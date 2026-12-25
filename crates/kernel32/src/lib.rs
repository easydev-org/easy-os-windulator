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

extern "win64" fn k32_get_proc_address(hmodule: HMODULE, lp_proc_name: LPCSTR) -> LPVOID {
    let name = unsafe { cstr_to_string(lp_proc_name) };
    if let Some(a) = lookup_kernel32(&name) { return a as LPVOID; }
    if let Some(a) = windulator_msvcrt::symbol_table().get(&name) { return *a as LPVOID; }
    for (_dll, tbl) in windulator_win32::symbol_tables() {
        if let Some(a) = tbl.get(&name) { return *a as LPVOID; }
    }
    let _ = hmodule;
    set_last_error(ERROR_PROC_NOT_FOUND);
    core::ptr::null_mut()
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

// ---- Phase 1c: kernel32 breadth needed by real CLI apps (curl, ...) ---------

use std::collections::HashMap as Map2;

static mut MODULE_HANDLES: Option<Map2<String, u64>> = None;
static mut STDHANDLES: [u64; 3] = [1, 2, 3];

const KNOWN_DLLS: &[&str] = &[
    "kernel32.dll", "kernelbase.dll", "ntdll.dll", "msvcrt.dll", "ucrtbase.dll",
    "ws2_32.dll", "wsock32.dll", "bcrypt.dll", "crypt32.dll", "normaliz.dll", "iphlpapi.dll",
    "secur32.dll", "user32.dll", "wldap32.dll", "advapi32.dll", "gdi32.dll", "shell32.dll",
    "shlwapi.dll", "ole32.dll", "oleaut32.dll", "version.dll", "winhttp.dll", "wininet.dll",
    "psapi.dll", "dbghelp.dll", "rpcrt4.dll", "comctl32.dll", "comdlg32.dll", "imm32.dll",
];
extern "win64" fn k32_get_module_handle_a(name: LPCSTR) -> HMODULE {
    if name.is_null() { return 0x140000000 as HMODULE; }
    let n = unsafe { cstr_to_string(name) }.to_ascii_lowercase();
    if !n.contains('.') { if KNOWN_DLLS.contains(&format!("{n}.dll").as_str()) { return 0x7ff800040000 as HMODULE; } }
    if KNOWN_DLLS.contains(&n.as_str()) {
        return match n.as_str() {
            "kernel32.dll" | "kernelbase.dll" | "ntdll.dll" => 0x7ff800000000 as HMODULE,
            "msvcrt.dll" | "ucrtbase.dll" => 0x7ff800010000 as HMODULE,
            _ => 0x7ff800020000 as HMODULE,
        };
    }
    set_last_error(126);
    core::ptr::null_mut()
}
extern "win64" fn k32_get_module_handle_w(name: LPCWSTR) -> HMODULE {
    if name.is_null() { return 0x140000000 as HMODULE; }
    let s = unsafe { wstr_to_string(name) };
    let mut b = s.into_bytes(); b.push(0);
    k32_get_module_handle_a(b.as_ptr() as LPCSTR)
}
extern "win64" fn k32_get_module_file_name_a(_h: HMODULE, buf: LPSTR, size: DWORD) -> DWORD {
    if buf.is_null() || size == 0 { return 0; }
    let path = std::env::args().nth(1).unwrap_or_else(|| "app.exe".into());
    let b = path.as_bytes();
    let n = b.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as DWORD
}
extern "win64" fn k32_get_module_file_name_w(_h: HMODULE, buf: LPWSTR, size: DWORD) -> DWORD {
    if buf.is_null() || size == 0 { return 0; }
    let path = std::env::args().nth(1).unwrap_or_else(|| "app.exe".into());
    let w: Vec<u16> = path.encode_utf16().collect();
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as DWORD
}
extern "win64" fn k32_query_performance_frequency(lp: *mut i64) -> BOOL {
    if lp.is_null() { return FALSE; }
    unsafe { *lp = 1_000_000; }
    TRUE
}
extern "win64" fn k32_get_tick_count64() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
extern "win64" fn k32_get_system_time_as_file_time(lp: *mut u64) {
    // FILETIME: 100ns intervals since 1601-01-01.
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as u64).unwrap_or(0);
    let ft = (secs + 11644473600) * 10_000_000;
    if !lp.is_null() { unsafe { *lp = ft; } }
}
extern "win64" fn k32_get_console_mode(_h: HANDLE, mode: *mut DWORD) -> BOOL {
    if !mode.is_null() { unsafe { *mode = 0; } }
    TRUE
}
extern "win64" fn k32_set_console_mode(_h: HANDLE, _mode: DWORD) -> BOOL { TRUE }
extern "win64" fn k32_get_console_screen_buffer_info(_h: HANDLE, info: *mut u8) -> BOOL {
    if info.is_null() { return FALSE; }
    unsafe {
        // CONSOLE_SCREEN_BUFFER_INFO: COORD size(4), COORD cursor(4),
        // WORD attrs(2), SMALL_RECT window(8), COORD max(4) = 22 bytes.
        for i in 0..22 { *info.add(i) = 0; }
        *(info as *mut u16) = 120; *(info.add(2) as *mut u16) = 30;
        *(info.add(8) as *mut u16) = 0x0007;
    }
    TRUE
}
extern "win64" fn k32_write_console_w(_h: HANDLE, buf: *const u16, len: DWORD, written: *mut DWORD, _reserved: *mut c_void) -> BOOL {
    if buf.is_null() { return FALSE; }
    let w = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    let s = String::from_utf16_lossy(w);
    write_console_bytes(s.as_bytes());
    if !written.is_null() { unsafe { *written = len; } }
    TRUE
}
extern "win64" fn k32_read_console_w(_h: HANDLE, _buf: *mut u16, _len: DWORD, read: *mut DWORD, _input: *mut c_void) -> BOOL {
    if !read.is_null() { unsafe { *read = 0; } }
    TRUE
}
fn write_console_bytes(data: &[u8]) {
    use std::io::Write;
    let _ = std::io::stdout().write_all(data);
    let _ = std::io::stdout().flush();
}
fn write_console_bytes_err(data: &[u8]) {
    use std::io::Write;
    let _ = std::io::stderr().write_all(data);
    let _ = std::io::stderr().flush();
}
extern "win64" fn k32_get_file_type(h: HANDLE) -> DWORD {
    match h as usize { 1 | 2 | 3 => 2 /* FILE_TYPE_CHAR */, 0 => 0, _ => 1 /* FILE_TYPE_DISK */ }
}
extern "win64" fn k32_set_std_handle(which: DWORD, h: HANDLE) -> BOOL {
    let i = match which { STD_INPUT_HANDLE => 0, STD_OUTPUT_HANDLE => 1, STD_ERROR_HANDLE => 2, _ => return FALSE };
    unsafe { STDHANDLES[i] = h as u64; }
    TRUE
}
extern "win64" fn k32_get_environment_variable_a(name: LPCSTR, buf: LPSTR, size: DWORD) -> DWORD {
    let n = unsafe { cstr_to_string(name) };
    match std::env::var(&n) {
        Ok(v) => {
            let b = v.as_bytes();
            if buf.is_null() || size as usize <= b.len() {
                return (b.len() + 1) as DWORD;
            }
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len()); *buf.add(b.len()) = 0; }
            b.len() as DWORD
        }
        Err(_) => { set_last_error(203 /* ERROR_ENVVAR_NOT_FOUND */); 0 }
    }
}
extern "win64" fn k32_get_current_process() -> HANDLE { 0xffffffffffffffffu64 as HANDLE }
extern "win64" fn k32_get_current_thread() -> HANDLE { 0xfffffffffffffffeu64 as HANDLE }
extern "win64" fn k32_close_handle(h: HANDLE) -> BOOL {
    let _ = h;
    TRUE
}
extern "win64" fn k32_acquire_srw_exclusive(_lock: *mut c_void) {}
extern "win64" fn k32_release_srw_exclusive(_lock: *mut c_void) {}
extern "win64" fn k32_acquire_srw_shared(_lock: *mut c_void) {}
extern "win64" fn k32_release_srw_shared(_lock: *mut c_void) {}
extern "win64" fn k32_try_acquire_srw_exclusive(_lock: *mut c_void) -> u8 { 1 }
extern "win64" fn k32_initialize_srw_lock(_lock: *mut c_void) {}
extern "win64" fn k32_init_once_begin(_init: *mut c_void) -> BOOL { TRUE }
extern "win64" fn k32_init_once_complete(_init: *mut c_void, _ctx: *mut c_void, _cb: usize) {}
extern "win64" fn k32_init_once_execute_once(_init: *mut c_void, cb: extern "win64" fn(*mut c_void, *mut c_void) -> BOOL, ctx: *mut c_void, param: *mut c_void) -> BOOL {
    let _ = param;
    unsafe { cb(_init, ctx) }
}
extern "win64" fn k32_init_cs_ex(cs: *mut c_void, _spin: DWORD, _flags: DWORD) -> BOOL { k32_init_cs(cs); TRUE }
extern "win64" fn k32_init_cs_and_spin(cs: *mut c_void, _spin: DWORD) -> BOOL { k32_init_cs(cs); TRUE }
extern "win64" fn k32_sleep_ex(ms: DWORD, _alertable: BOOL) -> DWORD { k32_sleep(ms); 0 }
extern "win64" fn k32_initialize_condition_variable(cv: *mut c_void) { if !cv.is_null() { unsafe { *(cv as *mut u64) = 0; } } }
extern "win64" fn k32_sleep_condition_variable_cs(cv: *mut c_void, cs: *mut c_void, _timeout: DWORD) -> BOOL {
    if !cv.is_null() { k32_leave_cs(cs); k32_enter_cs(cs); }
    TRUE
}
extern "win64" fn k32_wake_condition_variable(_cv: *mut c_void) {}
extern "win64" fn k32_wake_all_condition_variable(_cv: *mut c_void) {}

