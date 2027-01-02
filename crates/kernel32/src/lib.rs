//! windulator-kernel32 — minimal kernel32.dll implementation (phase 0).
//!
//! Exports a table of Win64 functions so PE import binding can resolve
//! kernel32 imports by name. All functions use the Microsoft x64 ABI
//! (`extern "win64"`), which Rust supports natively on x86_64.
//!
//! Phase 0 covers console output (GetStdHandle/WriteFile), last-error,
//! process exit, and a few memory/time helpers, enough for a minimal
//! mingw-linked hello program to run under `windulator-rt` on Linux.

/// Single-write trace helper: writes the formatted line to stderr fd 2 in one
/// write(2) so concurrent threads never interleave inside a trace line.
pub(crate) fn trace_enabled() -> bool {
    if std::env::var_os("WINDULATOR_TRACE_SYNC_HOST").is_none() {
        return std::env::var_os("WINDULATOR_TRACE_SYNC").is_some();
    }
    // Only the root (host) process traces; children inherit the pid through
    // the environment so they can compare against their own pid.
    let me = windulator_sys::process::id();
    let hp: u32 = match std::env::var("WINDULATOR_TRACE_HOST_PID") {
        Ok(v) => v.trim().parse().unwrap_or(0),
        Err(_) => { std::env::set_var("WINDULATOR_TRACE_HOST_PID", me.to_string()); me }
    };
    me == hp
}
pub(crate) fn raw_trace(args: core::fmt::Arguments) {
    use std::io::Write;
    let mut buf = Vec::with_capacity(128);
    let _ = buf.write_fmt(args);
    buf.push(b'\n');
    let _ = windulator_sys::stdio_write(2, &buf);
}

/// Trace-only: first bytes of a buffer as hex (for pipe payload debugging).
pub(crate) fn hexdump_full(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b { s.push_str(&format!("{:02x}", x)); }
    s
}
pub(crate) fn hexdump_head(b: &[u8], n: usize) -> String {
    let m = b.len().min(n);
    let mut s = String::new();
    for x in &b[..m] { s.push_str(&format!("{:02x}", x)); }
    s
}

/// Trace-only helper: "module+0xRVA" of the guest caller of the current API.
/// Scans the host stack upwards for the nearest return address that lies in
/// a loaded PE module's executable range (the Win32 call boundary).
pub(crate) fn guest_caller_tag() -> String {
    let anchor = 0u64;
    let sp = (&anchor as *const u64) as usize;
    let mut out: Vec<String> = Vec::new();
    unsafe {
        for i in 0..1024usize {
            let a = sp + i * 8;
            if !windulator_sys::mem_range_ok(a, 8, false) { break; }
            let v = *(a as *const u64);
            if v < 0x10000 { continue; }
            if let Some(m) = windulator_win32::dllmgr::find_module_by_addr(v) {
                if windulator_win32::seh::is_pe_code(v) {
                    let tag = format!("{}+{:#x}", m.name, v - m.base);
                    if !out.contains(&tag) { out.push(tag); }
                    if out.len() >= 8 { break; }
                }
            }
        }
    }
    if out.is_empty() { "?".into() } else { out.join(",") }
}
use std::cell::{Cell, RefCell, UnsafeCell};
// host libc primitives (read/write/mmap/str*/memset/...) from the sys boundary
use windulator_sys::libc::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use core::ffi::c_void;
mod threadpool;

use windulator_peapi::*;

thread_local! {
    static LAST_ERROR: RefCell<u32> = const { RefCell::new(0) };
}

fn set_last_error(e: DWORD) {
    LAST_ERROR.with(|c| *c.borrow_mut() = e);
}

// ---- console ----------------------------------------------------------------

// Standard handles are tagged values: low 3 bits are the fd (0/1/2), high
// bits are a tag so they never collide with opened file handles (0x10000+fd).
pub const STD_HANDLE_TAG: u64 = 0x100;
extern "win64" fn k32_get_std_handle(n_std_handle: DWORD) -> HANDLE {
    match n_std_handle {
        STD_INPUT_HANDLE => (STD_HANDLE_TAG + 0) as HANDLE,
        STD_OUTPUT_HANDLE => (STD_HANDLE_TAG + 1) as HANDLE,
        STD_ERROR_HANDLE => (STD_HANDLE_TAG + 2) as HANDLE,
        _ => { set_last_error(ERROR_INVALID_HANDLE); 0 as HANDLE }
    }
}

/// OVERLAPPED (x64): Internal@0, InternalHigh@8, Offset@16, OffsetHigh@20,
/// hEvent@24.
unsafe fn overlapped_offset(ov: *mut c_void) -> i64 {
    let p = ov as *const u8;
    let lo = *(p.add(16) as *const u32) as u64;
    let hi = *(p.add(20) as *const u32) as u64;
    ((hi << 32) | lo) as i64
}
unsafe fn overlapped_complete(ov: *mut c_void, bytes: u32, ok: bool) {
    let p = ov as *mut u8;
    *(p as *mut u64) = if ok { 0 } else { 0xC000_0001 }; // STATUS_SUCCESS / UNSUCCESSFUL
    *(p.add(8) as *mut u64) = bytes as u64;
    let ev = *(p.add(24) as *const u64) as HANDLE;
    if !ev.is_null() { k32_set_event(ev); }
}
/// Complete an overlapped operation on file handle `h`: sets the OVERLAPPED
/// status/bytes + event and, when the handle is associated with an I/O
/// completion port, queues a completion packet (key, ov, bytes, status).
unsafe fn overlapped_complete_h(h: u64, ov: *mut c_void, bytes: u32, ok: bool) {
    overlapped_complete(ov, bytes, ok);
    if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
        eprintln!("[iocp] complete_h h={:#x} ov={:#x} bytes={} ok={}", h, ov as u64, bytes, ok);
    }
    if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
        let ev = unsafe { *((ov as *const u8).add(24) as *const u64) };
        eprintln!("[iocp] complete_h ov event={:#x} (assoc={:?})", ev, crate::iocp_assoc().lock().unwrap().get(&h));
    }
    crate::iocp_post_for(h, ov as u64, bytes, if ok { 0 } else { 0xC000_0001 });
}
extern "win64" fn k32_write_file(
    h_file: HANDLE,
    lp_buffer: LPCVOID,
    n_number_of_bytes_to_write: DWORD,
    lp_number_of_bytes_written: *mut DWORD,
    lp_overlapped: *mut c_void,
) -> BOOL {
    if lp_buffer.is_null() {
        set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let data = unsafe { core::slice::from_raw_parts(lp_buffer as *const u8, n_number_of_bytes_to_write as usize) };
    let hval = h_file as usize;
    use std::io::Write;
    if !lp_overlapped.is_null() {
        if let Some(fd) = file_fd(h_file) {
            let is_pipe = pipe_names().lock().map(|g| g.contains_key(&(h_file as u64))).unwrap_or(false);
            if is_pipe {
                let r = unsafe { windulator_sys::libc::write(fd, data.as_ptr(), data.len()) };
                let err = if r < 0 { windulator_sys::last_errno() } else { 0 };
                let ok = r >= 0;
                unsafe { overlapped_complete_h(h_file as u64, lp_overlapped, if ok { r as u32 } else { 0 }, ok); }
                if !lp_number_of_bytes_written.is_null() { unsafe { *lp_number_of_bytes_written = if ok { r as u32 } else { 0 }; } }
                if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() { eprintln!("[pipe] WriteFile(ov pipe) pid={} tid={} h={:#x} fd={} n={} -> {} errno={} caller={} head={}", windulator_sys::process::id(), windulator_sys::thread_id(), h_file as u64, fd, data.len(), r, err, guest_caller_tag(), hexdump_head(data, 24)); }
                if std::env::var_os("WINDULATOR_TRACE_PIPE_FULL").is_some() && data.len() <= 1024 {
                    let line = format!("[pipe] WriteFileFULL pid={} h={:#x} n={} data={}\n", windulator_sys::process::id(), h_file as u64, data.len(), hexdump_full(data));
                    let _ = windulator_sys::stdio_write(2, line.as_bytes());
                }
                return if ok { TRUE } else { set_last_error(5); FALSE };
            }
            let off = unsafe { overlapped_offset(lp_overlapped) };
            let r = unsafe { pwrite(fd, data.as_ptr(), data.len(), off) };
            let ok = r >= 0;
            unsafe { overlapped_complete_h(h_file as u64, lp_overlapped, if ok { r as u32 } else { 0 }, ok); }
            if !lp_number_of_bytes_written.is_null() { unsafe { *lp_number_of_bytes_written = if ok { r as u32 } else { 0 }; } }
            return if ok { TRUE } else { set_last_error(5); FALSE };
        }
    }
    // STD handles are 0x100+fd; opened files are 0x10000+fd. Writing to a
    // non-std handle goes through the fd table (handle_write_file).
    let ok = if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&(hval as u64)) {
        let fd = hval as u64 - STD_HANDLE_TAG;
        if fd == 2 {
            windulator_sys::stdio_write(2, data)
        } else {
            windulator_sys::stdio_write(1, data)
        }
    } else if file_fd(h_file).is_none() && std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[pipe] WriteFile INVALID pid={} h={:#x} n={} tid={}\n", windulator_sys::process::id(), hval as u64, data.len(), windulator_sys::thread_id());
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
        set_last_error(ERROR_INVALID_HANDLE); false
    } else if let Some(fd) = file_fd(h_file) {
        let r = unsafe { windulator_sys::libc::write(fd, data.as_ptr(), data.len()) };
        if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() && pipe_names().lock().map(|g| g.contains_key(&(h_file as u64))).unwrap_or(false) {
            eprintln!("[pipe] WriteFile pid={} h={:#x} n={} -> {} tid={}", windulator_sys::process::id(), h_file as u64, data.len(), r, windulator_sys::thread_id());
        }
        if r == data.len() as isize { true } else { set_last_error(ERROR_INVALID_HANDLE); false }
    } else {
        set_last_error(ERROR_INVALID_HANDLE); false
    };
    if !lp_number_of_bytes_written.is_null() {
        unsafe { *lp_number_of_bytes_written = if ok { n_number_of_bytes_to_write } else { 0 }; }
    }
    if ok { TRUE } else { set_last_error(ERROR_INVALID_HANDLE); FALSE }
}

extern "win64" fn k32_get_last_error() -> DWORD {
    let e = LAST_ERROR.with(|c| *c.borrow());
    e
}
extern "win64" fn k32_set_last_error(err: DWORD) {
    set_last_error(err);
}
extern "win64" fn k32_exit_process(u_exit_code: UINT) -> ! {
    // ExitProcess terminates all threads immediately (Windows semantics) and
    // must not run glibc atexit/exit handlers: doing so races with worker
    // threads that are concurrently in pthread_exit()/FreeLibraryAndExitThread
    // (glibc aborts in that race).
    windulator_win32::win32k::dump_windows();
    windulator_win32::autostub::emit_report_if_enabled();
    if std::env::var_os("WINDULATOR_TRACE_EXIT").is_some() {
        eprintln!("[exit] pid={} ExitProcess code={:#x}", windulator_sys::process::id(), u_exit_code);
    }
    unsafe { _exit((u_exit_code & 0xff) as i32) }
}
extern "win64" fn k32_get_current_process_id() -> DWORD { windulator_sys::process::id() }
extern "win64" fn k32_get_current_thread_id() -> DWORD {
    // Low 32 bits of the host pthread id are unique enough for Win32 TID use.
    
    unsafe { gettid() as u32 }
}

/// GetCurrentThreadStackLimits(low*, high*): current thread stack bounds from
/// the TEB (NtTib.StackLimit@0x10 / StackBase@0x08), falling back to the
/// current stack pointer when the TEB is unavailable.
extern "win64" fn k32_get_current_thread_stack_limits(low: *mut usize, high: *mut usize) -> () {
    if low.is_null() || high.is_null() { return; }
    unsafe {
        // gs:[0x30] = TEB self pointer (NT_TIB); +0x08 StackBase, +0x10 StackLimit.
        let teb: u64;
        core::arch::asm!("mov {}, gs:[0x30]", out(reg) teb);
        let (base, limit) = if teb != 0 {
            (*( (teb + 0x08) as *const u64), *((teb + 0x10) as *const u64))
        } else { (0u64, 0u64) };
        if base != 0 && limit != 0 && limit < base {
            *low = limit as usize; *high = base as usize;
        } else {
            let sp: usize;
            core::arch::asm!("mov {}, rsp", out(reg) sp);
            *low = sp.saturating_sub(0x100000) & !0xfff;
            *high = (sp + 0xfff) & !0xfff;
        }
    }
}
extern "win64" fn k32_get_tick_count() -> DWORD { monotonic_ms() as DWORD }
extern "win64" fn k32_process_id_to_session_id(_pid: u32, out: *mut u32) -> BOOL {
    if !out.is_null() { unsafe { *out = 1; } }
    TRUE
}

/// P6.1: QueryPerformanceCounter must be monotonic and strictly increasing
/// (tools such as CMake busy-wait on it:  while (QPC() - start < delay) ;).
/// SystemTime has only microsecond resolution and can repeat, which turns such
/// waits into infinite loops — use a process-relative monotonic Instant in
/// microseconds (QPF = 1 MHz) plus a 1-second base so values are never 0.
pub(crate) fn monotonic_us() -> i64 {
    static BASE: std::sync::OnceLock<windulator_sys::time::Instant> = std::sync::OnceLock::new();
    let b = BASE.get_or_init(windulator_sys::time::Instant::now);
    b.elapsed().as_micros() as i64 + 1_000_000
}
pub(crate) fn monotonic_ms() -> u64 { (monotonic_us() / 1000) as u64 }
extern "win64" fn k32_query_performance_counter(lp: *mut i64) -> BOOL {
    if lp.is_null() { set_last_error(ERROR_INVALID_PARAMETER); return FALSE; }
    unsafe { *lp = monotonic_us(); }
    TRUE
}

extern "win64" fn k32_get_system_time(lp: *mut SYSTEMTIME) {
    if lp.is_null() { return; }
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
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
// Process heap: 16-byte header storing the allocation size, backed by libc
// malloc/free.  HeapAlloc zeroes when HEAP_ZERO_MEMORY (0x8) is set.

const HEAP_HEADER: usize = 16;
const HEAP_REDZONE: usize = 16;
const HEAP_HDR_MAGIC: u64 = 0x5749_4E44_48454150; // "WINDHEAP"
const HEAP_RZ_MAGIC: u64 = 0x5245_445A_4F4E_4531; // "REDZONE1"
fn heap_redzone() -> bool {
    static R: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *R.get_or_init(|| std::env::var_os("WINDULATOR_HEAP_REDZONE").is_some())
}
/// Write the redzone after a block (requires the allocator to have reserved
/// HEAP_REDZONE extra bytes; see heap_rz_alloc).
unsafe fn heap_redzone_write(p: *mut u8, sz: usize) {
    if heap_redzone() {
        core::ptr::write_unaligned(p.add(HEAP_HEADER + sz) as *mut u64, HEAP_RZ_MAGIC);
        core::ptr::write_unaligned(p.add(HEAP_HEADER + sz + 8) as *mut u64, HEAP_RZ_MAGIC);
    }
}
unsafe fn heap_redzone_check(p: *mut u8, sz: usize, where_: &str) -> bool {
    if !heap_redzone() { return true; }
    if core::ptr::read_unaligned(p.sub(8) as *const u64) != HEAP_HDR_MAGIC { return true; }
    // p is the user pointer (raw + HEAP_HEADER): the redzone follows the sz bytes.
    let a = core::ptr::read_unaligned(p.add(sz) as *const u64);
    let b = core::ptr::read_unaligned(p.add(sz + 8) as *const u64);
    if a != HEAP_RZ_MAGIC || b != HEAP_RZ_MAGIC {
        if std::env::var("WINDULATOR_HEAP_REDZONE").map(|v| v == "abort").unwrap_or(false) {
            let msg = format!("[heap-rdz] OVERFLOW at {} mem={:p} size={} rz={:#x}/{:?}\n", where_, p.add(HEAP_HEADER), sz, a, b);
            let _ = windulator_sys::stdio_write(2, msg.as_bytes());
            return false;
        }
        // log only (rate-limited)
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n < 40 {
            let mut hex = String::new();
            let show = sz.min(48);
            for i in 0..show { hex.push_str(&format!("{:02x}", *p.add(HEAP_HEADER + i))); }
            eprintln!("[heap-rdz] #{} overflow at {} size={} rz={:#x}/{:?} data={} bt:\n{}", n, where_, sz, a, b, hex, std::backtrace::Backtrace::force_capture());
        }
    }
    true
}
/// Debug mode (WINDULATOR_HEAP_GUARD=1): every HeapAlloc gets its own mmap
/// region whose end is aligned to a page boundary followed by a PROT_NONE
/// guard page, so a guest write past the block faults immediately (and the
/// glibc heap is never in a position to be corrupted).  For locating
/// heap-corruption bugs only — allocates a page-floored block per request.
fn heap_guard() -> bool {
    static G: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *G.get_or_init(|| std::env::var_os("WINDULATOR_HEAP_GUARD").is_some())
}
/// map: [data pages][guard page]; returns (user_ptr, map_base, map_len)
fn heap_guard_alloc(sz: usize) -> (*mut u8, *mut u8, usize) {
    use windulator_sys::libc::{mmap, mprotect};
    let need = HEAP_HEADER + sz;
    let pages = (need + 0xfff) / 0x1000;
    let len = (pages + 1) * 0x1000;
    // mmap(NULL, len, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0)
    let base = unsafe { mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
    if base.is_null() || base as usize == usize::MAX { return (core::ptr::null_mut(), core::ptr::null_mut(), 0); }
    unsafe { mprotect(base.add(pages * 0x1000), 0x1000, 0); }
    // user pointer = end of data area - sz (so block end is page-aligned)
    let user = unsafe { base.add(pages * 0x1000 - sz) };
    unsafe { core::ptr::write_unaligned((user as *mut u8).sub(HEAP_HEADER) as *mut usize, sz); }
    (user, base, len)
}
extern "win64" fn k32_heap_alloc(_heap: HANDLE, flags: DWORD, dw_bytes: SIZE_T) -> LPVOID {
    let sz = dw_bytes.max(1);
    if heap_guard() {
        let (user, _base, _len) = heap_guard_alloc(sz);
        if user.is_null() { return core::ptr::null_mut(); }
        if flags & 0x8 != 0 { unsafe { core::ptr::write_bytes(user, 0, sz); } }
        return user as LPVOID;
    }
    let reserve = if heap_redzone() { HEAP_HEADER + HEAP_REDZONE } else { HEAP_HEADER };
    let p = unsafe { malloc(sz + reserve) };
    if p.is_null() { return core::ptr::null_mut(); }
    unsafe {
        core::ptr::write_unaligned(p as *mut usize, sz);
        core::ptr::write_unaligned(p.add(8) as *mut u64, HEAP_HDR_MAGIC);
        let out = p.add(HEAP_HEADER);
        if flags & 0x8 != 0 { core::ptr::write_bytes(out, 0, sz); }
        // Optional debug redzone (WINDULATOR_HEAP_REDZONE=1): 16-byte guard
        // after the block so an overrun is reported at free/realloc time
        // instead of silently corrupting the glibc heap.
        heap_redzone_write(p, sz);
        out as LPVOID
    }
}
extern "win64" fn k32_heap_free(_heap: HANDLE, _flags: DWORD, mem: LPVOID) -> BOOL {
    if mem.is_null() { return TRUE; }
    if heap_guard() {
        // Find the mapping by scanning our own allocations (small table).
        let user = mem as *mut u8;
        let sz = unsafe { core::ptr::read_unaligned(user.sub(HEAP_HEADER) as *const usize) };
        let pages = (HEAP_HEADER + sz + 0xfff) / 0x1000;
        let base = unsafe { user.add(sz).sub(pages * 0x1000) };
        unsafe { windulator_sys::libc::munmap(base, (pages + 1) * 0x1000); }
        return TRUE;
    }
    unsafe {
        let mem = mem as *mut u8;
        let sz = core::ptr::read_unaligned(mem.sub(HEAP_HEADER) as *const usize);
        if !heap_redzone_check(mem, sz, "free") { windulator_sys::process::abort(); }
    }
    unsafe { free((mem as *mut u8).sub(HEAP_HEADER)); }
    TRUE
}
extern "win64" fn k32_heap_realloc(_heap: HANDLE, flags: DWORD, mem: LPVOID, bytes: SIZE_T) -> LPVOID {
    if mem.is_null() { return k32_heap_alloc(_heap, flags, bytes); }
    if heap_guard() {
        let old = unsafe { core::ptr::read_unaligned((mem as *const u8).sub(HEAP_HEADER) as *const usize) };
        let np = k32_heap_alloc(_heap, flags, bytes);
        if np.is_null() { return core::ptr::null_mut(); }
        unsafe { core::ptr::copy_nonoverlapping(mem as *const u8, np as *mut u8, old.min(bytes)); }
        k32_heap_free(_heap, 0, mem);
        return np;
    }
    let old = unsafe { core::ptr::read_unaligned((mem as *const u8).sub(HEAP_HEADER) as *const usize) };
    unsafe { if !heap_redzone_check(mem as *mut u8, old, "realloc") { windulator_sys::process::abort(); } }
    let np = k32_heap_alloc(_heap, flags, bytes);
    if np.is_null() { return core::ptr::null_mut(); }
    unsafe { core::ptr::copy_nonoverlapping(mem as *const u8, np as *mut u8, old.min(bytes)); }
    k32_heap_free(_heap, 0, mem);
    np
}
extern "win64" fn k32_heap_size(_heap: HANDLE, _flags: DWORD, mem: LPVOID) -> SIZE_T {
    if mem.is_null() { return 0; }
    if heap_guard() { return unsafe { core::ptr::read_unaligned((mem as *const u8).sub(HEAP_HEADER) as *const usize) }; }
    unsafe { core::ptr::read_unaligned((mem as *const u8).sub(HEAP_HEADER) as *const usize) }
}

extern "win64" fn k32_get_command_line_a() -> LPSTR {
    let s = win_cmdline_args() + "\0";
    let b = s.into_bytes();
    let p = b.as_ptr() as LPSTR;
    std::mem::forget(b);
    p
}

// ---- module / proc lookup ---------------------------------------------------

// ---- ICU (libicu* native) Win64 -> SysV thunk bridge ----------------------
// CoreCLR on Windows imports globalization functions from icu.dll using the
// Microsoft x64 calling convention.  On Linux the same APIs live in
// libicuuc/libicui18n with the System V AMD64 ABI, so GetProcAddress returns
// small generated thunks that shuffle the argument registers and jump to the
// host function.
#[repr(C)]
#[derive(Clone, Copy)]
struct IcuThunk { target: usize, code: usize }
struct IcuBridge { code: *mut u8, next: usize, thunks: Vec<IcuThunk> }
unsafe impl Send for IcuBridge {}
// GetProcAddress for icu.dll can be called from several threads at once (each
// builds/uses symbol tables): the thunk page and lookup table live behind a
// mutex.
static ICU_BRIDGE: std::sync::OnceLock<std::sync::Mutex<IcuBridge>> = std::sync::OnceLock::new();
fn icu_bridge() -> &'static std::sync::Mutex<IcuBridge> {
    ICU_BRIDGE.get_or_init(|| std::sync::Mutex::new(IcuBridge { code: core::ptr::null_mut(), next: 0, thunks: Vec::new() }))
}

#[unsafe(naked)]
unsafe extern "win64" fn icu_abi_trampoline() {
    // Win64 -> SysV AMD64 bridge.  Preserves all Win64 nonvolatile state
    // (rdi, rsi, xmm6-xmm15) and shifts stack arguments (arg7+ at Win64
    // rsp+0x38) to the SysV positions before calling the host function in r11.
    core::arch::naked_asm!(
        "sub rsp, 0x118",
        "mov [rsp + 0x40], rdi",
        "mov [rsp + 0x48], rsi",
        "movdqu [rsp + 0x50], xmm6",
        "movdqu [rsp + 0x60], xmm7",
        "movdqu [rsp + 0x70], xmm8",
        "movdqu [rsp + 0x80], xmm9",
        "movdqu [rsp + 0x90], xmm10",
        "movdqu [rsp + 0xa0], xmm11",
        "movdqu [rsp + 0xb0], xmm12",
        "movdqu [rsp + 0xc0], xmm13",
        "movdqu [rsp + 0xd0], xmm14",
        "movdqu [rsp + 0xe0], xmm15",
        // SysV stack args 7..10 from Win64 stack args (old rsp+0x38..).
        "mov rax, [rsp + 0x150]",
        "mov [rsp + 0x00], rax",
        "mov rax, [rsp + 0x158]",
        "mov [rsp + 0x08], rax",
        "mov rax, [rsp + 0x160]",
        "mov [rsp + 0x10], rax",
        "mov rax, [rsp + 0x168]",
        "mov [rsp + 0x18], rax",
        // Register args: Win64 rcx,rdx,r8,r9 -> SysV rdi,rsi,rdx,rcx.
        "mov rdi, rcx",
        "mov rsi, rdx",
        "mov rdx, r8",
        "mov rcx, r9",
        "mov r8, [rsp + 0x140]",
        "mov r9, [rsp + 0x148]",
        "call r11",
        "mov rdi, [rsp + 0x40]",
        "mov rsi, [rsp + 0x48]",
        "movdqu xmm6, [rsp + 0x50]",
        "movdqu xmm7, [rsp + 0x60]",
        "movdqu xmm8, [rsp + 0x70]",
        "movdqu xmm9, [rsp + 0x80]",
        "movdqu xmm10, [rsp + 0x90]",
        "movdqu xmm11, [rsp + 0xa0]",
        "movdqu xmm12, [rsp + 0xb0]",
        "movdqu xmm13, [rsp + 0xc0]",
        "movdqu xmm14, [rsp + 0xd0]",
        "movdqu xmm15, [rsp + 0xe0]",
        "add rsp, 0x118",
        "ret",
    );
}

fn icu_make_thunk(target: usize) -> usize {
    unsafe {
        let mut b = icu_bridge().lock().unwrap();
        if b.code.is_null() {
            
            let p = mmap(core::ptr::null_mut(), 0x10000, 7, 0x22, -1, 0);
            if p == !0usize as *mut u8 || p.is_null() { return 0; }
            b.code = p;
        }
        if let Some(t) = b.thunks.iter().find(|t| t.target == target) { return t.code; }
        if b.next + 32 > 0x10000 { return 0; }
        let code = b.code.add(b.next);
        b.next += 32;
        // mov r11, imm64 ; mov rax, imm64(common) ; jmp rax
        *code.add(0) = 0x49; *code.add(1) = 0xbb;
        core::ptr::write_unaligned(code.add(2) as *mut u64, target as u64);
        *code.add(10) = 0x48; *code.add(11) = 0xb8;
        core::ptr::write_unaligned(code.add(12) as *mut u64, icu_abi_trampoline as usize as u64);
        *code.add(20) = 0xff; *code.add(21) = 0xe0;
        let addr = code as usize;
        b.thunks.push(IcuThunk { target, code: addr });
        addr
    }
}



struct IcuHandles(Vec<usize>);
unsafe impl Send for IcuHandles {}
static ICU_HANDLES: std::sync::OnceLock<IcuHandles> = std::sync::OnceLock::new();
fn icu_handles() -> &'static IcuHandles {
    ICU_HANDLES.get_or_init(|| {
        let mut v = Vec::new();
        for lib in ["libicuuc.so.78", "libicui18n.so.78", "libicutu.so.78", "libicudata.so.78",
                    "libicuuc.so", "libicui18n.so", "libicuuc.so.72", "libicui18n.so.72",
                    "libicuuc.so.74", "libicui18n.so.74"] {
            let mut c = lib.as_bytes().to_vec(); c.push(0);
            if let Some(h) = windulator_sys::host_dlopen(&lib) { v.push(h); }
        }
        IcuHandles(v)
    })
}
fn icu_lookup(name: &str) -> Option<usize> {
    let hs = icu_handles();
    let mut cands = vec![name.to_string()];
    for ver in (50..=90).rev() {
        cands.push(format!("{name}_{ver}"));
    }
    for cand in &cands {
        let mut c = cand.as_bytes().to_vec(); c.push(0);
        for &h in &hs.0 {
            let _ = c;
            if let Some(p) = windulator_sys::host_dlsym(h, &cand) { return Some(p); }
        }
    }
    None
}

/// Normalize a synthetic-DLL name (may be a full Windows path like
/// `C:\Windows\System32\shlwapi.dll`) to the bare lowercase file name used as
/// the key in the built-in symbol tables.
fn synth_dll_key(dll: &str) -> String {
    let base = dll.rsplit(['\\', '/']).next().unwrap_or(dll);
    base.to_ascii_lowercase()
}
extern "win64" fn k32_get_proc_address(hmodule: HMODULE, lp_proc_name: LPCSTR) -> LPVOID {
    if std::env::var_os("WINDULATOR_TRACE_GETPROC").is_some() {
        let raw = lp_proc_name as usize;
        if raw != 0 && (raw >> 16) == 0 {
            eprintln!("[gpa] h={:#x} ord={}", hmodule as u64, raw & 0xffff);
        } else if !lp_proc_name.is_null() {
            eprintln!("[gpa] h={:#x} name={}", hmodule as u64, unsafe { cstr_to_string(lp_proc_name) });
        }
    }
    // GetProcAddress takes either a string pointer or an ordinal in the low
    // 16 bits of the pointer value (HIWORD == 0).
    let raw = lp_proc_name as usize;
    if raw != 0 && (raw >> 16) == 0 {
        let ord = raw as u16;
        let h = if hmodule.is_null() { windulator_win32::dllmgr::main_base() } else { hmodule as u64 };
        if std::env::var_os("WINDULATOR_TRACE_GETPROC").is_some() {
            eprintln!("[gpa-ord] h={:#x} synthetic={:?} ord={}", h, synthetic_module_name(h), ord);
        }
        if let Some(a) = windulator_win32::dllmgr::export_of(h, None, ord) { return a as LPVOID; }
        // Built-in (synthetic) modules: ordinal exports are stored as "#<ord>"
        // keys in the DLL's symbol table (e.g. shlwapi #219 QISearch).
        if let Some(dll) = synthetic_module_name(h) {
            let dll = synth_dll_key(&dll);
            let key = format!("#{ord}");
            if dll == "kernel32.dll" || dll == "kernelbase.dll" {
                let t = windulator_win32::kernel32_extra_table();
                if let Some(a) = t.get(&key) { return *a as LPVOID; }
            }
            if dll == "msvcrt.dll" || dll == "ucrtbase.dll" {
                let t = windulator_msvcrt::symbol_table();
                if let Some(a) = t.get(&key) { return *a as LPVOID; }
            }
            if let Some(t) = windulator_win32::symbol_tables().get(&dll) {
                if let Some(a) = t.get(&key) { return *a as LPVOID; }
            }
        }
        set_last_error(ERROR_PROC_NOT_FOUND);
        return core::ptr::null_mut();
    }
    let h = hmodule as usize as u64;
    let name = unsafe { cstr_to_string(lp_proc_name) };
    if h == ICU_FAKE_BASE {
        if let Some(t) = icu_lookup(&name) {
            let code = icu_make_thunk(t);
            if code != 0 { return code as LPVOID; }
            set_last_error(ERROR_PROC_NOT_FOUND);
            return core::ptr::null_mut();
        }
        set_last_error(ERROR_PROC_NOT_FOUND);
        return core::ptr::null_mut();
    }
    // Real DLL export, then built-in tables.
    if hmodule.is_null() {
        // NULL means the main executable module.
        let main = windulator_win32::dllmgr::main_base();
        if let Some(a) = windulator_win32::dllmgr::export_of(main, Some(&name), 0) { return a as LPVOID; }
    } else if let Some(a) = windulator_win32::dllmgr::export_of(h, Some(&name), 0) {
        return a as LPVOID;
    }
    // Synthetic (built-in) module handles: prefer the exact DLL's table so a
    // symbol present in several DLLs (e.g. NtCreateFile in ntdll vs a stub in
    // another table) resolves to the right implementation.
    if let Some(dll) = synthetic_module_name(h) {
        let dll = synth_dll_key(&dll);
        if dll == "kernel32.dll" || dll == "kernelbase.dll" {
            if let Some(a) = lookup_kernel32(&name) { return a as LPVOID; }
            if let Some(a) = windulator_win32::kernel32_extra_table().get(&name) { return *a as LPVOID; }
        }
        if dll == "msvcrt.dll" || dll == "ucrtbase.dll" {
            if let Some(a) = windulator_msvcrt::symbol_table().get(&name) { return *a as LPVOID; }
        }
        let tables = windulator_win32::symbol_tables();
        if let Some(a) = tables.get(&dll).and_then(|t| t.get(&name)) { return *a as LPVOID; }
        if dll == "ntdll.dll" {
            // ntdll exports live in the merged ntdll table; kernel32 extras
            // (RtlCaptureStackBackTrace etc.) also resolve here.
            if let Some(a) = windulator_win32::seh::symbol_table().get(&name) { return *a as LPVOID; }
        }
    }
    if let Some(a) = lookup_kernel32(&name) { return a as LPVOID; }
    // kernel32-extra surface (also reachable via api-ms-win-core-* sets).
    if let Some(a) = windulator_win32::kernel32_extra_table().get(&name) { return *a as LPVOID; }
    if let Some(a) = windulator_msvcrt::symbol_table().get(&name) { return *a as LPVOID; }
    for (_dll, tbl) in windulator_win32::symbol_tables() {
        if let Some(a) = tbl.get(&name) { return *a as LPVOID; }
    }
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

// ---- TLS ---------------------------------------------------------------------
// Win32 TLS uses process-global slot indices shared across threads with
// per-thread values (delegated to the ntdll SEH/TLS table keyed by host
// thread id).  A TLS slot allocated by one thread is visible to all threads.
extern "win64" fn k32_tls_alloc() -> DWORD { windulator_win32::seh::crt_tls_alloc() }
extern "win64" fn k32_fls_alloc(_cb: usize) -> DWORD { windulator_win32::seh::crt_tls_alloc() }
extern "win64" fn k32_tls_get_value(index: DWORD) -> LPVOID { windulator_win32::seh::crt_tls_get_value(index) }
extern "win64" fn k32_tls_set_value(index: DWORD, val: LPVOID) -> BOOL { windulator_win32::seh::crt_tls_set_value(index, val) }
extern "win64" fn k32_tls_free(index: DWORD) -> BOOL { windulator_win32::seh::crt_tls_free(index) }

// ---- critical sections / SRW locks / condition variables -------------------
// Real blocking synchronization primitives.  State lives in the caller's
// structure (opaque to callers), and blocking parks on a global notification
// hub so CoreCLR's GC/threadpool/JIT threads can synchronize correctly.
fn current_tid() -> u32 {
    
    unsafe { gettid() as u32 }
}
fn spin_until<F: Fn() -> bool>(mut f: F) {
    let mut spins = 0u32;
    loop {
        if f() { return; }
        spins = spins.wrapping_add(1);
        if spins < 400 { windulator_sys::thread::yield_now(); }
        else { wait_notified(windulator_sys::time::Duration::from_millis(20), false); spins = 0; }
    }
}
extern "win64" fn k32_enter_cs(cs: *mut c_void) -> () {
    if cs.is_null() { return; }
    let tid = current_tid();
    let owner = unsafe { cs.add(16) as *mut u32 };
    loop {
        let cur = unsafe { core::ptr::read_volatile(owner) };
        if cur == tid {
            unsafe { let rc = cs.add(12) as *mut u32; *rc = *rc + 1; }
            return;
        }
        if cur == 0 && unsafe { core::sync::atomic::AtomicU32::from_ptr(owner).compare_exchange(0, tid, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire).is_ok() } {
            unsafe { let rc = cs.add(12) as *mut u32; *rc = 1; }
            return;
        }
        spin_until(|| unsafe { core::ptr::read_volatile(owner) == 0 });
    }
}
extern "win64" fn k32_leave_cs(cs: *mut c_void) -> () {
    if cs.is_null() { return; }
    let rc = unsafe { cs.add(12) as *mut u32 };
    let r = unsafe { *rc };
    if r > 1 { unsafe { *rc = r - 1; } return; }
    unsafe {
        *rc = 0;
        core::ptr::write_volatile(cs.add(16) as *mut u32, 0);
    }
    notify_waiters();
}
extern "win64" fn k32_init_cs(cs: *mut c_void) -> () {
    if !cs.is_null() {
        unsafe {
            for off in [8usize, 12, 16] { core::ptr::write_volatile(cs.add(off) as *mut u32, 0); }
        }
    }
}
extern "win64" fn k32_delete_cs(cs: *mut c_void) -> () { let _ = cs; }
#[inline(never)]
extern "win64" fn k32_sleep_impl(ms: DWORD) -> () { windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(ms as u64)); }
/// Process-wide unhandled-exception filter (last installed wins).
static UEF: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
extern "win64" fn k32_set_uef(f: *mut c_void) -> *mut c_void {
    UEF.swap(f as u64, std::sync::atomic::Ordering::SeqCst) as *mut c_void
}
/// Current filter (used by the SEH dispatcher when no frame handles an exception).
pub fn unhandled_exception_filter() -> u64 { UEF.load(std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn k32_is_dbcs_lead_byte_ex(_cp: UINT, _b: DWORD) -> BOOL { FALSE }

// MultiByteToWideChar / WideCharToMultiByte (CP_ACP=0, CP_UTF8=65001).
extern "win64" fn k32_multibyte_to_widechar(cp: UINT, _flags: DWORD, src: LPCSTR, srclen: INT, dst: LPWSTR, dstlen: INT) -> INT {
    let bytes: Vec<u8> = if srclen < 0 {
        let n = if src.is_null() { 0 } else { unsafe { let mut n = 0usize; while *src.add(n) != 0 { n += 1; } n } };
        if n == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(src, n).to_vec() } }
    } else { unsafe { core::slice::from_raw_parts(src, srclen as usize).to_vec() } };
    let text = if cp == 65001 { String::from_utf8_lossy(&bytes).into_owned() } else { bytes.iter().map(|&b| b as char).collect::<String>() };
    let wide: Vec<u16> = text.encode_utf16().collect();
    let want_nul = srclen < 0;
    if dst.is_null() || dstlen == 0 { return (wide.len() + if want_nul { 1 } else { 0 }) as INT; }
    if want_nul {
        if dstlen as usize <= wide.len() { return 0; }
        unsafe { core::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len()); *dst.add(wide.len()) = 0; }
        return (wide.len() + 1) as INT;
    }
    let n = wide.len().min(dstlen as usize);
    unsafe { core::ptr::copy_nonoverlapping(wide.as_ptr(), dst, n); }
    n as INT
}
extern "win64" fn k32_widechar_to_multibyte(cp: UINT, _flags: DWORD, src: LPCWSTR, srclen: INT, dst: LPSTR, dstlen: INT, _defchar: LPCSTR, _useddef: *mut BOOL) -> INT {
    let w: Vec<u16> = if srclen < 0 {
        let n = if src.is_null() { 0 } else { unsafe { let mut n = 0usize; while *src.add(n) != 0 { n += 1; } n } };
        if n == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(src, n).to_vec() } }
    } else { unsafe { core::slice::from_raw_parts(src, srclen as usize).to_vec() } };
    let text = String::from_utf16_lossy(&w);
    let bytes: Vec<u8> = if cp == 65001 { text.into_bytes() } else { text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect() };
    let want_nul = srclen < 0;
    if dst.is_null() || dstlen == 0 { return (bytes.len() + if want_nul { 1 } else { 0 }) as INT; }
    if want_nul {
        if dstlen as usize <= bytes.len() { return 0; }
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len()); *dst.add(bytes.len()) = 0; }
        return (bytes.len() + 1) as INT;
    }
    let n = bytes.len().min(dstlen as usize);
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, n); }
    n as INT
}

// ---- Phase 1c: kernel32 breadth needed by real CLI apps (curl, ...) ---------

use std::collections::HashMap as Map2;

// Thread-safe global maps.  Previously these were bare `static mut HashMap`s
// mutated concurrently by every managed/threadpool/GC thread, which is UB and
// caused lost handles / corrupted state under GC pressure.
static SYNC_TYPES_M: std::sync::OnceLock<std::sync::Mutex<Map2<u64, u32>>> = std::sync::OnceLock::new();
static SYNC_EVENTS_M: std::sync::OnceLock<std::sync::Mutex<Map2<u64, bool>>> = std::sync::OnceLock::new();
// Semaphores: handle -> (current count, max count).
static SYNC_SEM_M: std::sync::OnceLock<std::sync::Mutex<Map2<u64, (i32, i32)>>> = std::sync::OnceLock::new();
fn sync_sems() -> &'static std::sync::Mutex<Map2<u64, (i32, i32)>> { SYNC_SEM_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }
static SYNC_THREADS_M: std::sync::OnceLock<std::sync::Mutex<Map2<u64, ThreadState>>> = std::sync::OnceLock::new();
static FILES_M: std::sync::OnceLock<std::sync::Mutex<Map2<u64, i32>>> = std::sync::OnceLock::new();
static NAMED_EVENTS_M: std::sync::OnceLock<std::sync::Mutex<Map2<String, u64>>> = std::sync::OnceLock::new();
static SYNC_NEXT_M: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x2000);
static MODULE_HANDLES_M: std::sync::OnceLock<std::sync::Mutex<Map2<String, u64>>> = std::sync::OnceLock::new();
static WINDULATOR_MODULE_CACHE_M: std::sync::OnceLock<std::sync::Mutex<Map2<String, u64>>> = std::sync::OnceLock::new();
fn sync_types() -> &'static std::sync::Mutex<Map2<u64, u32>> { SYNC_TYPES_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }
fn sync_events() -> &'static std::sync::Mutex<Map2<u64, bool>> { SYNC_EVENTS_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }
fn sync_threads() -> &'static std::sync::Mutex<Map2<u64, ThreadState>> { SYNC_THREADS_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }
fn files_m() -> &'static std::sync::Mutex<Map2<u64, i32>> { FILES_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }
/// P7: file/pipe handle values are allocated monotonically and never reused,
/// so a stale handle after CloseHandle can never alias a newly opened file
/// that happens to get the same host fd (Windows handle semantics).
static FILE_HANDLE_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x10000);
pub(crate) fn alloc_file_handle(fd: i32) -> u64 {
    let h = FILE_HANDLE_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    files_m().lock().unwrap().insert(h, fd);
    h
}
/// Bridge for ntdll/msvcrt: resolve a Win32 handle to its host fd.
#[no_mangle]
pub extern "C" fn __windulator_kernel_fd_of(h: u64) -> i32 {
    if let Some(&fd) = files_m().lock().unwrap().get(&h) { return fd; }
    unsafe { __windulator_nt_fd_of(h as *mut c_void) }
}
/// Bridge for msvcrt `_get_osfhandle(fd)`: return the existing handle that
/// owns `fd`, or allocate a fresh handle for a CRT-opened descriptor.
#[no_mangle]
pub extern "C" fn __windulator_kernel_handle_for_fd(fd: i32) -> u64 {
    if fd < 0 { return 0; }
    {
        let g = files_m().lock().unwrap();
        for (&h, &f) in g.iter() { if f == fd { return h; } }
    }
    alloc_file_handle(fd)
}
static PIPE_NAMES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, String>>> = std::sync::OnceLock::new();
fn pipe_names() -> &'static std::sync::Mutex<std::collections::HashMap<u64, String>> { PIPE_NAMES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())) }
fn named_events_m() -> &'static std::sync::Mutex<Map2<String, u64>> { NAMED_EVENTS_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }
fn module_handles_m() -> &'static std::sync::Mutex<Map2<String, u64>> { MODULE_HANDLES_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }
fn windulator_module_cache_m() -> &'static std::sync::Mutex<Map2<String, u64>> { WINDULATOR_MODULE_CACHE_M.get_or_init(|| std::sync::Mutex::new(Map2::new())) }

static STDHANDLES: [std::sync::atomic::AtomicU64; 3] = [
    std::sync::atomic::AtomicU64::new(1),
    std::sync::atomic::AtomicU64::new(2),
    std::sync::atomic::AtomicU64::new(3),
];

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
    if let Some(m) = windulator_win32::dllmgr::find_module(&n) { return m.base as HMODULE; }
    if let Some(m) = windulator_win32::dllmgr::find_module(&format!("{n}.dll")) { return m.base as HMODULE; }
    if !n.contains('.') || KNOWN_DLLS.contains(&n.as_str()) {
        let full = if n.ends_with(".dll") { n.clone() } else { format!("{n}.dll") };
        return synthetic_base(&full) as HMODULE;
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
fn module_path_for(h: HMODULE) -> String {
    // GetModuleFileName returns Windows-style backslash paths; callers (e.g.
    // the CoreCLR apphost) split on '\\' to locate the managed assembly.
    let p = if h.is_null() {
        windulator_win32::dllmgr::find_module_by_base(windulator_win32::dllmgr::main_base())
            .map(|m| m.path).unwrap_or_else(|| "app.exe".into())
    } else {
        windulator_win32::dllmgr::find_module_by_base(h as u64).map(|m| m.path).unwrap_or_else(|| "app.exe".into())
    };
    if let Some(w) = windows_presented_path(&p) { return w; }
    let mut s = p.replace('/', "\\");
    if s.starts_with('\\') {
        // POSIX-rooted host paths are presented as an absolute C: drive path.
        s.insert_str(0, "C:");
    } else if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        // already drive-qualified
    }
    s
}
extern "win64" fn k32_get_module_file_name_a(h: HMODULE, buf: LPSTR, size: DWORD) -> DWORD {
    if buf.is_null() || size == 0 { return 0; }
    let path = module_path_for(h);
    let b = path.as_bytes();
    let n = b.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as DWORD
}
extern "win64" fn k32_get_module_file_name_w(h: HMODULE, buf: LPWSTR, size: DWORD) -> DWORD {
    if buf.is_null() || size == 0 { return 0; }
    let path = module_path_for(h);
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
extern "win64" fn k32_get_tick_count64() -> u64 { monotonic_ms() }
extern "win64" fn k32_query_unbiased_interrupt_time(out: *mut u64) -> BOOL {
    // 100ns units, monotonic (CoreCLR TimerQueue tick source / CMake waits).
    if !out.is_null() { unsafe { *out = (monotonic_us() as u64).saturating_mul(10); } }
    TRUE
}
extern "win64" fn k32_get_system_times(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> BOOL {
    // FILETIME values in 100ns units.  Return plausible monotonic-ish values;
    // CoreCLR's PortableThreadPool GateThread only samples deltas.
    let now = windulator_sys::time::SystemTime::now()
        .duration_since(windulator_sys::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64 / 100)
        .unwrap_or(0);
    unsafe {
        if !idle.is_null() { *idle = now / 4; }
        if !kernel.is_null() { *kernel = now / 8; }
        if !user.is_null() { *user = now / 8; }
    }
    TRUE
}
extern "win64" fn k32_get_system_time_as_file_time(lp: *mut u64) {
    // FILETIME: 100ns intervals since 1601-01-01.
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as u64).unwrap_or(0);
    let ft = (secs + 11644473600) * 10_000_000;
    if !lp.is_null() { unsafe { *lp = ft; } }
}
extern "win64" fn k32_get_console_mode(h: HANDLE, mode: *mut DWORD) -> BOOL {
    if mode.is_null() { return FALSE; }
    let v = h as u64;
    if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&v) {
        let fd = (v - STD_HANDLE_TAG) as i32;
        if unsafe { isatty(fd) } == 0 { set_last_error(ERROR_INVALID_HANDLE); return FALSE; }
        unsafe { *mode = if fd == 0 { 0x1 } else { 0x3 }; }
        return TRUE;
    }
    // Non-standard handles: report a console-like mode so console apps still
    // work when wrapped by pseudo handles.
    unsafe { *mode = 0x3; }
    TRUE
}
// ---- P3.11 console state: mode, screen buffer (120x30), cursor, VT --------
#[derive(Clone, Copy)]
struct ConsoleCell { ch: u16, attr: u16 }
struct ConsoleState { mode: u32, cursor_x: i32, cursor_y: i32, attr: u16, cells: Vec<ConsoleCell> }
static CONSOLE: std::sync::OnceLock<std::sync::Mutex<ConsoleState>> = std::sync::OnceLock::new();
fn console_state() -> &'static std::sync::Mutex<ConsoleState> {
    CONSOLE.get_or_init(|| std::sync::Mutex::new(ConsoleState {
        mode: 0x3 | 0x4, cursor_x: 0, cursor_y: 0, attr: 0x7,
        cells: vec![ConsoleCell { ch: ' ' as u16, attr: 0x7 }; 120 * 30],
    }))
}
const VT_PROCESSING: u32 = 0x0004;
fn console_put_char(st: &mut ConsoleState, ch: u16) {
    if ch == 13 { st.cursor_x = 0; return; }
    if ch == 10 { st.cursor_y = (st.cursor_y + 1).min(29); return; }
    if ch == 8 { if st.cursor_x > 0 { st.cursor_x -= 1; } return; }
    if st.cursor_x >= 120 { st.cursor_x = 0; st.cursor_y = (st.cursor_y + 1).min(29); }
    let i = (st.cursor_y * 120 + st.cursor_x) as usize;
    st.cells[i] = ConsoleCell { ch, attr: st.attr };
    st.cursor_x += 1;
}
/// Minimal VT parser: SGR colors (30-37/40-47/90-97/100-107/0/1/7/39/49),
/// cursor movement (CUP/HVP), erase display/line, CR/LF.  Returns true when
/// the sequence was consumed.
fn console_vt(st: &mut ConsoleState, text: &str) -> bool {
    if !text.starts_with('\x1b') { return false; }
    let bytes: Vec<char> = text.chars().collect();
    if bytes.len() < 2 { return false; }
    match bytes[1] {
        '[' => {
            let mut j = 2usize;
            let mut params: Vec<u32> = Vec::new();
            let mut cur = 0u32; let mut any = false;
            while j < bytes.len() && !(bytes[j] >= '@' && bytes[j] <= '~') {
                if bytes[j] == ';' { params.push(cur); cur = 0; any = true; }
                else if let Some(d) = bytes[j].to_digit(10) { cur = cur * 10 + d; any = true; }
                else if bytes[j] == '?' { /* private mode: ignore */ }
                j += 1;
            }
            if any || params.is_empty() { params.push(cur); }
            if j >= bytes.len() { return false; }
            let cmd = bytes[j];
            match cmd {
                'm' => {
                    for p in params {
                        match p {
                            0 => st.attr = 0x7,
                            1 => st.attr |= 0x8,
                            7 => { let fg = st.attr & 0xf; let bg = (st.attr >> 4) & 0xf; st.attr = (fg << 4) | bg; }
                            30..=37 => { st.attr = (st.attr & 0xfff0) | (0x0 | (p as u16 - 30)); }
                            90..=97 => { st.attr = (st.attr & 0xfff0) | (0x8 | (p as u16 - 90)); }
                            40..=47 => { st.attr = (st.attr & 0xff0f) | (((p as u16 - 40) << 4)); }
                            100..=107 => { st.attr = (st.attr & 0xff0f) | (((p as u16 - 100) << 4)); }
                            39 => { st.attr = (st.attr & 0xfff0) | 0x7; }
                            49 => { st.attr = (st.attr & 0xff0f); }
                            _ => {}
                        }
                    }
                }
                'H' | 'f' => {
                    let row = params.get(0).copied().unwrap_or(1).max(1) as i32 - 1;
                    let col = params.get(1).copied().unwrap_or(1).max(1) as i32 - 1;
                    st.cursor_y = row.min(29); st.cursor_x = col.min(119);
                }
                'A' => st.cursor_y = (st.cursor_y - params.get(0).copied().unwrap_or(1).max(1) as i32).max(0),
                'B' => st.cursor_y = (st.cursor_y + params.get(0).copied().unwrap_or(1).max(1) as i32).min(29),
                'C' => st.cursor_x = (st.cursor_x + params.get(0).copied().unwrap_or(1).max(1) as i32).min(119),
                'D' => st.cursor_x = (st.cursor_x - params.get(0).copied().unwrap_or(1).max(1) as i32).max(0),
                'J' => {
                    let mode = params.get(0).copied().unwrap_or(0);
                    if mode == 2 || mode == 3 {
                        for c in st.cells.iter_mut() { *c = ConsoleCell { ch: ' ' as u16, attr: st.attr }; }
                        st.cursor_x = 0; st.cursor_y = 0;
                    } else {
                        let start = (st.cursor_y * 120 + st.cursor_x) as usize;
                        for c in st.cells.iter_mut().skip(start) { *c = ConsoleCell { ch: ' ' as u16, attr: st.attr }; }
                    }
                }
                'K' => {
                    let mode = params.get(0).copied().unwrap_or(0);
                    let y = st.cursor_y as usize;
                    match mode {
                        0 => { for x in st.cursor_x as usize..120 { st.cells[y * 120 + x] = ConsoleCell { ch: ' ' as u16, attr: st.attr }; } }
                        1 => { for x in 0..=(st.cursor_x as usize).min(119) { st.cells[y * 120 + x] = ConsoleCell { ch: ' ' as u16, attr: st.attr }; } }
                        2 => { for x in 0..120 { st.cells[y * 120 + x] = ConsoleCell { ch: ' ' as u16, attr: st.attr }; } }
                        _ => {}
                    }
                }
                'h' | 'l' => {
                    // DEC private modes like ?25h (cursor visibility) are accepted.
                }
                _ => {}
            }
            true
        }
        _ => false,
    }
}
/// WriteConsoleW/WriteFile to a console handle: when the mode has
/// ENABLE_VIRTUAL_TERMINAL_PROCESSING, parse VT sequences into the screen
/// buffer; otherwise plain text goes into the buffer as well.
extern "win64" fn k32_write_console_w(_h: HANDLE, buf: *const u16, len: DWORD, written: *mut DWORD, _reserved: *mut c_void) -> BOOL {
    if buf.is_null() { return FALSE; }
    let w = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    let s = String::from_utf16_lossy(w);
    {
        let mut st = console_state().lock().unwrap();
        let mut rest = s.as_str();
        while !rest.is_empty() {
            if rest.starts_with('\x1b') && st.mode & VT_PROCESSING != 0 {
                // Find the end of this escape sequence (letter @..~ after '[').
                let chars: Vec<char> = rest.chars().collect();
                let mut end = chars.len();
                if chars.len() > 1 && chars[1] == '[' {
                    for (i, &c) in chars.iter().enumerate().skip(2) {
                        if c >= '@' && c <= '~' { end = i + 1; break; }
                    }
                }
                let seq: String = chars[..end].iter().collect();
                if console_vt(&mut st, &seq) {
                    rest = &rest[seq.len()..];
                    continue;
                }
            }
            let ch = rest.chars().next().unwrap();
            let n = ch.len_utf8();
            let mut unit = [0u16; 2];
            let enc = ch.encode_utf16(&mut unit);
            if enc.len() == 1 { console_put_char(&mut st, enc[0]); }
            rest = &rest[n..];
        }
    }
    write_console_bytes(s.as_bytes());
    if !written.is_null() { unsafe { *written = len; } }
    TRUE
}
extern "win64" fn k32_set_console_mode(_h: HANDLE, mode: DWORD) -> BOOL { console_state().lock().unwrap().mode = mode; TRUE }
extern "win64" fn k32_set_console_cursor_position(_h: HANDLE, coord: u32) -> BOOL {
    let x = (coord & 0xffff) as i16 as i32; let y = ((coord >> 16) & 0xffff) as i16 as i32;
    let mut st = console_state().lock().unwrap();
    st.cursor_x = x.clamp(0, 119); st.cursor_y = y.clamp(0, 29);
    TRUE
}
/// ReadConsoleOutputCharacterW(h, buf, len, COORD packed in one 32-bit arg, read*).
extern "win64" fn k32_read_console_output_character_w(_h: HANDLE, buf: *mut u16, len: DWORD, coord: u32, read: *mut DWORD) -> BOOL {
    if buf.is_null() { return FALSE; }
    let (x, y) = ((coord & 0xffff) as i16 as i32, ((coord >> 16) & 0xffff) as i16 as i32);
    let st = console_state().lock().unwrap();
    let mut n = 0usize; let mut cx = x; let mut cy = y;
    while n < len as usize {
        if cx >= 120 { cx = 0; cy += 1; }
        if cy >= 30 || cx < 0 || cy < 0 { break; }
        unsafe { *buf.add(n) = st.cells[(cy * 120 + cx) as usize].ch; }
        n += 1; cx += 1;
    }
    if !read.is_null() { unsafe { *read = n as DWORD; } }
    TRUE
}
extern "win64" fn k32_read_console_output_attribute(_h: HANDLE, buf: *mut u16, len: DWORD, coord: u32, read: *mut DWORD) -> BOOL {
    if buf.is_null() { return FALSE; }
    let (x, y) = ((coord & 0xffff) as i16 as i32, ((coord >> 16) & 0xffff) as i16 as i32);
    let st = console_state().lock().unwrap();
    let mut n = 0usize; let mut cx = x; let mut cy = y;
    while n < len as usize {
        if cx >= 120 { cx = 0; cy += 1; }
        if cy >= 30 || cx < 0 || cy < 0 { break; }
        unsafe { *buf.add(n) = st.cells[(cy * 120 + cx) as usize].attr; }
        n += 1; cx += 1;
    }
    if !read.is_null() { unsafe { *read = n as DWORD; } }
    TRUE
}
extern "win64" fn k32_write_console_output_character_w(_h: HANDLE, buf: *const u16, len: DWORD, coord: u32, written: *mut DWORD) -> BOOL {
    if buf.is_null() { return FALSE; }
    let (x, y) = ((coord & 0xffff) as i16 as i32, ((coord >> 16) & 0xffff) as i16 as i32);
    let mut st = console_state().lock().unwrap();
    let mut n = 0usize; let mut cx = x; let mut cy = y;
    while n < len as usize {
        if cx >= 120 { cx = 0; cy += 1; }
        if cy >= 30 || cx < 0 || cy < 0 { break; }
        st.cells[(cy * 120 + cx) as usize] = ConsoleCell { ch: unsafe { *buf.add(n) }, attr: st.attr };
        n += 1; cx += 1;
    }
    if !written.is_null() { unsafe { *written = n as DWORD; } }
    TRUE
}
extern "win64" fn k32_get_console_title_w(_buf: *mut u16, _size: DWORD) -> DWORD { 0 }
extern "win64" fn k32_attach_console(_pid: DWORD) -> BOOL { FALSE }
extern "win64" fn k32_free_console() -> BOOL { TRUE }
extern "win64" fn k32_alloc_console() -> BOOL { TRUE }
extern "win64" fn k32_get_console_screen_buffer_info(_h: HANDLE, info: *mut u8) -> BOOL {
    if info.is_null() { return FALSE; }
    let st = console_state().lock().unwrap();
    unsafe {
        // CONSOLE_SCREEN_BUFFER_INFO: COORD size(4), COORD cursor(4),
        // WORD attrs(2), SMALL_RECT window(8), COORD max(4) = 22 bytes.
        for i in 0..22 { *info.add(i) = 0; }
        *(info as *mut u16) = 120; *(info.add(2) as *mut u16) = 30;
        *(info.add(4) as *mut u16) = st.cursor_x as u16; *(info.add(6) as *mut u16) = st.cursor_y as u16;
        *(info.add(8) as *mut u16) = st.attr;
        *(info.add(10) as *mut u16) = 0; *(info.add(12) as *mut u16) = 0;
        *(info.add(14) as *mut u16) = 119; *(info.add(16) as *mut u16) = 29;
        *(info.add(18) as *mut u16) = 120; *(info.add(20) as *mut u16) = 30;
    }
    TRUE
}
extern "win64" fn k32_read_console_w(_h: HANDLE, _buf: *mut u16, _len: DWORD, read: *mut DWORD, _input: *mut c_void) -> BOOL {
    if !read.is_null() { unsafe { *read = 0; } }
    TRUE
}
fn write_console_bytes(data: &[u8]) {
    use std::io::Write;
    let _ = windulator_sys::stdio_write(1, data);
    
}
fn write_console_bytes_err(data: &[u8]) {
    use std::io::Write;
    let _ = windulator_sys::stdio_write(2, data);
    
}
extern "win64" fn k32_get_file_type(h: HANDLE) -> DWORD {
    let v = h as u64;
    let r = if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&v) {
        let fd = (v - STD_HANDLE_TAG) as i32;
        if unsafe { isatty(fd) } != 0 { 2 /* FILE_TYPE_CHAR */ } else { 3 /* FILE_TYPE_PIPE */ }
    } else if h.is_null() { 0 }
    else if let Some(fd) = file_fd(h) {
        // P7: named pipes / sockets are FILE_TYPE_PIPE (3); a pipe handle
        // misreported as FILE_TYPE_DISK makes Chromium's connection code
        // reject the mojo channel and close it.
        let mut st = [0u8; 144];
        let mode = if unsafe { fstat(fd, st.as_mut_ptr()) } == 0 {
            u32::from_le_bytes([st[24], st[25], st[26], st[27]])
        } else { 0 };
        let ft = mode & 0o170000;
        if ft == 0o140000 /* S_IFSOCK */ || ft == 0o010000 /* S_IFIFO */ || pipe_names().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
            3 /* FILE_TYPE_PIPE */
        } else if ft == 0o020000 { 2 /* FILE_TYPE_CHAR */ } else { 1 /* FILE_TYPE_DISK */ }
    } else { 1 /* FILE_TYPE_DISK */ };
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[pipe] GetFileType pid={} h={:#x} -> {}\n", windulator_sys::process::id(), v, r);
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    r
}

extern "win64" fn k32_set_std_handle(which: DWORD, h: HANDLE) -> BOOL {
    let i = match which { STD_INPUT_HANDLE => 0, STD_OUTPUT_HANDLE => 1, STD_ERROR_HANDLE => 2, _ => return FALSE };
    STDHANDLES[i].store(h as u64, std::sync::atomic::Ordering::SeqCst);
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
pub(crate) extern "win64" fn k32_close_handle(h: HANDLE) -> BOOL {
    let v = h as u64;
    // Process/thread handles live in the process table.
    if proc_handle_pid(v).is_some() {
        // P6.1: process handles have aliases (hThread from PROCESS_INFORMATION
        // and DuplicateHandle results).  Closing an alias must not invalidate
        // the owning handle; closing the main handle keeps the entry readable
        // for GetExitCodeProcess (MSBuild's ToolTask closes hThread, then the
        // hProcess copy, then queries the exit code — a shared handle id made
        // csc appear STILL_ACTIVE=259).
        let mut g = match procs().lock() { Ok(g) => g, Err(_) => return TRUE };
        if g.aliases.remove(&v).is_some() { return TRUE; }
        if let Some(pe) = g.by_handle.get_mut(&v) {
            pe.close_count += 1;
            if pe.close_count >= 1 && pe.exited {
                // keep one entry for late GetExitCodeProcess queries on aliases
            }
        }
        return TRUE;
    }
    // Standard handles are not closable objects in this model.
    if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&v) { return TRUE; }
    // Protected handles cannot be closed.
    if v == 0 { set_last_error(ERROR_INVALID_HANDLE); return FALSE; }
    handle_meta().lock().unwrap().remove(&v);
    // P7: Windows closes the completion-port association with the handle;
    // otherwise a later handle that reuses the same numeric value inherits the
    // old port/key and completion packets go to the wrong port (this produced
    // FilePathWatcher's CHECK(watcher_entry_it != end) at msedge.dll
    // +0x8d5d5d1 after a watched directory handle was closed and reused).
    crate::iocp_unassociate(v);
    if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() && fmap_table().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
        eprintln!("[obj] CloseHandle fmap h={:#x} tid={}", v, windulator_sys::thread_id());
    }
    // File/pipe handles: close the underlying host fd.
    let fd = files_m().lock().unwrap().remove(&v);
    if fd.is_some() && std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        eprintln!("[pipe] CLOSE pid={} h={:#x} fd={:?}", windulator_sys::process::id(), v, fd);
    }
    let pipe_close_trace = fd.is_some() && pipe_names().lock().map(|g| g.contains_key(&v)).unwrap_or(false);
    if fd.is_some() && (std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() || (pipe_close_trace && std::env::var_os("WINDULATOR_TRACE_PIPE").is_some())) {
        let _ = pipe_close_trace;
        let pn = pipe_names().lock().unwrap().get(&v).cloned();
        raw_trace(format_args!("[obj] CloseHandle file h={:#x} fd={:?} pipe={:?} caller={} tid={} pid={}", v, fd, pn, guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id()));
    }
    windulator_win32::ntdll::reset_dir_state_handle(v as usize);
    if let Some(fd) = fd {
        unsafe { close(fd); }
        let _ = file_paths().lock().unwrap().remove(&v);
        return TRUE;
    }
    // File mapping objects: drop the mapping object (views remain valid until
    // unmapped, like Windows).
    if let Ok(mut g) = fmap_table().lock() {
        if let Some(m) = g.remove(&v) {
            if let Some(n) = m.name { fmap_names().lock().unwrap().remove(&n); }
            return TRUE;
        }
    }
    // Job objects: drop the job state (processes keep running).
    if let Ok(mut g) = jobs().lock() {
        if g.remove(&v).is_some() { return TRUE; }
    }
    // Sync objects (events/mutexes/semaphores) are released by dropping state.
    sync_types().lock().unwrap().remove(&v);
    sync_events().lock().unwrap().remove(&v);
    sync_sems().lock().unwrap().remove(&v);
    mutex_m().lock().unwrap().remove(&v);
    sync_threads().lock().unwrap().remove(&v);
    TRUE
}
// SRWLOCK is a single pointer-sized word.  Encoding: 0 = free, 1 = exclusive,
// 0x8000_0000 + n = n shared readers.
const SRW_SHARED: u32 = 0x8000_0000;
fn srw_at(lock: *mut c_void) -> &'static core::sync::atomic::AtomicU32 {
    unsafe { core::sync::atomic::AtomicU32::from_ptr(lock as *mut u32) }
}
extern "win64" fn k32_acquire_srw_exclusive(lock: *mut c_void) {
    if lock.is_null() { return; }
    let tr = trace_enabled();
    if tr { raw_trace(format_args!("[trace] acquire_srw_x lock={:#x} caller={} tid={} pid={}", lock as u64, guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id())); }
    let a = srw_at(lock);
    let mut spins = 0u32;
    loop {
        if a.compare_exchange(0, 1, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire).is_ok() {
            if tr && spins > 0 { raw_trace(format_args!("[trace] acquire_srw_x_got lock={:#x} spins={} tid={}", lock as u64, spins, windulator_sys::thread_id())); }
            return;
        }
        spins += 1;
        wait_notified(windulator_sys::time::Duration::from_millis(20), false);
    }
}
extern "win64" fn k32_try_acquire_srw_exclusive(lock: *mut c_void) -> u8 {
    if lock.is_null() { return 1; }
    if srw_at(lock).compare_exchange(0, 1, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire).is_ok() { 1 } else { 0 }
}
extern "win64" fn k32_release_srw_exclusive(lock: *mut c_void) {
    if lock.is_null() { return; }
    if trace_enabled() { raw_trace(format_args!("[trace] release_srw_x lock={:#x} caller={} tid={}", lock as u64, guest_caller_tag(), windulator_sys::thread_id())); }
    srw_at(lock).store(0, core::sync::atomic::Ordering::Release);
    notify_waiters();
}
extern "win64" fn k32_acquire_srw_shared(lock: *mut c_void) {
    if lock.is_null() { return; }
    let a = srw_at(lock);
    loop {
        let cur = a.load(core::sync::atomic::Ordering::Acquire);
        if cur != 1 {
            let nv = if cur == 0 { SRW_SHARED + 1 } else { cur + 1 };
            if a.compare_exchange(cur, nv, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire).is_ok() { return; }
        }
        wait_notified(windulator_sys::time::Duration::from_millis(20), false);
    }
}
extern "win64" fn k32_release_srw_shared(lock: *mut c_void) {
    if lock.is_null() { return; }
    let a = srw_at(lock);
    let mut cur = a.load(core::sync::atomic::Ordering::Acquire);
    loop {
        let nv = if cur <= SRW_SHARED + 1 { 0 } else { cur - 1 };
        match a.compare_exchange_weak(cur, nv, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire) {
            Ok(_) => break,
            Err(c) => cur = c,
        }
    }
    notify_waiters();
}
extern "win64" fn k32_initialize_srw_lock(lock: *mut c_void) { if !lock.is_null() { srw_at(lock).store(0, core::sync::atomic::Ordering::Release); } }
// INIT_ONCE: first word 0=uninit, 1=running, 2=done.  Contexts are kept in a
// side table keyed by the INIT_ONCE address (the kernel supplies the storage).
static INIT_ONCE_CTX: std::sync::OnceLock<std::sync::Mutex<HashMap<usize, usize>>> = std::sync::OnceLock::new();
fn init_once_ctx() -> &'static std::sync::Mutex<HashMap<usize, usize>> {
    INIT_ONCE_CTX.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
extern "win64" fn k32_init_once_begin(init: *mut c_void, flags: u32, pending: *mut BOOL, context: *mut *mut c_void) -> BOOL {
    if init.is_null() || pending.is_null() { set_last_error(87); return FALSE; }
    let a = unsafe { core::sync::atomic::AtomicU32::from_ptr(init as *mut u32) };
    let check_only = flags & 1 != 0; // INIT_ONCE_CHECK_ONLY
    if check_only {
        if a.load(core::sync::atomic::Ordering::Acquire) == 2 {
            unsafe { *pending = 0; if !context.is_null() { *context = *init_once_ctx().lock().unwrap().get(&(init as usize)).unwrap_or(&0) as *mut c_void; } }
            return TRUE;
        }
        set_last_error(21); // ERROR_NOT_READY
        return FALSE;
    }
    if a.compare_exchange(0, 1, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire).is_ok() {
        unsafe { *pending = 1; if !context.is_null() { *context = core::ptr::null_mut(); } }
        return TRUE;
    }
    spin_until(|| a.load(core::sync::atomic::Ordering::Acquire) != 1);
    if a.load(core::sync::atomic::Ordering::Acquire) != 2 {
        // The initializing thread's callback failed and reset the state.
        set_last_error(21); // ERROR_NOT_READY
        return FALSE;
    }
    unsafe { *pending = 0; if !context.is_null() { *context = *init_once_ctx().lock().unwrap().get(&(init as usize)).unwrap_or(&0) as *mut c_void; } }
    TRUE
}
extern "win64" fn k32_init_once_complete(init: *mut c_void, _flags: u32, ctx: *mut c_void) -> BOOL {
    if init.is_null() { set_last_error(87); return FALSE; }
    let a = unsafe { core::sync::atomic::AtomicU32::from_ptr(init as *mut u32) };
    if a.load(core::sync::atomic::Ordering::Acquire) != 1 {
        set_last_error(24); // ERROR_ALREADY_INITIALIZED
        return FALSE;
    }
    init_once_ctx().lock().unwrap().insert(init as usize, ctx as usize);
    a.store(2, core::sync::atomic::Ordering::Release);
    notify_waiters();
    TRUE
}
extern "win64" fn k32_init_once_execute_once(
    init: *mut c_void,
    cb: extern "win64" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> BOOL,
    param: *mut c_void,
    context: *mut *mut c_void,
) -> BOOL {
    if init.is_null() || cb as usize == 0 { set_last_error(87); return FALSE; }
    let a = unsafe { core::sync::atomic::AtomicU32::from_ptr(init as *mut u32) };
    let cur = a.load(core::sync::atomic::Ordering::Acquire);
    if cur == 2 {
        if !context.is_null() { unsafe { *context = *init_once_ctx().lock().unwrap().get(&(init as usize)).unwrap_or(&0) as *mut c_void; } }
        return TRUE;
    }
    if cur == 0 && a.compare_exchange(0, 1, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire).is_ok() {
        let mut ctx: *mut c_void = core::ptr::null_mut();
        let rc = unsafe { cb(init, param, &mut ctx) };
        if rc != 0 {
            init_once_ctx().lock().unwrap().insert(init as usize, ctx as usize);
            a.store(2, core::sync::atomic::Ordering::Release);
            notify_waiters();
            if !context.is_null() { unsafe { *context = ctx; } }
        } else {
            // Callback failed: per Windows semantics INIT_ONCE reverts to the
            // uninitialized state so a later caller retries; waiters see
            // ERROR_NOT_READY rather than a bogus "done with NULL context".
            init_once_ctx().lock().unwrap().remove(&(init as usize));
            a.store(0, core::sync::atomic::Ordering::Release);
            notify_waiters();
            set_last_error(21); // ERROR_NOT_READY
        }
        return if rc != 0 { 1 } else { 0 };
    }
    spin_until(|| a.load(core::sync::atomic::Ordering::Acquire) != 1);
    if a.load(core::sync::atomic::Ordering::Acquire) != 2 {
        set_last_error(21);
        return 0;
    }
    if !context.is_null() { unsafe { *context = *init_once_ctx().lock().unwrap().get(&(init as usize)).unwrap_or(&0) as *mut c_void; } }
    TRUE
}
extern "win64" fn k32_init_cs_ex(cs: *mut c_void, _spin: DWORD, _flags: DWORD) -> BOOL { k32_init_cs(cs); TRUE }
extern "win64" fn k32_init_cs_and_spin(cs: *mut c_void, _spin: DWORD) -> BOOL { k32_init_cs(cs); TRUE }
#[inline(never)]
extern "win64" fn k32_sleep_ex_impl(ms: DWORD, _alertable: BOOL) -> DWORD { k32_sleep_impl(ms); 0 }
extern "win64" fn k32_initialize_condition_variable(cv: *mut c_void) { if !cv.is_null() { unsafe { *(cv as *mut u64) = 0; } } }
#[inline(never)]
extern "win64" fn k32_sleep_condition_variable_cs_impl(cv: *mut c_void, cs: *mut c_void, timeout: DWORD) -> BOOL {
    if cv.is_null() { return TRUE; }
    let gen_before = { let hub = wait_hub(); *hub.0.lock().unwrap() };
    k32_leave_cs(cs);
    // Wait for a wake notification or the timeout.
    let deadline = if timeout == 0xffffffff { None } else { Some(windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(timeout as u64)) };
    let hub = wait_hub();
    let mut g = hub.0.lock().unwrap();
    loop {
        if *g != gen_before { break; }
        match deadline {
            Some(d) => {
                let now = windulator_sys::time::Instant::now();
                if now >= d { break; }
                let (ng, _) = hub.1.wait_timeout(g, d - now).unwrap();
                g = ng;
            }
            None => { g = hub.1.wait(g).unwrap(); }
        }
    }
    drop(g);
    k32_enter_cs(cs);
    TRUE
}
extern "win64" fn k32_wake_condition_variable(_cv: *mut c_void) { notify_waiters(); }
extern "win64" fn k32_wake_all_condition_variable(_cv: *mut c_void) { notify_waiters(); }
#[inline(never)]
extern "win64" fn k32_sleep_condition_variable_srw_impl(cv: *mut c_void, srw: *mut c_void, timeout: DWORD, flags: DWORD) -> BOOL {
    if cv.is_null() { return TRUE; }
    if trace_enabled() { raw_trace(format_args!("[trace] sleepcv_srw cv={:#x} srw={:#x} timeout={:#x} caller={} tid={} pid={}", cv as u64, srw as u64, timeout, guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id())); }
    let _ = flags;
    let gen_before = { let hub = wait_hub(); *hub.0.lock().unwrap() };
    k32_release_srw_exclusive(srw);
    let deadline = if timeout == 0xffffffff { None } else { Some(windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(timeout as u64)) };
    let hub = wait_hub();
    let mut g = hub.0.lock().unwrap();
    loop {
        if *g != gen_before { break; }
        match deadline {
            Some(d) => {
                let now = windulator_sys::time::Instant::now();
                if now >= d { break; }
                let (ng, _) = hub.1.wait_timeout(g, d - now).unwrap();
                g = ng;
            }
            None => {
                // Bounded wait: hosts may wake the condvar, but a timeout keeps
                // the wait responsive to external events (matches Windows only
                // in that the caller re-tests its predicate).
                let (ng, _) = hub.1.wait_timeout(g, windulator_sys::time::Duration::from_millis(20)).unwrap();
                g = ng;
            }
        }
    }
    drop(g);
    k32_acquire_srw_exclusive(srw);
    TRUE
}
extern "win64" fn k32_interlocked_flush_slist(head: *mut c_void) -> *mut c_void {
    if head.is_null() { return core::ptr::null_mut(); }
    let p = unsafe { *(head as *mut *mut c_void) };
    unsafe { *(head as *mut *mut c_void) = core::ptr::null_mut(); }
    p
}
extern "win64" fn k32_interlocked_push_entry_slist(head: *mut c_void, entry: *mut c_void) -> *mut c_void {
    if head.is_null() || entry.is_null() { return core::ptr::null_mut(); }
    let old = unsafe { *(head as *mut *mut c_void) };
    // SINGLE_LIST_ENTRY.Next at offset 0
    unsafe { *(entry as *mut *mut c_void) = old; *(head as *mut *mut c_void) = entry; }
    old
}
extern "win64" fn k32_interlocked_pop_entry_slist(head: *mut c_void) -> *mut c_void {
    if head.is_null() { return core::ptr::null_mut(); }
    let p = unsafe { *(head as *mut *mut c_void) };
    if !p.is_null() { unsafe { *(head as *mut *mut c_void) = *(p as *mut *mut c_void); } }
    p
}

// ---- M7: job objects --------------------------------------------------------
// A job is a named or anonymous container of processes with basic limits and
// termination: CreateJobObject, AssignProcessToJobObject, TerminateJobObject,
// IsProcessInJob, Query/SetInformationJobObject, OpenJobObject.
struct JobState {
    name: Option<String>,
    procs: Vec<u64>,       // process handles (ProcTable keys)
    pids: Vec<u32>,        // pids assigned even via pseudo handles (-1)
    active_limit: u32,     // 0 = unlimited
    limit_flags: u32,      // JobObjectExtendedLimitInformation.LimitFlags
    ui_restrictions: u32,  // JobObjectBasicUIRestrictions
    exit_code: Option<u32>,
}
static JOBS: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, JobState>>> = std::sync::OnceLock::new();
static JOB_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x7000_0000);
fn jobs() -> &'static std::sync::Mutex<HashMap<u64, JobState>> {
    JOBS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
fn create_job(name: Option<String>) -> HANDLE {
    let h = JOB_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    jobs().lock().unwrap().insert(h, JobState { name, procs: Vec::new(), pids: Vec::new(), active_limit: 0, limit_flags: 0, ui_restrictions: 0, exit_code: None });
    register_handle(h, HandleKind::Sync, false);
    h as HANDLE
}
extern "win64" fn k32_create_job_object_a(sa: *mut c_void, name: LPCSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { cstr_to_string(name) }) };
    let h = create_job(n.clone());
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() { eprintln!("[sbox] CreateJobObjectA name={:?} -> {:#x}", n, h as u64); }
    if unsafe { sa_inherit(sa) } { set_handle_inherit(h as u64, true); }
    h
}
extern "win64" fn k32_create_job_object_w(sa: *mut c_void, name: LPCWSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { wstr_to_string(name) }) };
    let h = create_job(n.clone());
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() { eprintln!("[sbox] CreateJobObjectW name={:?} -> {:#x}", n, h as u64); }
    if unsafe { sa_inherit(sa) } { set_handle_inherit(h as u64, true); }
    h
}
extern "win64" fn k32_open_job_object_w(access: DWORD, inherit: BOOL, name: LPCWSTR) -> HANDLE {
    let _ = access;
    if name.is_null() { set_last_error(87); return core::ptr::null_mut(); }
    let n = unsafe { wstr_to_string(name) };
    let mut g = jobs().lock().unwrap();
    for (&h, j) in g.iter() {
        if j.name.as_deref() == Some(n.as_str()) {
            if inherit != 0 { set_handle_inherit(h, true); }
            return h as HANDLE;
        }
    }
    set_last_error(2);
    core::ptr::null_mut()
}
extern "win64" fn k32_assign_process_to_job(job: HANDLE, proc: HANDLE) -> BOOL {
    let jv = job as u64;
    let pv = proc as u64;
    let pid = if pv == 0xffff_ffff_ffff_ffff { Some(windulator_sys::process::id()) } else { proc_handle_pid(pv) };
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] AssignProcessToJobObject job={:#x} proc={:#x} pid={:?}", jv, pv, pid);
    }
    if pid.is_none() { set_last_error(6); return FALSE; }
    let mut g = jobs().lock().unwrap();
    let Some(j) = g.get_mut(&jv) else { set_last_error(6); return FALSE; };
    if j.exit_code.is_some() { set_last_error(5); return FALSE; }
    if j.active_limit != 0 && j.procs.len() as u32 >= j.active_limit {
        set_last_error(1816 /* ERROR_NOT_ENOUGH_QUOTA */);
        return FALSE;
    }
    if !j.procs.contains(&pv) { j.procs.push(pv); }
    // Track the pid for JobObjectBasicProcessIdList (pseudo handle -1 has no ProcEntry).
    if !j.pids.contains(&pid.unwrap()) { j.pids.push(pid.unwrap()); }
    TRUE
}
extern "win64" fn k32_terminate_job_object(job: HANDLE, code: UINT) -> BOOL {
    let jv = job as u64;
    let members: Vec<u64> = {
        let mut g = jobs().lock().unwrap();
        let Some(j) = g.get_mut(&jv) else { set_last_error(6); return FALSE; };
        j.exit_code = Some(code);
        j.procs.clone()
    };
    for pv in members {
        if let Some(pid) = proc_handle_pid(pv) {
            let mut g = procs().lock().unwrap();
            if let Some(pe) = g.by_handle.get_mut(&pv) {
                let _ = pe.child.kill();
                let _ = pe.child.wait();
                pe.exited = true;
                pe.exit_code = Some(code);
                g.by_pid.remove(&pid);
            }
        }
    }
    notify_waiters();
    TRUE
}
extern "win64" fn k32_is_process_in_job(proc: HANDLE, job: HANDLE, result: *mut BOOL) -> BOOL {
    if result.is_null() { return FALSE; }
    let pv = proc as u64;
    let jv = job as u64;
    let g = jobs().lock().unwrap();
    let inside = if job.is_null() {
        // NULL job: is the process in *any* job?
        g.values().any(|j| j.procs.contains(&pv) || (pv == 0xffff_ffff_ffff_ffff && j.procs.iter().any(|&h| proc_handle_pid(h) == Some(windulator_sys::process::id()))))
    } else {
        g.get(&jv).map(|j| j.procs.contains(&pv) || (pv == 0xffff_ffff_ffff_ffff && j.procs.iter().any(|&h| proc_handle_pid(h) == Some(windulator_sys::process::id())))).unwrap_or(false)
    };
    unsafe { *result = inside as BOOL; }
    TRUE
}
extern "win64" fn k32_query_information_job_object(job: HANDLE, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> BOOL {
    let jv = job as u64;
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] QueryInformationJobObject job={:#x} class={} len={}", jv, class, len);
    }
    let g = jobs().lock().unwrap();
    let Some(j) = g.get(&jv) else { set_last_error(6); return FALSE; };
    let p = info as *mut u8;
    match class {
        1 => { // JobObjectBasicAccountingInformation (64 bytes)
            if info.is_null() || len < 64 { set_last_error(122); return FALSE; }
            unsafe {
                for i in 0..64 { *p.add(i) = 0; }
                *(p as *mut u32) = j.procs.len() as u32;        // TotalProcesses
                *(p.add(4) as *mut u32) = j.procs.len() as u32; // ActiveProcesses
                *(p.add(8) as *mut u32) = 0;                    // TotalTerminatedProcesses
                *(p.add(16) as *mut u64) = 0;                   // TotalUserTime
                *(p.add(24) as *mut u64) = 0;                   // TotalKernelTime
                *(p.add(56) as *mut u32) = j.exit_code.unwrap_or(0);
            }
            if !ret.is_null() { unsafe { *ret = 64; } }
            TRUE
        }
        2 => { // JobObjectBasicLimitInformation (64 bytes)
            if info.is_null() || len < 64 { set_last_error(122); return FALSE; }
            unsafe {
                for i in 0..64 { *p.add(i) = 0; }
                *(p as *mut u64) = 0;                       // PerProcessUserTimeLimit
                *(p.add(8) as *mut u64) = 0;                // PerJobUserTimeLimit
                *(p.add(16) as *mut u32) = j.active_limit;  // LimitFlags bit 0x8 = ACTIVE_PROCESS
                *(p.add(16) as *mut u32) = if j.active_limit != 0 { 0x8 } else { 0 };
                *(p.add(20) as *mut u32) = j.active_limit;  // ActiveProcessLimit
            }
            if !ret.is_null() { unsafe { *ret = 64; } }
            TRUE
        }
        9 => { // JobObjectExtendedLimitInformation (144 bytes)
            if info.is_null() || len < 144 { set_last_error(122); return FALSE; }
            unsafe {
                for i in 0..144 { *p.add(i) = 0; }
                *(p.add(16) as *mut u32) = j.limit_flags;        // BasicLimitInformation.LimitFlags
                *(p.add(20) as *mut u32) = j.active_limit;       // ActiveProcessLimit
            }
            if !ret.is_null() { unsafe { *ret = 144; } }
            TRUE
        }
        4 => { // JobObjectBasicUIRestrictions (4 bytes)
            if info.is_null() || len < 4 { set_last_error(122); return FALSE; }
            unsafe { *(p as *mut u32) = j.ui_restrictions; }
            if !ret.is_null() { unsafe { *ret = 4; } }
            TRUE
        }
        3 => { // JobObjectBasicProcessIdList
            if info.is_null() || len < 8 { set_last_error(122); return FALSE; }
            // JOBOBJECT_BASIC_PROCESS_ID_LIST: NumberOfAssignedProcesses@0,
            // NumberOfProcessIdsInList@4, ProcessIdList@8.
            let max = unsafe { *(p.add(4) as *const u32) } as usize;
            let mut pids: Vec<u32> = j.procs.iter().filter_map(|&h| proc_handle_pid(h)).collect();
            for p in &j.pids { if !pids.contains(p) { pids.push(*p); } }
            let n = pids.len();
            unsafe {
                *(p as *mut u32) = n as u32;
                *(p.add(4) as *mut u32) = n as u32;
                for (i, pid) in pids.iter().take(max.max(1)).enumerate() { *(p.add(8 + i * 4) as *mut u32) = *pid; }
            }
            if !ret.is_null() { unsafe { *ret = (8 + max.min(pids.len()) * 4) as u32; } }
            TRUE
        }
        _ => { set_last_error(87); FALSE }
    }
}
extern "win64" fn k32_set_information_job_object(job: HANDLE, class: u32, info: *mut c_void, len: u32) -> BOOL {
    let jv = job as u64;
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] SetInformationJobObject job={:#x} class={} len={}", jv, class, len);
    }
    let mut g = jobs().lock().unwrap();
    let Some(j) = g.get_mut(&jv) else { set_last_error(6); return FALSE; };
    if class == 2 && len >= 24 {
        let p = info as *const u8;
        let flags = unsafe { *(p.add(16) as *const u32) };
        let limit = unsafe { *(p.add(20) as *const u32) };
        j.active_limit = if flags & 0x8 != 0 { limit } else { 0 };
        TRUE
    } else if class == 9 { // JobObjectExtendedLimitInformation
        if len >= 24 {
            let flags = unsafe { *((info as *const u8).add(16) as *const u32) };
            let limit = unsafe { *((info as *const u8).add(20) as *const u32) };
            j.limit_flags = flags;
            j.active_limit = if flags & 0x8 != 0 { limit } else { 0 };
        }
        TRUE
    } else if class == 4 { // JobObjectBasicUIRestrictions (DWORD flags)
        if len >= 4 { j.ui_restrictions = unsafe { *(info as *const u32) }; }
        TRUE
    } else if class == 7 { // JobObjectAssociateCompletionPortInformation
        TRUE
    } else if class == 8 { // JobObjectBasicAndIoAccountingInformation
        TRUE
    } else if class == 6 { // JobObjectEndOfJobTimeInformation
        TRUE
    } else if class == 5 { // JobObjectSecurityLimitInformation
        TRUE
    } else { set_last_error(87); FALSE }
}
extern "win64" fn k32_close_job(job: HANDLE) -> BOOL {
    jobs().lock().unwrap().remove(&(job as u64));
    TRUE
}

// ---- M7: handle metadata (inherit flag / kind) -----------------------------
// Win32 HANDLEs have per-handle flags: HANDLE_FLAG_INHERIT (1) and
// HANDLE_FLAG_PROTECT_FROM_CLOSE (2).  `SetHandleInformation` /
// `GetHandleInformation` read and write them; `CreateProcess` with
// bInheritHandles=TRUE passes every inheritable file/pipe handle (beyond the
// three std handles) to the child.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HandleKind { File, Sync, Process, Fmap, Other }
#[derive(Clone, Copy)]
pub struct HandleMeta { pub inherit: bool, pub kind: HandleKind }
static HANDLE_META: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, HandleMeta>>> = std::sync::OnceLock::new();
fn handle_meta() -> &'static std::sync::Mutex<HashMap<u64, HandleMeta>> {
    HANDLE_META.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
pub fn register_handle(h: u64, kind: HandleKind, inherit: bool) {
    handle_meta().lock().unwrap().insert(h, HandleMeta { inherit, kind });
}
pub fn set_handle_inherit(h: u64, inherit: bool) {
    let mut g = handle_meta().lock().unwrap();
    let e = g.entry(h).or_insert(HandleMeta { inherit: false, kind: HandleKind::Other });
    e.inherit = inherit;
}
pub fn handle_is_inheritable(h: u64) -> bool {
    handle_meta().lock().unwrap().get(&h).map(|m| m.inherit).unwrap_or(false)
}
/// Inheritable file/pipe handles: (win32 handle, host fd).
pub fn inheritable_files() -> Vec<(u64, i32)> {
    let meta = handle_meta().lock().unwrap();
    let mut out = Vec::new();
    for (&h, &fd) in files_m().lock().unwrap().iter() {
        if meta.get(&h).map(|m| m.inherit).unwrap_or(false) { out.push((h, fd)); }
    }
    out
}
/// Child-side: import inherited handles from `$WINDULATOR_INHERITED_HANDLES`
/// (`h1:fd1;h2:fd2`), so handles created inheritable in the parent keep
/// working in the child process.
pub fn import_inherited_handles() {
    if let Ok(spec) = std::env::var("WINDULATOR_INHERITED_HANDLES") {
        for item in spec.split(';').filter(|s| !s.is_empty()) {
            if let Some((hs, fds)) = item.split_once(':') {
                if let (Ok(h), Ok(fd)) = (hs.parse::<u64>(), fds.parse::<i32>()) {
                    files_m().lock().unwrap().insert(h, fd);
                    register_handle(h, HandleKind::File, true);
                }
            }
        }
    }
    if let Ok(spec) = std::env::var("WINDULATOR_INHERITED_PIPES") {
        for item in spec.split(';').filter(|s| !s.is_empty()) {
            if let Some((hs, n)) = item.split_once(':') {
                if let Ok(h) = hs.parse::<u64>() {
                    pipe_names().lock().unwrap().insert(h, n.to_string());
                }
            }
        }
    }
}

// ---- M7: wait notification hub ---------------------------------------------
// A global generation counter + condvar.  SetEvent / thread-finish /
// ReleaseSemaphore bump the generation and wake waiters; convar waits use a
// short timeout so process handles (host children) are still polled.
static WAIT_GEN: std::sync::OnceLock<(std::sync::Mutex<u64>, std::sync::Condvar)> = std::sync::OnceLock::new();
fn wait_hub() -> &'static (std::sync::Mutex<u64>, std::sync::Condvar) {
    WAIT_GEN.get_or_init(|| (std::sync::Mutex::new(0), std::sync::Condvar::new()))
}
fn notify_waiters() {
    let hub = wait_hub();
    let mut g = hub.0.lock().unwrap();
    *g = g.wrapping_add(1);
    hub.1.notify_all();
}
/// Sleep until either a waiter notification arrives or `timeout` elapses.
/// When `poll` is true (a process handle is in the set and must be polled via
/// try_wait) the wait is bounded to 8 ms; otherwise this is a true blocking
/// wait woken by `notify_waiters` (SetEvent / thread finish / job terminate).
fn wait_notified(timeout: windulator_sys::time::Duration, poll: bool) {
    let hub = wait_hub();
    // Always bound the wait by a short poll interval: a notifier can bump the
    // generation between the caller's condition check and our gen0 snapshot,
    // which would otherwise leave us blocked until the full timeout (hang on
    // an infinite WaitForSingleObject(thread) when the worker just exited).
    let cap = if poll { 8 } else { 2 };
    let limit = timeout.min(windulator_sys::time::Duration::from_millis(cap));
    let gen0 = *hub.0.lock().unwrap();
    let deadline = windulator_sys::time::Instant::now() + limit;
    loop {
        let remain = match deadline.checked_duration_since(windulator_sys::time::Instant::now()) {
            Some(d) if !d.is_zero() => d,
            _ => return,
        };
        let g = hub.0.lock().unwrap();
        if *g != gen0 { return; }
        let (g2, res) = hub.1.wait_timeout(g, remain).unwrap();
        if *g2 != gen0 || res.timed_out() { return; }
    }
}

// synchronization objects (events/mutexes/semaphores are ids)
pub(crate) fn new_sync(kind: u32) -> HANDLE {
    let id = SYNC_NEXT_M.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    sync_types().lock().unwrap().insert(id, kind);
    register_handle(id, HandleKind::Sync, false);
    if trace_enabled() {
        raw_trace(format_args!("[trace] new id={:#x} kind={} tid={} pid={}", id, kind, windulator_sys::thread_id(), windulator_sys::process::id()));
    }
    id as HANDLE
}
fn create_event_common(attr: *mut c_void, manual: BOOL, initial: BOOL, name: Option<String>) -> HANDLE {
    // Named event that already exists: return the existing handle (Windows
    // ignores manual/initial in that case).
    if let Some(n) = &name {
        if let Some(&h) = named_events_m().lock().unwrap().get(n) { return h as HANDLE; }
    }
    let h = new_sync(if manual != 0 { 11 } else { 1 });
    if trace_enabled() {
        raw_trace(format_args!("[trace] create_event h={:#x} manual={} init={} caller={} tid={} pid={}", h as u64, manual, initial, guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id()));
    }
    if unsafe { sa_inherit(attr) } { set_handle_inherit(h as u64, true); }
    sync_events().lock().unwrap().insert(h as u64, initial != 0);
    if let Some(n) = name { named_events_m().lock().unwrap().insert(n, h as u64); }
    h
}
extern "win64" fn k32_create_event_a(attr: *mut c_void, manual: BOOL, initial: BOOL, name: LPCSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { cstr_to_string(name) }) };
    create_event_common(attr, manual, initial, n)
}
extern "win64" fn k32_create_event_ex_w(attr: *mut c_void, name: LPCWSTR, flags: DWORD, _access: DWORD) -> HANDLE {
    // CreateEventExW(attr, name, flags, access):
    // CREATE_EVENT_MANUAL_RESET = 0x1, CREATE_EVENT_INITIAL_SET = 0x2.
    let manual = (flags & 0x1) != 0;
    let initial = (flags & 0x2) != 0;
    let n = if name.is_null() { None } else { Some(unsafe { wstr_to_string(name) }) };
    create_event_common(attr, if manual { 1 } else { 0 }, if initial { 1 } else { 0 }, n)
}
extern "win64" fn k32_create_event_ex_a(attr: *mut c_void, name: LPCSTR, flags: DWORD, access: DWORD) -> HANDLE {
    if name.is_null() { return k32_create_event_ex_w(attr, core::ptr::null(), flags, access); }
    let n = unsafe { cstr_to_string(name) };
    let w: Vec<u16> = n.encode_utf16().chain(core::iter::once(0)).collect();
    k32_create_event_ex_w(attr, w.as_ptr(), flags, access)
}
extern "win64" fn k32_create_event_w(attr: *mut c_void, manual: BOOL, initial: BOOL, name: LPCWSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { wstr_to_string(name) }) };
    create_event_common(attr, manual, initial, n)
}
extern "win64" fn k32_open_event_w(access: DWORD, _inherit: BOOL, name: LPCWSTR) -> HANDLE {
    let _ = access;
    if name.is_null() { set_last_error(87); return core::ptr::null_mut(); }
    let n = unsafe { wstr_to_string(name) };
    match named_events_m().lock().unwrap().get(&n).copied() {
        Some(h) => h as HANDLE,
        None => { set_last_error(2); core::ptr::null_mut() }
    }
}
extern "win64" fn k32_open_event_a(access: DWORD, inherit: BOOL, name: LPCSTR) -> HANDLE {
    if name.is_null() { set_last_error(87); return core::ptr::null_mut(); }
    let n: Vec<u16> = unsafe { cstr_to_string(name) }.encode_utf16().collect();
    k32_open_event_w(access, inherit, n.as_ptr())
}
// Auto-reset events (kind 1) clear their signalled state when a wait succeeds.
fn event_take(h: u64) -> bool {
    let kind = sync_types().lock().unwrap().get(&h).copied().unwrap_or(0);
    let mut ev = sync_events().lock().unwrap();
    let sig = ev.get(&h).copied().unwrap_or(false);
    if sig && kind == 1 { ev.insert(h, false); }
    sig
}
pub use windulator_win32::threads::ThreadCtl;
pub type ThreadState = Arc<ThreadCtl>;
const PSEUDO_CURRENT_THREAD: u64 = 0xffff_ffff_ffff_fffe;

static THREAD_REG: OnceLock<Mutex<HashMap<u64, Arc<ThreadCtl>>>> = OnceLock::new();
fn thread_reg() -> &'static Mutex<HashMap<u64, Arc<ThreadCtl>>> {
    THREAD_REG.get_or_init(|| Mutex::new(HashMap::new()))
}
fn thread_ctl(h: u64) -> Option<Arc<ThreadCtl>> {
    thread_reg().lock().unwrap().get(&h).cloned()
}
thread_local! {
    static CURRENT_CTL: Cell<*const ThreadCtl> = const { Cell::new(core::ptr::null()) };
}
/// Lazily register the calling (main) thread and return its ctl + handle.
fn ensure_current_thread_ctl() -> (Arc<ThreadCtl>, u64) {
    let p = CURRENT_CTL.with(|c| c.get());
    if !p.is_null() {
        let ctl = unsafe { Arc::increment_strong_count(p); Arc::from_raw(p) };
        // Find the handle for this ctl.
        for (h, c) in thread_reg().lock().unwrap().iter() {
            if Arc::as_ptr(c) == p { return (ctl, *h); }
        }
        let id = new_sync(4) as u64;
        sync_threads().lock().unwrap().insert(id, ctl.clone());
        thread_reg().lock().unwrap().insert(id, ctl.clone());
        return (ctl, id);
    }
    let id = new_sync(4) as u64;
    let ctl = Arc::new(ThreadCtl::new());
    unsafe {
        
        ctl.tid.store(gettid() as u32, Ordering::SeqCst);
    }
    CURRENT_CTL.with(|c| c.set(Arc::as_ptr(&ctl)));
    windulator_win32::threads::install();
    windulator_win32::threads::set_current(Arc::as_ptr(&ctl));
    sync_threads().lock().unwrap().insert(id, ctl.clone());
    thread_reg().lock().unwrap().insert(id, ctl.clone());
    (ctl, id)
}
extern "win64" fn k32_create_waitable_timer_w(sa: *mut c_void, manual: BOOL, name: LPCWSTR) -> HANDLE {
    k32_create_event_w(sa, if manual != 0 { 1 } else { 0 }, 0, name)
}
extern "win64" fn k32_create_waitable_timer_ex(sa: *mut c_void, manual: BOOL, _flags: u32, name: LPCWSTR) -> HANDLE {
    k32_create_waitable_timer_w(sa, manual, name)
}
extern "win64" fn k32_set_waitable_timer(h: HANDLE, _due: *const i64, _period: i32, _routine: usize, _arg: *mut c_void, _resume: BOOL) -> BOOL {
    k32_set_event(h)
}
extern "win64" fn k32_cancel_waitable_timer(h: HANDLE) -> BOOL { k32_reset_event(h) }
pub(crate) extern "win64" fn k32_set_event(h: HANDLE) -> BOOL {
    if trace_enabled() {
        raw_trace(format_args!("[trace] set h={:#x} caller={} tid={} pid={}", h as u64, guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id()));
    }
    sync_events().lock().unwrap().insert(h as u64, true);
    notify_waiters();
    TRUE
}
extern "win64" fn k32_reset_event(h: HANDLE) -> BOOL { sync_events().lock().unwrap().insert(h as u64, false); TRUE }
fn create_mutex_common(attr: *mut c_void, initial: BOOL, name: Option<String>) -> HANDLE {
    if let Some(n) = &name {
        if let Some(&h) = named_events_m().lock().unwrap().get(n) { return h as HANDLE; }
    }
    let h = new_sync(2);
    if unsafe { sa_inherit(attr) } { set_handle_inherit(h as u64, true); }
    mutex_m().lock().unwrap().insert(h as u64, (if initial != 0 { current_tid() } else { 0 }, if initial != 0 { 1 } else { 0 }));
    if let Some(n) = name { named_events_m().lock().unwrap().insert(n, h as u64); }
    h
}
extern "win64" fn k32_create_mutex_a(attr: *mut c_void, initial: BOOL, name: LPCSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { cstr_to_string(name) }) };
    create_mutex_common(attr, initial, n)
}
extern "win64" fn k32_create_mutex_w(attr: *mut c_void, initial: BOOL, name: LPCWSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { wstr_to_string(name) }) };
    create_mutex_common(attr, initial, n)
}
extern "win64" fn k32_create_mutex_ex_w(attr: *mut c_void, name: LPCWSTR, _flags: u32, _access: u32) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { wstr_to_string(name) }) };
    create_mutex_common(attr, 0, n)
}
extern "win64" fn k32_create_mutex_ex_a(attr: *mut c_void, name: LPCSTR, _flags: u32, _access: u32) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { cstr_to_string(name) }) };
    create_mutex_common(attr, 0, n)
}
static MUTEX_M: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, (u32, u32)>>> = std::sync::OnceLock::new();
fn mutex_m() -> &'static std::sync::Mutex<HashMap<u64, (u32, u32)>> {
    MUTEX_M.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
/// Try to acquire a mutex handle: (owner_tid, recursion).  Owner 0 = free.
fn mutex_try_acquire(h: u64) -> bool {
    let tid = current_tid();
    let mut g = mutex_m().lock().unwrap();
    let e = g.entry(h).or_insert((0, 0));
    if e.0 == 0 || e.0 == tid {
        e.0 = tid;
        e.1 += 1;
        true
    } else {
        false
    }
}
extern "win64" fn k32_release_mutex(h: HANDLE) -> BOOL {
    let tid = current_tid();
    let mut g = mutex_m().lock().unwrap();
    let Some(e) = g.get_mut(&(h as u64)) else { set_last_error(6); return FALSE; };
    if e.0 != tid { set_last_error(288); return FALSE; }
    if e.1 > 0 { e.1 -= 1; }
    if e.1 == 0 { e.0 = 0; }
    drop(g);
    notify_waiters();
    TRUE
}
#[inline(never)]
pub(crate) extern "win64" fn k32_wait_for_single_object_impl(h: HANDLE, ms: DWORD) -> DWORD {
    if trace_enabled() {
        raw_trace(format_args!("[trace] wait h={:#x} ms={:#x} kind={} caller={} tid={} pid={}", h as u64, ms, sync_types().lock().unwrap().get(&(h as u64)).copied().unwrap_or(0), guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id()));
    }
    // P3 experiment: WPF's MILCore render thread can block forever on an
    // auto-reset event that our environment never signals (0x202e).  With
    // WINDULATOR_WPF_SIGNAL_WAITS=1, auto-reset-event infinite waits that stay
    // unsignalled for 150ms are auto-signalled so the caller can continue.
    if ms == 0xffffffff && std::env::var_os("WINDULATOR_WPF_SIGNAL_WAITS").is_some() {
        let kind = sync_types().lock().unwrap().get(&(h as u64)).copied().unwrap_or(0);
        if kind == 1 {
            let r = k32_wait_for_multiple_objects_impl(1, &h as *const HANDLE, TRUE, 150);
            if r == 0x102 {
                k32_set_event(h);
                return k32_wait_for_multiple_objects_impl(1, &h as *const HANDLE, TRUE, 1000);
            }
            return r;
        }
    }
    k32_wait_for_multiple_objects_impl(1, &h as *const HANDLE, TRUE, ms)
}
#[inline(never)]
extern "win64" fn k32_wait_for_single_object_ex_impl(h: HANDLE, ms: DWORD, _alert: BOOL) -> DWORD {
    k32_wait_for_single_object_impl(h, ms)
}
#[inline(never)]
extern "win64" fn k32_wait_for_multiple_objects_impl(count: DWORD, handles: *const HANDLE, wait_all: BOOL, ms: DWORD) -> DWORD {
    if count == 0 || handles.is_null() { return 0x102; }
    let hs: Vec<u64> = unsafe { (0..count as usize).map(|i| *handles.add(i) as u64).collect() };
    let deadline = if ms == 0xffffffff { None } else { Some(windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(ms as u64)) };
    loop {
        let mut any = false;
        let mut all = true;
        let mut first_idx: Option<usize> = None;
        for (i, &h) in hs.iter().enumerate() {
            // Process handles: poll the host child.
            if proc_handle_pid(h).is_some() {
                let sig = proc_poll(h);
                if sig { any = true; if first_idx.is_none() { first_idx = Some(i); } } else { all = false; }
                if wait_all == 0 && sig { return i as DWORD; }
                continue;
            }
            let kind = sync_types().lock().unwrap().get(&h).copied().unwrap_or(0);
            let sig = match kind {
                1 | 11 => event_take(h),
                4 => sync_threads().lock().unwrap().get(&h).map(|t| t.finished.load(std::sync::atomic::Ordering::SeqCst)).unwrap_or(true),
                2 => mutex_try_acquire(h),
                6 => {
                    // Semaphore: acquire one count if available.
                    let mut g = sync_sems().lock().unwrap();
                    if let Some(&(cur, max)) = g.get(&h) {
                        if cur > 0 { g.insert(h, (cur - 1, max)); true } else { false }
                    } else { false }
                }
                _ => true,
            };
            if sig { any = true; if first_idx.is_none() { first_idx = Some(i); } } else { all = false; }
            if wait_all == 0 && sig { return i as DWORD; }
        }
        if wait_all != 0 { if all { return 0; } } else if any { return first_idx.unwrap_or(0) as DWORD; }
        let has_process = hs.iter().any(|&h| proc_handle_pid(h).is_some());
        let remain = match deadline {
            Some(d) => {
                let now = windulator_sys::time::Instant::now();
                if now >= d { return 0x102; }
                d - now
            }
            None => windulator_sys::time::Duration::from_secs(3600),
        };
        wait_notified(remain, has_process);
    }
}
#[no_mangle]
pub extern "win64" fn k32_wait_handles_pub(count: DWORD, handles: *const HANDLE, wait_all: BOOL, ms: DWORD) -> DWORD {
    k32_wait_for_multiple_objects_impl(count, handles, wait_all, ms)
}
#[inline(never)]
extern "win64" fn k32_wait_for_multiple_objects_ex_impl(count: DWORD, handles: *const HANDLE, wait_all: BOOL, ms: DWORD, _alert: BOOL) -> DWORD {
    k32_wait_for_multiple_objects_impl(count, handles, wait_all, ms)
}
extern "win64" fn k32_signal_object_and_wait(h_sig: HANDLE, h_wait: HANDLE, ms: DWORD, _alert: BOOL) -> DWORD {
    k32_set_event(h_sig);
    k32_wait_for_single_object_impl(h_wait, ms)
}
extern "win64" fn k32_get_exit_code_thread(h: HANDLE, code: *mut DWORD) -> BOOL {
    if code.is_null() { return FALSE; }
    let v = h as u64;
    let t = sync_threads().lock().unwrap().get(&v).cloned();
    match t {
        Some(t) => {
            if t.finished.load(Ordering::SeqCst) {
                unsafe { *code = t.exit_code.load(Ordering::SeqCst); }
            } else {
                unsafe { *code = 259 /* STILL_ACTIVE */; }
            }
        }
        None => { set_last_error(6); return FALSE; }
    }
    TRUE
}
extern "win64" fn k32_duplicate_handle(_proc: HANDLE, src: HANDLE, _proc2: HANDLE, dst: *mut HANDLE, _access: DWORD, inh: BOOL, _opts: DWORD) -> BOOL {
    if dst.is_null() { return FALSE; }
    let v = src as u64;
    if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
        raw_trace(format_args!("[obj] DuplicateHandle src={:#x} proc={:#x} proc2={:#x} access={:#x} opts={:#x} caller={} tid={} pid={}", v, _proc as u64, _proc2 as u64, _access, _opts, guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id()));
    }
    // Duplicate file/pipe handles by duplicating the underlying fd.
    let fd = files_m().lock().unwrap().get(&v).copied();
    if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
        raw_trace(format_args!("[obj] DuplicateHandle fdlookup v={:#x} fd={:?} dst={:p}", v, fd, dst));
    }
    if let Some(fd) = fd {
        
        let nfd = unsafe { dup(fd) };
        if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
            raw_trace(format_args!("[obj] DuplicateHandle dupfd v={:#x} fd={} nfd={} dst={:p}", v, fd, nfd, dst));
        }
        if nfd < 0 { set_last_error(8); return FALSE; }
        let nh = alloc_file_handle(nfd);
        register_handle(nh, HandleKind::File, inh != 0);
        // P7: a duplicated pipe handle keeps the pipe name (FileNameInfo) and
        // the IOCP association of the source handle (EmbeddedBrowserWebView
        // duplicates its pipe and associates the copy with its port).
        // NB: bind in separate statements — an `if let` temporary (the MutexGuard)
        // lives for the whole body and re-locking the same mutex deadlocks.
        let dup_pn = { pipe_names().lock().unwrap().get(&v).cloned() };
        if let Some(pn) = dup_pn {
            pipe_names().lock().unwrap().insert(nh, pn);
        }
        let dup_assoc = { crate::iocp_assoc().lock().unwrap().get(&v).copied() };
        if let Some(assoc) = dup_assoc {
            crate::iocp_assoc().lock().unwrap().insert(nh, assoc);
        }
        if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() || (std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() && pipe_names().lock().map(|g| g.contains_key(&v)).unwrap_or(false)) {
            raw_trace(format_args!("[obj] DuplicateHandle file {:#x} fd={} -> {:#x} fd={} opts={:#x} proc={:#x} proc2={:#x} caller={} tid={} pid={}", v, fd, nh, nfd, _opts, _proc as u64, _proc2 as u64, guest_caller_tag(), windulator_sys::thread_id(), windulator_sys::process::id()));
            let hdr = format!("[pipe] CreateFileW pipe -> handle {:#x} fd {}\n", nh, nfd);
            let _ = windulator_sys::stdio_write(2, hdr.as_bytes());
        }
        unsafe { *dst = nh as HANDLE; }
        return TRUE;
    }
    // File-mapping handles: duplicate the mapping object under a new handle id
    // (views and named lookups stay attached to the object).
    // NB: bind the cloned entry in a separate statement so the mutex guard is
    // dropped before re-locking (an `if let` temporary lives for the whole body).
    let dup_fmap = { fmap_table().lock().unwrap().get(&v).cloned() };
    if let Some(m) = dup_fmap {
        // Requested access (0 = same access).  Chromium's
        // PlatformSharedMemoryRegion::CheckPlatformHandlePermissionsCorrespondToMode
        // probes write access by DuplicateHandle(FILE_MAP_WRITE) and expects
        // failure for a read-only section.
        let same = _opts & 2 /* DUPLICATE_SAME_ACCESS */ != 0 || _access == 0;
        if !same && (_access & !m.access) != 0 {
            if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
                eprintln!("[obj] DuplicateHandle fmap {:#x} access={:#x} denied (granted={:#x})", v, _access, m.access);
            }
            set_last_error(5 /* ERROR_ACCESS_DENIED */);
            return FALSE;
        }
        let nh = fmap_next().fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
            eprintln!("[obj] pid={} DuplicateHandle fmap {:#x} -> {:#x}", windulator_sys::process::id(), v, nh);
        }
        let eff_access = if _opts & 2 != 0 || _access == 0 { m.access } else { _access & m.access };
        if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
            eprintln!("[obj] fmap {:#x} prot={:#x} granted={:#x} req={:#x} eff={:#x}", v, m.prot, m.access, _access, eff_access);
        }
        let target_pid = if _proc2 == (!0u64 as HANDLE) || _proc2 as u64 == SELF_PROC_HANDLE {
            windulator_sys::process::id()
        } else { proc_handle_pid(_proc2 as u64).unwrap_or(windulator_sys::process::id()) };
        let src_entry = lookup_section_entry(v);
        let (bk_size, bk_path) = match &src_entry { Some((sz, _, bp)) => (*sz, bp.clone()), None => (m.size, String::new()) };
        let _ = target_pid;
        record_section_full(nh, eff_access, bk_size, &bk_path);
        if target_pid != windulator_sys::process::id() {
            // Cross-process duplicate: the handle is valid in the target
            // process (which has its own table), not in ours.
            if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
                eprintln!("[obj] cross-proc DuplicateHandle {:#x} -> pid {} handle {:#x}", v, target_pid, nh);
            }
            register_handle(nh, HandleKind::Fmap, inh != 0);
            unsafe { *dst = nh as HANDLE; }
            return TRUE;
        }
        fmap_table().lock().unwrap().insert(nh, m);
        register_handle(nh, HandleKind::Fmap, inh != 0);
        unsafe { *dst = nh as HANDLE; }
        return TRUE;
    }
    if v == PSEUDO_CURRENT_THREAD {
        let (_ctl, h) = ensure_current_thread_ctl();
        register_handle(h, HandleKind::Sync, inh != 0);
        unsafe { *dst = h as HANDLE; }
        return TRUE;
    }
    // Process/thread/sync handles: share the same table entry (refcount-free
    // model); the new handle value is the same, with its own inherit flag.
    if proc_handle_pid(v).is_some() {
        let main = proc_main_handle(v);
        let mut g = procs().lock().unwrap();
        let alias = g.next_handle; g.next_handle += 1;
        g.aliases.insert(alias, main);
        register_handle(alias, HandleKind::Process, inh != 0);
        unsafe { *dst = alias as HANDLE; }
        return TRUE;
    }
    // P7: inherited section handles (child processes get the raw handle value
    // via the inherited-handle table without a local FileMap entry).  The
    // section is read-only in the child unless proven writable, so a
    // DuplicateHandle requesting FILE_MAP_WRITE (Chromium's
    // CheckPlatformHandlePermissionsCorrespondToMode probe) must fail.
    if (0x3000_0000..0x4000_0000).contains(&v) {
        // Inherited/cross-process section handle: not in our local fmap_table
        // (created in the parent).  Look up its granted access from the shared
        // registry; deny requests for rights the section does not have.
        let granted = lookup_section_access(v).unwrap_or(0x001f_0007);
        let same = _opts & 2 != 0 || _access == 0;
        if !same && (_access & !granted) != 0 {
            if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
                eprintln!("[obj] DuplicateHandle inherited section {:#x} access={:#x} denied (granted={:#x})", v, _access, granted);
            }
            set_last_error(5);
            return FALSE;
        }
        let nh = fmap_next().fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let eff = if same { granted } else { _access & granted };
        if let Some((sz, _acc, bk)) = lookup_section_entry(v) {
            record_section_full(nh, eff, sz, &bk);
        } else {
            record_section_access(nh, eff);
        }
        if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
            eprintln!("[obj] DuplicateHandle inherited section {:#x} access={:#x} -> {:#x}", v, _access, nh);
        }
        register_handle(nh, HandleKind::Fmap, inh != 0);
        unsafe { *dst = nh as HANDLE; }
        return TRUE;
    }
    let kind = if sync_types().lock().unwrap().contains_key(&v) { HandleKind::Sync } else { HandleKind::Other };
    register_handle(v, kind, inh != 0);
    unsafe { *dst = src; }
    if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
        eprintln!("[obj] DuplicateHandle generic src={:#x} -> *dst={:#x} (same)", v, src as u64);
    }
    TRUE
}
extern "win64" fn k32_set_handle_information(h: HANDLE, mask: DWORD, flags: DWORD) -> BOOL {
    let v = h as u64;
    // Standard handles are always inheritable and cannot be changed here.
    if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&v) { return TRUE; }
    if mask & 1 != 0 { set_handle_inherit(v, flags & 1 != 0); }
    let _ = mask;
    TRUE
}
extern "win64" fn k32_get_handle_information(h: HANDLE, flags: *mut DWORD) -> BOOL {
    if flags.is_null() { return FALSE; }
    let v = h as u64;
    if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&v) {
        unsafe { *flags = 1; }
        return TRUE;
    }
    let known = files_m().lock().unwrap().contains_key(&v)
        || proc_handle_pid(v).is_some()
        || sync_types().lock().unwrap().contains_key(&v)
        || fmap_table().lock().map(|g| g.contains_key(&v)).unwrap_or(false);
    if !known { set_last_error(ERROR_INVALID_HANDLE); return FALSE; }
    let inh = handle_is_inheritable(v) as u32;
    unsafe { *flags = inh; }
    TRUE
}
extern "win64" fn k32_get_overlapped_result(h: HANDLE, ov: *mut c_void, transferred: *mut DWORD, wait: BOOL) -> BOOL {
    let _ = h;
    if ov.is_null() { set_last_error(ERROR_INVALID_PARAMETER); return FALSE; }
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let st = unsafe { *(ov as *const u64) };
        let by = unsafe { *((ov as *const u8).add(8) as *const u64) };
        let ev = unsafe { *((ov as *const u8).add(24) as *const u64) };
        eprintln!("[pipe] GetOverlappedResult pid={} h={:#x} wait={} ov={:#x} status={:#x} bytes={} ev={:#x}", windulator_sys::process::id(), h as u64, wait, ov as u64, st, by, ev);
    }
    unsafe {
        let p = ov as *const u8;
        let evh = *(p.add(24) as *const u64) as HANDLE;
        if wait != 0 && !evh.is_null() { k32_wait_for_single_object_impl(evh, 0xffffffff); }
        let status = *(p as *const u64);
        let bytes = *(p.add(8) as *const u64);
        if !transferred.is_null() { *transferred = bytes as DWORD; }
        if status != 0 { set_last_error(5); return FALSE; }
    }
    TRUE
}
extern "win64" fn k32_cancel_io(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_cancel_io_ex(h: HANDLE, _ov: *mut c_void) -> BOOL { let _ = h; TRUE }

// virtual memory: thin kernel32 wrappers over the single NT VM state machine
// in windulator_win32::ntdll.
extern "win64" fn k32_virtual_alloc(addr: LPVOID, size: SIZE_T, alloc_type: DWORD, protect: DWORD) -> LPVOID {
    match windulator_win32::ntdll::nt_allocate(addr as usize, size, alloc_type, protect) {
        Ok((b, _)) => b as LPVOID,
        Err(st) => {
            if std::env::var_os("WINDULATOR_TRACE_API").is_some() { eprintln!("[va] FAIL st={:#x}", st); }
            set_last_error(windulator_win32::ntdll::rtl_ntstatus_to_dos(st)); core::ptr::null_mut()
        }
    }
}
extern "win64" fn k32_virtual_free(addr: LPVOID, size: SIZE_T, free_type: DWORD) -> BOOL {
    match windulator_win32::ntdll::nt_free(addr as usize, size, free_type) {
        Ok(_) => TRUE,
        Err(st) => { set_last_error(windulator_win32::ntdll::rtl_ntstatus_to_dos(st)); FALSE }
    }
}
extern "win64" fn k32_virtual_protect(addr: LPVOID, size: SIZE_T, newprot: DWORD, old: *mut DWORD) -> BOOL {
    match windulator_win32::ntdll::nt_protect(addr as usize, size, newprot, old) {
        Ok(_) => TRUE,
        Err(st) => { set_last_error(windulator_win32::ntdll::rtl_ntstatus_to_dos(st)); FALSE }
    }
}
extern "win64" fn k32_virtual_query(addr: LPVOID, buf: *mut c_void, len: SIZE_T) -> SIZE_T {
    let n = core::mem::size_of::<windulator_win32::ntdll::MemoryBasicInformation>();
    if buf.is_null() || len < n { return 0; }
    let mbi = windulator_win32::ntdll::nt_query(addr as usize);
    unsafe { *(buf as *mut windulator_win32::ntdll::MemoryBasicInformation) = mbi; }
    n
}
// Number of online host CPUs as reported to guest Win32 APIs.  CoreCLR
// derives its GC/thread-suspension processor count from GetSystemInfo and
// GetProcessAffinityMask; reporting 1 while threads actually run on several
// cores makes it use uniprocessor synchronization assumptions under real SMP.
pub fn host_processor_count() -> u32 { windulator_win32::host_cpu_count() }
fn host_current_cpu() -> u8 {
    
    let c = unsafe { sched_getcpu() };
    if c < 0 { 0 } else { (c as u32 % host_processor_count().max(1)) as u8 }
}
extern "win64" fn k32_get_system_info(si: *mut u8) -> () {
    if si.is_null() { return; }
    let n = host_processor_count();
    let mask: u64 = if n >= 64 { !0u64 } else { (1u64 << n) - 1 };
    unsafe {
        for i in 0..48 { *si.add(i) = 0; }
        *(si as *mut u16) = 9;            // wProcessorArchitecture = AMD64
        *(si.add(4) as *mut u32) = 0x1000; // dwPageSize
        *(si.add(8) as *mut u64) = 0x10000; // lpMinimumApplicationAddress
        *(si.add(16) as *mut u64) = 0x7ffffffeffff; // lpMaximumApplicationAddress
        *(si.add(24) as *mut u64) = mask; // dwActiveProcessorMask
        *(si.add(32) as *mut u32) = n;    // dwNumberOfProcessors
        *(si.add(36) as *mut u32) = 8664; // dwProcessorType
        *(si.add(40) as *mut u32) = 0x10000; // dwAllocationGranularity
    }
}
fn cpuid_leaf(leaf: u32, sub: u32) -> (u32, u32, u32, u32) {
    let (a, b, c, d): (u32, u32, u32, u32);
    unsafe {
        core::arch::asm!("mov {0:e}, eax", "mov {1:e}, ebx", "mov {2:e}, ecx", "mov {3:e}, edx",
            out(reg) a, out(reg) b, out(reg) c, out(reg) d,
            inlateout("eax") leaf => _, inlateout("ecx") sub => _, options(nostack));
    }
    (a, b, c, d)
}
extern "win64" fn k32_is_processor_feature_present(feature: DWORD) -> BOOL {
    // PF_* values (winnt.h) -> CPUID feature bits on x64.
    let (_, _, c, d) = cpuid_leaf(1, 0);
    let present = match feature {
        10 /* PF_XMMI64_INSTRUCTIONS_AVAILABLE (SSE2) */ => (d >> 26) & 1 != 0,
        6  /* PF_MMX_INSTRUCTIONS_AVAILABLE */ => (d >> 23) & 1 != 0,
        9  /* PF_XMMI_INSTRUCTIONS_AVAILABLE (SSE) */ => (d >> 25) & 1 != 0,
        13 /* PF_NX_ENABLED */ => (d >> 20) & 1 != 0,
        17 /* PF_SSE3_INSTRUCTIONS_AVAILABLE */ => c & 1 != 0,
        36 /* PF_SSSE3_INSTRUCTIONS_AVAILABLE */ => (c >> 9) & 1 != 0,
        37 /* PF_SSE4_1_INSTRUCTIONS_AVAILABLE */ => (c >> 19) & 1 != 0,
        38 /* PF_SSE4_2_INSTRUCTIONS_AVAILABLE */ => (c >> 20) & 1 != 0,
        12 /* PF_COMPARE_EXCHANGE_DOUBLE (CMPXCHG8B) */ => d & (1 << 8) != 0,
        23 /* PF_FASTFAIL_AVAILABLE */ => true,
        28 /* PF_SAVE_XSTATE */ => false,
        _ => false,
    };
    if present { TRUE } else { FALSE }
}

// files
/// Normalize a Windows path (backslashes -> slashes, drive letter stripped and
/// rooted at the host root) for host file operations.
/// Present a host path under `<WINDULATOR_ROOT>/C:/...` as a clean Windows
/// path `C:\\...` (used by GetFullPathNameW so MSBuild sees rooted paths).
fn windows_presented_path(host: &str) -> Option<String> {
    let root = std::env::var("WINDULATOR_ROOT").ok()?;
    let root = root.trim_end_matches('/');
    let rest = host.strip_prefix(root)?.trim_start_matches('/');
    let b = rest.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/' {
        let drive = (b[0] as char).to_ascii_uppercase();
        let tail = rest[2..].replace('/', "\\");
        return Some(format!("{drive}:{tail}"));
    }
    None
}
fn kpath(p: &str) -> String {
    // P6.1: Windows accepts trailing "\.", "/." and repeated separators in
    // paths (tools such as CMake build them from GetCurrentDirectoryW); Linux
    // rejects the chdir/mkdir chains.
    let mut p: String = p.to_string();
    while p.ends_with("\\.") || p.ends_with("/.") { p.truncate(p.len() - 2); }
    if p.is_empty() { p = ".".into(); }
    let s = p.replace('\\', "/");
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        if let Ok(root) = std::env::var("WINDULATOR_ROOT") {
            let drive = (b[0] as char).to_ascii_uppercase();
            let rest = s[2..].trim_start_matches('/');
            let alt = format!("{}/{drive}:{}{}", root.trim_end_matches('/'), if rest.is_empty() { "" } else { "/" }, rest);
            let probe = match alt.rfind('/') { Some(i) if alt[i + 1..].contains(['*', '?']) => &alt[..i], _ => alt.as_str() };
            if std::path::Path::new(probe).exists() { return alt; }
            if let Some(i) = alt.rfind('/') { if std::path::Path::new(&alt[..i]).is_dir() { return alt; } }
            if std::path::Path::new(&format!("{}/{drive}:", root.trim_end_matches('/'))).is_dir() { return alt; }
        }
    }
    windulator_msvcrt::win_path(&p)
}
unsafe fn sa_inherit(sa: *const c_void) -> bool {
    if sa.is_null() { return false; }
    // SECURITY_ATTRIBUTES x64: nLength@0, lpSecurityDescriptor@8, bInheritHandle@16.
    *(sa.add(16) as *const i32) != 0
}
extern "win64" fn k32_create_file_a(path: LPCSTR, access: DWORD, share: DWORD, sa: *mut c_void, disp: DWORD, flags: DWORD, _tmpl: HANDLE) -> HANDLE {
    let _ = (share, flags);
    let p = unsafe { cstr_to_string(path) };
    let low = p.to_ascii_lowercase();
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() && low.contains("pipe") {
        eprintln!("[pipe] CreateFileA({:?}) access={:#x}", p, access);
    }
    if low.starts_with("\\\\.\\pipe\\") || low.starts_with("//./pipe/") {
        let bare: String = low.trim_start_matches("\\\\.\\pipe\\").trim_start_matches("//./pipe/").to_string();
        if let Some(fd) = windulator_win32::win32k::pipe_connect(&bare) {
            let h = alloc_file_handle(fd);
            register_handle(h, HandleKind::File, false);
            pipe_names().lock().unwrap().insert(h, bare.clone());
            if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() { eprintln!("[pipe] CreateFileW pipe -> handle {:#x} fd {}", h, fd); }
            return h as HANDLE;
        }
        set_last_error(2);
        return INVALID_HANDLE_VALUE;
    }
    let h = open_win_file(&p, access, disp);
    if h != INVALID_HANDLE_VALUE && !h.is_null() && unsafe { sa_inherit(sa) } { set_handle_inherit(h as u64, true); }
    h
}
extern "win64" fn k32_create_file_w(path: LPCWSTR, access: DWORD, share: DWORD, sa: *mut c_void, disp: DWORD, flags: DWORD, _tmpl: HANDLE) -> HANDLE {
    let _ = (share, flags);
    let p = unsafe { wstr_to_string(path) };
    // P4.3: named pipe client open: \\.\pipe\name -> connect to the unix
    // socket the server created.
    let low = p.to_ascii_lowercase();
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() && low.contains("pipe") {
        eprintln!("[pipe] CreateFileW({:?}) access={:#x}", p, access);
    }
    if low.starts_with("\\\\.\\pipe\\") || low.starts_with("//./pipe/") {
        let bare: String = low.trim_start_matches("\\\\.\\pipe\\").trim_start_matches("//./pipe/").to_string();
        if let Some(fd) = windulator_win32::win32k::pipe_connect(&bare) {
            let h = alloc_file_handle(fd);
            register_handle(h, HandleKind::File, false);
            windulator_win32::win32k::register_pipe_client(h, &bare);
            pipe_names().lock().unwrap().insert(h, bare.clone());
            if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() { eprintln!("[pipe] CreateFileW pipe -> handle {:#x} fd {} bare={}", h, fd, bare); }
            return h as HANDLE;
        }
        set_last_error(2);
        return INVALID_HANDLE_VALUE;
    }
    let h = open_win_file(&p, access, disp);
    if h != INVALID_HANDLE_VALUE && !h.is_null() && unsafe { sa_inherit(sa) } { set_handle_inherit(h as u64, true); }
    h
}
fn open_win_file(p: &str, access: DWORD, disp: DWORD) -> HANDLE {
    let p0 = p;
    // P6.1: console device names (CMake's stdio setup probes CONOUT$/CONIN$):
    // accept them and map to the corresponding standard handle.
    let low = p.trim().to_ascii_lowercase();
    if low == "conout$" || low == "conin$" {
        let h = if low == "conout$" { 0x101u64 } else { 0x100u64 } as HANDLE;
        return h;
    }
    // P6.1: the NUL device (libuv's uv_spawn opens it for ignored stdio fds;
    // CMake's process chain relies on it).  Map to the host null device.
    if low == "nul" || low == "nul:" {
        let want_read = access & 0x80000000 != 0 || access & 0x1 != 0;
        let want_write = access & 0x40000000 != 0 || access & 0x2 != 0 || access & 0x4 != 0;
        let of = windulator_sys::OpenFlags { read: want_read, write: want_write, create: false, truncate: false, append: false, exclusive: false };
        let fd = match windulator_sys::file_open("/dev/null", of, 0) { Ok(f) => f, Err(e) => { set_last_error(e as u32); return INVALID_HANDLE_VALUE; } };
        let h = alloc_file_handle(fd);
        register_handle(h, HandleKind::File, false);
        return h as HANDLE;
    }
    let p = windulator_msvcrt::win_path(p);
    if std::env::var_os("WINDULATOR_TRACE_FILE").is_some() { eprintln!("[file] open {:?} -> {:?}", p0, p); }
    // DELETE (0x00010000) and FILE_READ_ATTRIBUTES need at least a readable handle.
    let want_read = access & 0x80000000 != 0 || access & 0x1 != 0 || access & 0x8 != 0 || access == 0
        || access & 0x0001_0000 != 0 || access & 0x80 != 0;
    let want_write = access & 0x40000000 != 0 || access & 0x2 != 0 || access & 0x4 != 0;
    // Win32 CreateDisposition: 1=CREATE_NEW, 2=CREATE_ALWAYS, 3=OPEN_EXISTING,
    // 4=OPEN_ALWAYS, 5=TRUNCATE_EXISTING.
    let flags = windulator_sys::OpenFlags {
        read: want_read,
        write: want_write || matches!(disp, 1 | 2 | 4 | 5),
        create: matches!(disp, 1 | 2 | 4),
        truncate: matches!(disp, 2 | 5),
        append: false,
        exclusive: disp == 1,
    };
    match windulator_sys::file_open(&p, flags, 0o644) {
        Ok(fd) => {
            let h = alloc_file_handle(fd);
            file_paths().lock().unwrap().insert(h, p.clone());
            register_handle(h, HandleKind::File, false);
            windulator_win32::ntdll::reset_dir_state_handle(h as usize);
            h as HANDLE
        }
        Err(e) => { set_last_error(if e == 17 { 183 } else if e == 2 { 2 } else { e as u32 }); INVALID_HANDLE_VALUE }
    }
}
static FILE_PATHS: OnceLock<Mutex<HashMap<u64, String>>> = OnceLock::new();
fn file_paths() -> &'static Mutex<HashMap<u64, String>> { FILE_PATHS.get_or_init(|| Mutex::new(HashMap::new())) }
fn file_fd(h: HANDLE) -> Option<i32> {
    let v = h as u64;
    if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&v) { return Some((v - STD_HANDLE_TAG) as i32); }
    if let Some(&fd) = files_m().lock().unwrap().get(&v) { return Some(fd); }
    // P1: handles opened by the guest through ntdll (NtCreateFile/NtOpenFile)
    // live in ntdll's own handle table; consult it through the C bridge.
    let fd = unsafe { __windulator_nt_fd_of(h) };
    if fd >= 0 { Some(fd) } else { None }
}
/// TransactNamedPipe(hNamedPipe, lpvWriteBuf, nWrite, lpvReadBuf, nRead,
/// lpBytesRead, lpOverlapped): write the request and wait for the reply on the
/// pipe fd (blocking read until the peer replies; for message-mode pipes one
/// reply message is read).
extern "win64" fn k32_transact_named_pipe(h: HANDLE, wbuf: *mut c_void, wlen: DWORD, rbuf: *mut c_void, rlen: DWORD, read: *mut DWORD, _ov: *mut c_void) -> BOOL {
    let Some(fd) = file_fd(h) else { set_last_error(6); return FALSE; };
    if wbuf.is_null() { set_last_error(87); return FALSE; }
    let mut done = 0usize;
    while done < wlen as usize {
        let r = unsafe { windulator_sys::libc::write(fd, (wbuf as *const u8).add(done), wlen as usize - done) };
        if r <= 0 { set_last_error(109 /* ERROR_BROKEN_PIPE */); return FALSE; }
        done += r as usize;
    }
    if rbuf.is_null() || rlen == 0 { if !read.is_null() { unsafe { *read = 0; } } return TRUE; }
    let r = unsafe { windulator_sys::libc::read(fd, rbuf as *mut u8, rlen as usize) };
    if r < 0 { set_last_error(109); return FALSE; }
    if !read.is_null() { unsafe { *read = r as DWORD; } }
    if r == 0 { set_last_error(109); return FALSE; }
    TRUE
}
extern "win64" fn k32_call_named_pipe_w(name: *const u16, inbuf: *mut c_void, inlen: DWORD, outbuf: *mut c_void, outlen: DWORD, read: *mut DWORD, timeout: DWORD) -> BOOL {
    let _ = timeout;
    if name.is_null() { set_last_error(87); return FALSE; }
    let p = unsafe { wstr_to_string(name) };
    let low = p.to_ascii_lowercase();
    let bare = low.trim_start_matches("\\\\.\\pipe\\").trim_start_matches("//./pipe/").to_string();
    let Some(fd) = windulator_win32::win32k::pipe_connect(&bare) else { set_last_error(2); return FALSE; };
    let _ = fd;
    set_last_error(6);
    FALSE
}
extern "win64" fn k32_read_file(h: HANDLE, buf: LPVOID, n: DWORD, read: *mut DWORD, ov: *mut c_void) -> BOOL {
    if buf.is_null() { return FALSE; }
    let fd = match file_fd(h) { Some(f) => f, None => {
        if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
            let line = format!("[pipe] ReadFile INVALID pid={} h={:#x} n={} tid={}\n", windulator_sys::process::id(), h as u64, n, windulator_sys::thread_id());
            let _ = windulator_sys::stdio_write(2, line.as_bytes());
        }
        set_last_error(6); return FALSE; } };
    let pipe_trace = std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() && (pipe_names().lock().map(|g| g.contains_key(&(h as u64))).unwrap_or(false) || std::env::var_os("WINDULATOR_TRACE_PIPE_ALL").is_some());
    if !ov.is_null() {
        if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
            eprintln!("[iocp] ReadFile(ov) h={:#x} n={} ov={:#x}", h as u64, n, ov as u64);
        }
        let is_pipe = pipe_names().lock().map(|g| g.contains_key(&(h as u64))).unwrap_or(false);
        if pipe_trace { eprintln!("[pipe] ReadFile(ov) pid={} h={:#x} n={} is_pipe={}", windulator_sys::process::id(), h as u64, n, is_pipe); }
        if is_pipe {
            // P7: pipes/sockets don't support pread; use read().
            let r = unsafe { windulator_sys::libc::read(fd, buf as *mut u8, n as usize) };
            let err = if r < 0 { windulator_sys::last_errno() } else { 0 };
            // P7: Windows semantics — a pipe read that hits EOF (peer closed) fails
            // with ERROR_BROKEN_PIPE (109) and completes the OVERLAPPED with
            // STATUS_PIPE_BROKEN; it does NOT return TRUE with 0 bytes.  Chromium's
            // ChannelWin treats a successful 0-byte read as a fatal condition and
            // shuts the channel down.
            if r == 0 {
                if pipe_trace {
                    let line = format!("[pipe] EOF pid={} h={:#x} fd={} {}\n", windulator_sys::process::id(), h as u64, fd, windulator_sys::socket_fd_holders(fd));
                    let _ = windulator_sys::stdio_write(2, line.as_bytes());
                }
                unsafe { overlapped_complete_h(h as u64, ov, 0, false); }
                if !read.is_null() { unsafe { *read = 0; } }
                set_last_error(109 /* ERROR_BROKEN_PIPE */);
                if pipe_trace { eprintln!("[pipe] ReadFile(ov pipe) pid={} h={:#x} fd={} -> EOF(broken pipe) ov={:#x}", windulator_sys::process::id(), h as u64, fd, ov as u64); }
                return FALSE;
            }
            let ok = r >= 0;
            unsafe { overlapped_complete_h(h as u64, ov, if ok { r as u32 } else { 0 }, ok); }
            if !read.is_null() { unsafe { *read = if ok { r as u32 } else { 0 }; } }
            if pipe_trace { eprintln!("[pipe] ReadFile(ov pipe) pid={} tid={} h={:#x} fd={} -> {} errno={} ov={:#x} caller={} head={}", windulator_sys::process::id(), windulator_sys::thread_id(), h as u64, fd, r, err, ov as u64, guest_caller_tag(), if r > 0 { hexdump_head(unsafe { core::slice::from_raw_parts(buf as *const u8, r as usize) }, 24) } else { String::new() }); }
            if pipe_trace && r >= 16 {
                let hdr = unsafe { core::slice::from_raw_parts(buf as *const u8, 16) };
                let u32_at = |o: usize| u32::from_le_bytes([hdr[o], hdr[o+1], hdr[o+2], hdr[o+3]]);
                let line = format!("[pipe] msg hdr pid={} h={:#x} len={} f0={:#x} f4={:#x} f8={:#x} fc={:#x}\n", windulator_sys::process::id(), h as u64, r, u32_at(0), u32_at(4), u32_at(8), u32_at(12));
                let _ = windulator_sys::stdio_write(2, line.as_bytes());
            }
            if std::env::var_os("WINDULATOR_TRACE_PIPE_FULL").is_some() && r > 0 && (r as usize) <= 1024 {
                let line = format!("[pipe] ReadFileFULL pid={} h={:#x} n={} data={}\n", windulator_sys::process::id(), h as u64, r, hexdump_full(unsafe { core::slice::from_raw_parts(buf as *const u8, r as usize) }));
                let _ = windulator_sys::stdio_write(2, line.as_bytes());
            }
            if !ok { set_last_error(2); return FALSE; }
            return TRUE;
        }
        let off = unsafe { overlapped_offset(ov) };
        let r = unsafe { pread(fd, buf as *mut u8, n as usize, off) };
        let ok = r >= 0;
        unsafe { overlapped_complete_h(h as u64, ov, if ok { r as u32 } else { 0 }, ok); }
        if !read.is_null() { unsafe { *read = if ok { r as u32 } else { 0 }; } }
        if !ok { set_last_error(2); return FALSE; }
        return TRUE;
    }
    if n == 0 {
        // P6.1: Windows ReadFile(pipe, buf, 0) blocks until data is available
        // or the pipe is closed (libuv's zero-read thread relies on it).
        #[repr(C)] struct PollFd { fd: i32, events: i16, revents: i16 }
        let mut pf = PollFd { fd, events: 1 /* POLLIN */, revents: 0 };
        let pr = unsafe { windulator_sys::libc::poll(&mut pf as *mut PollFd as *mut core::ffi::c_void, 1, -1) };
        if pr < 0 { set_last_error(2); return FALSE; }
        if pf.revents & 0x18 != 0 { set_last_error(109); return FALSE; }
        if !read.is_null() { unsafe { *read = 0; } }
        return TRUE;
    }
    let r = unsafe { windulator_sys::libc::read(fd, buf as *mut u8, n as usize) };
    if pipe_trace { eprintln!("[pipe] ReadFile pid={} h={:#x} fd={} n={} -> {} tid={} head={}", windulator_sys::process::id(), h as u64, fd, n, r, windulator_sys::thread_id(), if r > 0 { hexdump_head(unsafe { core::slice::from_raw_parts(buf as *const u8, r as usize) }, 24) } else { String::new() }); }
    if r == 0 { set_last_error(109); return FALSE; }
    if r < 0 { set_last_error(2); return FALSE; }
    if !read.is_null() { unsafe { *read = r as DWORD; } }
    TRUE
}
extern "win64" fn k32_get_file_attributes_a(path: LPCSTR) -> DWORD {
    let p = kpath(&unsafe { cstr_to_string(path) });
    match windulator_sys::fs::metadata(&p) {
        Ok(m) => if m.is_dir() { 0x10 } else { 0x20 },
        Err(_) => { set_last_error(2); 0xffffffff }
    }
}
extern "win64" fn k32_get_file_attributes_w(path: LPCWSTR) -> DWORD {
    let s = unsafe { wstr_to_string(path) };
    if std::env::var_os("WINDULATOR_TRACE_FIND").is_some() { eprintln!("[attr] w {:?}", s); }
    let p = kpath(&s);
    if std::env::var_os("WINDULATOR_TRACE_FIND").is_some() { eprintln!("[proc] GetFileAttributesW({:?}) -> {:?}", s, p); }
    match windulator_sys::fs::metadata(&p) {
        Ok(m) => if m.is_dir() { 0x10 } else { 0x20 },
        Err(_) => { set_last_error(2); 0xffffffff }
    }
}
extern "win64" fn k32_find_first_file_a(spec: LPCSTR, data: *mut u8) -> HANDLE {
    let spec = kpath(&unsafe { cstr_to_string(spec) }).replace('\\', "/");
    let (dir, pat) = match spec.rfind(['/', '\\']) { Some(i) => (&spec[..i.max(1)], &spec[i + 1..]), None => (".", spec.as_str()) };
    let mut entries: Vec<(String, bool, u64)> = Vec::new();
    if let Ok(rd) = windulator_sys::fs::read_dir(if dir.is_empty() { "." } else { dir }) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !glob_match_simple(pat, &name) { continue; }
            let m = e.metadata().ok();
            entries.push((name, m.as_ref().map(|m| m.is_dir()).unwrap_or(false), m.map(|m| m.len()).unwrap_or(0)));
        }
    }
    if entries.is_empty() { set_last_error(2); return INVALID_HANDLE_VALUE; }
    let mut st = find_state().lock().unwrap();
    st.push(Some((entries, 1)));
    let id = st.len() - 1;
    fill_find_data(data, &st[id].as_ref().unwrap().0[0]);
    (id + 0x3000) as HANDLE
}
type FindEntry = Option<(Vec<(String, bool, u64)>, usize)>;
// FindFirstFile/FindNextFile/FindClose may be used from several threads (and
// directory_iterator walks); the handle table is shared state.
static FIND_STATE: std::sync::OnceLock<std::sync::Mutex<Vec<FindEntry>>> = std::sync::OnceLock::new();
fn find_state() -> &'static std::sync::Mutex<Vec<FindEntry>> {
    FIND_STATE.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}
fn fill_find_data(data: *mut u8, e: &(String, bool, u64)) {
    if data.is_null() { return; }
    unsafe {
        for i in 0..320 { *data.add(i) = 0; }
        *(data as *mut u32) = if e.1 { 0x10 } else { 0x20 };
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
    let id = h as usize;
    let mut st = find_state().lock().unwrap();
    if id < 0x3000 || id - 0x3000 >= st.len() { set_last_error(18); return FALSE; }
    if let Some((entries, pos)) = st[id - 0x3000].as_mut() {
        if *pos >= entries.len() { set_last_error(18); return FALSE; }
        fill_find_data(data, &entries[*pos]);
        *pos += 1;
        return TRUE;
    }
    FALSE
}
extern "win64" fn k32_find_close(h: HANDLE) -> BOOL {
    let id = h as usize;
    let mut st = find_state().lock().unwrap();
    if id >= 0x3000 && id - 0x3000 < st.len() { st[id - 0x3000] = None; }
    TRUE
}
extern "win64" fn k32_get_full_path_name_w(path: LPCWSTR, size: DWORD, buf: LPWSTR, file_part: *mut *mut u16) -> DWORD {
    let p = unsafe { wstr_to_string(path) };
    // P6.1: GetFullPathNameW must return a *rooted* path (MSBuild asserts
    // Path.IsPathRooted on it).  Resolve relative paths against the current
    // directory; if it exists on disk, use the canonical host path; otherwise
    // present the synthetic-root form (C:\...) like GetModuleFileNameW.
    let mut rel = p.replace('\\', "/");
    // drive-qualified input: present the clean Windows form when it exists
    // under $WINDULATOR_ROOT/C:/...
    if let Some(w) = windows_presented_path(&rel) { return full_path_out(&w, buf, size, file_part); }
    let cur = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".into());
    // If cwd is under the synthetic root (WINDULATOR_ROOT/C:/...), present it
    // as C:/... so joined paths stay in Windows form.
    let cur = windows_presented_path(&cur).map(|w| w.replace('\\', "/")).unwrap_or(cur);
    let joined = if rel.starts_with('/') { rel.clone() } else if rel.len() >= 2 && rel.as_bytes()[1] == b':' { rel.clone() } else { format!("{}/{}", cur.trim_end_matches('/'), rel) };
    let abs = match windulator_sys::fs::canonicalize(&joined) {
        Ok(c) => c.to_string_lossy().into_owned(),
        Err(_) => {
            // Not existing: still return a rooted path in the synthetic-root
            // presentation (strip duplicates, keep trailing name).
            match windows_presented_path(&joined) { Some(w) => w, None => joined.clone() }
        }
    };
    full_path_out(&abs, buf, size, file_part)
}
fn full_path_out(abs: &str, buf: LPWSTR, size: DWORD, file_part: *mut *mut u16) -> DWORD {
    // Windows path separators: GetFullPathNameW returns backslashes on real
    // Windows; host code (dotnet host's get_filename) splits on '\\' only.
    let norm = if abs.len() >= 2 && abs.as_bytes()[1] == b':' && abs.as_bytes()[0].is_ascii_alphabetic() {
        abs.replace('/', "\\")
    } else { abs.to_string() };
    let abs: &str = &norm;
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
    match windulator_sys::fs::rename(o, n) { Ok(_) => TRUE, Err(_) => { set_last_error(2); FALSE } }
}
// ---- M8: real file mappings + views ---------------------------------------
#[derive(Clone)]
struct FileMap {
    fd: Option<i32>,      // Some: backed by a file; None: anonymous
    size: usize,
    prot: DWORD,          // PAGE_READONLY / PAGE_READWRITE / PAGE_WRITECOPY
    name: Option<String>,
    shared: std::sync::Arc<MapBacking>,
    /// P7: granted mapping access (FILE_MAP_READ=1, FILE_MAP_WRITE=2,
    /// SECTION_QUERY=0x800 etc.) — DuplicateHandle checks requested access
    /// against it (Chromium's PlatformSharedMemoryRegion probes write access
    /// with DuplicateHandle(FILE_MAP_WRITE) and expects failure for RO).
    access: u32,
}
/// Backing storage for anonymous mappings (and the size for file mappings).
/// File-backed maps read/write the host fd; anonymous maps use a host page.
struct MapBacking {
    // Anonymous section: lazily allocated per-view backing keyed by aligned
    // offset (sections can reserve huge ranges like 2TB that are only
    // committed pagewise as views are mapped).
    anon: std::sync::Mutex<HashMap<usize, (*mut u8, usize)>>,
}
unsafe impl Send for MapBacking {}
unsafe impl Sync for MapBacking {}
static FMAPS: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, FileMap>>> = std::sync::OnceLock::new();
static FMAP_NAMES: std::sync::OnceLock<std::sync::Mutex<HashMap<String, u64>>> = std::sync::OnceLock::new();
/// Per-process unique base: section handle values must not collide between
/// processes because Chromium passes raw handle values across processes and we
/// keep a global access registry keyed by handle value.
fn fmap_next() -> &'static std::sync::atomic::AtomicU64 {
    static NEXT: std::sync::OnceLock<std::sync::atomic::AtomicU64> = std::sync::OnceLock::new();
    NEXT.get_or_init(|| {
        let pid = windulator_sys::process::id() as u64;
        let base = 0x3000_0000u64 + (pid % 0x1000) * 0x1_0000;
        std::sync::atomic::AtomicU64::new(base)
    })
}
/// P7: cross-process section access registry.  Child processes receive section
/// handle values via handle duplication over IPC (the handle is created in the
/// parent's table); the child must know whether the section is read-only or
/// writable because Chromium's PlatformSharedMemoryRegion probes write access
/// with DuplicateHandle(FILE_MAP_WRITE) and expects failure for RO sections.
fn section_access_registry_path() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    let mut p = std::path::PathBuf::from(home);
    p.push("tmp");
    p.push(".windulator_sections");
    Some(p)
}
/// Registry lines: `<handle> <access>`; handle values are globally unique
/// across processes (see fmap_next), so cross-process section handles passed
/// by Chromium resolve to the access granted when the duplicate was created.
fn record_section_access_for(_pid: u32, h: u64, access: u32) {
    record_section_full(h, access, 0, "");
}
/// Registry line: `<handle> <access> <size> <backing>`; backing is a host file
/// path for file-backed sections or the shared anonymous backing file created
/// at section creation, so another process can MapViewOfFile the same memory.
fn record_section_full(h: u64, access: u32, size: usize, backing: &str) {
    if let Some(path) = section_access_registry_path() {
        use windulator_sys::fs::Write;
        let ps = path.to_string_lossy().into_owned();
        if let Ok(mut f) = windulator_sys::fs::OpenOptions::new().create(true).append(true).open(&ps) {
            let _ = writeln!(f, "{} {} {} {}", h, access, size, if backing.is_empty() { "-" } else { backing });
        }
    }
}
fn record_section_access(h: u64, access: u32) {
    record_section_access_for(windulator_sys::process::id(), h, access);
}
fn lookup_section_access(h: u64) -> Option<u32> {
    lookup_section_entry(h).map(|e| e.1)
}
/// (size, access, backing) for a section handle created in this or another
/// process (global registry).
fn lookup_section_entry(h: u64) -> Option<(usize, u32, String)> {
    let path = section_access_registry_path()?;
    let text = windulator_sys::fs::read_to_string(path.to_string_lossy().into_owned()).ok()?;
    let mut found = None;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(hs), Some(as_), Some(ss)) = (it.next(), it.next(), it.next()) {
            let bk = it.next().unwrap_or("-");
            if let (Ok(hv), Ok(av), Ok(sv)) = (hs.parse::<u64>(), as_.parse::<u32>(), ss.parse::<usize>()) {
                if hv == h { found = Some((sv, av, if bk == "-" { String::new() } else { bk.to_string() })); }
            }
        }
    }
    found
}
fn fmap_table() -> &'static std::sync::Mutex<HashMap<u64, FileMap>> {
    FMAPS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
fn fmap_names() -> &'static std::sync::Mutex<HashMap<String, u64>> {
    FMAP_NAMES.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
/// Pages of mapped views (base -> (len, fmap handle)) so UnmapViewOfFile can
/// unmap the range and release the fd reference.
static VIEWS: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, (usize, u64, bool)>>> = std::sync::OnceLock::new();
fn views() -> &'static std::sync::Mutex<HashMap<u64, (usize, u64, bool)>> {
    VIEWS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
fn create_file_mapping_common(hfile: HANDLE, prot: DWORD, maxhi: DWORD, maxlo: DWORD, name: Option<String>) -> HANDLE {
    // Named mappings are shared process-wide (single process in this model).
    if let Some(n) = &name {
        if let Some(h) = fmap_names().lock().unwrap().get(n).copied() {
            return h as HANDLE;
        }
    }
    let fd = file_fd(hfile);
    let size_req = ((maxhi as u64) << 32 | maxlo as u64) as usize;
    let mut size = size_req;
    if size == 0 {
        if let Some(fd) = fd {
            
            let cur = unsafe { lseek(fd, 0, 1) };
            let end = unsafe { lseek(fd, 0, 2) };
            unsafe { lseek(fd, cur, 0); }
            if end > 0 { size = end as usize; }
        }
    }
    if size == 0 { size = 0x10000; }
    let h = fmap_next().fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
        eprintln!("[obj] pid={} CreateFileMapping hfile={:#x} name={:?} -> h={:#x}", windulator_sys::process::id(), hfile as u64, name, h);
    }
    let shared = std::sync::Arc::new(MapBacking { anon: std::sync::Mutex::new(HashMap::new()) });
    // Granted access derived from the page protection.
    let access: u32 = match prot {
        0x01 | 0x02 => 1,          // PAGE_READONLY / PAGE_READWRITE? see below
        _ => 1 | 2 | 4 | 0x800 | 0x0010_0000,
    };
    // PAGE_READONLY=0x02, PAGE_READWRITE=0x04, PAGE_WRITECOPY=0x08.
    // A writable section also grants the access-control rights that
    // CreateFileMapping gives the creator (READ_CONTROL, WRITE_DAC,
    // WRITE_OWNER, DELETE = 0x0001_0000 | 0x0004_0000 | 0x0008_0000 |
    // 0x0002_0000).  Chromium's CreateFileMappingWithReducedPermissions
    // duplicates the handle requesting
    // FILE_MAP_READ|FILE_MAP_WRITE|SECTION_QUERY|READ_CONTROL (0x20007) and
    // treats failure as "could not reduce permissions".
    let access = if prot == 0x04 || prot == 0x08 {
        1 | 2 | 4 | 0x800 | 0x0010_0000 | 0x0004_0000 | 0x0008_0000 | 0x0002_0000
    } else { 1 | 0x800 | 0x0010_0000 };
    let _ = access;
    // P7: cross-process shared memory.  An anonymous section is backed by a
    // host file under $HOME/tmp/.windulator_shm so another process that gets
    // this section handle (Chromium passes raw handle values via IPC) can
    // MapViewOfFile the same pages.
    let backing: String = if let Some(f) = fd {
        file_paths().lock().unwrap().get(&(hfile as u64)).cloned()
            .or_else(|| windulator_sys::fd_path(f))
            .unwrap_or_default()
    } else {
        let dir = section_access_registry_path().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let mut bp = String::new();
        if let Some(dir) = dir {
            let _ = windulator_sys::fs::create_dir_all(dir.to_string_lossy().into_owned());
            let bpth = dir.join(format!("sec_{:x}_{:x}", windulator_sys::process::id(), h));
            let bps = bpth.to_string_lossy().into_owned();
            if let Ok(bfd) = windulator_sys::file_open(&bps, windulator_sys::OpenFlags { read: true, write: true, create: true, truncate: true, append: false, exclusive: false }, 0o644) {
                let _ = unsafe { ftruncate(bfd, size as i64) };
                let _ = windulator_sys::file_close(bfd);
                bp = bps;
            }
        }
        bp
    };
    let fmap = FileMap { fd, size, prot, name: name.clone(), shared, access };
    record_section_full(h, access, size, &backing);
    fmap_table().lock().unwrap().insert(h, fmap);
    register_handle(h, HandleKind::Fmap, false);
    if let Some(n) = name { fmap_names().lock().unwrap().insert(n, h); }
    h as HANDLE
}
extern "win64" fn k32_create_file_mapping_a(hfile: HANDLE, _sa: *mut c_void, prot: DWORD, maxhi: DWORD, maxlo: DWORD, name: LPCSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { cstr_to_string(name) }) };
    create_file_mapping_common(hfile, prot, maxhi, maxlo, n)
}
extern "win64" fn k32_create_file_mapping_w(hfile: HANDLE, _sa: *mut c_void, prot: DWORD, maxhi: DWORD, maxlo: DWORD, name: LPCWSTR) -> HANDLE {

    let n = if name.is_null() { None } else { Some(unsafe { wstr_to_string(name) }) };
    create_file_mapping_common(hfile, prot, maxhi, maxlo, n)
}
extern "win64" fn k32_open_file_mapping_w(access: DWORD, _inh: BOOL, name: LPCWSTR) -> HANDLE {
    let _ = access;
    if name.is_null() { return core::ptr::null_mut(); }
    let n = unsafe { wstr_to_string(name) };
    match fmap_names().lock().unwrap().get(&n).copied() {
        Some(h) => h as HANDLE,
        None => { set_last_error(2); core::ptr::null_mut() }
    }
}
extern "win64" fn k32_open_file_mapping_a(access: DWORD, _inh: BOOL, name: LPCSTR) -> HANDLE {
    let _ = access;
    if name.is_null() { return core::ptr::null_mut(); }
    let n = unsafe { cstr_to_string(name) };
    match fmap_names().lock().unwrap().get(&n).copied() {
        Some(h) => h as HANDLE,
        None => { set_last_error(2); core::ptr::null_mut() }
    }
}
fn map_view_common(h: HANDLE, access: DWORD, offhi: DWORD, offlo: DWORD, size: SIZE_T, fixed: *mut u8) -> LPVOID {
    let _ = access;
    let hv = h as u64;
    let mut cross_proc = false;
    let (mut fd, total, prot, shared) = {
        let g = fmap_table().lock().unwrap();
        match g.get(&hv) {
            Some(m) => (m.fd, m.size, m.prot, m.shared.clone()),
            None => {
                // P7: section created by another process (Chromium passes raw
                // handle values over IPC).  Use the global registry entry to
                // map the same backing memory.
                if let Some((size, _acc, backing)) = lookup_section_entry(hv) {
                    if !backing.is_empty() {
                        if let Ok(bfd) = windulator_sys::file_open(&backing, windulator_sys::OpenFlags { read: true, write: true, create: false, truncate: false, append: false, exclusive: false }, 0o644) {
                            cross_proc = true;
                            (Some(bfd), size, 0x04u32, std::sync::Arc::new(MapBacking { anon: std::sync::Mutex::new(HashMap::new()) }))
                        } else {
                            if std::env::var_os("WINDULATOR_TRACE_FMAP").is_some() {
                                eprintln!("[fmap] MapViewOfFile: cross-proc handle {:#x} backing open failed: {}", hv, backing);
                            }
                            set_last_error(6); return core::ptr::null_mut();
                        }
                    } else {
                        set_last_error(6); return core::ptr::null_mut();
                    }
                } else {
                    if std::env::var_os("WINDULATOR_TRACE_FMAP").is_some() {
                        eprintln!("[fmap] MapViewOfFile: no mapping for handle {:#x}; have {:?}", hv, g.keys().collect::<Vec<_>>());
                    }
                    set_last_error(6); return core::ptr::null_mut();
                }
            }
        }
    };
    // Anonymous section created in this process: if it has a shared backing
    // file, map that instead of the private anon pages so cross-process views
    // share memory.
    if fd.is_none() && !cross_proc {
        if let Some((_size, _acc, backing)) = lookup_section_entry(hv) {
            if !backing.is_empty() {
                if let Ok(bfd) = windulator_sys::file_open(&backing, windulator_sys::OpenFlags { read: true, write: true, create: false, truncate: false, append: false, exclusive: false }, 0o644) {
                    fd = Some(bfd);
                }
            }
        }
    }
    let off = (((offhi as u64) << 32) | (offlo as u64)) as usize;
    if off >= total && total != 0 { set_last_error(87); return core::ptr::null_mut(); }
    let mut len = if size == 0 { total.saturating_sub(off) } else { size };
    if len == 0 { len = 0x1000; }
    let map_len = (len + 0xfff) & !0xfff;
    // P6.1: the view's access matters, not just the mapping's protect:
    // .NET's HostWriter (CreateAppHost) maps a PAGE_READONLY file mapping
    // with FILE_MAP_COPY (0x1) and writes through it (copy-on-write).  A
    // view mapped read-only segfaulted in SafeBuffer.WriteSpan.
    // Only a read-only mapping asked for FILE_MAP_COPY (0x1) is a
    // copy-on-write private view; FILE_MAP_ALL_ACCESS on a PAGE_READWRITE
    // mapping must stay MAP_SHARED so writes are visible to other views/file.
    let copy_on_write = access & 0x1 != 0 && (prot & 0xff) == 0x02; // FILE_MAP_COPY + PAGE_READONLY
    let want_write = access & 0x2 != 0 || (access & 0x1 != 0 && (prot & 0xff) == 0x02) || copy_on_write; // FILE_MAP_WRITE
    let prot_bits = if want_write { 3 } else { match prot & 0xff {
        0x02 => 1,                       // PAGE_READONLY
        0x04 | 0x08 | 0x40 => 3,         // READWRITE / WRITECOPY / EXECUTE_READWRITE
        _ => 3,
    } };
    // Anonymous mapping: pages shared between all views of the same fmap.
    // P1: a mapping over a character device (e.g. link.exe's CreateFileMapping
    // of /dev/urandom to seed its hash table) cannot be mmap'd file-backed
    // (SIGBUS on an empty device) — use an anonymous page and fill it with
    // data read from the handle.
    let is_dev = if let Some(fd) = fd {
        let mut st = [0u8; 144];
        unsafe { fstat(fd, st.as_mut_ptr()) == 0 && ((u32::from_le_bytes([st[24], st[25], st[26], st[27]]) & 0o170000) == 0o020000) }
    } else { false };
    // P1: CreateFileMapping with a maximum size larger than the file must
    // extend the file (Windows semantics); link.exe maps its temp lnk{...}
    // file 1 MB wide and writes into it.  Without the extension the mapping
    // faults with SIGBUS on the first page past EOF.
    if !is_dev {
        if let Some(fd) = fd {
            let mut st = [0u8; 144];
            if unsafe { fstat(fd, st.as_mut_ptr()) } == 0 {
                let fsize = i64::from_le_bytes([st[48],st[49],st[50],st[51],st[52],st[53],st[54],st[55]]) as usize;
                if off + map_len > fsize { let _ = unsafe { ftruncate(fd, (off + map_len) as i64) }; }
            }
        }
    }
    let base = if is_dev {
        let q = unsafe { mmap(core::ptr::null_mut(), map_len, 3, 0x22, -1, 0) };
        if q == !0usize as *mut u8 || q.is_null() { set_last_error(8); return core::ptr::null_mut(); }
        let mut done = 0usize;
        while done < len {
            let r = unsafe { pread(fd.unwrap(), q.add(done), len - done, (off + done) as i64) };
            if r <= 0 { break; }
            done += r as usize;
        }
        q
    } else if let Some(fd) = fd {
        // File-backed: map the host file's pages with MAP_SHARED so writes
        // through the view are visible to the file and other views; a
        // FILE_MAP_COPY view is MAP_PRIVATE (writes stay process-local).
        let addr = if fixed.is_null() { core::ptr::null_mut() } else { fixed };
        let share = if copy_on_write { 0x02 /* MAP_PRIVATE */ } else { 0x01 /* MAP_SHARED */ };
        let flags = share | if fixed.is_null() { 0 } else { 0x10 /* MAP_FIXED */ };
        let p = unsafe { mmap(addr, map_len, prot_bits, flags, fd, off as i64) };
        if p == !0usize as *mut u8 || p.is_null() {
            // Fall back to a private anonymous copy of the file contents.
            let q = unsafe { mmap(core::ptr::null_mut(), map_len, 3, 0x22, -1, 0) };
            if q == !0usize as *mut u8 || q.is_null() {
                set_last_error(8); return core::ptr::null_mut();
            }
            // Copy the file bytes into the anonymous mapping.
            
            let mut done = 0usize;
            while done < len {
                let r = unsafe { pread(fd, q.add(done), len - done, (off + done) as i64) };
                if r <= 0 { break; }
                done += r as usize;
            }
            if prot_bits == 1 {  unsafe { mprotect(q, map_len, 1); } }
            q
        } else { p }
    } else {
        // Anonymous: allocate the backing page range once, then map it into
        // the caller's address space (each view gets its own mapping of the
        // same host pages via memfd-free approach: just return the shared
        // backing directly).
        let key = off & !0xfff;
        let mut g = shared.anon.lock().unwrap();
        let ent = g.entry(key).or_insert_with(|| {
            let alloc_len = map_len.max(0x1000);
            let p = unsafe { mmap(core::ptr::null_mut(), alloc_len, 3, 0x22, -1, 0) };
            if p == !0usize as *mut u8 || p.is_null() { (core::ptr::null_mut(), 0) } else { (p, alloc_len) }
        });
        if ent.0.is_null() { set_last_error(8); return core::ptr::null_mut(); }
        unsafe { ent.0.add(off - key) }
    };
    if std::env::var_os("WINDULATOR_TRACE_FMAP").is_some() {
        eprintln!("[fmap] MapViewOfFile h={:#x} access={:#x} off={:#x} size={:#x} -> {:p} (cross={})", hv, access, off, len, base, cross_proc);
    }
    views().lock().unwrap().insert(base as u64, (map_len, hv, fd.is_some()));
    base as LPVOID
}
extern "win64" fn k32_map_view_of_file(h: HANDLE, access: DWORD, offhi: DWORD, offlo: DWORD, size: SIZE_T) -> LPVOID {
    let p = map_view_common(h, access, offhi, offlo, size, core::ptr::null_mut());
    if p.is_null() {
    }
    p
}
extern "win64" fn k32_map_view_of_file_ex(h: HANDLE, access: DWORD, offhi: DWORD, offlo: DWORD, size: SIZE_T, base: LPVOID) -> LPVOID {
    map_view_common(h, access, offhi, offlo, size, base as *mut u8)
}
/// P6.1: FlushViewOfFile(addr, len): flush the mapped pages of a view so
/// MemoryMappedView.Flush (called on Dispose of a writable/COPY view) succeeds.
/// For file-backed MAP_SHARED views msync(MS_SYNC) writes dirty pages back.
extern "win64" fn k32_flush_view_of_file(addr: LPCVOID, len: SIZE_T) -> BOOL {
    if addr.is_null() { set_last_error(87); return FALSE; }
    let base = addr as u64;
    let ent = views().lock().unwrap().get(&base).copied();
    let flush_len = if len != 0 { (len + 0xfff) & !0xfff } else { ent.map(|(l, _, _)| l).unwrap_or(0) };
    if flush_len == 0 { return TRUE; }
    // msync is not in the sys crate's libc list; use raw syscall SYS_msync(26).
    let r = unsafe { windulator_sys::syscall6(26, addr as u64, flush_len as u64, 4 /* MS_SYNC */, 0, 0, 0) };
    let _ = r;
    TRUE
}
extern "win64" fn k32_unmap_view_of_file(addr: LPCVOID) -> BOOL {
    if addr.is_null() { return FALSE; }
    let base = addr as u64;
    let ent = views().lock().unwrap().remove(&base);
    if let Some((len, _hv, is_file)) = ent {
        // Only munmap file-backed views; anonymous backing stays owned by the
        // mapping object (shared by other views).
        if is_file {
            
            unsafe { munmap(addr as *mut u8, len); }
        }
    }
    TRUE
}
/// P6.1: libuv's search_path calls NeedCurrentDirectoryForExePathW(name) to
/// decide whether to look in the cwd first; Windows returns TRUE unless the
/// NoDefaultCurrentDirectoryInExePath env var is set.
extern "win64" fn k32_need_current_directory_for_exe_path(_name: LPCWSTR) -> BOOL {
    if std::env::var_os("NoDefaultCurrentDirectoryInExePath").is_some() { FALSE } else { TRUE }
}
/// P6.1: libuv's uv_pipe_open -> uv__set_pipe_handle calls
/// SetNamedPipeHandleState(pipe, &mode=PIPE_READMODE_BYTE|PIPE_WAIT, NULL, NULL)
/// on pipe handles; accept it for host pipe fds.
/// P7: QueryProcessCycleTime / QueryThreadCycleTime / QueryIdleProcessorCycleTime:
/// Chromium's CPU-time sampler divides by the process cycle counter and
/// requires the call to succeed (an auto-stub returning FALSE tripped
/// msedge.dll +0x8d50fca).  Report a monotonic pseudo-cycle count derived
/// from the host clock.
extern "win64" fn k32_query_process_cycle_time(_h: HANDLE, cycles: *mut u64) -> BOOL {
    if cycles.is_null() { return FALSE; }
    let ns = windulator_sys::clock_realtime_ns() as u64;
    unsafe { *cycles = ns.saturating_mul(3); }
    TRUE
}
extern "win64" fn k32_query_thread_cycle_time(_h: HANDLE, cycles: *mut u64) -> BOOL {
    if cycles.is_null() { return FALSE; }
    let ns = windulator_sys::clock_realtime_ns() as u64;
    unsafe { *cycles = ns.saturating_mul(3); }
    TRUE
}
extern "win64" fn k32_query_idle_processor_cycle_time(len: *mut DWORD, buf: *mut u64) -> BOOL {
    if len.is_null() { return FALSE; }
    let n = unsafe { *len } as usize;
    if !buf.is_null() { for i in 0..n { unsafe { *buf.add(i) = windulator_sys::clock_realtime_ns() as u64 * 3; } } }
    TRUE
}
extern "win64" fn k32_get_named_pipe_server_process_id(h: HANDLE, pid: *mut DWORD) -> BOOL {
    if pid.is_null() { return FALSE; }
    let v = h as u64;
    let server = windulator_win32::win32k::pipe_server_pid(v).unwrap_or(0);
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[pipe] GetNamedPipeServerProcessId pid={} h={:#x} server={}\n", windulator_sys::process::id(), v, server);
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    if server == 0 {
        // For a client handle the server pid was recorded at connect time.
        let s = windulator_win32::win32k::pipe_server_pid_for_handle(v).unwrap_or(0);
        if s == 0 { set_last_error(6); return FALSE; }
        unsafe { *pid = s; }
        return TRUE;
    }
    unsafe { *pid = server; }
    TRUE
}
extern "win64" fn k32_get_named_pipe_client_process_id(h: HANDLE, pid: *mut DWORD) -> BOOL {
    if pid.is_null() { return FALSE; }
    let v = h as u64;
    let c = windulator_win32::win32k::pipe_client_pid(v).unwrap_or(0);
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[pipe] GetNamedPipeClientProcessId pid={} h={:#x} client={}\n", windulator_sys::process::id(), v, c);
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    if c == 0 { set_last_error(6); return FALSE; }
    unsafe { *pid = c; }
    TRUE
}
extern "win64" fn k32_get_named_pipe_info(h: HANDLE, flags: *mut DWORD, outsz: *mut DWORD, insz: *mut DWORD, max: *mut DWORD) -> BOOL {
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        eprintln!("[pipe] GetNamedPipeInfo pid={} h={:#x} caller={}", windulator_sys::process::id(), h as u64, guest_caller_tag());
    }
    if windulator_win32::win32k::pipe_is_listener(h as u64) || files_m().lock().map(|g| g.contains_key(&(h as u64))).unwrap_or(false) {
        if !flags.is_null() { unsafe { *flags = 0; } }
        if !outsz.is_null() { unsafe { *outsz = 4096; } }
        if !insz.is_null() { unsafe { *insz = 4096; } }
        if !max.is_null() { unsafe { *max = 1; } }
        TRUE
    } else { set_last_error(6); FALSE }
}
extern "win64" fn k32_set_named_pipe_handle_state(h: HANDLE, _mode: *mut DWORD, _max: *mut DWORD, _timeout: *mut DWORD) -> BOOL {
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let m = if _mode.is_null() { u32::MAX } else { unsafe { *_mode } };
        eprintln!("[pipe] SetNamedPipeHandleState pid={} h={:#x} mode={:#x} caller={}", windulator_sys::process::id(), h as u64, m, guest_caller_tag());
    }
    if file_fd(h).is_some() { TRUE } else { set_last_error(6); FALSE }
}
extern "win64" fn k32_peek_named_pipe(h: HANDLE, buf: *mut c_void, bufsize: DWORD, read: *mut DWORD, avail: *mut DWORD, left: *mut DWORD) -> BOOL {
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        eprintln!("[pipe] PeekNamedPipe pid={} h={:#x} size={} caller={}", windulator_sys::process::id(), h as u64, bufsize, guest_caller_tag());
    }
    let Some(fd) = file_fd(h) else { set_last_error(6); return FALSE; };
    
    // P6.1: a pipe whose write end was closed reports no data via FIONREAD,
    // but Windows signals EOF: PeekNamedPipe must fail with ERROR_BROKEN_PIPE
    // (libuv's zero-read loop relies on this to call the read callback with
    // UV_EOF; otherwise it spins forever).
    #[repr(C)] struct PollFd { fd: i32, events: i16, revents: i16 }
    let mut pf = PollFd { fd, events: 1 /* POLLIN */, revents: 0 };
    let pr = unsafe { windulator_sys::libc::poll(&mut pf as *mut PollFd as *mut core::ffi::c_void, 1, 0) };
    if pr > 0 && pf.revents & 0x18 != 0 && pf.revents & 1 == 0 {
        set_last_error(109 /* ERROR_BROKEN_PIPE */);
        return FALSE;
    }
    let mut n: i32 = 0;
    // FIONREAD = 0x541B on Linux.
    if unsafe { ioctl(fd, 0x541B, &mut n as *mut i32) } != 0 {
        if !read.is_null() { unsafe { *read = 0; } }
        if !avail.is_null() { unsafe { *avail = 0; } }
        if !left.is_null() { unsafe { *left = 0; } }
        return TRUE;
    }
    let have = n.max(0) as u32;
    let mut copied = 0u32;
    if !buf.is_null() && bufsize > 0 && have > 0 {
        // Peek without consuming: read into buf only if the fd is a regular
        // file (pread) or fall back to reporting zero bytes copied.
        copied = have.min(bufsize);
        
        let got = unsafe { windulator_sys::libc::read(fd, buf as *mut u8, copied as usize) };
        if got > 0 { copied = got as u32; } else { copied = 0; }
    }
    if !read.is_null() { unsafe { *read = copied; } }
    if !avail.is_null() { unsafe { *avail = have; } }
    if !left.is_null() { unsafe { *left = 0; } }
    TRUE
}
extern "win64" fn k32_wait_named_pipe_a(_name: LPCSTR, _timeout: DWORD) -> BOOL { FALSE }
extern "win64" fn k32_get_file_time(h: HANDLE, c: *mut u64, a: *mut u64, w: *mut u64) -> BOOL {
    if let Some(fd) = file_fd(h) {
        
        let mut st = [0u8; 144];
        if unsafe { fstat(fd, st.as_mut_ptr()) } == 0 {
            let u64_at = |o: usize| u64::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3], st[o+4], st[o+5], st[o+6], st[o+7]]);
            let ft = |secs: i64| ((secs + 11644473600i64) as u64).wrapping_mul(10_000_000);
            let m = ft(u64_at(88) as i64);
            if !c.is_null() { unsafe { *c = m; } }
            if !a.is_null() { unsafe { *a = ft(u64_at(72) as i64); } }
            if !w.is_null() { unsafe { *w = m; } }
        }
    } else {
        if !c.is_null() { unsafe { *c = 0; } }
        if !a.is_null() { unsafe { *a = 0; } }
        if !w.is_null() { unsafe { *w = 0; } }
    }
    TRUE
}
extern "win64" fn k32_set_file_time(h: HANDLE, c: *const u64, a: *const u64, w: *const u64) -> BOOL {
    let Some(fd) = file_fd(h) else { set_last_error(6); return FALSE; };
    
    let to_ts = |ft: u64| -> (i64, i64) {
        let ns = ft.saturating_mul(100).wrapping_sub((11644473600u64).wrapping_mul(1_000_000_000));
        ((ns / 1_000_000_000) as i64, (ns % 1_000_000_000) as i64)
    };
    // utimensat times: [atime_s, atime_ns, mtime_s, mtime_ns]; UTIME_OMIT = (1<<30)-2.
    let omit: i64 = (1i64 << 30) - 2;
    let mut t: [u64; 4] = [omit as u64, omit as u64, omit as u64, omit as u64];
    if !a.is_null() { let (s, ns) = to_ts(unsafe { *a }); t[0] = s as u64; t[1] = ns as u64; }
    if !w.is_null() { let (s, ns) = to_ts(unsafe { *w }); t[2] = s as u64; t[3] = ns as u64; }
    let _ = c; // creation time not supported on POSIX
    if unsafe { futimens(fd, t.as_ptr()) } == 0 { TRUE } else { set_last_error(5); FALSE }
}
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
/// P7: SystemTimeToTzSpecificLocalTime / TzSpecificLocalTimeToSystemTime (and
/// Ex variants): the host timezone is UTC, so the conversion is a copy.
/// Chromium's time formatting calls these; an auto-stub that leaves the output
/// uninitialized produced garbage SYSTEMTIME values and tripped DCHECKs in
/// calendar/interval math (msedge.dll +0x8d8d04e).
extern "win64" fn k32_system_time_to_tz_specific_local_time(_tz: *mut c_void, st: *const SYSTEMTIME, out: *mut SYSTEMTIME) -> BOOL {
    if st.is_null() || out.is_null() { return FALSE; }
    unsafe { *out = *st; }
    TRUE
}
extern "win64" fn k32_tz_specific_local_time_to_system_time(_tz: *mut c_void, st: *const SYSTEMTIME, out: *mut SYSTEMTIME) -> BOOL {
    if st.is_null() || out.is_null() { return FALSE; }
    unsafe { *out = *st; }
    TRUE
}
/// TIME_ZONE_INFORMATION (172 bytes) layout: the Ex variants take a
/// DYNAMIC_TIME_ZONE_INFORMATION pointer instead; we only copy the SYSTEMTIME.
extern "win64" fn k32_system_time_to_tz_specific_local_time_ex(_tz: *mut c_void, st: *const SYSTEMTIME, out: *mut SYSTEMTIME) -> BOOL {
    k32_system_time_to_tz_specific_local_time(_tz, st, out)
}
extern "win64" fn k32_tz_specific_local_time_to_system_time_ex(_tz: *mut c_void, st: *const SYSTEMTIME, out: *mut SYSTEMTIME) -> BOOL {
    k32_tz_specific_local_time_to_system_time(_tz, st, out)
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
extern "win64" fn k32_get_version() -> DWORD { 0x23F0_0206 } // 6.2 build 9200 (unmanifested)
extern "win64" fn k32_verify_version_info_w(_info: *mut c_void, _type: DWORD, _cond: u64) -> BOOL { TRUE }
extern "win64" fn k32_ver_set_condition_mask(_mask: u64, _type: u32, _cond: u8) -> u64 { 0 }
static CONSOLE_CTRL_HANDLER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
extern "win64" fn k32_set_console_ctrl_handler(handler: usize, add: BOOL) -> BOOL {
    if add != 0 { CONSOLE_CTRL_HANDLER.store(handler, std::sync::atomic::Ordering::Release); }
    else if handler == 0 { CONSOLE_CTRL_HANDLER.store(0, std::sync::atomic::Ordering::Release); }
    TRUE
}
extern "win64" fn k32_terminate_process(h: HANDLE, code: UINT) -> BOOL {
    let v = h as u64;
    let trace = std::env::var_os("WINDULATOR_TRACE_EXIT").is_some();
    if trace {
        let known: Vec<u64> = procs().lock().map(|g| g.by_handle.keys().copied().collect()).unwrap_or_default();
        raw_trace(format_args!("[exit] pid={} TerminateProcess h={:#x} code={:#x} caller={} known={:?} aliases={:?}", windulator_sys::process::id(), v, code, guest_caller_tag(), known, procs().lock().map(|g| g.aliases.clone()).unwrap_or_default()));
    }
    // P7: only the pseudo handle GetCurrentProcess() (-1) or the self-process
    // handle terminates THIS process.  An unknown handle must fail with
    // ERROR_INVALID_HANDLE: previously we called _exit() as a fallback, so the
    // browser's own TerminateProcess(stale handle, 1) killed the caller
    // (silent browser death, controller callback never fired).
    if v == 0xffff_ffff_ffff_ffff || v == SELF_PROC_HANDLE || proc_handle_pid(v) == Some(windulator_sys::process::id()) {
        unsafe { _exit((code & 0xff) as i32) }
    }
    if let Some(pid) = proc_handle_pid(v) {
        let mut g = procs().lock().unwrap();
        let key = g.aliases.get(&v).copied().unwrap_or(v);
        if let Some(pe) = g.by_handle.get_mut(&key) {
            let _ = pe.child.kill();
            let _ = pe.child.wait();
            pe.exit_code = Some(code);
            pe.exited = true;
            g.by_pid.remove(&pid);
            return TRUE;
        }
    }
    set_last_error(6 /* ERROR_INVALID_HANDLE */);
    FALSE
}
extern "win64" fn k32_load_library_a(name: LPCSTR) -> HMODULE {
    if name.is_null() { return 0x140000000 as HMODULE; }
    let n = unsafe { cstr_to_string(name) };
    k32_load_library_w_str(&n)
}
extern "win64" fn k32_load_library_w(name: LPCWSTR) -> HMODULE {
    if name.is_null() { return 0x140000000 as HMODULE; }
    let n = unsafe { wstr_to_string(name) };
    k32_load_library_w_str(&n)
}
/// P1: Thread/UI language APIs used by MSVC tools to pick a resource DLL
/// (clui.dll etc.).  A minimal en-US implementation.
static THREAD_UI_LANGS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u32, Vec<String>>>> = std::sync::OnceLock::new();
fn thread_ui_langs() -> &'static std::sync::Mutex<std::collections::HashMap<u32, Vec<String>>> {
    THREAD_UI_LANGS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}
extern "win64" fn k32_set_thread_preferred_ui_languages(flags: u32, langs: *const u16, num: u32) -> BOOL {
    let tid = k32_get_current_thread_id();
    let mut v: Vec<String> = Vec::new();
    if !langs.is_null() {
        let mut p = langs;
        for _ in 0..num.max(1) {
            let s = unsafe { wstr_to_string(p) };
            if s.is_empty() { break; }
            let off = s.encode_utf16().count() + 1;
            p = unsafe { p.add(off) };
            v.push(s);
        }
    }
    if v.is_empty() { v.push("en-US".into()); v.push("en".into()); }
    thread_ui_langs().lock().unwrap().insert(tid, v);
    let _ = flags;
    TRUE
}
extern "win64" fn k32_get_thread_preferred_ui_languages(flags: u32, num: *mut u32, buf: *mut u16, size: *mut u32) -> BOOL {
    let tid = k32_get_current_thread_id();
    let v = thread_ui_langs().lock().unwrap().get(&tid).cloned().unwrap_or_else(|| vec!["en-US".into(), "en".into()]);
    let mut w: Vec<u16> = Vec::new();
    for l in &v { w.extend(l.encode_utf16()); w.push(0); }
    w.push(0);
    if !num.is_null() { unsafe { *num = v.len() as u32; } }
    if size.is_null() { return FALSE; }
    let cap = unsafe { *size } as usize;
    // Windows: a NULL buffer (or one too small) queries the required size and
    // still returns TRUE (MSVC cl.exe calls with pvBuffer=NULL first).
    if buf.is_null() || cap < w.len() { unsafe { *size = w.len() as u32; } return TRUE; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *size = w.len() as u32; }
    let _ = flags;
    TRUE
}
extern "win64" fn k32_get_thread_ui_language() -> u16 { 0x0409 }
extern "win64" fn k32_get_user_default_ui_language() -> u16 { 0x0409 }
extern "win64" fn k32_get_system_default_ui_language() -> u16 { 0x0409 }
extern "win64" fn k32_get_user_default_lang_id() -> u16 { 0x0409 }
extern "win64" fn k32_get_system_default_lang_id() -> u16 { 0x0409 }
extern "win64" fn k32_get_user_default_lcid() -> u32 { 0x0409 }
extern "win64" fn k32_get_system_default_lcid() -> u32 { 0x0409 }
extern "win64" fn k32_get_thread_locale_name(_flags: u32, name: *mut u16, cch: i32) -> i32 {
    if name.is_null() || cch <= 0 { return 0; }
    let w: Vec<u16> = "en-US\0".encode_utf16().collect();
    let n = w.len().min(cch as usize);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), name, n); }
    n as i32
}
extern "win64" fn k32_get_user_default_locale_name_k(buf: *mut u16, cch: i32) -> i32 {
    if buf.is_null() || cch <= 0 { return 0; }
    let w: Vec<u16> = "en-US\0".encode_utf16().collect();
    let n = w.len().min(cch as usize);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); }
    n as i32
}
fn k32_load_library_w_str(n: &str) -> HMODULE {
    if std::env::var_os("WINDULATOR_TRACE_API").is_some() { eprintln!("[k32] LoadLibrary({n})"); }
    // Built-in (Rust) DLLs may already be "loaded": return a synthetic base.
    match windulator_win32::dllmgr::load_library(n) {
        Some(m) => m.base as HMODULE,
        None => {
            // Built-in table only (kernel32, user32 stub, ...)
            let lower = n.to_ascii_lowercase();
            // Windows LoadLibrary appends ".dll" when the name has no extension
            // (Edge/WebView2 calls LoadLibraryW(L"bcryptprimitives") and then
            // GetProcAddress("ProcessPrng")).
            let normalized = if !lower.ends_with(".dll") && !lower.contains('.') {
                format!("{lower}.dll")
            } else { lower.clone() };
            if normalized.ends_with(".dll") || normalized.contains("api-ms-win") || normalized == "ntdll" {
                synthetic_base(&normalized) as HMODULE
            } else {
                set_last_error(ERROR_MOD_NOT_FOUND);
                core::ptr::null_mut()
            }
        }
    }
}
pub const ICU_FAKE_BASE: u64 = 0x7ff8_0003_0000;
static SYNTH_MODS: OnceLock<Mutex<Vec<(u64, String)>>> = OnceLock::new();
fn synth_mods() -> &'static Mutex<Vec<(u64, String)>> {
    SYNTH_MODS.get_or_init(|| Mutex::new(Vec::new()))
}
fn synthetic_base(name: &str) -> u64 {
    if name == "icu.dll" || name.starts_with("icu") && name.ends_with(".dll") || name == "icu" {
        return ICU_FAKE_BASE;
    }
    let mut g = synth_mods().lock().unwrap();
    if let Some((b, _)) = g.iter().find(|(_, n)| n == name) { return *b; }
    // Stable handle values: keep the historical shared values for the core
    // DLLs, then allocate one unique base per other synthetic DLL so
    // GetProcAddress resolves deterministically within that DLL.
    // P7: each synthetic DLL image is 1 MiB (PE header + export directory +
    // trampolines), so bases must be spaced 1 MiB apart.  Previously kernel32,
    // msvcrt and ntdll were 64 KiB apart, which made their MAP_FIXED mappings
    // overwrite each other.
    let base = match name {
        "kernel32.dll" | "kernelbase.dll" => 0x7ff800000000,
        "msvcrt.dll" | "ucrtbase.dll" => 0x7ff800100000,
        "ntdll.dll" => 0x7ff800200000,
        _ => 0x7ff8_1000_0000u64 + ((g.len() as u64) + 1) * 0x10_0000,
    };
    g.push((base, name.to_string()));
    drop(g);
    ensure_synthetic_pe_image(base, name);
    base
}
/// Map a synthetic DLL image (1 MiB) at `base` with a real PE32+ header,
/// section table and EXPORT DIRECTORY.  Some guest code (crashpad's
/// GET_FUNCTION_REQUIRED in msedgewebview2.exe) resolves exports by parsing
/// the module's PE export table itself instead of calling kernel32
/// GetProcAddress; with an empty header every lookup returned NULL and the
/// caller hit ud2 (msedgewebview2.exe +0x1a3633, "NtOpenThread").
///
/// Layout: 0x0000 headers (0x400), 0x1000 export directory + EAT/ENPT/ordinals
/// + name strings, then 16-byte-aligned trampolines (mov rax, imm64; jmp rax).
fn ensure_synthetic_pe_image(base: u64, name: &str) {
    static DONE: std::sync::OnceLock<Mutex<std::collections::HashSet<u64>>> = std::sync::OnceLock::new();
    let done = DONE.get_or_init(|| Mutex::new(std::collections::HashSet::new()));
    if !done.lock().unwrap().insert(base) { return; }
    const IMAGE_SIZE: usize = 0x10_0000;
    unsafe {
        let p = windulator_sys::libc::mmap(base as *mut u8, IMAGE_SIZE, 7 /* RWX */, 0x32 /* PRIVATE|ANON|FIXED */, -1, 0);
        if p == !0usize as *mut u8 || p.is_null() || p as u64 != base { return; }
        let b = base as *mut u8;
        core::ptr::write_bytes(b, 0, IMAGE_SIZE);
        // DOS header.
        *b = b'M'; *b.add(1) = b'Z';
        *(b.add(0x3c) as *mut u32) = 0x80;
        let pe = b.add(0x80);
        *pe = b'P'; *pe.add(1) = b'E'; *pe.add(2) = 0; *pe.add(3) = 0;
        // IMAGE_FILE_HEADER (20 bytes).
        *(pe.add(4) as *mut u16) = 0x8664;  // Machine AMD64 (IMAGE_FILE_HEADER starts at PE+4)
        *(pe.add(6) as *mut u16) = 1;       // NumberOfSections
        *(pe.add(20) as *mut u16) = 0xF0;   // SizeOfOptionalHeader (PE+4+16)
        *(pe.add(22) as *mut u16) = 0x2022; // Characteristics (PE+4+18): DLL | EXECUTABLE_IMAGE
        // IMAGE_OPTIONAL_HEADER64 (0xF0 bytes).
        let opt = pe.add(24);
        *(opt as *mut u16) = 0x20B;          // Magic PE32+
        *(opt.add(16) as *mut u32) = 0x1000; // AddressOfEntryPoint (unused)
        *(opt.add(24) as *mut u64) = base;   // ImageBase
        *(opt.add(32) as *mut u32) = 0x1000; // SectionAlignment
        *(opt.add(36) as *mut u32) = 0x200;  // FileAlignment
        *(opt.add(56) as *mut u32) = IMAGE_SIZE as u32; // SizeOfImage
        *(opt.add(60) as *mut u32) = 0x400;  // SizeOfHeaders
        *(opt.add(108) as *mut u32) = 16;    // NumberOfRvaAndSizes
        // Section header: .text at RVA 0x1000, RWX.
        let sec = pe.add(24 + 0xF0);
        let nm = b".text\0\0\0";
        for i in 0..8 { *sec.add(i) = nm[i]; }
        *(sec.add(8) as *mut u32) = (IMAGE_SIZE - 0x1000) as u32; // VirtualSize
        *(sec.add(12) as *mut u32) = 0x1000;                       // VirtualAddress
        *(sec.add(16) as *mut u32) = (IMAGE_SIZE - 0x1000) as u32; // SizeOfRawData
        *(sec.add(20) as *mut u32) = 0x400;                        // PointerToRawData
        *(sec.add(36) as *mut u32) = 0x6000_0020;                  // CODE|EXECUTE|READ

        // Collect exports from the DLL's symbol table (real + autostub).
        let dll_key = synth_dll_key(name);
        let mut syms: Vec<(String, u64)> = Vec::new();
        if let Some(tbl) = windulator_win32::symbol_tables().get(&dll_key) {
            for (n, a) in tbl.iter() {
                if n.starts_with('#') || *a == 0 { continue; }
                syms.push((n.clone(), *a));
            }
        }
        syms.sort_by(|a, b| a.0.cmp(&b.0));
        // Export directory at RVA 0x1000.
        let ed = b.add(0x1000);
        let n = syms.len();
        // Compute offsets after the export directory (40 bytes).
        let eat_rva = 0x1000u32 + 40;
        let enpt_rva = eat_rva + (n as u32) * 4;
        let ord_rva = enpt_rva + (n as u32) * 4;
        let names_rva = ord_rva + (n as u32) * 2;
        let mut cur = names_rva;
        let mut name_rvas: Vec<u32> = Vec::with_capacity(n);
        for (nm, _) in &syms {
            name_rvas.push(cur);
            for byte in nm.as_bytes() { *b.add(cur as usize) = *byte; cur += 1; }
            *b.add(cur as usize) = 0; cur += 1;
        }
        cur = (cur + 15) & !15;
        let tramp_rva = cur;
        // Write EAT, ENPT, ordinals, names, trampolines.
        for (i, (_, addr)) in syms.iter().enumerate() {
            let tr = tramp_rva + (i as u32) * 16;
            let t = b.add(tr as usize);
            // mov rax, imm64; jmp rax
            *t = 0x48; *t.add(1) = 0xB8;
            core::ptr::write_unaligned(t.add(2) as *mut u64, *addr);
            *t.add(10) = 0xFF; *t.add(11) = 0xE0;
            *(b.add(eat_rva as usize + i * 4) as *mut u32) = tr;
            *(b.add(enpt_rva as usize + i * 4) as *mut u32) = name_rvas[i];
            *(b.add(ord_rva as usize + i * 2) as *mut u16) = i as u16;
        }
        // IMAGE_EXPORT_DIRECTORY (40 bytes).
        *(ed.add(12) as *mut u32) = names_rva;  // AddressOfNames
        *(ed.add(16) as *mut u32) = 1;          // OrdinalBase
        *(ed.add(20) as *mut u32) = n as u32;   // NumberOfFunctions
        *(ed.add(24) as *mut u32) = n as u32;   // NumberOfNames
        *(ed.add(28) as *mut u32) = eat_rva;    // AddressOfFunctions
        *(ed.add(32) as *mut u32) = enpt_rva;   // AddressOfNames
        *(ed.add(36) as *mut u32) = ord_rva;    // AddressOfNameOrdinals
        let exp_size = tramp_rva + (n as u32) * 16 - 0x1000;
        // DataDirectory[0] (Export) at opt + 112.
        *(opt.add(112) as *mut u32) = 0x1000;
        *(opt.add(116) as *mut u32) = exp_size;
        if std::env::var_os("WINDULATOR_TRACE_GETPROC").is_some() {
            let has = syms.iter().any(|(n, _)| n == "NtOpenThread");
            eprintln!("[synth-pe] {} base={:#x} exports={} has_NtOpenThread={} first={:?} last={:?} exp_rva=0x1000 exp_size={:#x}", name, base, n, has,
                syms.first().map(|x| x.0.as_str()), syms.last().map(|x| x.0.as_str()), exp_size);
        }
    }
}
/// Name of the synthetic DLL associated with a base, if any.
pub fn synthetic_module_name(base: u64) -> Option<String> {
    synth_mods().lock().ok()?.iter().find(|(b, _)| *b == base).map(|(_, n)| n.clone())
}
/// P6.2: AllocateLocallyUniqueId (advapi32) — DXVK uses it to allocate the
/// DXGI adapter LUID; without it the LUID stays 0:0 and device creation fails.
extern "win64" fn k32_allocate_locally_unique_id(out: *mut [u32; 2]) -> BOOL {
    if out.is_null() { set_last_error(87); return FALSE; }
    static LUID_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x0000_1000_0000_0001);
    let v = LUID_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    unsafe { *out = [v as u32, (v >> 32) as u32]; }
    TRUE
}
extern "win64" fn k32_free_library(h: HMODULE) -> BOOL { windulator_win32::dllmgr::free_library(h as u64); TRUE }
extern "win64" fn k32_free_library_when_callback_returns(_m: *mut c_void, _r: u32) {}
extern "win64" fn k32_disable_thread_library_calls(_h: HMODULE) -> BOOL { TRUE }
extern "win64" fn k32_query_depth_slist(_h: *mut c_void) -> u16 { 0 }
extern "win64" fn k32_app_policy_get_process_termination_method(_token: HANDLE, out: *mut u32) -> i32 {
    if !out.is_null() { unsafe { *out = 0; } } // AppPolicyProcessTerminationMethod_ExitProcess
    0
}
static USER_DLL_DIRS: OnceLock<Mutex<Vec<(u64, String)>>> = OnceLock::new();
fn user_dll_dirs() -> &'static Mutex<Vec<(u64, String)>> { USER_DLL_DIRS.get_or_init(|| Mutex::new(Vec::new())) }
static DEFAULT_DLL_FLAGS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
extern "win64" fn k32_set_default_dll_directories(flags: u32) -> BOOL { DEFAULT_DLL_FLAGS.store(flags, std::sync::atomic::Ordering::SeqCst); TRUE }
/// AddDllDirectory(path): records a user DLL search directory and returns a
/// cookie (NULL if the directory does not exist).
extern "win64" fn k32_add_dll_directory(path: LPCWSTR) -> HANDLE {
    if path.is_null() { set_last_error(87); return core::ptr::null_mut(); }
    let p = kpath(&unsafe { wstr_to_string(path) });
    if !std::path::Path::new(&p).is_dir() { set_last_error(3 /* ERROR_PATH_NOT_FOUND */); return core::ptr::null_mut(); }
    let mut g = user_dll_dirs().lock().unwrap();
    let id = 0x1234_0001u64 + g.len() as u64;
    g.push((id, p));
    id as HANDLE
}
extern "win64" fn k32_remove_dll_directory(h: HANDLE) -> BOOL {
    let mut g = user_dll_dirs().lock().unwrap();
    let n = g.len();
    g.retain(|(id, _)| *id != h as u64);
    (g.len() != n) as BOOL
}
/// Search the user DLL directories (LOAD_LIBRARY_SEARCH_USER_DIRS/DEFAULT_DIRS)
/// for a bare DLL name; returns the host path when found.
fn find_in_user_dirs(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cands = [base.to_string(), format!("{base}.dll")];
    let g = user_dll_dirs().lock().unwrap();
    for d in g.iter().map(|(_, d)| d) {
        for c in &cands { let p = format!("{d}/{c}"); if std::path::Path::new(&p).is_file() { return Some(p); } }
    }
    None
}
extern "win64" fn k32_close_threadpool_work(p: *mut c_void) { threadpool::close_work(p) }
extern "win64" fn k32_close_threadpool_timer(p: *mut c_void) { threadpool::close_timer(p) }
extern "win64" fn k32_close_threadpool_wait(p: *mut c_void) { threadpool::close_wait(p) }
extern "win64" fn k32_submit_threadpool_work(p: *mut c_void) { threadpool::submit_work(p) }
extern "win64" fn k32_wait_for_threadpool_work(p: *mut c_void, cancel: BOOL) { threadpool::wait_work(p, cancel) }
extern "win64" fn k32_wait_for_threadpool_timer_callbacks(p: *mut c_void, cancel: BOOL) { threadpool::wait_timer(p, cancel) }
extern "win64" fn k32_set_threadpool_wait(p: *mut c_void, h: HANDLE, t: *const i64) { threadpool::set_wait(p, h, t) }
extern "win64" fn k32_set_threadpool_timer_cb(t: *mut c_void, due: *const i64, period: u32, cb: usize) { threadpool::set_timer(t, due, period, cb) }
extern "win64" fn k32_create_threadpool_work(cb: usize, ctx: *mut c_void, _env: *mut c_void) -> *mut c_void { threadpool::create_work(cb, ctx) }
extern "win64" fn k32_create_threadpool_timer(cb: usize, ctx: *mut c_void, _env: *mut c_void) -> *mut c_void { threadpool::create_timer(cb, ctx) }
extern "win64" fn k32_create_threadpool_wait(cb: usize, ctx: *mut c_void, _env: *mut c_void) -> *mut c_void { threadpool::create_wait(cb, ctx) }
extern "win64" fn k32_try_submit_callback(cb: usize, ctx: *mut c_void, _env: *mut c_void) -> i32 { threadpool::submit_callback(cb, ctx) }
extern "win64" fn k32_queue_user_work_item(cb: usize, ctx: *mut c_void, _flags: u32) -> i32 { threadpool::queue_work_item(cb, ctx) }
extern "win64" fn k32_register_wait(out: *mut *mut c_void, h: HANDLE, cb: usize, ctx: *mut c_void, timeout: u32, flags: u32) -> i32 { threadpool::register_wait(out, h, cb, ctx, timeout, flags) }
extern "win64" fn k32_unregister_wait(h: *mut c_void) { threadpool::unregister_wait(h, 1) }
extern "win64" fn k32_unregister_wait_ex(h: *mut c_void, ev: HANDLE) -> i32 {
    // Windows semantics: if CompletionEvent is non-NULL it is signaled when
    // all wait callbacks have completed (callers such as Chromium's
    // WaitableEventWatcher::StopWatching wait on it).  Wait for callbacks to
    // finish, then signal the completion event.
    threadpool::unregister_wait(h, if ev.is_null() { 0 } else { 1 });
    if !ev.is_null() { k32_set_event(ev); }
    1
}
extern "win64" fn k32_create_timer_queue() -> HANDLE { threadpool::create_timer_queue() }
extern "win64" fn k32_create_timer_queue_timer(out: *mut *mut c_void, q: HANDLE, cb: usize, ctx: *mut c_void, due: u32, period: u32, flags: u32) -> i32 { threadpool::create_timer_queue_timer(out, q, cb, ctx, due, period, flags) }
extern "win64" fn k32_delete_timer_queue_timer(h: *mut c_void, ev: HANDLE, wait: i32) -> i32 { threadpool::delete_timer_queue_timer(h, ev, wait) }

extern "win64" fn k32_create_threadpool_placeholder(_r: *mut c_void) -> *mut c_void { 0x7200 as *mut c_void }
extern "win64" fn k32_create_tp_cleanup_group() -> *mut c_void { 0x7201 as *mut c_void }
extern "win64" fn k32_close_threadpool_placeholder(_p: *mut c_void) {}
extern "win64" fn k32_close_tp_group_members(_g: *mut c_void, _c: i32, _t: *const i64) {}
extern "win64" fn k32_delete_timer_queue_ex(_q: *mut c_void, _ev: *mut c_void) -> i32 { 1 }
extern "win64" fn k32_copy_file_w(a: LPCWSTR, b: LPCWSTR, fail: BOOL) -> BOOL {
    let sa = unsafe { wstr_to_string(a) }; let sb = unsafe { wstr_to_string(b) };
    match windulator_sys::fs::copy(kpath(&sa), kpath(&sb)) { Ok(_) => TRUE, Err(_) => { if fail == 0 { set_last_error(2); } FALSE } }
}
// ---- P3.11 modern file-system API ------------------------------------------
extern "win64" fn k32_move_file_ex_w(existing: LPCWSTR, newp: LPCWSTR, flags: DWORD) -> BOOL {
    let a = kpath(&unsafe { wstr_to_string(existing) });
    let b = kpath(&unsafe { wstr_to_string(newp) });
    // MOVEFILE_REPLACE_EXISTING = 1: overwrite destination if present.
    if flags & 1 != 0 { let _ = windulator_sys::fs::remove_file(&b); }
    if windulator_sys::fs::rename(&a, &b).is_ok() { return TRUE; }
    // Cross-device move: copy + remove.
    if windulator_sys::fs::copy(&a, &b).is_ok() { let _ = windulator_sys::fs::remove_file(&a); return TRUE; }
    set_last_error(2); FALSE
}
/// CopyFile2(src, dst, *COPYFILE2_EXTENDED_PARAMETERS) -> HRESULT.
extern "win64" fn k32_copy_file2(src: LPCWSTR, dst: LPCWSTR, params: *mut u8) -> i32 {
    let a = kpath(&unsafe { wstr_to_string(src) });
    let b = kpath(&unsafe { wstr_to_string(dst) });
    // Extended params: dwSize@0, dwCopyFlags@4, pfCancel@8, pProgressRoutine@16, pvCallbackContext@24.
    let (mut cb, mut ctx) = (0u64, 0u64);
    if !params.is_null() { cb = unsafe { *(params.add(16) as *const u64) }; ctx = unsafe { *(params.add(24) as *const u64) }; }
    match windulator_sys::fs::copy(&a, &b) {
        Ok(_) => {
            if cb != 0 {
                // COPYFILE2_PROGRESS_CONTINUE = 1
                let f: extern "win64" fn(u32, u64, u64, u64, u64, u64, u64, *mut u8, *mut c_void) -> u32 = unsafe { core::mem::transmute(cb) };
                let size = windulator_sys::fs::read(&b).map(|v| v.len() as u64).unwrap_or(0);
                let mut info = [0u8; 48];
                let _ = f(1, size, size, 0, size, 0, 0, info.as_mut_ptr(), ctx as *mut c_void);
            }
            0
        }
        Err(_) => { set_last_error(2); 0x8007_0002u32 as i32 }
    }
}
/// GetLongPathNameW: fails (0) when the path does not exist; for an existing
/// path Linux names are already long, so the input is returned unchanged.
extern "win64" fn k32_get_long_path_name_w(src: LPCWSTR, dst: LPWSTR, size: DWORD) -> DWORD {
    if src.is_null() { return 0; }
    let s = unsafe { wstr_to_string(src) };
    let host = kpath(&s);
    if windulator_sys::fs::metadata(&host).is_err() { return 0; }
    let w: Vec<u16> = s.encode_utf16().collect();
    if dst.is_null() || size == 0 { return (w.len() + 1) as DWORD; }
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, n); *dst.add(n) = 0; }
    n as DWORD
}
extern "win64" fn k32_get_short_path_name_w(src: LPCWSTR, dst: LPWSTR, size: DWORD) -> DWORD {
    k32_get_long_path_name_w(src, dst, size)
}
/// GetTempFileNameW(path, prefix, unique, out): creates a unique zero-byte file.
extern "win64" fn k32_get_temp_file_name_w(path: LPCWSTR, prefix: LPCWSTR, unique: UINT, out: LPWSTR) -> UINT {
    if out.is_null() { set_last_error(87); return 0; }
    let dir = if path.is_null() { "C:\\".to_string() } else { unsafe { wstr_to_string(path) } };
    let pre = if prefix.is_null() { "tmp".to_string() } else { unsafe { wstr_to_string(prefix) } };
    let mut p = dir.trim_end_matches('\\').to_string();
    if !p.ends_with(':') && !p.ends_with('/') { p.push('\\'); }
    let name = format!("{p}{pre}{unique:04x}.tmp");
    let host = kpath(&name);
    let _ = windulator_sys::fs::write(&host, b"");
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len()); }
    unique
}
/// CreateFile2(name, access, share, disposition, *CREATEFILE2_EXTENDED_PARAMETERS).
extern "win64" fn k32_create_file2(path: LPCWSTR, access: DWORD, share: DWORD, disp: DWORD, params: *mut u8) -> HANDLE {
    let (mut flags, mut attrs) = (0u32, 0u32);
    if !params.is_null() {
        // dwSize@0, dwFileAttributes@4, dwFileFlags@8, dwSecurityQosFlags@12, lpSecurityAttributes@16, hTemplateFile@24
        attrs = unsafe { *(params.add(4) as *const u32) };
        flags = unsafe { *(params.add(8) as *const u32) };
    }
    let _ = attrs;
    k32_create_file_w(path, access, share, core::ptr::null_mut(), disp, flags, core::ptr::null_mut())
}
/// GetFileInformationByHandleEx / SetFileInformationByHandle basic classes
/// (FILE_BASIC_INFO=0, FILE_STANDARD_INFO=1, FILE_NAME_INFO=2).
extern "win64" fn k32_get_file_information_by_handle_ex2(h: HANDLE, class: u32, buf: *mut u8, size: DWORD) -> BOOL {
    if buf.is_null() { set_last_error(87); return FALSE; }
    let Some(fd) = file_fd(h) else { set_last_error(6); return FALSE; };
    match class {
        0 => { // FILE_BASIC_INFO (40 bytes): creation/access/write/change FILETIMEs, attrs
            let mut st = [0u8; 144];
            if unsafe { windulator_sys::libc::fstat(fd, st.as_mut_ptr()) } != 0 { set_last_error(6); return FALSE; }
            let mtime = i64::from_le_bytes(st[88..96].try_into().unwrap_or([0; 8]));
            let ft = ((mtime as i128 + 11644473600i128) * 10_000_000) as u64;
            unsafe { core::ptr::write_bytes(buf, 0, (size as usize).min(40));
                *(buf as *mut u64) = ft; *(buf.add(8) as *mut u64) = ft; *(buf.add(16) as *mut u64) = ft; *(buf.add(24) as *mut u64) = ft;
                *(buf.add(32) as *mut u32) = 0x80; }
            TRUE
        }
        1 => { // FILE_STANDARD_INFO (24 bytes): allocSize, endOfFile, links, deletePending, directory
            let mut st = [0u8; 144];
            if unsafe { windulator_sys::libc::fstat(fd, st.as_mut_ptr()) } != 0 { set_last_error(6); return FALSE; }
            let sz = i64::from_le_bytes(st[48..56].try_into().unwrap_or([0; 8])) as u64;
            let mode = u32::from_le_bytes(st[24..28].try_into().unwrap_or([0; 4]));
            unsafe { core::ptr::write_bytes(buf, 0, (size as usize).min(24));
                *(buf as *mut u64) = sz; *(buf.add(8) as *mut u64) = sz; *(buf.add(16) as *mut u32) = 1;
                *(buf.add(20) as *mut u8) = 0; *(buf.add(21) as *mut u8) = if mode & 0o040000 != 0 { 1 } else { 0 }; }
            TRUE
        }
        2 => { // FILE_NAME_INFO: FileNameLength + UTF-16 name
            let mut bufw = [0u16; 512];
            let n = __windulator_file_final_path_w(h, bufw.as_mut_ptr(), 512);
            let bytes = (n * 2) as usize;
            if (size as usize) < 4 + bytes { set_last_error(122); return FALSE; }
            unsafe { *(buf as *mut u32) = bytes as u32; core::ptr::copy_nonoverlapping(bufw.as_ptr() as *const u8, buf.add(4), bytes); }
            TRUE
        }
        _ => { set_last_error(87); FALSE }
    }
}
extern "win64" fn k32_set_file_information_by_handle2(h: HANDLE, class: u32, buf: *mut u8, size: DWORD) -> BOOL {
    if buf.is_null() { set_last_error(87); return FALSE; }
    let Some(fd) = file_fd(h) else { set_last_error(6); return FALSE; };
    match class {
        0 => { // FILE_BASIC_INFO: FileAttributes at +32
            let attrs = unsafe { *(buf.add(32) as *const u32) };
            let _ = (fd, attrs, size);
            TRUE
        }
        4 => { // FILE_DISPOSITION_INFO: BOOLEAN DeleteFile
            if size < 1 { set_last_error(87); return FALSE; }
            let del = unsafe { *(buf as *const u8) } != 0;
            if !del { return TRUE; }
            // Mark-delete: remove the host path now (Windows removes on the last
            // close; a path-based remove keeps std::filesystem::remove working
            // even while our handle is still open).
            let v = h as u64;
            if let Some(p) = file_paths().lock().unwrap().get(&v).cloned() {
                let ok = windulator_sys::fs::remove_file(&p).is_ok() || windulator_sys::fs::remove_dir(&p).is_ok();
                if ok { TRUE } else { set_last_error(5); FALSE }
            } else { set_last_error(6); FALSE }
        }
        6 => { // FILE_END_OF_FILE_INFO: LARGE_INTEGER EndOfFile
            if size < 8 { set_last_error(87); return FALSE; }
            let newlen = unsafe { *(buf as *const i64) };
            let ok = unsafe { ftruncate(fd, newlen) } == 0;
            if !ok { set_last_error(6); }
            if ok { TRUE } else { FALSE }
        }
        14 => { // FILE_POSITION_INFO: LARGE_INTEGER CurrentByteOffset
            if size < 8 { set_last_error(87); return FALSE; }
            let off = unsafe { *(buf as *const i64) };
            let ok = unsafe { lseek(fd, off, 0) } >= 0;
            if !ok { set_last_error(6); }
            if ok { TRUE } else { FALSE }
        }
        _ => { set_last_error(87); FALSE }
    }
}
extern "win64" fn k32_create_symbolic_link_w(newp: LPCWSTR, oldp: LPCWSTR, flags: DWORD) -> BOOL {
    let n = kpath(&unsafe { wstr_to_string(newp) });
    let o = kpath(&unsafe { wstr_to_string(oldp) });
    #[cfg(unix)]
    {
        let r = windulator_sys::fs_symlink(&o, &n);
        if r == 0 { return TRUE; }
    }
    let _ = (n, o);
    set_last_error(1); FALSE
}

extern "win64" fn k32_free_library_and_exit_thread(h: HMODULE, code: DWORD) -> ! {
    windulator_win32::dllmgr::free_library(h as u64);
    exit_current_os_thread(code)
}
extern "win64" fn k32_is_valid_locale(locale: u32, flags: DWORD) -> BOOL {
    let _ = flags;
    // LCID 0x0409 (en-US), 0x7f (LOCALE_INVARIANT), 0x0800 (system default)
    // and any primary language in our supported set are valid.
    if locale == 0x0409 || locale == 0x7f || locale == 0x0800 || locale == 0x00000409 { TRUE } else { FALSE }
}
extern "win64" fn k32_enum_system_locales_w(proc: usize, flags: DWORD) -> BOOL {
    let _ = flags;
    if proc == 0 { set_last_error(87); return FALSE; }
    // Callback WCHAR buffer: "0409\0" - return TRUE after the first locale.
    let f: extern "win64" fn(*const u16) -> BOOL = unsafe { core::mem::transmute(proc) };
    let name: Vec<u16> = "0409\0".encode_utf16().collect();
    let r = f(name.as_ptr());
    let _ = r;
    TRUE
}
extern "win64" fn k32_global_alloc(flags: UINT, bytes: SIZE_T) -> LPVOID { k32_heap_alloc(core::ptr::null_mut(), if flags & 0x40 != 0 { 0x8 } else { 0 }, bytes) }
extern "win64" fn k32_global_free(mem: LPVOID) -> LPVOID { k32_heap_free(core::ptr::null_mut(), 0, mem); core::ptr::null_mut() }
extern "win64" fn k32_local_alloc(flags: UINT, bytes: SIZE_T) -> LPVOID { k32_heap_alloc(core::ptr::null_mut(), if flags & 0x40 != 0 { 0x8 } else { 0 }, bytes) }
extern "win64" fn k32_local_free(mem: LPVOID) -> LPVOID {
    if !mem.is_null() && std::env::var_os("WINDULATOR_TRACE_LOCAL").is_some() {
        unsafe {
            let hdr = (mem as *const u8).sub(HEAP_HEADER) as *const usize;
            let h = core::ptr::read_unaligned(hdr);
            let h2 = core::ptr::read_unaligned(hdr.add(1));
            eprintln!("[local] free {:p} hdr={:#x} hdr2={:#x}", mem, h, h2);
        }
    }
    k32_heap_free(core::ptr::null_mut(), 0, mem); core::ptr::null_mut()
}
extern "win64" fn k32_global_realloc(mem: LPVOID, bytes: SIZE_T, _flags: UINT) -> LPVOID { k32_heap_realloc(core::ptr::null_mut(), 0, mem, bytes) }
extern "win64" fn k32_output_debug_string_a(s: *const u8) {
    if s.is_null() { return; }
    if std::env::var_os("WINDULATOR_DEBUG_STRING").is_some() {
        eprintln!("[OutputDebugStringA] {}", unsafe { cstr_to_string(s) });
    }
}
extern "win64" fn k32_set_environment_variable_a(name: LPCSTR, val: LPCSTR) -> BOOL {
    if name.is_null() { set_last_error(87); return FALSE; }
    let n = unsafe { cstr_to_string(name) };
    if n.is_empty() || n.contains('=') { set_last_error(87); return FALSE; }
    if val.is_null() {
        std::env::remove_var(&n);
        set_last_error(0);
        return TRUE;
    }
    let v = unsafe { cstr_to_string(val) };
    std::env::set_var(&n, &v);
    set_last_error(0);
    TRUE
}
fn win_cmdline_args() -> String {
    // Reconstruct a Windows-style command line from argv[1..].  Arguments with
    // spaces or quotes are double-quoted with embedded quotes doubled, so a
    // C runtime that re-parses GetCommandLineW sees the original argv.
    let mut out = Vec::new();
    for a in std::env::args().skip(1) {
        let needq = a.is_empty() || a.contains(' ') || a.contains('\t') || a.contains('"');
        if needq {
            let mut q = String::from("\"");
            for ch in a.chars() {
                if ch == '"' { q.push('"'); }
                q.push(ch);
            }
            q.push('"');
            out.push(q);
        } else {
            out.push(a);
        }
    }
    out.join(" ")
}
extern "win64" fn k32_get_command_line_w() -> LPWSTR {
    let s = win_cmdline_args();
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}
extern "win64" fn k32_get_full_path_name_a(path: LPCSTR, size: DWORD, buf: LPSTR, file_part: *mut LPSTR) -> DWORD {
    let p = unsafe { cstr_to_string(path) };
    let joined = if p.starts_with('\\') || p.starts_with('/') || (p.len() >= 2 && p.as_bytes()[1] == b':') {
        p.clone()
    } else {
        let cwd = std::env::current_dir().map(|c| c.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".into());
        format!("{}/{}", cwd.trim_end_matches('/'), p)
    };
    let unix = kpath(&joined);
    // Lexically collapse `.` and `..` (Windows GetFullPathName does not touch the filesystem).
    let mut parts: Vec<&str> = Vec::new();
    for seg in unix.split('/') {
        match seg {
            "" | "." => {}
            ".." => { parts.pop(); }
            s => parts.push(s),
        }
    }
    let abs = format!("Z:/{}", parts.join("/"));
    let win = abs.replace('/', "\\");
    let b = win.as_bytes();
    if buf.is_null() || size == 0 { return b.len() as DWORD; }
    let n = b.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    if !file_part.is_null() {
        let mut last = 0usize;
        for i in 0..n { if b[i] == b'\\' || b[i] == b'/' { last = i + 1; } }
        unsafe { *file_part = buf.add(last); }
    }
    n as DWORD
}




// Real Win64 threads: each created thread gets its own GS-based TEB (via
// windulator_rt::install_teb_thread) before entering the Win64 start routine.
extern "win64" fn k32_create_thread(_sa: *mut c_void, _stack: SIZE_T, start: usize, param: *mut c_void, _flags: DWORD, tid: *mut DWORD) -> HANDLE {
    if std::env::var_os("WINDULATOR_VERBOSE").is_some() { eprintln!("[windulator] CreateThread start={start:#x}"); }
    let f: usize = start;
    let p = param as usize;
    let id_u = new_sync(4) as u64;
    let id = id_u;
    register_handle(id, HandleKind::Sync, false);
    let new_ctl = Arc::new(ThreadCtl::new());
    sync_threads().lock().unwrap().insert(id as u64, new_ctl.clone());
    thread_reg().lock().unwrap().insert(id as u64, new_ctl.clone());
    let id_u: u64 = id_u;
    let ctl = new_ctl;
    let ctl_for_thread = ctl.clone();
    // P6.1: real Windows threads default to a 1 MiB stack, but the MSBuild
    // scheduler recurses deeply (SchedulableRequest/Dictionary cctors); give
    // Win64 threads 8 MiB like modern Windows x64 default thread stacks.
    let h = match windulator_sys::thread::spawn_sized(8 * 1024 * 1024, move || {
        install_teb_thread();
        CURRENT_THREAD_HANDLE.with(|c| *c.borrow_mut() = id_u);
        ctl_for_thread.tid.store(unsafe { gettid() as u32 }, Ordering::SeqCst);
        windulator_win32::threads::install();
        CURRENT_CTL.with(|c| c.set(Arc::as_ptr(&ctl_for_thread)));
        windulator_win32::threads::set_current(Arc::as_ptr(&ctl_for_thread));
        let ff: extern "win64" fn(*mut c_void) -> DWORD = unsafe { core::mem::transmute(f) };
        let rc = ff(p as *mut c_void);
        ctl_for_thread.exit_code.store(rc, Ordering::SeqCst);
        if trace_enabled() {
            raw_trace(format_args!("[trace] thread_return start={:#x} rc={} tid={} pid={}", start, rc, windulator_sys::thread_id(), windulator_sys::process::id()));
        }
        // std::async waits on future state set inside the thread's task; the
        // thread returning is the completion signal our poll-based join uses.
        if std::env::var_os("WINDULATOR_TRACE_THREAD").is_some() { eprintln!("[thread] start={:#x} rc={} tid={}", start, rc, ctl_for_thread.tid.load(Ordering::SeqCst)); }
        // Remember a valid context and mark finished before the OS thread goes
        // away: CoreCLR can still try to suspend a just-exited thread handle.
        windulator_win32::threads::capture_current(&ctl_for_thread);
        ctl_for_thread.finished.store(true, Ordering::SeqCst);
        finish_current_thread();
        let _ = (gettid, rc);
    }) { Ok(h) => h, Err(_) => { set_last_error(8); return core::ptr::null_mut(); } };
    if !tid.is_null() { unsafe { *tid = (id as u32) & 0xffffff; } }
    std::mem::forget(h);
    id as u64 as HANDLE
}
extern "win64" fn k32_exit_thread(code: DWORD) -> ! {
    exit_current_os_thread(code)
}
extern "win64" fn k32_create_toolhelp32_snapshot(_flags: DWORD, _pid: DWORD) -> HANDLE { new_sync(5) }
extern "win64" fn k32_module32_first(_h: HANDLE, _entry: *mut u8) -> BOOL { FALSE }
extern "win64" fn k32_module32_next(_h: HANDLE, _entry: *mut u8) -> BOOL { FALSE }
extern "win64" fn k32_get_current_directory_a(size: DWORD, buf: LPSTR) -> DWORD {
    let cwd0 = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into());
    let cwd = windows_presented_path(&cwd0).unwrap_or(cwd0);
    let b = cwd.as_bytes();
    if buf.is_null() || size as usize <= b.len() { return (b.len() + 1) as DWORD; }
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len()); *buf.add(b.len()) = 0; }
    b.len() as DWORD
}
extern "win64" fn k32_get_current_directory_w(size: DWORD, buf: LPWSTR) -> DWORD {
    // GetCurrentDirectoryW(DWORD nBufferLength, LPWSTR lpBuffer)
    let cwd0 = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into());
    let cwd = windows_presented_path(&cwd0).unwrap_or(cwd0);
    let w: Vec<u16> = cwd.encode_utf16().collect();
    if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as DWORD; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    w.len() as DWORD
}
extern "win64" fn k32_set_current_directory_a(path: LPCSTR) -> BOOL {
    match std::env::set_current_dir(kpath(&unsafe { cstr_to_string(path) })) { Ok(_) => TRUE, Err(_) => FALSE }
}
extern "win64" fn k32_set_current_directory_w(path: LPCWSTR) -> BOOL {
    let raw = unsafe { wstr_to_string(path) };
    let p = kpath(&raw);
    match std::env::set_current_dir(&p) {
        Ok(_) => TRUE,
        Err(_) => { set_last_error(3); FALSE }
    }
}


// ---- per-thread TEB/PEB (GS base) -------------------------------------------
// Mirrors the runner's install_teb for threads created by CreateThread: map a
// TEB+PEB pair and point GS at the TEB so gs:[0x30]/gs:[0x60] work on the new
// thread.  TEB frame fields: +0x30 Self, +0x60 PEB.

const SYS_ARCH_PRCTL: i64 = 158;
const ARCH_SET_GS: i64 = 0x1001;

pub fn install_teb_thread() -> u64 {
    unsafe {
        // Windows 11 TEB is 0x1878 bytes (ReservedForOle at +0x1758); map a
        // full 0x2000 TEB page and place the PEB in the following page.
        let teb = windulator_sys::libc::mmap(core::ptr::null_mut(), 0x4000, 3, 0x22, -1, 0);
        if teb == !0usize as *mut u8 || teb.is_null() { return 0; }
        // Threads share the process PEB (so gs:[0x60] on a worker thread sees
        // the same ImageBase/Ldr/LoaderLock/version fields as the main thread).
        let primary = windulator_win32::dllmgr::primary_peb();
        let peb = if primary != 0 { primary as *mut u8 } else { teb.add(0x2000) };
        // TEB.NtTib: StackBase@0x08 (high address), StackLimit@0x10.
        // CoreCLR relies on these for stack-overflow / GC stack bounds.
        let mut stack_base = 0u64;
        let mut stack_limit = 0u64;
        #[repr(C)] struct Attr([u8; 128]);
        let mut attr = Attr([0u8; 128]);
        if pthread_getattr_np(pthread_self(), attr.0.as_mut_ptr()) == 0 {
            let mut addr: *mut u8 = core::ptr::null_mut();
            let mut size: usize = 0;
            if pthread_attr_getstack(attr.0.as_ptr(), &mut addr, &mut size) == 0 && size > 0 {
                stack_limit = addr as u64;
                stack_base = addr as u64 + size as u64;
            }
            pthread_attr_destroy(attr.0.as_mut_ptr());
        }
        if stack_base == 0 {
            let sp: u64;
            core::arch::asm!("mov {}, rsp", out(reg) sp);
            stack_base = (sp + 0xfff) & !0xfff;
            stack_limit = stack_base.saturating_sub(0x100000);
        }
        *(teb.add(0x08) as *mut u64) = stack_base;
        *(teb.add(0x10) as *mut u64) = stack_limit;
        *(teb.add(0x30) as *mut u64) = teb as u64;
        *(teb.add(0x40) as *mut u64) = windulator_sys::process::id() as u64;
        *(teb.add(0x48) as *mut u64) = gettid() as u64;
        *(teb.add(0x60) as *mut u64) = peb as u64;
        if primary == 0 { *(peb.add(0x10) as *mut u64) = 0x140000000; }
        syscall(SYS_ARCH_PRCTL, ARCH_SET_GS, teb as usize);
        windulator_win32::tls::install_thread_tls(teb as u64);
        windulator_win32::tls::run_callbacks(2);
        teb as u64
    }
}


// ---- _beginthreadex / _endthreadex (UCRT thread helpers) --------------------
// Declared by the CRT layer but implemented here where CreateThread/ExitThread
// live.
#[repr(C)]
struct CrtThreadArg { func: usize, arg: *mut c_void }

// Per-host-thread state: the Win32 thread handle we are running as.
thread_local! {
    static CURRENT_THREAD_HANDLE: RefCell<u64> = const { RefCell::new(0) };
}
fn finish_current_thread() {
    let h = CURRENT_THREAD_HANDLE.with(|c| *c.borrow());
    if h != 0 {
        unsafe {
            if let Some(st) = sync_threads().lock().unwrap().get(&h) {
                st.finished.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        notify_waiters();
    }
}
/// End the current OS thread without going through glibc's cancellation
/// unwinder.  MSVC CRT threads exit by calling ExitThread/FreeLibraryAndExitThread
/// deep inside guest code; glibc's pthread_exit() can abort (forced-unwind
/// race with other exiting threads) in that situation.  SYS_exit terminates
/// only this thread; Win32 thread handles track completion via
/// `finish_current_thread()` and the detached Rust JoinHandle is forgotten.
fn exit_current_os_thread(code: u32) -> ! {
    if std::env::var_os("WINDULATOR_TRACE_EXIT").is_some() {
        eprintln!("[exit] pid={} ExitThread code={:#x} tid={}", windulator_sys::process::id(), code, windulator_sys::thread_id());
    }
    finish_current_thread();
    unsafe { syscall(60 /* SYS_exit */, code as usize, 0usize, 0usize, 0usize, 0usize, 0usize); }
    loop { windulator_sys::thread::yield_now(); }
}
/// C-ABI helper (win32 ipc): register an accepted named-pipe fd under handle
/// `h` so ReadFile/WriteFile/CloseHandle operate on it.
#[no_mangle]
/// C-ABI bridge for the advapi32 CreateProcessAsUserW/WithTokenW wrappers.
#[no_mangle]
pub extern "C" fn __windulator_create_process_w(app: *const u16, cmd: *const u16, inherit: i32, flags: u32, env: *mut c_void, cwd: *const u16, si: *mut c_void, pi: *mut u8) -> i32 {
    let a = if app.is_null() { None } else { Some(unsafe { wstr_to_string(app) }) };
    let c = if cmd.is_null() { None } else { Some(unsafe { wstr_to_string(cmd) }) };
    let d = if cwd.is_null() { None } else { Some(unsafe { wstr_to_string(cwd) }) };
    create_process_common(a, c, inherit, flags, env as *const u8, true, d, si as *const u8, pi)
}
#[no_mangle]
#[no_mangle]
/// P7: complete an OVERLAPPED ConnectNamedPipe when a client connects: set the
/// OVERLAPPED status/bytes/event and post a completion packet to the handle's
/// IOCP (EmbeddedBrowserWebView's host side uses overlapped ConnectNamedPipe).
#[no_mangle]
pub extern "C" fn __windulator_pipe_connected(h: u64, ov: *mut c_void, ok: i32) {
    if !ov.is_null() {
        unsafe { overlapped_complete_h(h, ov, 0, ok != 0); }
    } else {
        crate::iocp_post_for(h, 0, 0, if ok != 0 { 0 } else { 0xC000_0001 });
    }
}
#[no_mangle]
pub extern "C" fn __windulator_register_pipe(h: u64, fd: i32, inherit: i32, name: *const u8, name_len: u32) {
    files_m().lock().unwrap().insert(h, fd);
    register_handle(h, HandleKind::File, inherit != 0);
    let n = if name.is_null() { String::new() } else { core::str::from_utf8(unsafe { core::slice::from_raw_parts(name, name_len as usize) }).unwrap_or("").to_string() };
    if !n.is_empty() { PIPE_NAMES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())).lock().unwrap().insert(h, n); }
}
#[no_mangle]
pub extern "C" fn __windulator_set_pipe_name(h: u64, name: *const u8, name_len: u32) {
    let n = if name.is_null() { String::new() } else { core::str::from_utf8(unsafe { core::slice::from_raw_parts(name, name_len as usize) }).unwrap_or("").to_string() };
    if !n.is_empty() { pipe_names().lock().unwrap().insert(h, n); }
}
#[no_mangle]
pub extern "C" fn __windulator_register_file(h: u64, fd: i32) {
    files_m().lock().unwrap().insert(h, fd);
    register_handle(h, HandleKind::File, false);
}
/// C-ABI helper: close a registered file fd (pipe disconnect).
#[no_mangle]
pub extern "C" fn __windulator_close_fd(fd: i32) { unsafe { close(fd); } }
/// C-ABI helper for msvcp/concrt (std::thread): spawn a Win64 thread and
/// return its Win32 thread id (0 on failure).  The trampoline runs the Win64
/// start routine on a real thread with its own TEB.
#[no_mangle]
pub extern "C" fn __windulator_cpp_spawn(start: usize, param: usize) -> u32 {
    let mut tid: DWORD = 0;
    let h = k32_create_thread(core::ptr::null_mut(), 0, start, param as *mut c_void, 0, &mut tid);
    if h.is_null() { 0 } else { tid }
}
/// C-ABI helper: is the Win32 thread `tid` finished?  (std::thread::join polls.)
#[no_mangle]
pub extern "C" fn __windulator_cpp_thread_done(tid: u32) -> i32 {
    let reg = thread_reg().lock().unwrap();
    for (h, c) in reg.iter() {
        if c.tid.load(Ordering::SeqCst) == tid || (*h as u32 & 0xffffff) == tid {
            return c.finished.load(Ordering::SeqCst) as i32;
        }
    }
    1
}
/// C-ABI helper: exit the current thread with `code` (std::thread::join).
#[no_mangle]
pub extern "C" fn __windulator_cpp_exit_thread(code: u32) -> ! { exit_current_os_thread(code) }
extern "win64" fn k32_crt_thread_tramp(p: *mut c_void) -> DWORD {
    let a = unsafe { Box::from_raw(p as *mut CrtThreadArg) };
    let f: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(a.func) };
    let rc = f(a.arg);
    finish_current_thread();
    rc
}
#[no_mangle]
#[export_name = "beginthreadex_impl"]
pub extern "win64" fn k32_crt_beginthreadex(_sa: *mut c_void, stack: usize, start: usize, arg: *mut c_void, flags: DWORD, tid: *mut DWORD) -> usize {
    let a = Box::into_raw(Box::new(CrtThreadArg { func: start, arg }));
    let h = k32_create_thread(core::ptr::null_mut(), stack, k32_crt_thread_tramp as usize, a as *mut c_void, flags, tid);
    h as usize
}
#[no_mangle]
#[export_name = "endthreadex_impl"]
pub extern "win64" fn k32_crt_endthreadex(code: DWORD) -> ! {
    exit_current_os_thread(code)
}


// ---- Phase 2b: kernel32 file/process/console breadth ------------------------
fn mkdir_all(p: &str) -> bool {
    windulator_sys::fs::create_dir_all(kpath(p)).is_ok()
}
extern "win64" fn k32_create_directory_a(path: LPCSTR, _sa: *mut c_void) -> BOOL {
    if mkdir_all(&unsafe { cstr_to_string(path) }) { TRUE } else { set_last_error(2); FALSE }
}
extern "win64" fn k32_create_directory_w(path: LPCWSTR, _sa: *mut c_void) -> BOOL {
    let p = unsafe { wstr_to_string(path) };
    if p.is_empty() { return FALSE; }
    // P6.1: create the full chain (Windows callers like .NET's CreateDirectory
    // on a known-folder path expect the intermediate roots to exist; in the
    // synthetic zone layout they may not have been materialised yet).
    let hp = kpath(&p);
    if std::path::Path::new(&hp).is_dir() { set_last_error(183); return FALSE; }
    match windulator_sys::fs::create_dir_all(&hp) {
        Ok(_) => TRUE,
        Err(_) => { set_last_error(3); FALSE }
    }
}
extern "win64" fn k32_remove_directory_a(path: LPCSTR) -> BOOL {
    match windulator_sys::fs::remove_dir(kpath(&unsafe { cstr_to_string(path) })) { Ok(_) => TRUE, Err(_) => FALSE }
}
extern "win64" fn k32_delete_file_a(path: LPCSTR) -> BOOL {
    match windulator_sys::fs::remove_file(kpath(&unsafe { cstr_to_string(path) })) { Ok(_) => TRUE, Err(_) => { set_last_error(2); FALSE } }
}
extern "win64" fn k32_delete_file_w(path: LPCWSTR) -> BOOL {
    match windulator_sys::fs::remove_file(kpath(&unsafe { wstr_to_string(path) })) { Ok(_) => TRUE, Err(_) => { set_last_error(2); FALSE } }
}
extern "win64" fn k32_move_file_a(a: LPCSTR, b: LPCSTR) -> BOOL {
    match windulator_sys::fs::rename(kpath(&unsafe { cstr_to_string(a) }), kpath(&unsafe { cstr_to_string(b) })) { Ok(_) => TRUE, Err(_) => FALSE }
}
extern "win64" fn k32_move_file_w(a: LPCWSTR, b: LPCWSTR) -> BOOL {
    match windulator_sys::fs::rename(kpath(&unsafe { wstr_to_string(a) }), kpath(&unsafe { wstr_to_string(b) })) { Ok(_) => TRUE, Err(_) => FALSE }
}
fn fill_find_data_w(data: *mut u8, e: &(String, bool, u64)) {
    if data.is_null() { return; }
    unsafe {
        core::ptr::write_bytes(data, 0, 592);
        *(data as *mut u32) = if e.1 { 0x10 } else { 0x20 };
        *(data.add(28) as *mut u32) = (e.2 >> 32) as u32;
        *(data.add(32) as *mut u32) = e.2 as u32;
        let w: Vec<u16> = e.0.encode_utf16().collect();
        let n = w.len().min(259);
        core::ptr::copy_nonoverlapping(w.as_ptr(), data.add(44) as *mut u16, n);
    }
}
fn find_first_entries(spec: &str) -> Option<Vec<(String, bool, u64)>> {
    let spec = kpath(spec);
    let spec = spec.replace('\\', "/");
    let (dir, pat) = match spec.rfind('/') { Some(i) => (&spec[..i.max(1)], &spec[i + 1..]), None => (".", spec.as_str()) };
    let mut entries: Vec<(String, bool, u64)> = Vec::new();
    if let Ok(rd) = windulator_sys::fs::read_dir(if dir.is_empty() { "." } else { dir }) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !glob_match_simple(pat, &name) { continue; }
            let m = e.metadata().ok();
            entries.push((name, m.as_ref().map(|m| m.is_dir()).unwrap_or(false), m.map(|m| m.len()).unwrap_or(0)));
        }
    }
    if entries.is_empty() { None } else { Some(entries) }
}
extern "win64" fn k32_find_first_file_w(spec: LPCWSTR, data: *mut u8) -> HANDLE {
    let s = unsafe { wstr_to_string(spec) };
    if std::env::var_os("WINDULATOR_TRACE_FIND").is_some() { eprintln!("[find] first {:?}", s); }
    let Some(entries) = find_first_entries(&s) else {
        set_last_error(2);
        return INVALID_HANDLE_VALUE;
    };
    let mut st = find_state().lock().unwrap();
    st.push(Some((entries, 1)));
    let id = st.len() - 1;
    fill_find_data_w(data, &st[id].as_ref().unwrap().0[0]);
    (id + 0x3000) as HANDLE
}
extern "win64" fn k32_find_next_file_w(h: HANDLE, data: *mut u8) -> BOOL {
    let id = h as usize;
    let mut st = find_state().lock().unwrap();
    if id < 0x3000 || id - 0x3000 >= st.len() { set_last_error(18); return FALSE; }
    if let Some((entries, pos)) = st[id - 0x3000].as_mut() {
        if *pos >= entries.len() { set_last_error(18); return FALSE; }
        fill_find_data_w(data, &entries[*pos]);
        *pos += 1;
        return TRUE;
    }
    FALSE
}
fn file_attr_data(p: &str, data: *mut u8) -> BOOL {
    // WIN32_FILE_ATTRIBUTE_DATA (36 bytes): dwFileAttributes(4),
    // ftCreationTime(8)@4, ftLastAccessTime(8)@12, ftLastWriteTime(8)@20,
    // nFileSizeHigh(4)@28, nFileSizeLow(4)@32.
    //
    // P6.1: MSBuild's FileMatcher calls GetFileAttributesExW on a WILDCARD
    // path ("...\ImportAfter\*") to test whether the directory has matches;
    // real Windows returns the attributes of the first matching entry (a
    // directory's attributes when only dirs match), so a stat() of the literal
    // path fails and the wildcard import is dropped.  Implement the wildcard
    // case by enumerating.
    let host = kpath(p);
    if p.contains('*') || p.contains('?') {
        if let Some(entries) = find_first_entries(p) {
            if let Some((name, is_dir, size)) = entries.first() {
                unsafe {
                    for i in 0..36 { *data.add(i) = 0; }
                    *(data as *mut u32) = if *is_dir { 0x10 } else { 0x20 };
                    *(data.add(28) as *mut u32) = (*size >> 32) as u32;
                    *(data.add(32) as *mut u32) = *size as u32;
                    let _ = name;
                }
                return TRUE;
            }
        }
        set_last_error(2);
        return FALSE;
    }
    match windulator_sys::stat(&host) {
        Some(m) => unsafe {
            let ft = |secs: i64| ((secs as i64 + 11644473600i64) as u64).wrapping_mul(10_000_000);
            for i in 0..36 { *data.add(i) = 0; }
            *(data as *mut u32) = if m.is_dir() { 0x10 } else { 0x20 };
            *(data.add(4) as *mut u64) = ft(m.ctime);
            *(data.add(12) as *mut u64) = ft(m.atime);
            *(data.add(20) as *mut u64) = ft(m.mtime);
            let sz = m.len();
            *(data.add(28) as *mut u32) = (sz >> 32) as u32;
            *(data.add(32) as *mut u32) = sz as u32;
            TRUE
        },
        None => { set_last_error(2); FALSE }
    }
}
extern "win64" fn k32_get_file_attributes_ex_a(path: LPCSTR, _info: u32, data: *mut c_void) -> BOOL {
    if data.is_null() { return FALSE; }
    let p = unsafe { cstr_to_string(path) };
    file_attr_data(&p, data as *mut u8)
}
extern "win64" fn k32_get_file_attributes_ex_w(path: LPCWSTR, _info: u32, data: *mut c_void) -> BOOL {
    if data.is_null() { return FALSE; }
    let p = unsafe { wstr_to_string(path) };
    if std::env::var_os("WINDULATOR_TRACE_FIND").is_some() { eprintln!("[attr] ex {:?}", p); }
    file_attr_data(&p, data as *mut u8)
}

extern "win64" fn k32_get_file_size(h: HANDLE, hi: *mut u32) -> DWORD {
    if !hi.is_null() { unsafe { *hi = 0; } }
    if let Some(fd) = file_fd(h) {
        
        let cur = unsafe { lseek(fd, 0, 1) };
        let end = unsafe { lseek(fd, 0, 2) };
        unsafe { lseek(fd, cur, 0); }
        if end >= 0 {
            if !hi.is_null() { unsafe { *hi = ((end as u64) >> 32) as u32; } }
            return (end as u64 & 0xffff_ffff) as DWORD;
        }
    }
    0xffff_ffff
}
extern "win64" fn k32_get_file_size_ex(h: HANDLE, out: *mut u64) -> BOOL {
    if out.is_null() { return FALSE; }
    let mut hi = 0u32;
    let lo = k32_get_file_size(h, &mut hi as *mut u32);
    if lo == 0xffff_ffff && hi == 0xffff_ffff { return FALSE; }
    unsafe { *out = ((hi as u64) << 32) | lo as u64; }
    TRUE
}
extern "win64" fn k32_set_file_pointer(h: HANDLE, dist: i32, hi: *mut i32, method: DWORD) -> DWORD {
    let mut newpos = 0i64;
    let ok = k32_set_file_pointer_ex(h, dist as i64, &mut newpos as *mut i64, method);
    if ok == 0 { return 0xffff_ffff; }
    if !hi.is_null() { unsafe { *hi = (newpos >> 32) as i32; } }
    (newpos & 0xffff_ffff) as DWORD
}
extern "win64" fn k32_set_file_pointer_ex(h: HANDLE, dist: i64, newpos: *mut i64, method: DWORD) -> BOOL {
    if h.is_null() { set_last_error(ERROR_INVALID_HANDLE); return FALSE; }
    if let Some(fd) = file_fd(h) {
        let w = match method { 1 => 1, 2 => 2, _ => 0 };
        let r = unsafe { lseek(fd, dist, w) };
        if r < 0 {
            // Pipes/consoles are not seekable; report position 0 (like Windows
            // does for character devices) rather than failing the whole op.
            if !newpos.is_null() { unsafe { *newpos = 0; } }
            return TRUE;
        }
        if !newpos.is_null() { unsafe { *newpos = r; } }
        TRUE
    } else { set_last_error(ERROR_INVALID_HANDLE); FALSE }
}
extern "win64" fn k32_get_local_time(st: *mut SYSTEMTIME) { k32_get_system_time(st); }
extern "win64" fn k32_get_native_system_info(si: *mut u8) { k32_get_system_info(si); }
extern "win64" fn k32_get_startup_info_a(si: *mut u8) {
    if si.is_null() { return; }
    unsafe {
        for i in 0..104 { *si.add(i) = 0; }
        *(si as *mut u32) = 104;
        *(si.add(60) as *mut u32) = 0x100 | 0x1; // STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW
        *(si.add(64) as *mut u16) = 1;            // wShowWindow = SW_SHOWNORMAL
        *(si.add(80) as *mut u64) = STD_HANDLE_TAG + 0;
        *(si.add(88) as *mut u64) = STD_HANDLE_TAG + 1;
        *(si.add(96) as *mut u64) = STD_HANDLE_TAG + 2;
    }
}
pub fn import_inherited() { import_inherited_handles(); }
extern "win64" fn k32_get_startup_info_w(si: *mut u8) {
    if si.is_null() { return; }
    unsafe {
        for i in 0..104 { *si.add(i) = 0; }
        *(si as *mut u32) = 104;
        *(si.add(60) as *mut u32) = 0x100 | 0x1; // STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW
        *(si.add(64) as *mut u16) = 1;            // wShowWindow = SW_SHOWNORMAL
        *(si.add(80) as *mut u64) = STD_HANDLE_TAG + 0;
        *(si.add(88) as *mut u64) = STD_HANDLE_TAG + 1;
        *(si.add(96) as *mut u64) = STD_HANDLE_TAG + 2;
    }
}
extern "win64" fn k32_get_temp_path_a(size: DWORD, buf: LPSTR) -> DWORD {
    let p = std::env::temp_dir().to_string_lossy().into_owned() + "/";
    let b = p.as_bytes();
    if buf.is_null() || size as usize <= b.len() { return (b.len() + 1) as DWORD; }
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len()); *buf.add(b.len()) = 0; }
    b.len() as DWORD
}
extern "win64" fn k32_get_temp_file_name_a(path: LPCSTR, prefix: LPCSTR, unique: UINT, out: LPSTR) -> UINT {
    if out.is_null() { return 0; }
    let dir = if path.is_null() { String::new() } else { unsafe { cstr_to_string(path) } };
    let pre = if prefix.is_null() { "tmp".to_string() } else { unsafe { cstr_to_string(prefix) } };
    let pre = if pre.len() > 3 { pre[..3].to_string() } else { pre };
    let dir = if dir.is_empty() { std::env::temp_dir().to_string_lossy().into_owned() } else { dir };
    let mut n = unique;
    if n == 0 {
        static CTR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        n = (windulator_sys::process::id() as u32 & 0xffff) | (CTR.fetch_add(1, std::sync::atomic::Ordering::SeqCst) << 16);
    }
    let host_dir = kpath(&dir);
    let name = format!("{}{:04X}.TMP", pre, (n & 0xffff) as u16);
    let host = format!("{}/{}", host_dir.trim_end_matches('/'), name);
    let _ = windulator_sys::HostFile::create(&host);
    let full = format!("{}{}{}", dir.trim_end_matches(['\\', '/']), '\\', name);
    let b = full.as_bytes();
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len()); *out.add(b.len()) = 0; }
    n
}
static ATOMS: OnceLock<Mutex<Vec<(u16, String)>>> = OnceLock::new();
fn atoms() -> &'static Mutex<Vec<(u16, String)>> { ATOMS.get_or_init(|| Mutex::new(Vec::new())) }
extern "win64" fn k32_global_add_atom_a(s: LPCSTR) -> u16 {
    if s.is_null() { return 0; }
    let name = unsafe { cstr_to_string(s) };
    let mut g = atoms().lock().unwrap();
    if let Some((id, _)) = g.iter().find(|(_, n)| n.eq_ignore_ascii_case(&name)) { return *id; }
    let id = (g.len() as u16 + 0xc000).wrapping_add(1);
    g.push((id, name)); id
}
extern "win64" fn k32_global_add_atom_w(s: LPCWSTR) -> u16 {
    if s.is_null() { return 0; }
    let name = unsafe { wstr_to_string(s) };
    let b = name.into_bytes();
    k32_global_add_atom_a(b.as_ptr())
}
extern "win64" fn k32_global_find_atom_a(s: LPCSTR) -> u16 {
    if s.is_null() { return 0; }
    let name = unsafe { cstr_to_string(s) };
    atoms().lock().unwrap().iter().find(|(_, n)| n.eq_ignore_ascii_case(&name)).map(|(id, _)| *id).unwrap_or(0)
}
extern "win64" fn k32_global_delete_atom(a: u16) -> u16 {
    let mut g = atoms().lock().unwrap();
    if let Some(i) = g.iter().position(|(id, _)| *id == a) { g.remove(i); 0 } else { a }
}
extern "win64" fn k32_global_get_atom_name_a(a: u16, buf: LPSTR, n: i32) -> u32 {
    let g = atoms().lock().unwrap();
    let Some((_, name)) = g.iter().find(|(id, _)| *id == a) else { set_last_error(1411); return 0; };
    if buf.is_null() || n <= 0 { return 0; }
    let b = name.as_bytes();
    if b.len() + 1 > n as usize { set_last_error(122); return 0; }
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len()); *buf.add(b.len()) = 0; }
    b.len() as u32
}
/// P1: SearchPathW(lpPath, lpFileName, lpExtension, nBufferLength, lpBuffer, lpFilePart)
/// Search the given path list (or the exe dir + cwd + PATH) for a file,
/// trying the name as-is and with lpExtension appended (MSVC cl.exe uses
/// SearchPathW(NULL, L"c1", L".dll", ...) to locate c1.dll).
extern "win64" fn k32_search_path_w(path: LPCWSTR, file: LPCWSTR, ext: LPCWSTR, buflen: DWORD, buf: LPWSTR, filepart: *mut *mut u16) -> DWORD {
    let f = if file.is_null() { String::new() } else { unsafe { wstr_to_string(file) } };
    if f.is_empty() { set_last_error(87); return 0; }
    let e = if ext.is_null() { String::new() } else { unsafe { wstr_to_string(ext) } };
    let mut dirs: Vec<String> = Vec::new();
    if !path.is_null() {
        let p = unsafe { wstr_to_string(path) };
        for d in p.split(';') { if !d.is_empty() { dirs.push(d.to_string()); } }
    } else {
        // exe directory
        if let Ok(exe) = std::env::current_exe() {
            if let Some(d) = exe.parent() { dirs.push(windows_presented_path(&d.to_string_lossy()).unwrap_or_else(|| d.to_string_lossy().into_owned())); }
        }
        if let Ok(cwd) = std::env::current_dir() { dirs.push(windows_presented_path(&cwd.to_string_lossy()).unwrap_or_else(|| cwd.to_string_lossy().into_owned())); }
        if let Ok(p) = std::env::var("PATH") { for d in p.split(':') { if !d.is_empty() { dirs.push(d.to_string()); } } }
    }
    // Windows semantics (Wine file.c): try the name as-is, then append
    // lpExtension when it is non-NULL.  A NULL lpExtension appends nothing
    // (cl.exe calls SearchPathW(NULL, L"c1", NULL) to probe for a plain "c1"
    // file and relies on it not being found before loading c1.dll).
    let mut cands: Vec<String> = vec![f.clone()];
    if !e.is_empty() && !f.to_ascii_lowercase().ends_with(&e.to_ascii_lowercase()) {
        cands.push(format!("{f}{e}"));
    }
    for d in &dirs {
        let d = d.trim_end_matches(['\\', '/']);
        for c in &cands {
            let full = format!("{d}\\{c}");
            let hp = windulator_msvcrt::win_path(&full);
            if std::path::Path::new(&hp).is_file() {
                let w: Vec<u16> = full.encode_utf16().collect();
                if buf.is_null() || (buflen as usize) <= w.len() { return (w.len() + 1) as DWORD; }
                unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
                if !filepart.is_null() {
                    let base = full.rfind(['\\', '/']).map(|i| i + 1).unwrap_or(0);
                    unsafe { *filepart = buf.add(base); }
                }
                return w.len() as DWORD;
            }
        }
    }
    set_last_error(2);
    0
}
extern "win64" fn k32_get_temp_path_w(size: DWORD, buf: LPWSTR) -> DWORD {
    let p = std::env::temp_dir().to_string_lossy().into_owned() + "/";
    let w: Vec<u16> = p.encode_utf16().collect();
    if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as DWORD; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    w.len() as DWORD
}
extern "win64" fn k32_get_version_ex_w(info: *mut u8) -> BOOL {
    if info.is_null() { return FALSE; }
    unsafe {
        *(info.add(4) as *mut u32) = 6;    // GetVersionEx without a supportedOS manifest lies: 6.2.9200
        *(info.add(8) as *mut u32) = 2;
        *(info.add(12) as *mut u32) = 9200;
        *(info.add(16) as *mut u32) = 2;
    }
    TRUE
}
extern "win64" fn k32_lock_file_ex(_h: HANDLE, _f: DWORD, _r: DWORD, _lo: DWORD, _hi: DWORD, _ov: *mut c_void) -> BOOL { TRUE }
extern "win64" fn k32_unlock_file_ex(_h: HANDLE, _r: DWORD, _lo: DWORD, _hi: DWORD, _ov: *mut c_void) -> BOOL { TRUE }
extern "win64" fn k32_flush_file_buffers(h: HANDLE) -> BOOL {
    if let Some(fd) = file_fd(h) {  let _ = unsafe { fsync(fd) }; }
    TRUE
}
extern "win64" fn k32_set_end_of_file(h: HANDLE) -> BOOL {
    if let Some(fd) = file_fd(h) {
        
        let pos = unsafe { lseek(fd, 0, 1) };
        if pos < 0 { return FALSE; }
        return if unsafe { ftruncate(fd, pos) } == 0 { TRUE } else { FALSE };
    }
    FALSE
}
extern "win64" fn k32_get_file_information_by_handle_ex(h: HANDLE, cls: i32, info: *mut c_void, len: DWORD) -> BOOL {
    if info.is_null() { return FALSE; }
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        eprintln!("[gfi] pid={} h={:#x} cls={} len={} in_files={} fd={:?}", windulator_sys::process::id(), h as u64, cls, len, files_m().lock().unwrap().contains_key(&(h as u64)), file_fd(h));
    }
    if let Some(name) = pipe_names().lock().unwrap().get(&(h as u64)).cloned() {
        let p = info as *mut u8;
        match cls {
            0 => { if len < 40 { set_last_error(122); return FALSE; } unsafe { core::ptr::write_bytes(p, 0, 40); } }
            1 => { if len < 24 { set_last_error(122); return FALSE; } unsafe { core::ptr::write_bytes(p, 0, 24); } }
            2 => {
                // FILE_NAME_INFO: FileNameLength (bytes) + L"\<pipe-name>"
                let w: Vec<u16> = format!("\\{name}").encode_utf16().collect();
                let bytes = w.len() * 2;
                if (len as usize) < 4 + bytes { set_last_error(122); return FALSE; }
                unsafe { *(p as *mut u32) = bytes as u32; core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p.add(4), bytes); }
            }
            5 | 9 => { if len < 8 { set_last_error(122); return FALSE; } unsafe { *(p as *mut u32) = 0; *(p.add(4) as *mut u32) = 0; } }
            _ => { set_last_error(87); return FALSE; }
        }
        return TRUE;
    }
    let Some(fd) = file_fd(h) else {
        set_last_error(6); return FALSE;
    };
    
    let mut st = [0u8; 144];
    if unsafe { fstat(fd, st.as_mut_ptr()) } != 0 { set_last_error(6); return FALSE; }
    let u64_at = |o: usize| -> u64 { u64::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3], st[o+4], st[o+5], st[o+6], st[o+7]]) };
    let u32_at = |o: usize| -> u32 { u32::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3]]) };
    let mode = u32_at(24);
    let is_dir = (mode & 0o170000) == 0o040000;
    let size = u64_at(48);
    let p = info as *mut u8;
    match cls {
        0 => { // FileBasicInfo (40 bytes): times + attrs
            if len < 40 { return FALSE; }
            unsafe {
                core::ptr::write_bytes(p, 0, 40);
                let ft = |secs: i64| ((secs + 11644473600) as u64).wrapping_mul(10_000_000);
                *(p.add(0) as *mut i64) = ft(u64_at(72) as i64) as i64;
                *(p.add(8) as *mut i64) = ft(u64_at(80) as i64) as i64;
                *(p.add(16) as *mut i64) = ft(u64_at(88) as i64) as i64;
                *(p.add(24) as *mut i64) = ft(u64_at(88) as i64) as i64;
                *(p.add(32) as *mut u32) = if is_dir { 0x10 } else { 0x20 };
            }
            TRUE
        }
        1 => { // FileStandardInfo (24 bytes): AllocationSize, EndOfFile, NumberOfLinks, DeletePending, Directory
            if len < 24 { return FALSE; }
            unsafe {
                core::ptr::write_bytes(p, 0, 24);
                let alloc = (size + 4095) & !4095;
                *(p as *mut i64) = alloc as i64;
                *(p.add(8) as *mut i64) = size as i64;
                *(p.add(16) as *mut u32) = u32_at(20); // st_nlink
                *(p.add(20) as *mut u8) = 0;
                *(p.add(21) as *mut u8) = if is_dir { 1 } else { 0 };
            }
            TRUE
        }
        5 => { // FileAttributeTagInfo (8 bytes): FileAttributes + ReparseTag
            if len < 8 { return FALSE; }
            unsafe {
                *(p as *mut u32) = if is_dir { 0x10 } else { 0x20 };
                *(p.add(4) as *mut u32) = 0;
            }
            TRUE
        }
        2 => { // FileNameInfo: FileNameLength (bytes) + UTF-16 name
            let mut bufw = [0u16; 512];
            let n = __windulator_file_final_path_w(h, bufw.as_mut_ptr(), 512);
            let bytes = (n * 2) as usize;
            if (len as usize) < 4 + bytes { set_last_error(122); return FALSE; }
            unsafe { *(p as *mut u32) = bytes as u32; core::ptr::copy_nonoverlapping(bufw.as_ptr() as *const u8, p.add(4), bytes); }
            TRUE
        }
        6 => { // FileEndOfFileInfo (8 bytes)
            if len < 8 { return FALSE; }
            unsafe { *(p as *mut i64) = size as i64; }
            TRUE
        }
        9 => { // FileAttributeTagInfo
            if len < 8 { return FALSE; }
            unsafe { *(p as *mut u32) = if is_dir { 0x10 } else { 0x20 }; *(p.add(4) as *mut u32) = 0; }
            TRUE
        }
        14 => { // FilePositionInfo
            if len < 8 { return FALSE; }
            
            let cur = unsafe { lseek(fd, 0, 1) };
            unsafe { *(p as *mut i64) = cur; }
            TRUE
        }
        18 => { // FileIdInfo (24 bytes): VolumeSerialNumber(8), FileId(16)
            if len < 24 { return FALSE; }
            unsafe {
                core::ptr::write_bytes(p, 0, 24);
                *(p as *mut u64) = 0x5749_4e44_0000_0001;
                *(p.add(8) as *mut u64) = u64_at(8); // st_ino (low)
                *(p.add(16) as *mut u64) = u64_at(0); // st_dev
            }
            TRUE
        }
        _ => { set_last_error(87); FALSE }
    }
}
fn create_semaphore_common(sa: *mut c_void, init: i32, max: i32, name: Option<String>) -> HANDLE {
    if init < 0 || max <= 0 || init > max {
        set_last_error(87);
        return core::ptr::null_mut();
    }
    if let Some(n) = &name {
        if let Some(&h) = named_events_m().lock().unwrap().get(n) { return h as HANDLE; }
    }
    let h = new_sync(6);
    if unsafe { sa_inherit(sa) } { set_handle_inherit(h as u64, true); }
    sync_sems().lock().unwrap().insert(h as u64, (init, max));
    if let Some(n) = name { named_events_m().lock().unwrap().insert(n, h as u64); }
    h
}
extern "win64" fn k32_create_semaphore_a(sa: *mut c_void, init: i32, max: i32, name: LPCSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { cstr_to_string(name) }) };
    create_semaphore_common(sa, init, max, n)
}
extern "win64" fn k32_create_semaphore_w(sa: *mut c_void, init: i32, max: i32, name: LPCWSTR) -> HANDLE {
    let n = if name.is_null() { None } else { Some(unsafe { wstr_to_string(name) }) };
    create_semaphore_common(sa, init, max, n)
}
extern "win64" fn k32_create_semaphore_ex_w(sa: *mut c_void, init: i32, max: i32, name: LPCWSTR, _flags: u32, _access: u32) -> HANDLE {
    k32_create_semaphore_w(sa, init, max, name)
}
extern "win64" fn k32_release_semaphore(h: HANDLE, n: i32, prev: *mut i32) -> BOOL {
    if n <= 0 { set_last_error(87); return FALSE; }
    let mut g = sync_sems().lock().unwrap();
    let Some(&(cur, max)) = g.get(&(h as u64)) else { set_last_error(6); return FALSE; };
    if cur + n > max {
        set_last_error(298); // ERROR_TOO_MANY_POSTS
        return FALSE;
    }
    if !prev.is_null() { unsafe { *prev = cur; } }
    g.insert(h as u64, (cur + n, max));
    drop(g);
    notify_waiters();
    TRUE
}
extern "win64" fn k32_write_console_a(_h: HANDLE, buf: *const u8, len: DWORD, written: *mut DWORD, _res: *mut c_void) -> BOOL {
    if buf.is_null() { return FALSE; }
    let data = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    write_console_bytes(data);
    if !written.is_null() { unsafe { *written = len; } }
    TRUE
}
/// P6.1: Windows reserves "=X:" environment variables for the per-drive
/// current directory.  ucrt's _wchdir sets "=C:" via SetEnvironmentVariableW
/// after a successful SetCurrentDirectoryW and treats a failure as EINVAL;
/// Rust's std::env rejects names containing '=', so keep those in a side map.
static DRIVE_CWD: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = std::sync::OnceLock::new();
fn drive_cwd() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    DRIVE_CWD.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}
extern "win64" fn k32_set_environment_variable_w(n: LPCWSTR, v: LPCWSTR) -> BOOL {
    if n.is_null() { set_last_error(87); return FALSE; }
    let name = unsafe { wstr_to_string(n) };
    if name.is_empty() || name.contains('=') {
        // Allow the reserved "=<drive>:" per-drive current directory variables.
        if name.len() == 3 && name.starts_with('=') && name.as_bytes()[2] == b':' {
            if v.is_null() { drive_cwd().lock().unwrap().remove(&name); return TRUE; }
            let val = unsafe { wstr_to_string(v) };
            drive_cwd().lock().unwrap().insert(name, val);
            return TRUE;
        }
        set_last_error(87); return FALSE;
    }
    if v.is_null() {
        std::env::remove_var(&name);
        return TRUE;
    }
    let val = unsafe { wstr_to_string(v) };
    std::env::set_var(&name, &val);
    TRUE
}


extern "win64" fn k32_get_cp_info(cp: UINT, info: *mut u8) -> BOOL {
    if info.is_null() { return FALSE; }
    unsafe {
        for i in 0..20 { *info.add(i) = 0; }
        *(info as *mut u32) = if cp == 65001 { 4 } else { 1 };
    }
    TRUE
}
extern "win64" fn k32_get_process_affinity_mask(_h: HANDLE, proc: *mut usize, sys: *mut usize) -> BOOL {
    let n = host_processor_count();
    let mask: usize = if n >= 64 { !0usize } else { (1usize << n) - 1 };
    if !proc.is_null() { unsafe { *proc = mask; } }
    if !sys.is_null() { unsafe { *sys = mask; } }
    TRUE
}
extern "win64" fn k32_set_process_affinity_mask(_h: HANDLE, _mask: usize) -> BOOL { TRUE }
thread_local! {
    static THREAD_PRIORITY: Cell<i32> = const { Cell::new(0) };
}
extern "win64" fn k32_get_thread_priority(_h: HANDLE) -> i32 {
    THREAD_PRIORITY.with(|c| c.get())
}
extern "win64" fn k32_set_thread_priority(h: HANDLE, p: i32) -> BOOL {
    // Validate the priority class range [-15, 15] (THREAD_PRIORITY_IDLE..TIME_CRITICAL).
    if p < -15 || p > 15 { set_last_error(87); return FALSE; }
    let _ = h;
    THREAD_PRIORITY.with(|c| c.set(p));
    TRUE
}
extern "win64" fn k32_suspend_thread(h: HANDLE) -> DWORD {
    let v = h as u64;
    let ctl = if v == PSEUDO_CURRENT_THREAD { ensure_current_thread_ctl().0 } else { match thread_ctl(v) { Some(c) => c, None => { set_last_error(6); return 0xffff_ffff; } } };
    if ctl.finished.load(Ordering::SeqCst) { set_last_error(6); return 0xffff_ffff; }
    let r = windulator_win32::threads::suspend(&ctl);
    if std::env::var_os("WINDULATOR_THREAD_DEBUG").is_some() { eprintln!("[k32] SuspendThread h={:#x} tid={} -> {} has_ctx={}", v, ctl.tid.load(Ordering::SeqCst), r, ctl.has_ctx.load(Ordering::SeqCst)); }
    r
}
extern "win64" fn k32_resume_thread(h: HANDLE) -> DWORD {
    let v = h as u64;
    let ctl = if v == PSEUDO_CURRENT_THREAD { ensure_current_thread_ctl().0 } else { match thread_ctl(v) { Some(c) => c, None => { set_last_error(6); return 0xffff_ffff; } } };
    windulator_win32::threads::resume(&ctl)
}
extern "win64" fn k32_get_thread_context_impl(h: HANDLE, ctx: *mut c_void) -> BOOL {
    if ctx.is_null() { set_last_error(87); return FALSE; }
    let v = h as u64;
    let ctl = if v == PSEUDO_CURRENT_THREAD { ensure_current_thread_ctl().0 } else { match thread_ctl(v) { Some(c) => c, None => { set_last_error(6); return FALSE; } } };
    if ctl.finished.load(Ordering::SeqCst) { set_last_error(6); return FALSE; }
    // CoreCLR may query a cooperative thread that is not OS-suspended; request
    // an on-demand capture so its stack roots are walked.  For a thread that
    // is already suspended, copy_ctx returns the captured context directly.
    windulator_win32::threads::capture_now(&ctl);
    let ok = windulator_win32::threads::copy_ctx(&ctl, ctx);
    if std::env::var_os("WINDULATOR_THREAD_DEBUG").is_some() { eprintln!("[k32] GetThreadContext h={:#x} tid={} -> {}", v, ctl.tid.load(Ordering::SeqCst), ok); }
    if ok { TRUE } else { set_last_error(5); FALSE }
}
extern "win64" fn k32_set_thread_context(h: HANDLE, ctx: *const c_void) -> BOOL {
    if ctx.is_null() { set_last_error(87); return FALSE; }
    let v = h as u64;
    let ctl = if v == PSEUDO_CURRENT_THREAD { ensure_current_thread_ctl().0 } else { match thread_ctl(v) { Some(c) => c, None => { set_last_error(6); return FALSE; } } };
    if windulator_win32::threads::set_ctx(&ctl, ctx) { TRUE } else { set_last_error(5); FALSE }
}


// ---- console / process / volume / console-info breadth (phase 3) -------------
extern "win64" fn k32_are_file_apis_ansi() -> BOOL { TRUE }
/// P6.1: GetACP must return a real ANSI code page (Windows returns 1252 on
/// en-US without a UTF-8 manifest).  Returning 0 makes tools (CMake's
/// ConsoleBuf) pass codepage 0 to WideCharToMultiByte, which fails and leaves
/// std::cout in a bad state (observed as cmake --version looping).
extern "win64" fn k32_get_acp() -> UINT { 1252 }
extern "win64" fn k32_get_console_cp() -> UINT { 0 /* OEM CP */ }
extern "win64" fn k32_get_console_output_cp() -> UINT { 0 }
extern "win64" fn k32_get_console_window() -> HWND { 0 as HWND }
extern "win64" fn k32_get_console_title_a(buf: LPSTR, size: DWORD) -> DWORD {
    if buf.is_null() || size == 0 { return 0; }
    let s = b"windulator";
    let n = s.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as DWORD
}
extern "win64" fn k32_create_console_screen_buffer(_access: DWORD, _share: DWORD, sa: *mut c_void, _flags: DWORD, _reserved: *mut c_void) -> HANDLE {
    let h = 0x101 as HANDLE;
    if unsafe { sa_inherit(sa) } { set_handle_inherit(h as u64, true); }
    h
}
extern "win64" fn k32_set_error_mode(_mode: UINT) -> UINT { 0 }
extern "win64" fn k32_generate_console_ctrl_event(_ev: DWORD, _group: DWORD) -> BOOL { TRUE }
extern "win64" fn k32_fill_console_output_character(_h: HANDLE, _ch: u16, _len: DWORD, _cell: *mut u32, _written: *mut DWORD) -> BOOL { TRUE }
extern "win64" fn k32_fill_console_output_attribute(_h: HANDLE, _attr: u16, _len: DWORD, _cell: *mut u32, _written: *mut DWORD) -> BOOL { TRUE }
extern "win64" fn k32_create_pipe(read: *mut HANDLE, write: *mut HANDLE, sa: *mut c_void, _size: DWORD) -> BOOL {
    // Host pipe via libc pipe(2).
    
    let mut fds = [0i32; 2];
    if unsafe { pipe(fds.as_mut_ptr()) } != 0 { set_last_error(8); return FALSE; }
    let inh = unsafe { sa_inherit(sa) };
    unsafe {
        {
            let mut fg = files_m().lock().unwrap();
            let rh = FILE_HANDLE_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let wh = FILE_HANDLE_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            fg.insert(rh, fds[0]); fg.insert(wh, fds[1]);
            register_handle(rh, HandleKind::File, inh);
            register_handle(wh, HandleKind::File, inh);
            if !read.is_null() { *read = rh as HANDLE; }
            if !write.is_null() { *write = wh as HANDLE; }
        }
    }
    TRUE
}
extern "win64" fn k32_create_named_pipe_a(_name: LPCSTR, _mode: DWORD, _pmode: DWORD, _max: DWORD, _out: DWORD, _in: DWORD, _timeout: DWORD, _sa: *mut c_void) -> HANDLE { new_sync(7) }
fn disk_free_space(path: Option<&str>, avail: *mut u64, total: *mut u64, free: *mut u64) -> BOOL {
    
    let p = path.unwrap_or(".");
    let c = std::ffi::CString::new(kpath(p)).unwrap_or_default();
    let mut st = [0u8; 256];
    let OK = if unsafe { statvfs(c.as_ptr(), st.as_mut_ptr()) } == 0 {
        // Linux x86_64 struct statvfs: f_bsize@0, f_frsize@8, f_blocks@16,
        // f_bfree@24, f_bavail@32 (all unsigned long / u64).
        let rd = |o: usize| u64::from_le_bytes([st[o],st[o+1],st[o+2],st[o+3],st[o+4],st[o+5],st[o+6],st[o+7]]);
        let frsize = rd(8);
        let blocks = rd(16); let bfree = rd(24); let bavail = rd(32);
        if !total.is_null() { unsafe { *total = blocks.saturating_mul(frsize); } }
        if !free.is_null() { unsafe { *free = bfree.saturating_mul(frsize); } }
        if !avail.is_null() { unsafe { *avail = bavail.saturating_mul(frsize); } }
        TRUE
    } else { set_last_error(2); FALSE };
    OK
}
extern "win64" fn k32_get_disk_free_space_ex_a(path: LPCSTR, avail: *mut u64, total: *mut u64, free: *mut u64) -> BOOL {
    let p = if path.is_null() { None } else { Some(unsafe { cstr_to_string(path) }) };
    disk_free_space(p.as_deref(), avail, total, free)
}
extern "win64" fn k32_get_disk_free_space_ex_w(path: LPCWSTR, avail: *mut u64, total: *mut u64, free: *mut u64) -> BOOL {
    let p = if path.is_null() { None } else { Some(unsafe { wstr_to_string(path) }) };
    disk_free_space(p.as_deref(), avail, total, free)
}
extern "win64" fn k32_get_drive_type_a(_root: LPCSTR) -> UINT { 3 /* DRIVE_FIXED */ }
extern "win64" fn k32_get_compressed_file_size_a(_path: LPCSTR, hi: *mut DWORD) -> DWORD { if !hi.is_null() { unsafe { *hi = 0; } } 0 }
extern "win64" fn k32_find_first_volume_a(_buf: LPSTR, size: DWORD) -> HANDLE {
    if _buf.is_null() || size < 8 { return 0xffffffffu64 as HANDLE; }
    let s = b"C:\\\0";
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), _buf, 5); }
    0x4444 as HANDLE
}
extern "win64" fn k32_find_first_volume_w(_buf: LPWSTR, size: DWORD) -> HANDLE {
    if _buf.is_null() || size < 8 { return 0xffffffffu64 as HANDLE; }
    let s: [u16; 4] = [b'C' as u16, b':' as u16, 92, 0];
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), _buf, 4); }
    0x4444 as HANDLE
}
extern "win64" fn k32_find_next_volume_a(_h: HANDLE, _buf: LPSTR, _size: DWORD) -> BOOL { set_last_error(18); FALSE }
extern "win64" fn k32_find_next_volume_w(_h: HANDLE, _buf: LPWSTR, _size: DWORD) -> BOOL { set_last_error(18); FALSE }
extern "win64" fn k32_find_volume_close(_h: HANDLE) -> BOOL { TRUE }
// ---- M7: object manager (process table) + real CreateProcess ---------------
//
// Win32 HANDLEs are opaque process-wide values.  File/pipe handles live in
// `FILES` (fd + 0x10000); sync objects in `SYNC_*`; processes live here.
// Each spawned process is a real host child (`windulator-rt <exe> [args...]`)
// with inherited/redirected std handles, an optional environment block and
// working directory.  Wait/GetExitCodeProcess observe the host child.
struct ProcEntry {
    child: windulator_sys::process::Child,
    pid: u32,
    exited: bool,
    exit_code: Option<u32>,
    close_count: u32,
}
struct ProcTable {
    by_handle: HashMap<u64, ProcEntry>,
    by_pid: HashMap<u32, u64>,
    /// P6.1: alias handles (thread handle from PROCESS_INFORMATION, or
    /// DuplicateHandle of a process handle) -> the owning process handle id.
    /// Closing an alias must not invalidate the process handle, and
    /// GetExitCodeProcess on any alias must still observe the child.
    aliases: HashMap<u64, u64>,
    next_handle: u64,
}
static PROCS: std::sync::OnceLock<std::sync::Mutex<ProcTable>> = std::sync::OnceLock::new();
fn procs() -> &'static std::sync::Mutex<ProcTable> {
    PROCS.get_or_init(|| std::sync::Mutex::new(ProcTable { by_handle: HashMap::new(), by_pid: HashMap::new(), aliases: HashMap::new(), next_handle: 0x50000 }))
}
fn proc_handle_pid(h: u64) -> Option<u32> {
    if h == SELF_PROC_HANDLE { return Some(windulator_sys::process::id()); }
    let g = procs().lock().ok()?;
    let key = g.aliases.get(&h).copied().unwrap_or(h);
    g.by_handle.get(&key).map(|p| p.pid)
}
/// Resolve a process handle (or alias) to the owning handle id.
fn proc_main_handle(h: u64) -> u64 {
    if let Ok(g) = procs().lock() { if let Some(&m) = g.aliases.get(&h) { return m; } }
    h
}
fn proc_handle_for_pid(pid: u32) -> Option<u64> {
    procs().lock().ok()?.by_pid.get(&pid).copied()
}
/// Poll a process handle: returns true when the process has exited (and caches
/// its exit code).  Non-process handles return false.
fn proc_poll(h: u64) -> bool {
    let h = proc_main_handle(h);
    let mut g = match procs().lock() { Ok(g) => g, Err(_) => return false };
    let mut remove_pid: Option<u32> = None;
    {
        let Some(pe) = g.by_handle.get_mut(&h) else { return false; };
        if !pe.exited {
            match pe.child.try_wait() {
                Ok(Some(st)) => {
                    pe.exited = true;
                    pe.exit_code = Some(st.code().unwrap_or(0) as u32);
                    remove_pid = Some(pe.pid);
                }
                Ok(None) => return false,
                Err(_) => { pe.exited = true; pe.exit_code = Some(0xffff_ffff); }
            }
        }
    }
    let _ = remove_pid;
    true
}
fn proc_exit_code(h: u64) -> Option<u32> {
    let h = proc_main_handle(h);
    proc_poll(h);
    let g = procs().lock().ok()?;
    g.by_handle.get(&h).and_then(|p| if p.exited { Some(p.exit_code.unwrap_or(0)) } else { None })
}

/// Parse a Windows command line into argv (whitespace separated, double quotes
/// group, backslash-escaped quotes minimal).
fn split_cmdline(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut has = false;
    let mut it = cmd.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => { in_q = !in_q; has = true; }
            '\\' if it.peek() == Some(&'"') => { it.next(); cur.push('"'); has = true; }
            c if c.is_whitespace() && !in_q => {
                if has { out.push(core::mem::take(&mut cur)); has = false; }
            }
            c => { cur.push(c); has = true; }
        }
    }
    if has { out.push(cur); }
    out
}

/// Locate the windulator runner binary (the current executable, or
/// `$WINDULATOR_RT`).
fn runner_exe() -> String {
    if let Ok(p) = std::env::var("WINDULATOR_RT") { if !p.is_empty() { return p; } }
    match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(_) => "windulator-rt".into(),
    }
}

/// Resolve a Windows executable path to a host path: absolute (drive or
/// slash), relative to the current directory, or searched in
/// `$WINDULATOR_LIBPATH` and `$PATH`.
fn resolve_exe_host(app: &str) -> Option<String> {
    let p = kpath(app);
    if std::path::Path::new(&p).is_file() { return Some(p); }
    let mut dirs: Vec<String> = Vec::new();
    if let Ok(lp) = std::env::var("WINDULATOR_LIBPATH") { dirs.extend(lp.split(':').filter(|s| !s.is_empty()).map(|s| s.to_string())); }
    if let Ok(path) = std::env::var("PATH") { dirs.extend(path.split(':').filter(|s| !s.is_empty()).map(|s| s.to_string())); }
    for d in dirs {
        let c = format!("{d}/{p}");
        if std::path::Path::new(&c).is_file() { return Some(c); }
    }
    None
}

/// Read a UTF-16 environment block (`K=V\0...\0\0`) into (key, value) pairs.
unsafe fn read_env_block_w(p: *const u16) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if p.is_null() { return out; }
    let mut i = 0usize;
    loop {
        let start = p.add(i);
        if *start == 0 { break; }
        let mut n = 0usize;
        while *start.add(n) != 0 { n += 1; }
        let s = String::from_utf16_lossy(core::slice::from_raw_parts(start, n));
        if let Some((k, v)) = s.split_once('=') { out.push((k.to_string(), v.to_string())); }
        i += n + 1;
        if i > 65536 { break; }
    }
    out
}
unsafe fn read_env_block_a(p: *const u8) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if p.is_null() { return out; }
    let mut i = 0usize;
    loop {
        let start = p.add(i);
        if *start == 0 { break; }
        let mut n = 0usize;
        while *start.add(n) != 0 { n += 1; }
        let s = String::from_utf8_lossy(core::slice::from_raw_parts(start, n)).into_owned();
        if let Some((k, v)) = s.split_once('=') { out.push((k.to_string(), v.to_string())); }
        i += n + 1;
        if i > 65536 { break; }
    }
    out
}

/// STARTUPINFOW x64 offsets: dwFlags@60, hStdInput@80, hStdOutput@88, hStdError@96.
const STARTF_USESTDHANDLES: u32 = 0x100;
fn startup_std_handles(si: *const u8) -> (Option<i32>, Option<i32>, Option<i32>) {
    if si.is_null() { return (None, None, None); }
    let flags = unsafe { *(si.add(60) as *const u32) };
    if flags & STARTF_USESTDHANDLES == 0 { return (None, None, None); }
    let hin = unsafe { *(si.add(80) as *const u64) };
    let hout = unsafe { *(si.add(88) as *const u64) };
    let herr = unsafe { *(si.add(96) as *const u64) };
    (file_fd(hin as HANDLE), file_fd(hout as HANDLE), file_fd(herr as HANDLE))
}

/// Shared CreateProcess implementation.  `env` is either null (inherit) or a
/// pointer to a KEY=VALUE\0...\0\0 block; `wide_env` selects UTF-16.
fn create_process_common(
    app: Option<String>, cmdline: Option<String>, inherit: BOOL, flags: DWORD,
    env: *const u8, wide_env: bool, cwd: Option<String>, si: *const u8, pi: *mut u8,
) -> BOOL {
    if pi.is_null() { set_last_error(87); return FALSE; }
    unsafe { for i in 0..24 { *pi.add(i) = 0; } }
    let line = cmdline.unwrap_or_default();
    let argv = split_cmdline(&line);
    let exe_arg = match app {
        Some(a) if !a.is_empty() => a,
        _ => match argv.first() { Some(a) => a.clone(), None => { set_last_error(87); return FALSE; } },
    };
    let exe_host = match resolve_exe_host(&exe_arg) {
        Some(p) => p,
        None => { set_last_error(2); return FALSE; }
    };
    // Windows refuses to CreateProcess a DLL image (ERROR_BAD_EXE_FORMAT,
    // 193).  MSVC's cl.exe probes for the compiler back-end with
    // CreateProcessW("...\\c1.dll", "c1") and relies on that failure to fall
    // back to LoadLibrary("c1.dll") + GetProcAddress("InvokeCompilerPassW");
    // actually "running" the DLL made the probe look like a failed compiler.
    if let Ok(f) = windulator_sys::fs::read(&exe_host) {
        if f.len() > 0x40 {
            let e_lfanew = u32::from_le_bytes([f[0x3c], f[0x3d], f[0x3e], f[0x3f]]) as usize;
            if e_lfanew + 24 <= f.len() && &f[e_lfanew..e_lfanew + 4] == b"PE\0\0" {
                let chars = u16::from_le_bytes([f[e_lfanew + 22], f[e_lfanew + 23]]);
                if chars & 0x2000 != 0 {
                    set_last_error(193 /* ERROR_BAD_EXE_FORMAT */);
                    return FALSE;
                }
            }
        }
    }
    let child_args: Vec<String> = argv.iter().skip(1).cloned().collect();
    let rt = runner_exe();
    let mut cmd = windulator_sys::process::Command::new(&rt);
    cmd.arg(&exe_host);
    for a in &child_args { cmd.arg(a); }
    // Environment block.
    if !env.is_null() {
        let vars = if wide_env { unsafe { read_env_block_w(env as *const u16) } } else { unsafe { read_env_block_a(env) } };
        cmd.env_clear();
        for (k, v) in vars { cmd.env(k, v); }
    }
    if let Some(dir) = cwd {
        if !dir.is_empty() {
            let hp = kpath(&dir);
            if std::path::Path::new(&hp).is_dir() { cmd.current_dir(hp); }
        }
    }
    // STARTUPINFOEXW (EXTENDED_STARTUPINFO_PRESENT): lpAttributeList at +104;
    // PROC_THREAD_ATTRIBUTE_HANDLE_LIST restricts inheritance to the listed
    // handles (others are not passed to the child).
    let mut only_handles: Option<Vec<u64>> = None;
    if flags & 0x0008_0000 != 0 && !si.is_null() {
        let list = unsafe { *(si.add(104) as *const usize) };
        if list != 0 { only_handles = windulator_win32::procattr::handle_list(list); }
    }
    // Extra handle inheritance: every inheritable file/pipe handle is passed
    // to the child through `$WINDULATOR_INHERITED_HANDLES` (handle:fd pairs)
    // with FD_CLOEXEC cleared so the fd survives exec.
    if inherit != 0 {
        let mut pairs = Vec::new();
        let mut pipes: Vec<String> = Vec::new();
        let pnames = pipe_names().lock().unwrap().clone();
        for (h, fd) in inheritable_files() {
            if let Some(only) = &only_handles { if !only.contains(&h) { continue; } }
            // Standard handles are inherited through stdio redirection below.
            if (STD_HANDLE_TAG..STD_HANDLE_TAG + 3).contains(&h) { continue; }
            
            unsafe { fcntl(fd, 2 /* F_SETFD */, 0 /* clear FD_CLOEXEC */); }
            pairs.push(format!("{h}:{fd}"));
            // P7: named-pipe handles also inherit their pipe NAME so the child
            // (crashpad handler) can answer GetFileInformationByHandleEx(
            // FileNameInfo) — otherwise it gets a host path and its
            // CreateNamedPipe(\\.\pipe<hostpath>) fails with ERROR_INVALID_PARAMETER.
            if let Some(n) = pnames.get(&h) { pipes.push(format!("{h}:{n}")); }
        }
        if !pairs.is_empty() {
            cmd.env("WINDULATOR_INHERITED_HANDLES", pairs.join(";"));
        }
        if !pipes.is_empty() {
            cmd.env("WINDULATOR_INHERITED_PIPES", pipes.join(";"));
        }
    }
    // Std handles: redirect when STARTF_USESTDHANDLES is set and the handle is
    // a real file/pipe (standard handles mean "inherit").
    let (hin, hout, herr) = startup_std_handles(si);
    
    
    if let Some(fd) = hin { if let Some(s) = windulator_sys::process::stdio_from_fd(fd) { cmd.stdin(s); } }
    if let Some(fd) = hout { if let Some(s) = windulator_sys::process::stdio_from_fd(fd) { cmd.stdout(s); } }
    if let Some(fd) = herr { if let Some(s) = windulator_sys::process::stdio_from_fd(fd) { cmd.stderr(s); } }
    if std::env::var_os("WINDULATOR_TRACE_PROC").is_some() {
        eprintln!("[proc] CreateProcess pid={} exe={:?} args={:?} inherit={} flags={:#x}", windulator_sys::process::id(), exe_host, child_args, inherit, flags);
    }
    match cmd.spawn() {
        Ok(child) => {
            let pid = child.id();
            if std::env::var_os("WINDULATOR_TRACE_PROC").is_some() {
                eprintln!("[proc]   spawned pid={}", pid);
            }
            let mut g = procs().lock().unwrap();
            let h = g.next_handle; g.next_handle += 1;
            g.by_handle.insert(h, ProcEntry { child, pid, exited: false, exit_code: None, close_count: 0 });
            g.by_pid.insert(pid, h);
            let ht = g.next_handle; g.next_handle += 1;
            g.aliases.insert(ht, h);
            // PROCESS_INFORMATION: hProcess@0, hThread@8, dwProcessId@16, dwThreadId@20.
            unsafe {
                *(pi as *mut u64) = h;
                *(pi.add(8) as *mut u64) = ht; // thread handle alias
                *(pi.add(16) as *mut u32) = pid;
                *(pi.add(20) as *mut u32) = pid;
            }
            TRUE
        }
        Err(e) => {
            if std::env::var_os("WINDULATOR_VERBOSE").is_some() || std::env::var_os("WINDULATOR_TRACE_PROC").is_some() { eprintln!("[windulator] CreateProcess spawn {rt} {exe_host} failed: {e}"); }
            set_last_error(2);
            FALSE
        }
    }
}
extern "win64" fn k32_create_process_a(app: LPCSTR, cmd: LPSTR, _pa: *mut c_void, _ta: *mut c_void, inherit: BOOL, flags: DWORD, env: *mut c_void, cwd: LPCSTR, si: *mut c_void, pi: *mut u8) -> BOOL {
    let a = if app.is_null() { None } else { Some(unsafe { cstr_to_string(app) }) };
    let c = if cmd.is_null() { None } else { Some(unsafe { cstr_to_string(cmd) }) };
    let d = if cwd.is_null() { None } else { Some(unsafe { cstr_to_string(cwd) }) };
    create_process_common(a, c, inherit, flags, env as *const u8, false, d, si as *const u8, pi)
}
extern "win64" fn k32_create_process_w(app: LPCWSTR, cmd: LPWSTR, _pa: *mut c_void, _ta: *mut c_void, inherit: BOOL, flags: DWORD, env: *mut c_void, cwd: LPCWSTR, si: *mut c_void, pi: *mut u8) -> BOOL {
    let a = if app.is_null() { None } else { Some(unsafe { wstr_to_string(app) }) };
    let c = if cmd.is_null() { None } else { Some(unsafe { wstr_to_string(cmd) }) };
    let d = if cwd.is_null() { None } else { Some(unsafe { wstr_to_string(cwd) }) };
    create_process_common(a, c, inherit, flags, env as *const u8, true, d, si as *const u8, pi)
}
extern "win64" fn k32_get_exit_code_process(h: HANDLE, code: *mut DWORD) -> BOOL {
    if code.is_null() { return FALSE; }
    let v = h as u64;
    // The pseudo handle (GetCurrentProcess) and OpenProcess on the current pid
    // both refer to the running process: STILL_ACTIVE (259), as on real Windows.
    if v == 0xffff_ffff_ffff_ffff || v == SELF_PROC_HANDLE || proc_handle_pid(v) == Some(windulator_sys::process::id()) { unsafe { *code = 259; } return TRUE; }
    match proc_exit_code(v) {
        Some(c) => { unsafe { *code = c; } TRUE }
        None => { unsafe { *code = 259 /* STILL_ACTIVE */; } TRUE }
    }
}
extern "win64" fn k32_get_process_id(h: HANDLE) -> DWORD {
    let v = h as u64;
    if v == 0xffff_ffff_ffff_ffff || v == SELF_PROC_HANDLE { return windulator_sys::process::id(); }
    if v == 0xffff_ffff_ffff_ffff { return windulator_sys::process::id(); }
    proc_handle_pid(v).unwrap_or(0)
}
/// Pseudo handle returned by OpenProcess for the current process.  Must NOT be
/// -1 (the GetCurrentProcess pseudo handle): .NET's SafeProcessHandle treats
/// -1 as invalid and re-enters ProcessManager.IsProcessRunning -> OpenProcess
/// recursively (stack overflow / 0x80131506).
pub(crate) const SELF_PROC_HANDLE: u64 = 0x10000;
extern "win64" fn k32_open_process(_access: DWORD, _inherit: BOOL, pid: DWORD) -> HANDLE {
    if pid == windulator_sys::process::id() { return SELF_PROC_HANDLE as HANDLE; }
    match proc_handle_for_pid(pid) { Some(h) => h as HANDLE, None => { set_last_error(87); core::ptr::null_mut() } }
}
extern "win64" fn k32_create_remote_thread(_p: HANDLE, _sa: *mut c_void, _stack: usize, _start: usize, _param: *mut c_void, _flags: DWORD, _tid: *mut DWORD) -> HANDLE { core::ptr::null_mut() }
extern "win64" fn k32_device_io_control(_h: HANDLE, _code: DWORD, _in: *mut c_void, _inlen: DWORD, _out: *mut c_void, _outlen: DWORD, _ret: *mut DWORD, _ov: *mut c_void) -> BOOL { FALSE }
extern "win64" fn k32_get_environ_w(name: LPCWSTR, buf: LPWSTR, size: DWORD) -> DWORD {
    let n = unsafe { wstr_to_string(name) };
    if n.starts_with('=') {
        if let Some(v) = drive_cwd().lock().unwrap().get(&n).cloned() {
            let w: Vec<u16> = v.encode_utf16().collect();
            if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as DWORD; }
            unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
            return w.len() as DWORD;
        }
        set_last_error(203); return 0;
    }
    // P1: MSVC tools look up sibling compiler DLLs (c1.dll/c1xx.dll) via
    // SearchPathW(NULL, L"c1", ...) using PATH; present a Windows-style PATH
    // that includes the executable's directory first.
    if n.eq_ignore_ascii_case("PATH") {
        let exe_dir = module_path_for(core::ptr::null_mut()).rsplit('\\').next().map(|_| {
            let m = module_path_for(core::ptr::null_mut());
            match m.rfind('\\') { Some(i) => m[..i].to_string(), None => String::new() }
        }).unwrap_or_default();
        let val = format!("{};C:\\Windows\\System32;C:\\Windows", exe_dir);
        let w: Vec<u16> = val.encode_utf16().collect();
        if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as DWORD; }
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
        return w.len() as DWORD;
    }
    match std::env::var(&n).ok().or_else(|| windulator_win32::win_env_default(&n)) {
        Some(v) => { let w: Vec<u16> = v.encode_utf16().collect(); if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as DWORD; } unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; } w.len() as DWORD }
        None => { set_last_error(203); 0 }
    }
}


extern "win64" fn k32_load_library_ex_a(name: LPCSTR, _h: HANDLE, _flags: DWORD) -> HMODULE { k32_load_library_a(name) }
extern "win64" fn k32_load_library_ex_w(name: LPCWSTR, _h: HANDLE, flags: DWORD) -> HMODULE {
    if name.is_null() { return 0x140000000 as HMODULE; }
    let n = unsafe { wstr_to_string(name) };
    // LOAD_LIBRARY_SEARCH_USER_DIRS (0x400) / LOAD_LIBRARY_SEARCH_DEFAULT_DIRS
    // (0x1000): look in directories registered with AddDllDirectory first.
    if flags & 0x1400 != 0 && !n.contains('/') && !n.contains('\\') {
        if let Some(full) = find_in_user_dirs(&n) {
            if let Some(m) = windulator_win32::dllmgr::load_library(&full) { return m.base as HMODULE; }
        }
    }
    if flags & 0x2 != 0 { // LOAD_LIBRARY_AS_DATAFILE / LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE
        if let Some(m) = windulator_win32::dllmgr::load_library_as_data(&n) { return m.base as HMODULE; }
        set_last_error(ERROR_MOD_NOT_FOUND);
        return core::ptr::null_mut();
    }
    k32_load_library_w_str(&n)
}
extern "win64" fn k32_get_system_directory_a(buf: LPSTR, size: UINT) -> UINT {
    let s = b"C:\\Windows\\System32";
    if buf.is_null() || size as usize <= s.len() { return (s.len() + 1) as UINT; }
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len()); *buf.add(s.len()) = 0; }
    s.len() as UINT
}
extern "win64" fn k32_get_windows_directory_a(buf: LPSTR, size: UINT) -> UINT {
    let s = b"C:\\Windows";
    if buf.is_null() || size as usize <= s.len() { return (s.len() + 1) as UINT; }
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len()); *buf.add(s.len()) = 0; }
    s.len() as UINT
}
extern "win64" fn k32_get_system_directory_w(buf: LPWSTR, size: UINT) -> UINT {
    let w: Vec<u16> = "C:\\Windows\\System32".encode_utf16().collect();
    if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as UINT; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    w.len() as UINT
}


#[no_mangle]
pub extern "win64" fn k32_find_next_file_impl(h: HANDLE, data: *mut u8) -> BOOL { k32_find_next_file_a(h, data) }
#[no_mangle]
pub extern "win64" fn k32_find_next_file_w_impl(h: HANDLE, data: *mut u8) -> BOOL { k32_find_next_file_w(h, data) }

pub fn extra_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("GetModuleHandleA", k32_get_module_handle_a as usize),
        ("GetModuleHandleW", k32_get_module_handle_w as usize),
        ("GetModuleFileNameA", k32_get_module_file_name_a as usize),
        ("GetModuleFileNameW", k32_get_module_file_name_w as usize),
        ("QueryPerformanceFrequency", k32_query_performance_frequency as usize),
        ("GetTickCount64", k32_get_tick_count64 as usize),
        ("ProcessIdToSessionId", k32_process_id_to_session_id as usize),
        ("GetSystemTimes", k32_get_system_times as usize),
        ("QueryUnbiasedInterruptTime", k32_query_unbiased_interrupt_time as usize),
        ("GetSystemTimeAsFileTime", k32_get_system_time_as_file_time as usize),
        ("GetConsoleMode", k32_get_console_mode as usize),
        ("SetConsoleMode", k32_set_console_mode as usize),
        ("SetConsoleCursorPosition", k32_set_console_cursor_position as usize),
        ("ReadConsoleOutputCharacterW", k32_read_console_output_character_w as usize),
        ("ReadConsoleOutputAttribute", k32_read_console_output_attribute as usize),
        ("WriteConsoleOutputCharacterW", k32_write_console_output_character_w as usize),
        ("GetConsoleTitleW", k32_get_console_title_w as usize),
        ("AttachConsole", k32_attach_console as usize),
        ("FreeConsole", k32_free_console as usize),
        ("AllocConsole", k32_alloc_console as usize),
        ("GetConsoleScreenBufferInfo", k32_get_console_screen_buffer_info as usize),
        ("WriteConsoleW", k32_write_console_w as usize),
        ("ReadConsoleW", k32_read_console_w as usize),
        ("GetFileType", k32_get_file_type as usize),
        ("SetStdHandle", k32_set_std_handle as usize),
        ("GetEnvironmentVariableA", k32_get_environment_variable_a as usize),
        ("AllocateLocallyUniqueId", k32_allocate_locally_unique_id as usize),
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
        ("SleepEx", k32_sleep_ex_tramp as usize),
        ("InitializeConditionVariable", k32_initialize_condition_variable as usize),
        ("SleepConditionVariableCS", k32_sleep_condition_variable_cs_tramp as usize),
        ("WakeConditionVariable", k32_wake_condition_variable as usize),
        ("WakeAllConditionVariable", k32_wake_all_condition_variable as usize),
        ("SleepConditionVariableSRW", k32_sleep_condition_variable_srw_tramp as usize),
        ("InterlockedFlushSList", k32_interlocked_flush_slist as usize),
        ("InterlockedPushEntrySList", k32_interlocked_push_entry_slist as usize),
        ("InterlockedPopEntrySList", k32_interlocked_pop_entry_slist as usize),
        ("CreateEventA", k32_create_event_a as usize),
        ("CreateEventW", k32_create_event_w as usize),
        ("CreateEventExW", k32_create_event_ex_w as usize),
        ("CreateEventExA", k32_create_event_ex_a as usize),
        ("CreateIoCompletionPort", k32_create_io_completion_port as usize),
        ("PostQueuedCompletionStatus", k32_post_queued_completion_status as usize),
        ("GetQueuedCompletionStatus", k32_get_queued_completion_status_tramp as usize),
        ("GetQueuedCompletionStatusEx", k32_get_queued_completion_status_ex_tramp as usize),
        ("OpenEventA", k32_open_event_a as usize),
        ("OpenEventW", k32_open_event_w as usize),
        ("SetEvent", k32_set_event as usize),
        ("CreateWaitableTimerExW", k32_create_waitable_timer_ex as usize),
        ("CreateWaitableTimerW", k32_create_waitable_timer_w as usize),
        ("SetWaitableTimer", k32_set_waitable_timer as usize),
        ("CancelWaitableTimer", k32_cancel_waitable_timer as usize),
        ("ResetEvent", k32_reset_event as usize),
        ("CreateMutexA", k32_create_mutex_a as usize),
        ("CreateMutexW", k32_create_mutex_w as usize),
        ("CreateMutexExW", k32_create_mutex_ex_w as usize),
        ("CreateMutexExA", k32_create_mutex_ex_a as usize),
        ("ReleaseMutex", k32_release_mutex as usize),
        ("WaitForSingleObject", k32_wait_for_single_object_tramp as usize),
        ("WaitForSingleObjectEx", k32_wait_for_single_object_ex_tramp as usize),
        ("WaitForMultipleObjectsEx", k32_wait_for_multiple_objects_ex_tramp as usize),
        ("SignalObjectAndWait", k32_signal_object_and_wait as usize),
        ("GetExitCodeThread", k32_get_exit_code_thread as usize),
        ("WaitForMultipleObjects", k32_wait_for_multiple_objects_tramp as usize),
        ("DuplicateHandle", k32_duplicate_handle as usize),
        ("SetHandleInformation", k32_set_handle_information as usize),
        ("GetHandleInformation", k32_get_handle_information as usize),
        ("CreateJobObjectA", k32_create_job_object_a as usize),
        ("CreateJobObjectW", k32_create_job_object_w as usize),
        ("OpenJobObjectW", k32_open_job_object_w as usize),
        ("AssignProcessToJobObject", k32_assign_process_to_job as usize),
        ("TerminateJobObject", k32_terminate_job_object as usize),
        ("IsProcessInJob", k32_is_process_in_job as usize),
        ("QueryInformationJobObject", k32_query_information_job_object as usize),
        ("SetInformationJobObject", k32_set_information_job_object as usize),
        ("CloseJob", k32_close_job as usize),
        ("GetOverlappedResult", k32_get_overlapped_result as usize),
        ("CancelIo", k32_cancel_io as usize),
        ("CancelIoEx", k32_cancel_io_ex as usize),
        ("VirtualAlloc", k32_virtual_alloc as usize),
        ("VirtualFree", k32_virtual_free as usize),
        ("GetSystemInfo", k32_get_system_info as usize),
        ("IsProcessorFeaturePresent", k32_is_processor_feature_present as usize),
        ("CreateFileA", k32_create_file_a as usize),
        ("CreateFileW", k32_create_file_w as usize),
        ("TransactNamedPipe", k32_transact_named_pipe as usize),
        ("CallNamedPipeW", k32_call_named_pipe_w as usize),
        ("CallNamedPipeA", k32_call_named_pipe_w as usize),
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
        ("CreateFileMappingW", k32_create_file_mapping_w as usize),
        ("OpenFileMappingA", k32_open_file_mapping_a as usize),
        ("OpenFileMappingW", k32_open_file_mapping_w as usize),
        ("MapViewOfFile", k32_map_view_of_file as usize),
        ("MapViewOfFileEx", k32_map_view_of_file_ex as usize),
        ("UnmapViewOfFile", k32_unmap_view_of_file as usize),
        ("FlushViewOfFile", k32_flush_view_of_file as usize),
        ("PeekNamedPipe", k32_peek_named_pipe as usize),
        ("SetNamedPipeHandleState", k32_set_named_pipe_handle_state as usize),
        ("GetNamedPipeServerProcessId", k32_get_named_pipe_server_process_id as usize),
        ("GetNamedPipeClientProcessId", k32_get_named_pipe_client_process_id as usize),
        ("GetNamedPipeInfo", k32_get_named_pipe_info as usize),
        ("QueryProcessCycleTime", k32_query_process_cycle_time as usize),
        ("QueryThreadCycleTime", k32_query_thread_cycle_time as usize),
        ("QueryIdleProcessorCycleTime", k32_query_idle_processor_cycle_time as usize),
        ("NeedCurrentDirectoryForExePathW", k32_need_current_directory_for_exe_path as usize),
        ("NeedCurrentDirectoryForExePathA", k32_need_current_directory_for_exe_path as usize),
        ("WaitNamedPipeA", k32_wait_named_pipe_a as usize),
        ("GetFileTime", k32_get_file_time as usize),
        ("SetFileTime", k32_set_file_time as usize),
        ("FileTimeToSystemTime", k32_file_time_to_system_time as usize),
        ("SystemTimeToFileTime", k32_system_time_to_file_time as usize),
        ("CompareFileTime", k32_compare_file_time as usize),
        ("SystemTimeToTzSpecificLocalTime", k32_system_time_to_tz_specific_local_time as usize),
        ("SystemTimeToTzSpecificLocalTimeEx", k32_system_time_to_tz_specific_local_time_ex as usize),
        ("TzSpecificLocalTimeToSystemTime", k32_tz_specific_local_time_to_system_time as usize),
        ("TzSpecificLocalTimeToSystemTimeEx", k32_tz_specific_local_time_to_system_time_ex as usize),
        ("GetTimeZoneInformation", k32_get_time_zone_information as usize),
        ("FormatMessageA", k32_format_message_a as usize),
        ("GetVersion", k32_get_version as usize),
        ("VerifyVersionInfoW", k32_verify_version_info_w as usize),
        ("VerSetConditionMask", k32_ver_set_condition_mask as usize),
        ("SetConsoleCtrlHandler", k32_set_console_ctrl_handler as usize),
        ("TerminateProcess", k32_terminate_process as usize),
        ("LoadLibraryA", k32_load_library_a as usize),
        ("LoadLibraryW", k32_load_library_w as usize),
        ("SetThreadPreferredUILanguages", k32_set_thread_preferred_ui_languages as usize),
        ("GetThreadPreferredUILanguages", k32_get_thread_preferred_ui_languages as usize),
        ("GetThreadUILanguage", k32_get_thread_ui_language as usize),
        ("GetUserDefaultUILanguage", k32_get_user_default_ui_language as usize),
        ("GetSystemDefaultUILanguage", k32_get_system_default_ui_language as usize),
        ("GetUserDefaultLangID", k32_get_user_default_lang_id as usize),
        ("GetSystemDefaultLangID", k32_get_system_default_lang_id as usize),
        ("GetUserDefaultLCID", k32_get_user_default_lcid as usize),
        ("GetSystemDefaultLCID", k32_get_system_default_lcid as usize),
        ("GetThreadLocale", k32_get_user_default_lcid as usize),
        ("GetThreadLocaleName", k32_get_thread_locale_name as usize),
        ("GetUserDefaultLocaleName", k32_get_user_default_locale_name_k as usize),
        ("FreeLibrary", k32_free_library as usize),
        ("FreeLibraryWhenCallbackReturns", k32_free_library_when_callback_returns as usize),
        ("DisableThreadLibraryCalls", k32_disable_thread_library_calls as usize),
        ("SetDefaultDllDirectories", k32_set_default_dll_directories as usize),
        ("AppPolicyGetProcessTerminationMethod", k32_app_policy_get_process_termination_method as usize),
        ("AddDllDirectory", k32_add_dll_directory as usize),
        ("RemoveDllDirectory", k32_remove_dll_directory as usize),
        ("QueryDepthSList", k32_query_depth_slist as usize),
        ("CloseThreadpoolWork", k32_close_threadpool_work as usize),
        ("CloseThreadpoolTimer", k32_close_threadpool_timer as usize),
        ("CloseThreadpoolWait", k32_close_threadpool_wait as usize),
        ("SubmitThreadpoolWork", k32_submit_threadpool_work as usize),
        ("WaitForThreadpoolWorkCallbacks", k32_wait_for_threadpool_work as usize),
        ("WaitForThreadpoolTimerCallbacks", k32_wait_for_threadpool_timer_callbacks as usize),
        ("SetThreadpoolWait", k32_set_threadpool_wait as usize),
        ("SetThreadpoolTimer", k32_set_threadpool_timer_cb as usize),
        ("CreateThreadpoolWork", k32_create_threadpool_work as usize),
        ("CreateThreadpoolTimer", k32_create_threadpool_timer as usize),
        ("CreateThreadpoolWait", k32_create_threadpool_wait as usize),
        ("TrySubmitThreadpoolCallback", k32_try_submit_callback as usize),
        ("QueueUserWorkItem", k32_queue_user_work_item as usize),
        ("RegisterWaitForSingleObject", k32_register_wait as usize),
        ("UnregisterWait", k32_unregister_wait as usize),
        ("UnregisterWaitEx", k32_unregister_wait_ex as usize),
        ("CreateTimerQueue", k32_create_timer_queue as usize),
        ("CreateTimerQueueTimer", k32_create_timer_queue_timer as usize),
        ("DeleteTimerQueueTimer", k32_delete_timer_queue_timer as usize),
        ("DeleteTimerQueueEx", k32_delete_timer_queue_ex as usize),
        ("CreateThreadpool", k32_create_threadpool_placeholder as usize),
        ("CloseThreadpool", k32_close_threadpool_placeholder as usize),
        ("CreateThreadpoolCleanupGroup", k32_create_tp_cleanup_group as usize),
        ("CloseThreadpoolCleanupGroup", k32_close_threadpool_placeholder as usize),
        ("CloseThreadpoolCleanupGroupMembers", k32_close_tp_group_members as usize),

        ("CopyFileW", k32_copy_file_w as usize),
        ("CreateSymbolicLinkW", k32_create_symbolic_link_w as usize),
        ("MoveFileExW", k32_move_file_ex_w as usize),
        ("CopyFile2", k32_copy_file2 as usize),
        ("GetLongPathNameW", k32_get_long_path_name_w as usize),
        ("GetShortPathNameW", k32_get_short_path_name_w as usize),
        ("GetTempFileNameW", k32_get_temp_file_name_w as usize),
        ("CreateFile2", k32_create_file2 as usize),
        ("GetFileInformationByHandleEx", k32_get_file_information_by_handle_ex2 as usize),
        ("SetFileInformationByHandle", k32_set_file_information_by_handle2 as usize),
        ("FreeLibraryAndExitThread", k32_free_library_and_exit_thread as usize),
        ("EnumSystemLocalesW", k32_enum_system_locales_w as usize),
        ("IsValidLocale", k32_is_valid_locale as usize),
        ("GlobalAlloc", k32_global_alloc as usize),
        ("GlobalFree", k32_global_free as usize),
        ("GlobalReAlloc", k32_global_realloc as usize),
        ("LocalAlloc", k32_local_alloc as usize),
        ("LocalFree", k32_local_free as usize),
        ("OutputDebugStringA", k32_output_debug_string_a as usize),
        ("SetEnvironmentVariableA", k32_set_environment_variable_a as usize),
        ("GetCommandLineW", k32_get_command_line_w as usize),
        ("CreateDirectoryA", k32_create_directory_a as usize),
        ("CreateDirectoryW", k32_create_directory_w as usize),
        ("RemoveDirectoryA", k32_remove_directory_a as usize),
        ("DeleteFileA", k32_delete_file_a as usize),
        ("DeleteFileW", k32_delete_file_w as usize),
        ("MoveFileA", k32_move_file_a as usize),
        ("MoveFileW", k32_move_file_w as usize),
        ("FindFirstFileW", k32_find_first_file_w as usize),
        ("GetFileAttributesExA", k32_get_file_attributes_ex_a as usize),
        ("GetFileAttributesExW", k32_get_file_attributes_ex_w as usize),
        ("GetFileSize", k32_get_file_size as usize),
        ("GetFileSizeEx", k32_get_file_size_ex as usize),
        ("SetFilePointer", k32_set_file_pointer as usize),
        ("SetFilePointerEx", k32_set_file_pointer_ex as usize),
        ("GetLocalTime", k32_get_local_time as usize),
        ("GetNativeSystemInfo", k32_get_native_system_info as usize),
        ("GetStartupInfoA", k32_get_startup_info_a as usize),
        ("GetStartupInfoW", k32_get_startup_info_w as usize),
        ("GetTempPathA", k32_get_temp_path_a as usize),
        ("GetTempPathW", k32_get_temp_path_w as usize),
        ("SearchPathW", k32_search_path_w as usize),
        ("GetTempFileNameA", k32_get_temp_file_name_a as usize),
        ("GlobalAddAtomA", k32_global_add_atom_a as usize),
        ("GlobalAddAtomW", k32_global_add_atom_w as usize),
        ("GlobalFindAtomA", k32_global_find_atom_a as usize),
        ("GlobalDeleteAtom", k32_global_delete_atom as usize),
        ("GlobalGetAtomNameA", k32_global_get_atom_name_a as usize),
        ("GetVersionExW", k32_get_version_ex_w as usize),
        ("HeapReAlloc", k32_heap_realloc as usize),
        ("HeapSize", k32_heap_size as usize),
        ("LockFileEx", k32_lock_file_ex as usize),
        ("UnlockFileEx", k32_unlock_file_ex as usize),
        ("FlushFileBuffers", k32_flush_file_buffers as usize),
        ("SetEndOfFile", k32_set_end_of_file as usize),
        ("GetFileInformationByHandleEx", k32_get_file_information_by_handle_ex as usize),
        ("CreateSemaphoreA", k32_create_semaphore_a as usize),
        ("CreateSemaphoreW", k32_create_semaphore_w as usize),
        ("ReleaseSemaphore", k32_release_semaphore as usize),
        ("WriteConsoleA", k32_write_console_a as usize),
        ("SetEnvironmentVariableW", k32_set_environment_variable_w as usize),
        ("GetCPInfo", k32_get_cp_info as usize),
        ("AreFileApisANSI", k32_are_file_apis_ansi as usize),
        ("GetACP", k32_get_acp as usize), ("GetConsoleCP", k32_get_console_cp as usize),
        ("GetConsoleOutputCP", k32_get_console_output_cp as usize),
        ("GetConsoleWindow", k32_get_console_window as usize),
        ("GetConsoleTitleA", k32_get_console_title_a as usize),
        ("CreateConsoleScreenBuffer", k32_create_console_screen_buffer as usize),
        ("SetErrorMode", k32_set_error_mode as usize),
        ("GenerateConsoleCtrlEvent", k32_generate_console_ctrl_event as usize),
        ("FillConsoleOutputCharacterA", k32_fill_console_output_character as usize),
        ("FillConsoleOutputAttribute", k32_fill_console_output_attribute as usize),
        ("CreatePipe", k32_create_pipe as usize),
        ("CreateNamedPipeA", k32_create_named_pipe_a as usize),
        ("GetDiskFreeSpaceExA", k32_get_disk_free_space_ex_a as usize),
        ("GetDiskFreeSpaceExW", k32_get_disk_free_space_ex_w as usize),
        ("GetDriveTypeA", k32_get_drive_type_a as usize),
        ("GetCompressedFileSizeA", k32_get_compressed_file_size_a as usize),
        ("FindFirstVolumeA", k32_find_first_volume_a as usize),
        ("FindFirstVolumeW", k32_find_first_volume_w as usize),
        ("FindNextVolumeA", k32_find_next_volume_a as usize),
        ("FindNextVolumeW", k32_find_next_volume_w as usize),
        ("FindVolumeClose", k32_find_volume_close as usize),
        ("CreateProcessA", k32_create_process_a as usize),
        ("CreateProcessW", k32_create_process_w as usize),
        ("GetExitCodeProcess", k32_get_exit_code_process as usize),
        ("GetProcessId", k32_get_process_id as usize),
        ("CreateRemoteThread", k32_create_remote_thread as usize),
        ("DeviceIoControl", k32_device_io_control as usize),
        ("GetEnvironmentVariableW", k32_get_environ_w as usize),
        ("LoadLibraryExA", k32_load_library_ex_a as usize),
        ("LoadLibraryExW", k32_load_library_ex_w as usize),
        ("GetSystemDirectoryA", k32_get_system_directory_a as usize),
        ("GetWindowsDirectoryA", k32_get_windows_directory_a as usize),
        ("GetSystemDirectoryW", k32_get_system_directory_w as usize),
        ("GetProcessAffinityMask", k32_get_process_affinity_mask as usize),
        ("SetProcessAffinityMask", k32_set_process_affinity_mask as usize),
        ("GetThreadPriority", k32_get_thread_priority as usize),
        ("SetThreadPriority", k32_set_thread_priority as usize),
        ("SuspendThread", k32_suspend_thread as usize),
        ("ResumeThread", k32_resume_thread as usize),
        ("OpenProcess", k32_open_process as usize),
        ("GetThreadContext", k32_get_thread_context_impl as usize),
        ("SetThreadContext", k32_set_thread_context as usize),
        ("CreateThread", k32_create_thread as usize),
        ("ExitThread", k32_exit_thread as usize),
        ("_beginthreadex", k32_crt_beginthreadex as usize),
        ("_endthreadex", k32_crt_endthreadex as usize),
        ("TryEnterCriticalSection", k32_try_enter_cs as usize),
        ("GetThreadId", k32_get_thread_id as usize),
        ("CreateToolhelp32Snapshot", k32_create_toolhelp32_snapshot as usize),
        ("Module32First", k32_module32_first as usize),
        ("Module32Next", k32_module32_next as usize),
        ("GetCurrentDirectoryA", k32_get_current_directory_a as usize),
        ("GetCurrentDirectoryW", k32_get_current_directory_w as usize),
        ("SetCurrentDirectoryA", k32_set_current_directory_a as usize),
        ("SetCurrentDirectoryW", k32_set_current_directory_w as usize),
    ]
}

extern "win64" fn k32_try_enter_cs(cs: *mut c_void) -> BOOL {
    if cs.is_null() { return FALSE; }
    let tid = current_tid();
    let owner = unsafe { cs.add(16) as *mut u32 };
    let cur = unsafe { core::ptr::read_volatile(owner) };
    if cur == tid {
        unsafe { let rc = cs.add(12) as *mut u32; *rc = *rc + 1; }
        return TRUE;
    }
    if cur == 0 && unsafe {
        core::sync::atomic::AtomicU32::from_ptr(owner).compare_exchange(0, tid,
            core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire).is_ok()
    } {
        unsafe { let rc = cs.add(12) as *mut u32; *rc = 1; }
        return TRUE;
    }
    FALSE
}
extern "win64" fn k32_get_thread_id(h: HANDLE) -> DWORD {
    let v = h as u64;
    if v == PSEUDO_CURRENT_THREAD {  return unsafe { gettid() as u32 }; }
    if let Some(c) = thread_ctl(v) { let t = c.tid.load(Ordering::SeqCst); if t != 0 { return t; } }
    
    unsafe { gettid() as u32 }
}

pub fn export_table() -> Vec<(&'static str, usize)> {
    let _ = k32_dummy;
    windulator_win32::win32k::set_wait_fn(k32_wait_handles_pub);
    let mut v = vec![
        ("GetStdHandle", k32_get_std_handle as usize),
        ("WriteFile", k32_write_file as usize),
        ("GetLastError", k32_get_last_error as usize),
        ("SetLastError", k32_set_last_error as usize),
        ("ExitProcess", k32_exit_process as usize),
        ("GetCurrentProcessId", k32_get_current_process_id as usize),
        ("GetCurrentThreadId", k32_get_current_thread_id as usize),
        ("GetCurrentThreadStackLimits", k32_get_current_thread_stack_limits as usize),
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
        ("Sleep", k32_sleep_tramp as usize),
        ("SetUnhandledExceptionFilter", k32_set_uef as usize),
        ("IsDBCSLeadByteEx", k32_is_dbcs_lead_byte_ex as usize),
        ("MultiByteToWideChar", k32_multibyte_to_widechar as usize),
        ("WideCharToMultiByte", k32_widechar_to_multibyte as usize),
        ("VirtualQuery", k32_virtual_query as usize),
        ("VirtualProtect", k32_virtual_protect as usize),
    ];
    v.extend(extra_exports());
    // Win64 exception handling / Rtl* / TLS live in the ntdll surface; on
    // Windows mingw binaries import some of them from kernel32 too.
    for (n, a) in windulator_win32::seh::symbol_table() {
        if !v.iter().any(|(e, _)| *e == n.as_str()) {
            v.push((Box::leak(n.into_boxed_str()) as &'static str, a as usize));
        }
    }
    v
}


// ---- I/O completion ports (needed by CoreCLR PortableThreadPool) ------------
// Windows semantics: each port has its OWN completion queue, and
// GetQueuedCompletionStatus(port) only dequeues packets posted to that port.
// Chromium/Edge create one port per internal object; posting packets to a
// global queue and handing them to whichever port waits mixes up objects
// (overlapped pointers that belong to another port) - which shows up as the
// 0x7dd206 / 0x7de406 crashes (rbx=1 from a foreign packet).
#[derive(Clone, Copy)]
struct IocpPacket { key: u64, ov: u64, status: u64, bytes: u32 }
struct IocpState {
    /// Per-port pending completion packets.
    queues: HashMap<u64, std::collections::VecDeque<IocpPacket>>,
    /// Legacy single-port id (kept for compatibility; packets are keyed by port).
    port: u64,
}
static IOCP: std::sync::OnceLock<(std::sync::Mutex<IocpState>, std::sync::Condvar)> = std::sync::OnceLock::new();
fn iocp() -> &'static (std::sync::Mutex<IocpState>, std::sync::Condvar) {
    IOCP.get_or_init(|| (std::sync::Mutex::new(IocpState { queues: HashMap::new(), port: 0 }), std::sync::Condvar::new()))
}
static IOCP_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x5000);
/// Map a Win32 handle to the port id it is associated with (for file handles).
static IOCP_ASSOC: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, (u64, u64)>>> = std::sync::OnceLock::new();
pub(crate) fn iocp_assoc() -> &'static std::sync::Mutex<HashMap<u64, (u64, u64)>> { IOCP_ASSOC.get_or_init(|| std::sync::Mutex::new(HashMap::new())) }
/// Remove the completion-port association for a handle (called on CloseHandle,
/// per Windows semantics: closing the handle ends its association).
pub(crate) fn iocp_unassociate(h: u64) {
    iocp_assoc().lock().unwrap().remove(&h);
}
/// Push a completion packet for `h` if it is associated with a port.
pub(crate) fn iocp_post_for(h: u64, ov: u64, bytes: u32, status: u64) {
    if let Some(&(port, key)) = iocp_assoc().lock().unwrap().get(&h) {
        if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
            eprintln!("[iocp] post h={:#x} port={:#x} key={:#x} ov={:#x} bytes={} status={:#x}", h, port, key, ov, bytes, status);
        }
        let (m, cv) = iocp();
        let mut st = m.lock().unwrap();
        st.queues.entry(port).or_default().push_back(IocpPacket { key, ov, status, bytes });
        cv.notify_all();
    }
}
extern "win64" fn k32_create_io_completion_port(file: HANDLE, existing: *mut c_void, key: usize, _threads: u32) -> HANDLE {
    let (m, _) = iocp();
    let mut st = m.lock().unwrap();
    if !existing.is_null() {
        // Associate the file handle with the existing port + completion key.
        if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
            eprintln!("[iocp] assoc h={:#x} port={:#x} key={:#x} caller={}", file as u64, existing as u64, key as u64, guest_caller_tag());
        }
        iocp_assoc().lock().unwrap().insert(file as u64, (existing as u64, key as u64));
        return existing as HANDLE;
    }
    let id = IOCP_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
        eprintln!("[iocp] new port={:#x} file={:#x} key={:#x} caller={} tid={}", id, file as u64, key as u64, guest_caller_tag(), windulator_sys::thread_id());
    }
    if st.port == 0 { st.port = id; }
    if !file.is_null() && (file as u64) != 0xffff_ffff_ffff_ffff {
        // CreateIoCompletionPort(newfile, NULL, key, n) creates the port and
        // associates the file with it.
        iocp_assoc().lock().unwrap().insert(file as u64, (id, key as u64));
    }
    register_handle(id, HandleKind::Sync, false);
    id as HANDLE
}
extern "win64" fn k32_post_queued_completion_status(port: HANDLE, bytes: u32, key: usize, ov: *mut c_void) -> BOOL {
    let (m, cv) = iocp();
    let mut st = m.lock().unwrap();
    let pid = port as u64;
    if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
        eprintln!("[iocp] pqcs port={:#x} key={:#x} ov={:#x} bytes={}", pid, key as u64, ov as u64, bytes);
    }
    st.queues.entry(pid).or_default().push_back(IocpPacket { key: key as u64, ov: ov as u64, status: 0, bytes });
    cv.notify_all();
    TRUE
}
/// Pop one packet from `port`'s queue (blocking up to `timeout_ms`).
fn iocp_pop(port: u64, timeout_ms: u32) -> Option<IocpPacket> {
    let (m, cv) = iocp();
    let mut st = m.lock().unwrap();
    let deadline = if timeout_ms == 0xffff_ffff || timeout_ms == 0xffff_fffe {
        None
    } else {
        Some(windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(timeout_ms as u64))
    };
    loop {
        if let Some(q) = st.queues.get_mut(&port) {
            if let Some(p) = q.pop_front() { return Some(p); }
        }
        match deadline {
            None => { st = cv.wait(st).unwrap(); }
            Some(dl) => {
                let now = windulator_sys::time::Instant::now();
                if now >= dl { return None; }
                let (g, res) = cv.wait_timeout(st, dl - now).unwrap();
                st = g;
                if res.timed_out() {
                    // one last look before giving up
                    if let Some(q) = st.queues.get_mut(&port) { if let Some(p) = q.pop_front() { return Some(p); } }
                    return None;
                }
            }
        }
    }
}
#[inline(never)]
extern "win64" fn k32_get_queued_completion_status_impl(port: HANDLE, bytes: *mut u32, key: *mut usize, ov: *mut *mut c_void, timeout: u32) -> BOOL {
    match iocp_pop(port as u64, timeout) {
        Some(p) => {
            if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
                eprintln!("[iocp] gqcs port={:#x} -> key={:#x} ov={:#x} bytes={} status={:#x}", port as u64, p.key, p.ov, p.bytes, p.status);
            }
            unsafe {
                if !bytes.is_null() { *bytes = p.bytes; }
                if !key.is_null() { *key = p.key as usize; }
                if !ov.is_null() { *ov = p.ov as *mut c_void; }
            }
            TRUE
        }
        None => { set_last_error(258); FALSE }
    }
}
#[inline(never)]
extern "win64" fn k32_get_queued_completion_status_ex_impl(port: HANDLE, entries: *mut u8, count: u32, removed: *mut u32, timeout: u32, _alertable: BOOL) -> BOOL {
    let _ = port;
    if entries.is_null() || count == 0 { set_last_error(87); return FALSE; }
    let first = match iocp_pop(port as u64, timeout) {
        Some(p) => p,
        None => { set_last_error(258); return FALSE; }
    };
    let mut n = 0u32;
    let mut cur = Some(first);
    while let Some(p) = cur {
        if n >= count { break; }
        // OVERLAPPED_ENTRY: key@0, overlapped@8, internal@16, bytes@24, size 32.
        let e = unsafe { entries.add(n as usize * 32) };
        unsafe {
            *(e as *mut u64) = p.key;
            *(e.add(8) as *mut u64) = p.ov;
            *(e.add(16) as *mut u64) = p.status;
            *(e.add(24) as *mut u32) = p.bytes;
        }
        n += 1;
        if n < count {
            let (m, _) = iocp();
            cur = m.lock().unwrap().queues.get_mut(&(port as u64)).and_then(|q| q.pop_front());
        } else { cur = None; }
    }
    if !removed.is_null() { unsafe { *removed = n; } }
    TRUE
}


// ---- blocking-API entry trampolines -----------------------------------------
//
// A managed thread frequently blocks inside a kernel32 wait/sleep API.  When
// the GC suspends it there, its interrupted RIP is in host (Rust/libc) code,
// which has no Windows unwind metadata.  Each trampoline snapshots the PE
// caller frame into the thread's ThreadCtl before forwarding to the real
// implementation, so GetThreadContext presents a genuine PE frame (and the
// caller's nonvolatile registers) to CoreCLR's stack walker.
core::arch::global_asm!(
    ".text",
    ".globl k32_sleep_tramp",
    ".type k32_sleep_tramp, @function",
    "k32_sleep_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_sleep_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_sleep_ex_tramp",
    ".type k32_sleep_ex_tramp, @function",
    "k32_sleep_ex_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_sleep_ex_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_wait_for_single_object_tramp",
    ".type k32_wait_for_single_object_tramp, @function",
    "k32_wait_for_single_object_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_wait_for_single_object_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_wait_for_single_object_ex_tramp",
    ".type k32_wait_for_single_object_ex_tramp, @function",
    "k32_wait_for_single_object_ex_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_wait_for_single_object_ex_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_wait_for_multiple_objects_tramp",
    ".type k32_wait_for_multiple_objects_tramp, @function",
    "k32_wait_for_multiple_objects_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_wait_for_multiple_objects_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_wait_for_multiple_objects_ex_tramp",
    ".type k32_wait_for_multiple_objects_ex_tramp, @function",
    "k32_wait_for_multiple_objects_ex_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_wait_for_multiple_objects_ex_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_sleep_condition_variable_cs_tramp",
    ".type k32_sleep_condition_variable_cs_tramp, @function",
    "k32_sleep_condition_variable_cs_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_sleep_condition_variable_cs_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_sleep_condition_variable_srw_tramp",
    ".type k32_sleep_condition_variable_srw_tramp, @function",
    "k32_sleep_condition_variable_srw_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_sleep_condition_variable_srw_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_get_queued_completion_status_tramp",
    ".type k32_get_queued_completion_status_tramp, @function",
    "k32_get_queued_completion_status_tramp:",
    "sub rsp, 0x98",
    // P6.1: 5th arg (timeout) lives on the stack; copy it where the Rust
    // callee reads it ([callee_rsp+0x28] = [tramp_rsp+0x20]).
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "mov rax, [rsp + 0xc0]",
    "mov [rsp + 0x20], rax",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_get_queued_completion_status_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);
core::arch::global_asm!(
    ".text",
    ".globl k32_get_queued_completion_status_ex_tramp",
    ".type k32_get_queued_completion_status_ex_tramp, @function",
    "k32_get_queued_completion_status_ex_tramp:",
    "sub rsp, 0x98",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov [rsp + 0x40], rbx",
    "mov [rsp + 0x48], rbp",
    "mov [rsp + 0x50], rsi",
    "mov [rsp + 0x58], rdi",
    "mov [rsp + 0x60], r12",
    "mov [rsp + 0x68], r13",
    "mov [rsp + 0x70], r14",
    "mov [rsp + 0x78], r15",
    "mov rax, [rsp + 0x98]",
    "mov [rsp + 0x80], rax",
    "lea rax, [rsp + 0xa0]",
    "mov [rsp + 0x88], rax",
    "lea rcx, [rsp + 0x40]",
    "call {cap}",
    "mov rcx, [rsp + 0x20]",
    "mov rdx, [rsp + 0x28]",
    "mov r8,  [rsp + 0x30]",
    "mov r9,  [rsp + 0x38]",
    "mov rbx, [rsp + 0x40]",
    "mov rbp, [rsp + 0x48]",
    "mov rsi, [rsp + 0x50]",
    "mov rdi, [rsp + 0x58]",
    "mov r12, [rsp + 0x60]",
    "mov r13, [rsp + 0x68]",
    "mov r14, [rsp + 0x70]",
    "mov r15, [rsp + 0x78]",
    "mov rax, [rsp + 0xc0]",
    "mov [rsp + 0x20], rax",
    "mov rax, [rsp + 0xc8]",
    "mov [rsp + 0x28], rax",
    "call {real}",
    "mov [rsp + 0x80], rax",
    "call {clr}",
    "mov rax, [rsp + 0x80]",
    "add rsp, 0x98",
    "ret",
    clr = sym windulator_win32::threads::clear_entry_win64,
    real = sym k32_get_queued_completion_status_ex_impl,
    cap = sym windulator_win32::threads::capture_entry_win64,
);

extern "C" {
    fn k32_sleep_tramp();
    fn k32_sleep_ex_tramp();
    fn k32_wait_for_single_object_tramp();
    fn k32_wait_for_single_object_ex_tramp();
    fn k32_wait_for_multiple_objects_tramp();
    fn k32_wait_for_multiple_objects_ex_tramp();
    fn k32_sleep_condition_variable_cs_tramp();
    fn k32_sleep_condition_variable_srw_tramp();
    fn k32_get_queued_completion_status_tramp();
    fn k32_get_queued_completion_status_ex_tramp();
    fn __windulator_nt_fd_of(h: *mut c_void) -> i32;
}

pub fn symbol_table() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for (n, a) in export_table() { m.insert(n.to_string(), a as u64); }
    m
}

// C-ABI bridges for crates/win32 (avoids a kernel32<->win32 cycle).
#[no_mangle]
pub extern "C" fn __windulator_write_file(h: *mut c_void, buf: *const c_void, n: u32, w: *mut u32, ov: *mut c_void) -> i32 {
    k32_write_file(h, buf, n, w, ov)
}
#[no_mangle]
pub extern "C" fn __windulator_read_file(h: *mut c_void, buf: *mut c_void, n: u32, r: *mut u32, ov: *mut c_void) -> i32 {
    k32_read_file(h, buf, n, r, ov)
}
/// P7: NtQueryObject bridge — returns the NT object type name for a handle
/// (Section for file mappings, File for files, Event/Mutant/Semaphore for sync
/// objects, Thread/Process for threads/processes).  Writes UTF-16 to `buf`
/// (up to `max` chars) and returns the character count.
#[no_mangle]
pub extern "C" fn __windulator_object_type_name(h: *mut c_void, buf: *mut u16, max: u32) -> u32 {
    let v = h as u64;
    // file-mapping ids start at 0x3000_0000 and are allocated monotonically,
    // so any handle in that range is a Section even if the entry was moved
    // (DuplicateHandle re-keys the mapping under a fresh id).
    let is_fmap = v >= 0x3000_0000 && v < 0x4000_0000;
    let name: &str = if is_fmap || fmap_table().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
        "Section"
    } else if files_m().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
        "File"
    } else if sync_threads().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
        "Thread"
    } else if procs().lock().map(|g| g.by_handle.contains_key(&v)).unwrap_or(false) {
        "Process"
    } else if sync_events().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
        "Event"
    } else if sync_sems().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
        "Semaphore"
    } else if mutex_m().lock().map(|g| g.contains_key(&v)).unwrap_or(false) {
        "Mutant"
    } else if (0x5000..0x6000).contains(&v) {
        "IoCompletion"
    } else {
        "File"
    };
    if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
        eprintln!("[obj] pid={} tid={} NtQueryObject h={:#x} -> {:?}", windulator_sys::process::id(), windulator_sys::thread_id(), v, name);
    }
    let w: Vec<u16> = name.encode_utf16().collect();
    let n = w.len().min(max as usize);
    if !buf.is_null() && n > 0 { unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); } }
    n as u32
}

#[no_mangle]
pub extern "C" fn __windulator_file_final_path_w(h: *mut c_void, buf: *mut u16, size: u32) -> u32 {
    let Some(fd) = file_fd(h) else { return 0; };
    let Some(real) = windulator_sys::fd_path(fd) else { return 0; };
    let s = real;
    // Map the host path back to a C:\... drive path.
    let win = if let Some(rest) = s.strip_prefix("/") {
        format!("C:\\{}", rest.replace('/', "\\"))
    } else { s.replace('/', "\\") };
    let w: Vec<u16> = win.encode_utf16().collect();
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}
#[no_mangle]
pub extern "C" fn __windulator_find_first_file_w(name: *const u16, data: *mut u8) -> *mut c_void {
    k32_find_first_file_w(name, data)
}

/// Helper for crates/win32 GetFileInformationByHandle: stat the fd behind a handle.
#[no_mangle]
pub extern "C" fn __windulator_handle_fstat(h: *mut c_void, attrs: *mut u32, size: *mut u64, ino: *mut u64, dev: *mut u64, atime: *mut i64, mtime: *mut i64, ctime: *mut i64) -> i32 {
    let Some(fd) = file_fd(h) else { return -1; };
    
    let mut st = [0u8; 144];
    if unsafe { fstat(fd, st.as_mut_ptr()) } != 0 { return -1; }
    let u64_at = |o: usize| -> u64 { u64::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3], st[o+4], st[o+5], st[o+6], st[o+7]]) };
    let u32_at = |o: usize| -> u32 { u32::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3]]) };
    let mode = u32_at(24);
    unsafe {
        if !attrs.is_null() { *attrs = if (mode & 0o170000) == 0o040000 { 0x10 } else { 0x20 }; }
        if !size.is_null() { *size = u64_at(48); }
        if !ino.is_null() { *ino = u64_at(8); }
        if !dev.is_null() { *dev = u64_at(0); }
        if !atime.is_null() { *atime = u64_at(72) as i64; }
        if !mtime.is_null() { *mtime = u64_at(88) as i64; }
        if !ctime.is_null() { *ctime = u64_at(96) as i64; }
    }
    0
}

/// ntdll bridge: return the host path behind a kernel32 file handle (UTF-8,
/// NUL-terminated) into `buf` (cap bytes); returns the byte length or -1.
#[no_mangle]
pub extern "C" fn __windulator_handle_path(h: *mut c_void, buf: *mut u8, cap: u32) -> i32 {
    let v = h as u64;
    let p = file_paths().lock().unwrap().get(&v).cloned();
    let Some(p) = p else { return -1; };
    let b = p.as_bytes();
    if buf.is_null() || cap == 0 { return b.len() as i32; }
    let n = b.len().min(cap as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as i32
}
/// C bridge: LocalAlloc-style allocation whose memory can be freed by LocalFree
/// (CommandLineToArgvW returns such a block; CMake calls LocalFree on it).
#[no_mangle]
pub extern "C" fn __windulator_local_alloc(bytes: usize) -> *mut c_void {
    k32_heap_alloc(core::ptr::null_mut(), 0, bytes)
}
/// ntdll bridge: read from a kernel32 handle (returns 1 ok / 0 error, sets last error).
#[no_mangle]
pub extern "C" fn __windulator_nt_read(h: *mut c_void, buf: *mut c_void, n: u32, out: *mut u32, off: i64) -> i32 {
    let Some(fd) = file_fd(h) else { set_last_error(6); return 0; };
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[nt] NtReadFile pid={} h={:#x} fd={} n={} off={}\n", windulator_sys::process::id(), h as u64, fd, n, off);
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    let r = if off >= 0 {
        
        unsafe { pread(fd, buf as *mut u8, n as usize, off) }
    } else {
        unsafe { windulator_sys::libc::read(fd, buf as *mut u8, n as usize) }
    };
    if r < 0 { set_last_error(2); return 0; }
    if !out.is_null() { unsafe { *out = r as u32; } }
    1
}
#[no_mangle]
pub extern "C" fn __windulator_nt_write(h: *mut c_void, buf: *const c_void, n: u32, out: *mut u32, off: i64) -> i32 {
    let Some(fd) = file_fd(h) else { set_last_error(6); return 0; };
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[nt] NtWriteFile pid={} h={:#x} fd={} n={} off={}\n", windulator_sys::process::id(), h as u64, fd, n, off);
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    let r = if off >= 0 {
        
        unsafe { pwrite(fd, buf as *const u8, n as usize, off) }
    } else {
        unsafe { windulator_sys::libc::write(fd, buf as *const u8, n as usize) }
    };
    if r < 0 { set_last_error(5); return 0; }
    if !out.is_null() { unsafe { *out = r as u32; } }
    1
}
#[no_mangle]
#[no_mangle]
pub extern "C" fn __windulator_exit_thread(code: u32) -> ! { exit_current_os_thread(code) }
#[no_mangle]
pub extern "C" fn __windulator_new_sync(kind: u32) -> *mut c_void {
    new_sync(kind)
}
#[no_mangle]
pub extern "C" fn __windulator_create_semaphore(init: i32, max: i32, name: *const u16, inherit: i32) -> *mut c_void {
    let n = if name.is_null() { None } else {
        let mut len = 0usize;
        unsafe { while *name.add(len) != 0 { len += 1; } }
        Some(String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(name, len) }))
    };
    let h = create_semaphore_common(core::ptr::null_mut(), init, max, n);
    if inherit != 0 { set_handle_inherit(h as u64, true); }
    h
}
#[no_mangle]
pub extern "C" fn __windulator_open_event_w(name: *const u16) -> *mut c_void {
    if name.is_null() { set_last_error(87); return core::ptr::null_mut(); }
    let mut len = 0usize;
    unsafe { while *name.add(len) != 0 { len += 1; } }
    let n = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(name, len) });
    match named_events_m().lock().unwrap().get(&n).copied() {
        Some(h) => h as *mut c_void,
        None => { set_last_error(2); core::ptr::null_mut() }
    }
}
#[no_mangle]
pub extern "C" fn __windulator_set_last_error(e: u32) {
    set_last_error(e);
}

// C-ABI bridges for ntdll thin wrappers (M16).
#[no_mangle]
pub extern "C" fn __windulator_m16_suspend(h: *mut c_void) -> u32 { k32_suspend_thread(h) }
#[no_mangle]
pub extern "C" fn __windulator_m16_resume(h: *mut c_void) -> u32 { k32_resume_thread(h) }
#[no_mangle]
pub extern "C" fn __windulator_m16_wait(h: *mut c_void, ms: u32) -> u32 {
    let r = k32_wait_for_single_object_impl(h, ms);
    if r == 0 || r == 0x102 { r } else { 0 }
}
#[no_mangle]
pub extern "C" fn __windulator_m16_wait_multiple(count: u32, handles: *const *mut c_void, wait_all: i32, ms: u32) -> u32 {
    // Convert the ntdll HANDLE array (same pointer size) and wait.
    let hs = unsafe { core::slice::from_raw_parts(handles, count as usize) };
    let mut conv: Vec<HANDLE> = Vec::with_capacity(count as usize);
    for h in hs { conv.push(*h as HANDLE); }
    k32_wait_for_multiple_objects_impl(count, conv.as_ptr(), if wait_all != 0 { TRUE } else { FALSE }, ms)
}
#[no_mangle]
pub extern "C" fn __windulator_m16_create_event(manual: i32, initial: i32) -> *mut c_void {
    k32_create_event_w(core::ptr::null_mut(), manual, initial, core::ptr::null())
}
#[no_mangle]
pub extern "C" fn __windulator_m16_set_event(h: *mut c_void) -> i32 { k32_set_event(h) }
#[no_mangle]
pub extern "C" fn __windulator_m16_reset_event(h: *mut c_void) -> i32 { k32_reset_event(h) }
#[no_mangle]
pub extern "C" fn __windulator_m16_close(h: *mut c_void) -> i32 { k32_close_handle(h) }
#[no_mangle]
pub extern "C" fn __windulator_m16_get_context(h: *mut c_void, ctx: *mut c_void) -> i32 {
    k32_get_thread_context_impl(h, ctx)
}
#[no_mangle]
pub extern "C" fn __windulator_m16_set_context(h: *mut c_void, ctx: *const c_void) -> i32 {
    k32_set_thread_context(h, ctx)
}
/// P7: open a thread by Win32 thread id (NtOpenThread).  Returns a thread
/// handle (0xffff_ffff_ffff_fffe for the current thread, else the registered
/// handle) or 0 if unknown.
#[no_mangle]
pub extern "C" fn __windulator_open_thread(tid: u32) -> u64 {
    let cur = unsafe { gettid() as u32 };
    if tid == cur || tid == 0 { return PSEUDO_CURRENT_THREAD; }
    for (h, c) in thread_reg().lock().unwrap().iter() {
        if c.tid.load(Ordering::SeqCst) == tid || (*h as u32 & 0xffffff) == tid { return *h; }
    }
    0
}
/// P7: NtSuspendProcess / NtResumeProcess: suspend/resume all registered
/// threads of the current process (crashpad's process snapshot uses these).
#[no_mangle]
pub extern "C" fn __windulator_suspend_process(_h: *mut c_void, suspend: i32) -> u32 {
    let list: Vec<Arc<ThreadCtl>> = thread_reg().lock().unwrap().values().cloned().collect();
    for c in list {
        if suspend != 0 { let _ = windulator_win32::threads::suspend(&c); }
        else { windulator_win32::threads::resume(&c); }
    }
    0
}
/// P7: NtCreateThreadEx (crashpad): create a thread via CreateThread.
#[no_mangle]
pub extern "C" fn __windulator_create_thread_ex(
    out: *mut *mut c_void, _access: u32, _oa: *mut c_void, _proc: *mut c_void,
    start: usize, arg: *mut c_void, _flags: u32, _zero: usize, _stack: usize, _max: usize, _attr: *mut c_void,
) -> u32 {
    if out.is_null() { return 0xc000_000d; }
    let mut tid: DWORD = 0;
    let h = k32_create_thread(core::ptr::null_mut(), 0, start, arg, 0, &mut tid);
    if h.is_null() { return 0xc000_0017; }
    unsafe { *out = h as *mut c_void; }
    0
}

/// Delete a file/dir by handle (SetFileInformationByHandle FileDispositionInfo).
#[no_mangle]
pub extern "win64" fn __windulator_delete_on_close(h: *mut c_void) -> i32 {
    let v = h as u64;
    let Some(fd) = file_fd(h) else { return 0; };
    
    let path = file_paths().lock().unwrap().remove(&v);
    files_m().lock().unwrap().remove(&v);
    let _ = fd;
    if let Some(p) = path {
        let _ = windulator_sys::fs::remove_file(&p).or_else(|_| windulator_sys::fs::remove_dir(&p));
        return 1;
    }
    0
}
#[no_mangle]
pub extern "win64" fn __windulator_seek_file(h: *mut c_void, off: i64) -> i32 {
    let Some(fd) = file_fd(h) else { return 0; };
    
    if unsafe { lseek(fd, off, 0) } >= 0 { 1 } else { 0 }
}
#[no_mangle]
pub extern "win64" fn __windulator_truncate_file(h: *mut c_void, size: i64) -> i32 {
    let Some(fd) = file_fd(h) else { return 0; };
    
    if unsafe { ftruncate(fd, size) } == 0 { 1 } else { 0 }
}
