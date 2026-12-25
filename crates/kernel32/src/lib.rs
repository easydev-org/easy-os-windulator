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

fn k32_dummy() {}

// ---- TLS (phase 1) ----------------------------------------------------------
// We keep a small fixed TLS slot table per thread (single-threaded for now).
thread_local! {
    static TLS_VALUES: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}
extern "win64" fn k32_tls_alloc() -> DWORD {
    TLS_VALUES.with(|t| { let mut v = t.borrow_mut(); v.push(0); (v.len() - 1) as DWORD })
}
extern "win64" fn k32_tls_get_value(index: DWORD) -> LPVOID {
    TLS_VALUES.with(|t| { let v = t.borrow(); v.get(index as usize).copied().unwrap_or(0) as LPVOID })
}
extern "win64" fn k32_tls_set_value(index: DWORD, val: LPVOID) -> BOOL {
    TLS_VALUES.with(|t| { let mut v = t.borrow_mut(); if (index as usize) < v.len() { v[index as usize] = val as u64; TRUE } else { FALSE } })
}
extern "win64" fn k32_tls_free(index: DWORD) -> BOOL { let _ = index; TRUE }

// ---- critical sections (single-threaded: no-op that records value) ---------
extern "win64" fn k32_enter_cs(cs: *mut c_void) -> () { if !cs.is_null() { unsafe { *(cs as *mut i32) = 1; } } }
extern "win64" fn k32_leave_cs(cs: *mut c_void) -> () { if !cs.is_null() { unsafe { *(cs as *mut i32) = 0; } } }
extern "win64" fn k32_init_cs(cs: *mut c_void) -> () { if !cs.is_null() { unsafe { *(cs as *mut i32) = 0; } } }
extern "win64" fn k32_delete_cs(cs: *mut c_void) -> () { let _ = cs; }
extern "win64" fn k32_sleep(ms: DWORD) -> () { std::thread::sleep(std::time::Duration::from_millis(ms as u64)); }
extern "win64" fn k32_set_uef(f: *mut c_void) -> *mut c_void { let _ = f; core::ptr::null_mut() }
extern "win64" fn k32_is_dbcs_lead_byte_ex(_cp: UINT, _b: DWORD) -> BOOL { FALSE }

// MultiByteToWideChar / WideCharToMultiByte (CP_ACP=0, CP_UTF8=65001).
extern "win64" fn k32_multibyte_to_widechar(cp: UINT, _flags: DWORD, src: LPCSTR, srclen: INT, dst: LPWSTR, dstlen: INT) -> INT {
    let bytes: Vec<u8> = if srclen < 0 {
        let n = if src.is_null() { 0 } else { unsafe { let mut n = 0usize; while *src.add(n) != 0 { n += 1; } n } };
        if n == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(src, n).to_vec() } }
    } else { unsafe { core::slice::from_raw_parts(src, srclen as usize).to_vec() } };
    let text = if cp == 65001 { String::from_utf8_lossy(&bytes).into_owned() } else { bytes.iter().map(|&b| b as char).collect::<String>() };
    let wide: Vec<u16> = text.encode_utf16().collect();
    if dst.is_null() || dstlen == 0 { return (wide.len() + if srclen < 0 { 1 } else { 0 }) as INT; }
    let n = wide.len().min(dstlen as usize);
    unsafe { core::ptr::copy_nonoverlapping(wide.as_ptr(), dst, n); }
    if srclen < 0 && (n as INT) < dstlen { unsafe { *dst.add(n) = 0; } }
    n as INT
}
extern "win64" fn k32_widechar_to_multibyte(cp: UINT, _flags: DWORD, src: LPCWSTR, srclen: INT, dst: LPSTR, dstlen: INT, _defchar: LPCSTR, _useddef: *mut BOOL) -> INT {
    let w: Vec<u16> = if srclen < 0 {
        let n = if src.is_null() { 0 } else { unsafe { let mut n = 0usize; while *src.add(n) != 0 { n += 1; } n } };
        if n == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(src, n).to_vec() } }
    } else { unsafe { core::slice::from_raw_parts(src, srclen as usize).to_vec() } };
    let text = String::from_utf16_lossy(&w);
    let bytes: Vec<u8> = if cp == 65001 { text.into_bytes() } else { text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect() };
    if dst.is_null() || dstlen == 0 { return (bytes.len() + if srclen < 0 { 1 } else { 0 }) as INT; }
    let n = bytes.len().min(dstlen as usize);
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, n); }
    if srclen < 0 && (n as INT) < dstlen { unsafe { *dst.add(n) = 0; } }
    n as INT
}

// Virtual memory stubs.
extern "win64" fn k32_virtual_query(addr: LPVOID, buf: *mut c_void, len: SIZE_T) -> SIZE_T {
    if !buf.is_null() && len >= 48 {
        unsafe {
            let p = buf as *mut u8;
            *(p as *mut u64) = addr as u64;            // BaseAddress
            *(p.add(8) as *mut u64) = addr as u64;     // AllocationBase
            *(p.add(16) as *mut u32) = 0;              // AllocationProtect
            *(p.add(24) as *mut u64) = 0x10000;        // RegionSize
            *(p.add(32) as *mut u32) = 0x1000;         // State = MEM_COMMIT
            *(p.add(36) as *mut u32) = 0x04;           // Protect = PAGE_READWRITE
            *(p.add(40) as *mut u32) = 0x20000;        // Type = MEM_PRIVATE
        }
        48
    } else { 0 }
}
extern "win64" fn k32_virtual_protect(addr: LPVOID, size: SIZE_T, newprot: DWORD, old: *mut DWORD) -> BOOL {
    let _ = (addr, size, newprot);
    if !old.is_null() { unsafe { *old = 0x04; } }
    TRUE
}

pub fn export_table() -> Vec<(&'static str, usize)> {
    let _ = k32_dummy;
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
        ("TlsAlloc", k32_tls_alloc as usize),
        ("TlsGetValue", k32_tls_get_value as usize),
        ("TlsSetValue", k32_tls_set_value as usize),
        ("TlsFree", k32_tls_free as usize),
        ("EnterCriticalSection", k32_enter_cs as usize),
        ("LeaveCriticalSection", k32_leave_cs as usize),
        ("InitializeCriticalSection", k32_init_cs as usize),
        ("DeleteCriticalSection", k32_delete_cs as usize),
        ("Sleep", k32_sleep as usize),
        ("SetUnhandledExceptionFilter", k32_set_uef as usize),
        ("IsDBCSLeadByteEx", k32_is_dbcs_lead_byte_ex as usize),
        ("MultiByteToWideChar", k32_multibyte_to_widechar as usize),
        ("WideCharToMultiByte", k32_widechar_to_multibyte as usize),
        ("VirtualQuery", k32_virtual_query as usize),
        ("VirtualProtect", k32_virtual_protect as usize),
    ]
}

pub fn symbol_table() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for (n, a) in export_table() { m.insert(n.to_string(), a as u64); }
    m
}