// synchronization: minimal single-thread semantics (events/mutexes are ids)
static mut SYNC_NEXT: u64 = 0x2000;
static mut SYNC_TYPES: Option<Map2<u64, u32>> = None;
fn new_sync(kind: u32) -> HANDLE {
    unsafe {
        let id = SYNC_NEXT; SYNC_NEXT += 1;
        if SYNC_TYPES.is_none() { SYNC_TYPES = Some(Map2::new()); }
        SYNC_TYPES.as_mut().unwrap().insert(id, kind);
        id as HANDLE
    }
}
extern "win64" fn k32_create_event_a(_attr: *mut c_void, _manual: BOOL, _initial: BOOL, name: LPCSTR) -> HANDLE {
    let _ = name;
    new_sync(1)
}
extern "win64" fn k32_create_event_w(_attr: *mut c_void, _manual: BOOL, _initial: BOOL, name: LPCWSTR) -> HANDLE {
    let _ = name;
    new_sync(1)
}
extern "win64" fn k32_set_event(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_reset_event(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_create_mutex_a(_attr: *mut c_void, _initial: BOOL, name: LPCSTR) -> HANDLE {
    let _ = name;
    new_sync(2)
}
extern "win64" fn k32_create_mutex_w(_attr: *mut c_void, _initial: BOOL, name: LPCWSTR) -> HANDLE {
    let _ = name;
    new_sync(2)
}
extern "win64" fn k32_release_mutex(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_wait_for_single_object(_h: HANDLE, _ms: DWORD) -> DWORD { 0 }
extern "win64" fn k32_wait_for_single_object_ex(_h: HANDLE, _ms: DWORD, _alert: BOOL) -> DWORD { 0 }
extern "win64" fn k32_wait_for_multiple_objects(count: DWORD, handles: *const HANDLE, _wait_all: BOOL, _ms: DWORD) -> DWORD {
    if count == 0 || handles.is_null() { return 0; }
    unsafe { for i in 0..count as usize { let _ = *handles.add(i); } }
    0
}
extern "win64" fn k32_duplicate_handle(_proc: HANDLE, src: HANDLE, _proc2: HANDLE, dst: *mut HANDLE, _access: DWORD, _inh: BOOL, _opts: DWORD) -> BOOL {
    if !dst.is_null() { unsafe { *dst = src; } }
    TRUE
}
extern "win64" fn k32_set_handle_information(h: HANDLE, _mask: DWORD, _flags: DWORD) -> BOOL { let _ = h; TRUE }
extern "win64" fn k32_get_overlapped_result(h: HANDLE, _ov: *mut c_void, transferred: *mut DWORD, _wait: BOOL) -> BOOL {
    let _ = h;
    if !transferred.is_null() { unsafe { *transferred = 0; } }
    TRUE
}
extern "win64" fn k32_cancel_io(_h: HANDLE, _ov: *mut c_void) -> BOOL { TRUE }

// virtual memory
extern "win64" fn k32_virtual_alloc(addr: LPVOID, size: SIZE_T, alloc_type: DWORD, protect: DWORD) -> LPVOID {
    let _ = (alloc_type, protect);
    let sz = (size + 0xfff) & !0xfff;
    let p = unsafe { mmap(addr as *mut u8, sz.max(0x1000), 3, 0x22, -1, 0) };
    if p == !0usize as *mut u8 { core::ptr::null_mut() } else { p as LPVOID }
}
extern "win64" fn k32_virtual_free(addr: LPVOID, _size: SIZE_T, _free_type: DWORD) -> BOOL {
    let _ = addr;
    TRUE
}
extern "win64" fn k32_get_system_info(si: *mut u8) -> () {
    if si.is_null() { return; }
    unsafe {
        for i in 0..48 { *si.add(i) = 0; }
        *(si as *mut u16) = 9;            // wProcessorArchitecture = AMD64
        *(si.add(4) as *mut u32) = 0x1000; // dwPageSize
        *(si.add(8) as *mut u64) = 0x10000; // lpMinimumApplicationAddress
        *(si.add(16) as *mut u64) = 0x7ffffffeffff; // lpMaximumApplicationAddress
        *(si.add(24) as *mut u64) = 1;    // dwActiveProcessorMask
        *(si.add(32) as *mut u32) = 1;    // dwNumberOfProcessors
        *(si.add(36) as *mut u32) = 8664; // dwProcessorType
        *(si.add(40) as *mut u32) = 0x10000; // dwAllocationGranularity
    }
}
extern "win64" fn k32_is_processor_feature_present(feature: DWORD) -> BOOL {
    let _ = feature;
    FALSE
}

// files
extern "win64" fn k32_create_file_a(path: LPCSTR, access: DWORD, share: DWORD, _sa: *mut c_void, disp: DWORD, flags: DWORD, _tmpl: HANDLE) -> HANDLE {
    let _ = (share, flags);
    let p = unsafe { cstr_to_string(path) };
    open_win_file(&p, access, disp)
}
extern "win64" fn k32_create_file_w(path: LPCWSTR, access: DWORD, share: DWORD, _sa: *mut c_void, disp: DWORD, flags: DWORD, _tmpl: HANDLE) -> HANDLE {
    let _ = (share, flags);
    let p = unsafe { wstr_to_string(path) };
    open_win_file(&p, access, disp)
}
fn open_win_file(p: &str, access: DWORD, disp: DWORD) -> HANDLE {
    let p = windulator_msvcrt::win_path(p);
    let mut o = std::fs::OpenOptions::new();
    o.read(access & 0x80000000 != 0 || disp == 3);
    o.write(access & 0x40000000 != 0 || disp == 2 || disp == 4);
    match disp {
        2 => { o.write(true).create(true).truncate(true); }
        4 => { o.write(true).create(true).append(true); }
        1 => { o.write(true).create_new(true); }
        3 => { o.write(true).create(true); }
        _ => {}
    }
    match o.open(&p) {
        Ok(f) => {
            use std::os::unix::io::IntoRawFd;
            let fd = f.into_raw_fd();
            unsafe { if FILES.is_none() { FILES = Some(Map2::new()); } FILES.as_mut().unwrap().insert(fd as u64 + 0x10000, fd); }
            (fd as u64 + 0x10000) as HANDLE
        }
        Err(_) => { set_last_error(2); core::ptr::null_mut() }
    }
}
static mut FILES: Option<Map2<u64, i32>> = None;
fn file_fd(h: HANDLE) -> Option<i32> {
    let v = h as u64;
    if (1..=3).contains(&v) { return Some((v - 1) as i32); }
    unsafe { FILES.as_ref().and_then(|m| m.get(&v).copied()) }
}
extern "win64" fn k32_read_file(h: HANDLE, buf: LPVOID, n: DWORD, read: *mut DWORD, _ov: *mut c_void) -> BOOL {
    if buf.is_null() { return FALSE; }
    let fd = match file_fd(h) { Some(f) => f, None => { set_last_error(6); return FALSE; } };
    let r = unsafe { libc_read(fd, buf as *mut u8, n as usize) };
    if r < 0 { set_last_error(2); return FALSE; }
    if !read.is_null() { unsafe { *read = r as DWORD; } }
    TRUE
}
extern "win64" fn k32_get_file_attributes_a(path: LPCSTR) -> DWORD {
    let p = unsafe { cstr_to_string(path) };
    match std::fs::metadata(&p) {
        Ok(m) => if m.is_dir() { 0x10 } else { 0x80 },
        Err(_) => { set_last_error(2); 0xffffffff }
    }
}
extern "win64" fn k32_get_file_attributes_w(path: LPCWSTR) -> DWORD {
    let p = unsafe { wstr_to_string(path) };
    match std::fs::metadata(&p) {
        Ok(m) => if m.is_dir() { 0x10 } else { 0x80 },
        Err(_) => { set_last_error(2); 0xffffffff }
    }
}
extern "win64" fn k32_find_first_file_a(spec: LPCSTR, data: *mut u8) -> HANDLE {
    let spec = unsafe { cstr_to_string(spec) };
    let (dir, pat) = match spec.rfind(['/', '\\']) { Some(i) => (&spec[..i.max(1)], &spec[i + 1..]), None => (".", spec.as_str()) };
    let mut entries: Vec<(String, bool, u64)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(if dir.is_empty() { "." } else { dir }) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !glob_match_simple(pat, &name) { continue; }
            let m = e.metadata().ok();
            entries.push((name, m.as_ref().map(|m| m.is_dir()).unwrap_or(false), m.map(|m| m.len()).unwrap_or(0)));
        }
    }
    if entries.is_empty() { set_last_error(2); return core::ptr::null_mut(); }
    unsafe {
        FIND_STATE.push(Some((entries, 0)));
        let id = FIND_STATE.len() - 1;
        fill_find_data(data, &FIND_STATE[id].as_ref().unwrap().0[0]);
        (id + 0x3000) as HANDLE
    }
}
static mut FIND_STATE: Vec<Option<(Vec<(String, bool, u64)>, usize)>> = Vec::new();
fn fill_find_data(data: *mut u8, e: &(String, bool, u64)) {
    if data.is_null() { return; }
    unsafe {
        for i in 0..320 { *data.add(i) = 0; }
        *(data as *mut u32) = if e.1 { 0x10 } else { 0x80 };
        *(data.add(32) as *mut u64) = e.2; // nFileSizeHigh/Low region (simplified)
        let nb = e.0.as_bytes();
        let n = nb.len().min(259);
        core::ptr::copy_nonoverlapping(nb.as_ptr(), data.add(44), n);
    }
}
fn glob_match_simple(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    fn go(p: &[char], n: &[char]) -> bool {
        if p.is_empty() { return n.is_empty(); }
        match p[0] {
            '*' => (0..=n.len()).any(|i| go(&p[1..], &n[i..])),
            '?' => !n.is_empty() && go(&p[1..], &n[1..]),
            c => !n.is_empty() && n[0].eq_ignore_ascii_case(&c) && go(&p[1..], &n[1..]),
        }
    }
    go(&p, &n)
}
extern "win64" fn k32_find_next_file_a(h: HANDLE, data: *mut u8) -> BOOL {
    unsafe {
        let id = h as usize;
        if id < 0x3000 || id - 0x3000 >= FIND_STATE.len() { set_last_error(18); return FALSE; }
        if let Some((entries, pos)) = FIND_STATE[id - 0x3000].as_mut() {
            if *pos >= entries.len() { set_last_error(18); return FALSE; }
            fill_find_data(data, &entries[*pos]);
            *pos += 1;
            return TRUE;
        }
    }
    FALSE
}
extern "win64" fn k32_find_close(h: HANDLE) -> BOOL {
    unsafe {
        let id = h as usize;
        if id >= 0x3000 && id - 0x3000 < FIND_STATE.len() { FIND_STATE[id - 0x3000] = None; }
    }
    TRUE
}
extern "win64" fn k32_get_full_path_name_w(path: LPCWSTR, buf: LPWSTR, size: DWORD, file_part: *mut *mut u16) -> DWORD {
    let p = unsafe { wstr_to_string(path) };
    let abs = std::fs::canonicalize(&p).map(|c| c.to_string_lossy().into_owned()).unwrap_or(p);
    let w: Vec<u16> = abs.encode_utf16().collect();
    if buf.is_null() || size == 0 { return w.len() as DWORD; }
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    if !file_part.is_null() {
        let mut last = 0usize;
        for i in 0..n { if w[i] == b'/' as u16 || w[i] == b'\\' as u16 { last = i + 1; } }
        unsafe { *file_part = buf.add(last); }
    }
    n as DWORD
}
extern "win64" fn k32_move_file_ex_a(old: LPCSTR, new: LPCSTR, _flags: DWORD) -> BOOL {
    let o = unsafe { cstr_to_string(old) };
    let n = unsafe { cstr_to_string(new) };
    match std::fs::rename(o, n) { Ok(_) => TRUE, Err(_) => { set_last_error(2); FALSE } }
}
extern "win64" fn k32_create_file_mapping_a(_hfile: HANDLE, _sa: *mut c_void, _prot: DWORD, _maxhi: DWORD, _maxlo: DWORD, name: LPCSTR) -> HANDLE {
    let _ = name;
    new_sync(3)
}
extern "win64" fn k32_map_view_of_file(_h: HANDLE, _access: DWORD, _offhi: DWORD, _offlo: DWORD, size: SIZE_T) -> LPVOID {
    let p = unsafe { mmap(core::ptr::null_mut(), size.max(0x1000), 3, 0x22, -1, 0) };
    if p == !0usize as *mut u8 { core::ptr::null_mut() } else { p as LPVOID }
}
extern "win64" fn k32_unmap_view_of_file(_addr: LPCVOID) -> BOOL { TRUE }
extern "win64" fn k32_peek_named_pipe(_h: HANDLE, _avail: *mut DWORD, _left: *mut DWORD, _r: *mut u8) -> BOOL { FALSE }
extern "win64" fn k32_wait_named_pipe_a(_name: LPCSTR, _timeout: DWORD) -> BOOL { FALSE }
extern "win64" fn k32_get_file_time(_h: HANDLE, c: *mut u64, a: *mut u64, w: *mut u64) -> BOOL {
    if !c.is_null() { unsafe { *c = 0; } }
    if !a.is_null() { unsafe { *a = 0; } }
    if !w.is_null() { unsafe { *w = 0; } }
    TRUE
}
extern "win64" fn k32_set_file_time(_h: HANDLE, _c: *const u64, _a: *const u64, _w: *const u64) -> BOOL { TRUE }
extern "win64" fn k32_file_time_to_system_time(ft: *const u64, st: *mut SYSTEMTIME) -> BOOL {
    if ft.is_null() || st.is_null() { return FALSE; }
    let t = unsafe { (*ft / 10_000_000) as i64 - 11644473600 };
    let days = t.div_euclid(86400);
    let rem = t.rem_euclid(86400);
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
    unsafe {
        *st = SYSTEMTIME {
            wYear: year as u16, wMonth: m as u16, wDayOfWeek: (days + 4).rem_euclid(7) as u16,
            wDay: d as u16, wHour: (rem / 3600) as u16, wMinute: ((rem % 3600) / 60) as u16,
            wSecond: (rem % 60) as u16, wMilliseconds: 0,
        };
    }
    TRUE
}
extern "win64" fn k32_system_time_to_file_time(st: *const SYSTEMTIME, ft: *mut u64) -> BOOL {
    if st.is_null() || ft.is_null() { return FALSE; }
    let s = unsafe { &*st };
    let (y, m, d) = (s.wYear as i64, s.wMonth as i64, s.wDay as i64);
    let yadj = if m <= 2 { y - 1 } else { y };
    let era = if yadj >= 0 { yadj } else { yadj - 399 } / 400;
    let yoe = yadj - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let secs = days * 86400 + s.wHour as i64 * 3600 + s.wMinute as i64 * 60 + s.wSecond as i64;
    unsafe { *ft = ((secs + 11644473600) * 10_000_000) as u64; }
    TRUE
}
extern "win64" fn k32_compare_file_time(a: *const u64, b: *const u64) -> i32 {
    if a.is_null() || b.is_null() { return 0; }
    let (x, y) = unsafe { (*a, *b) };
    if x < y { -1 } else if x > y { 1 } else { 0 }
}
extern "win64" fn k32_get_time_zone_information(tz: *mut u8) -> DWORD {
    if !tz.is_null() { unsafe { for i in 0..172 { *tz.add(i) = 0; } } }
    0
}
extern "win64" fn k32_format_message_a(_flags: DWORD, _src: LPVOID, _id: DWORD, _lang: DWORD, buf: LPSTR, size: DWORD, _args: *mut c_void) -> DWORD {
    if buf.is_null() || size == 0 { return 0; }
    let msg = b"error\0";
    let n = (msg.len() - 1).min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(msg.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as DWORD
}
extern "win64" fn k32_get_version() -> DWORD { 0x000A0000 } // 10.0
extern "win64" fn k32_verify_version_info_w(_info: *mut c_void, _type: DWORD, _cond: u64) -> BOOL { TRUE }
extern "win64" fn k32_ver_set_condition_mask(_mask: u64, _type: u32, _cond: u8) -> u64 { 0 }
extern "win64" fn k32_set_console_ctrl_handler(_h: usize) -> BOOL { TRUE }
extern "win64" fn k32_terminate_process(h: HANDLE, code: UINT) -> BOOL { let _ = (h, code); std::process::exit((code & 0xff) as i32) }
extern "win64" fn k32_load_library_a(name: LPCSTR) -> HMODULE {
    if name.is_null() { return 0x140000000 as HMODULE; }
    let _ = unsafe { cstr_to_string(name) };
    0x7ff800020000 as HMODULE
}
extern "win64" fn k32_load_library_w(name: LPCWSTR) -> HMODULE {
    if name.is_null() { return 0x140000000 as HMODULE; }
    0x7ff800020000 as HMODULE
}
extern "win64" fn k32_free_library(_h: HMODULE) -> BOOL { TRUE }
extern "win64" fn k32_global_alloc(_flags: UINT, bytes: SIZE_T) -> LPVOID { k32_heap_alloc(core::ptr::null_mut(), bytes) }
extern "win64" fn k32_global_free(_mem: LPVOID) -> LPVOID { core::ptr::null_mut() }
extern "win64" fn k32_local_alloc(_flags: UINT, bytes: SIZE_T) -> LPVOID { k32_heap_alloc(core::ptr::null_mut(), bytes) }
extern "win64" fn k32_local_free(_mem: LPVOID) -> LPVOID { core::ptr::null_mut() }
extern "win64" fn k32_output_debug_string_a(_fmt: *const u8, _args: *const u64) {}
extern "win64" fn k32_set_environment_variable_a(_name: LPCSTR, _val: LPCSTR, _overwrite: BOOL) -> BOOL { FALSE }
extern "win64" fn k32_get_command_line_w() -> LPWSTR {
    let s = std::env::args().collect::<Vec<_>>().join(" ");
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}
extern "win64" fn k32_get_full_path_name_a(path: LPCSTR, buf: LPSTR, size: DWORD, file_part: *mut LPSTR) -> DWORD {
    let p = unsafe { cstr_to_string(path) };
    let abs = p;
    let b = abs.as_bytes();
    if buf.is_null() || size == 0 { return b.len() as DWORD; }
    let n = b.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    if !file_part.is_null() { unsafe { *file_part = buf; } }
    n as DWORD
}

extern "C" {
    #[link_name = "read"] fn libc_read(fd: i32, buf: *mut u8, n: usize) -> isize;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}


extern "win64" fn k32_create_thread(_sa: *mut c_void, _stack: SIZE_T, start: usize, param: *mut c_void, _flags: DWORD, _tid: *mut DWORD) -> HANDLE {
    let f: extern "win64" fn(*mut c_void) -> DWORD = unsafe { core::mem::transmute(start) };
    let p = param as usize;
    let h = std::thread::spawn(move || { f(p as *mut c_void); });
    std::mem::forget(h);
    new_sync(4)
}
extern "win64" fn k32_create_toolhelp32_snapshot(_flags: DWORD, _pid: DWORD) -> HANDLE { new_sync(5) }
extern "win64" fn k32_module32_first(_h: HANDLE, _entry: *mut u8) -> BOOL { FALSE }
extern "win64" fn k32_module32_next(_h: HANDLE, _entry: *mut u8) -> BOOL { FALSE }
extern "win64" fn k32_rtl_virtual_unwind(_handler: *mut c_void, _image: u64, _pc: u64, _func: *mut u8, _ctx: *mut c_void, _ctxptrs: *mut c_void) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn k32_get_current_directory_a(buf: LPSTR, size: DWORD) -> DWORD {
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into());
    let b = cwd.as_bytes();
    if buf.is_null() || size as usize <= b.len() { return (b.len() + 1) as DWORD; }
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len()); *buf.add(b.len()) = 0; }
    b.len() as DWORD
}
extern "win64" fn k32_get_current_directory_w(buf: LPWSTR, size: DWORD) -> DWORD {
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into());
    let w: Vec<u16> = cwd.encode_utf16().collect();
    if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as DWORD; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    w.len() as DWORD
}
extern "win64" fn k32_set_current_directory_a(path: LPCSTR) -> BOOL {
    match std::env::set_current_dir(unsafe { cstr_to_string(path) }) { Ok(_) => TRUE, Err(_) => FALSE }
}
extern "win64" fn k32_set_current_directory_w(path: LPCWSTR) -> BOOL {
    match std::env::set_current_dir(unsafe { wstr_to_string(path) }) { Ok(_) => TRUE, Err(_) => FALSE }
}

