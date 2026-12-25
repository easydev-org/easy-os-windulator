//! windulator-kernel32 — minimal kernel32.dll implementation (phase 0).
//!
//! Exports a table of Win64 functions so PE import binding can resolve
//! kernel32 imports by name. All functions use the Microsoft x64 ABI
//! (`extern "win64"`), which Rust supports natively on x86_64.
//!
//! Phase 0 covers console output (GetStdHandle/WriteFile), last-error,
//! process exit, and a few memory/time helpers, enough for a minimal
//! mingw-linked hello program to run under `windulator-rt` on Linux.

use std::cell::RefCell;
use std::collections::HashMap;
use core::ffi::c_void;

use windulator_peapi::*;

thread_local! {
    static LAST_ERROR: RefCell<u32> = const { RefCell::new(0) };
}

fn set_last_error(e: DWORD) {
    LAST_ERROR.with(|c| *c.borrow_mut() = e);
}

// ---- console ----------------------------------------------------------------

extern "win64" fn k32_get_std_handle(n_std_handle: DWORD) -> HANDLE {
    match n_std_handle {
        STD_INPUT_HANDLE => 1 as HANDLE,
        STD_OUTPUT_HANDLE => 2 as HANDLE,
        STD_ERROR_HANDLE => 3 as HANDLE,
        _ => { set_last_error(ERROR_INVALID_HANDLE); 0 as HANDLE }
    }
}

extern "win64" fn k32_write_file(
    h_file: HANDLE,
    lp_buffer: LPCVOID,
    n_number_of_bytes_to_write: DWORD,
    lp_number_of_bytes_written: *mut DWORD,
    _lp_overlapped: *mut c_void,
) -> BOOL {
    if lp_buffer.is_null() {
        set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let data = unsafe { core::slice::from_raw_parts(lp_buffer as *const u8, n_number_of_bytes_to_write as usize) };
    let hval = h_file as usize;
    use std::io::Write;
    let ok = if hval == 3 {
        let mut e = std::io::stderr();
        e.write_all(data).is_ok()
    } else {
        let mut o = std::io::stdout();
        o.write_all(data).is_ok()
    };
    if !lp_number_of_bytes_written.is_null() {
        unsafe { *lp_number_of_bytes_written = if ok { n_number_of_bytes_to_write } else { 0 }; }
    }
    if ok { TRUE } else { set_last_error(ERROR_INVALID_HANDLE); FALSE }
}

extern "win64" fn k32_get_last_error() -> DWORD {
    LAST_ERROR.with(|c| *c.borrow())
}
extern "win64" fn k32_set_last_error(err: DWORD) {
    set_last_error(err);
}
extern "win64" fn k32_exit_process(u_exit_code: UINT) {
    std::process::exit((u_exit_code & 0xff) as i32);
}
extern "win64" fn k32_get_current_process_id() -> DWORD { std::process::id() }
extern "win64" fn k32_get_current_thread_id() -> DWORD { 1 }

extern "win64" fn k32_get_tick_count() -> DWORD {
    use std::time::{SystemTime, UNIX_EPOCH};
    (SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u32).unwrap_or(0))
}

extern "win64" fn k32_query_performance_counter(lp: *mut i64) -> BOOL {
    use std::time::{SystemTime, UNIX_EPOCH};
    if lp.is_null() { set_last_error(ERROR_INVALID_PARAMETER); return FALSE; }
    let us = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros() as i64).unwrap_or(0);
    unsafe { *lp = us; }
    TRUE
}

extern "win64" fn k32_get_system_time(lp: *mut SYSTEMTIME) {
    if lp.is_null() { return; }
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    let dow = (days + 4).rem_euclid(7) as u16;
    let st = SYSTEMTIME {
        wYear: year as u16, wMonth: m as u16, wDayOfWeek: dow, wDay: d as u16,
        wHour: (rem / 3600) as u16, wMinute: ((rem % 3600) / 60) as u16,
        wSecond: (rem % 60) as u16, wMilliseconds: 0,
    };
    unsafe { *lp = st; }
}

// ---- memory -----------------------------------------------------------------

extern "win64" fn k32_get_process_heap() -> HANDLE { 0x1000 as HANDLE }
extern "win64" fn k32_heap_alloc(_heap: HANDLE, dw_bytes: SIZE_T) -> LPVOID {
    let mut v = Vec::<u8>::with_capacity(dw_bytes.max(1));
    let p = v.as_mut_ptr() as LPVOID;
    std::mem::forget(v);
    p
}
extern "win64" fn k32_heap_free(_heap: HANDLE, _mem: LPVOID) -> BOOL { TRUE }

extern "win64" fn k32_get_command_line_a() -> LPSTR {
    let s = std::env::args().collect::<Vec<_>>().join(" ") + "\0";
    let b = s.into_bytes();
    let p = b.as_ptr() as LPSTR;
    std::mem::forget(b);
    p
}

// ---- module / proc lookup ---------------------------------------------------

extern "win64" fn k32_get_proc_address(_hmodule: HMODULE, lp_proc_name: LPCSTR) -> LPVOID {
    let name = unsafe { cstr_to_string(lp_proc_name) };
    match lookup_kernel32(&name) {
        Some(a) => a as LPVOID,
        None => { set_last_error(ERROR_PROC_NOT_FOUND); core::ptr::null_mut() }
    }
}

pub fn lookup_kernel32(name: &str) -> Option<usize> {
    for (n, f) in export_table() {
        if n.eq_ignore_ascii_case(name) { return Some(f); }
    }
    None
}

pub fn export_table() -> Vec<(&'static str, usize)> {
    vec![
        ("GetStdHandle", k32_get_std_handle as usize),
        ("WriteFile", k32_write_file as usize),
        ("GetLastError", k32_get_last_error as usize),
        ("SetLastError", k32_set_last_error as usize),
        ("ExitProcess", k32_exit_process as usize),
        ("GetCurrentProcessId", k32_get_current_process_id as usize),
        ("GetCurrentThreadId", k32_get_current_thread_id as usize),
        ("GetTickCount", k32_get_tick_count as usize),
        ("QueryPerformanceCounter", k32_query_performance_counter as usize),
        ("GetSystemTime", k32_get_system_time as usize),
        ("GetProcessHeap", k32_get_process_heap as usize),
        ("HeapAlloc", k32_heap_alloc as usize),
        ("HeapFree", k32_heap_free as usize),
        ("GetCommandLineA", k32_get_command_line_a as usize),
        ("GetProcAddress", k32_get_proc_address as usize),
    ]
}

pub fn symbol_table() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for (n, a) in export_table() { m.insert(n.to_string(), a as u64); }
    m
}