pub fn extra_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("GetModuleHandleA", k32_get_module_handle_a as usize),
        ("GetModuleHandleW", k32_get_module_handle_w as usize),
        ("GetModuleFileNameA", k32_get_module_file_name_a as usize),
        ("GetModuleFileNameW", k32_get_module_file_name_w as usize),
        ("QueryPerformanceFrequency", k32_query_performance_frequency as usize),
        ("GetTickCount64", k32_get_tick_count64 as usize),
        ("GetSystemTimeAsFileTime", k32_get_system_time_as_file_time as usize),
        ("GetConsoleMode", k32_get_console_mode as usize),
        ("SetConsoleMode", k32_set_console_mode as usize),
        ("GetConsoleScreenBufferInfo", k32_get_console_screen_buffer_info as usize),
        ("WriteConsoleW", k32_write_console_w as usize),
        ("ReadConsoleW", k32_read_console_w as usize),
        ("GetFileType", k32_get_file_type as usize),
        ("SetStdHandle", k32_set_std_handle as usize),
        ("GetEnvironmentVariableA", k32_get_environment_variable_a as usize),
        ("GetCurrentProcess", k32_get_current_process as usize),
        ("GetCurrentThread", k32_get_current_thread as usize),
        ("CloseHandle", k32_close_handle as usize),
        ("AcquireSRWLockExclusive", k32_acquire_srw_exclusive as usize),
        ("ReleaseSRWLockExclusive", k32_release_srw_exclusive as usize),
        ("AcquireSRWLockShared", k32_acquire_srw_shared as usize),
        ("ReleaseSRWLockShared", k32_release_srw_shared as usize),
        ("TryAcquireSRWLockExclusive", k32_try_acquire_srw_exclusive as usize),
        ("InitializeSRWLock", k32_initialize_srw_lock as usize),
        ("InitOnceBeginInitialize", k32_init_once_begin as usize),
        ("InitOnceComplete", k32_init_once_complete as usize),
        ("InitOnceExecuteOnce", k32_init_once_execute_once as usize),
        ("InitializeCriticalSectionEx", k32_init_cs_ex as usize),
        ("InitializeCriticalSectionAndSpinCount", k32_init_cs_and_spin as usize),
        ("SleepEx", k32_sleep_ex as usize),
        ("InitializeConditionVariable", k32_initialize_condition_variable as usize),
        ("SleepConditionVariableCS", k32_sleep_condition_variable_cs as usize),
        ("WakeConditionVariable", k32_wake_condition_variable as usize),
        ("WakeAllConditionVariable", k32_wake_all_condition_variable as usize),
        ("CreateEventA", k32_create_event_a as usize),
        ("CreateEventW", k32_create_event_w as usize),
        ("SetEvent", k32_set_event as usize),
        ("ResetEvent", k32_reset_event as usize),
        ("CreateMutexA", k32_create_mutex_a as usize),
        ("CreateMutexW", k32_create_mutex_w as usize),
        ("ReleaseMutex", k32_release_mutex as usize),
        ("WaitForSingleObject", k32_wait_for_single_object as usize),
        ("WaitForSingleObjectEx", k32_wait_for_single_object_ex as usize),
        ("WaitForMultipleObjects", k32_wait_for_multiple_objects as usize),
        ("DuplicateHandle", k32_duplicate_handle as usize),
        ("SetHandleInformation", k32_set_handle_information as usize),
        ("GetOverlappedResult", k32_get_overlapped_result as usize),
        ("CancelIo", k32_cancel_io as usize),
        ("VirtualAlloc", k32_virtual_alloc as usize),
        ("VirtualFree", k32_virtual_free as usize),
        ("GetSystemInfo", k32_get_system_info as usize),
        ("IsProcessorFeaturePresent", k32_is_processor_feature_present as usize),
        ("CreateFileA", k32_create_file_a as usize),
        ("CreateFileW", k32_create_file_w as usize),
        ("ReadFile", k32_read_file as usize),
        ("GetFileAttributesA", k32_get_file_attributes_a as usize),
        ("GetFileAttributesW", k32_get_file_attributes_w as usize),
        ("FindFirstFileA", k32_find_first_file_a as usize),
        ("FindNextFileA", k32_find_next_file_a as usize),
        ("FindClose", k32_find_close as usize),
        ("GetFullPathNameW", k32_get_full_path_name_w as usize),
        ("GetFullPathNameA", k32_get_full_path_name_a as usize),
        ("MoveFileExA", k32_move_file_ex_a as usize),
        ("CreateFileMappingA", k32_create_file_mapping_a as usize),
        ("MapViewOfFile", k32_map_view_of_file as usize),
        ("UnmapViewOfFile", k32_unmap_view_of_file as usize),
        ("PeekNamedPipe", k32_peek_named_pipe as usize),
        ("WaitNamedPipeA", k32_wait_named_pipe_a as usize),
        ("GetFileTime", k32_get_file_time as usize),
        ("SetFileTime", k32_set_file_time as usize),
        ("FileTimeToSystemTime", k32_file_time_to_system_time as usize),
        ("SystemTimeToFileTime", k32_system_time_to_file_time as usize),
        ("CompareFileTime", k32_compare_file_time as usize),
        ("GetTimeZoneInformation", k32_get_time_zone_information as usize),
        ("FormatMessageA", k32_format_message_a as usize),
        ("GetVersion", k32_get_version as usize),
        ("VerifyVersionInfoW", k32_verify_version_info_w as usize),
        ("VerSetConditionMask", k32_ver_set_condition_mask as usize),
        ("SetConsoleCtrlHandler", k32_set_console_ctrl_handler as usize),
        ("TerminateProcess", k32_terminate_process as usize),
        ("LoadLibraryA", k32_load_library_a as usize),
        ("LoadLibraryW", k32_load_library_w as usize),
        ("FreeLibrary", k32_free_library as usize),
        ("GlobalAlloc", k32_global_alloc as usize),
        ("GlobalFree", k32_global_free as usize),
        ("LocalAlloc", k32_local_alloc as usize),
        ("LocalFree", k32_local_free as usize),
        ("OutputDebugStringA", k32_output_debug_string_a as usize),
        ("SetEnvironmentVariableA", k32_set_environment_variable_a as usize),
        ("GetCommandLineW", k32_get_command_line_w as usize),
        ("CreateThread", k32_create_thread as usize),
        ("CreateToolhelp32Snapshot", k32_create_toolhelp32_snapshot as usize),
        ("Module32First", k32_module32_first as usize),
        ("Module32Next", k32_module32_next as usize),
        ("RtlVirtualUnwind", k32_rtl_virtual_unwind as usize),
        ("GetCurrentDirectoryA", k32_get_current_directory_a as usize),
        ("GetCurrentDirectoryW", k32_get_current_directory_w as usize),
        ("SetCurrentDirectoryA", k32_set_current_directory_a as usize),
        ("SetCurrentDirectoryW", k32_set_current_directory_w as usize),
    ]
}

pub fn export_table() -> Vec<(&'static str, usize)> {
    let _ = k32_dummy;
    let mut v = vec![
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
    ];
    v.extend(extra_exports());
    v
}

pub fn symbol_table() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for (n, a) in export_table() { m.insert(n.to_string(), a as u64); }
    m
}
