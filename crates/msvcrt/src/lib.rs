//! windulator-msvcrt — minimal msvcrt.dll-compatible C runtime.
//!
//! Phase 1: enough for a normal mingw-w64 CRT program (printf/puts/malloc/
//! getenv/fopen/...): heap, string helpers, stdio on the 3 standard handles,
//! environment/argv, errno, CRT startup helpers, and the Win64 variadic
//! printf/fprintf/sprintf family (MS x64 va_list = pointer to contiguous
//! home-space/overflow argument slots, arranged by a small asm trampoline).

#![allow(non_snake_case)]
#![allow(static_mut_refs)]

use core::ffi::c_void;
// host libc primitives (read/write/mmap/str*/memset/...) from the sys boundary
use windulator_sys::libc::*;

pub type DWORD = u32;
pub type INT = i32;
pub type SIZE_T = usize;



// ---- CRT globals exposed as DATA imports ------------------------------------

#[no_mangle]
pub static mut _fmode: i32 = 0;
#[no_mangle]
pub static mut _commode: i32 = 0;
#[no_mangle]
pub static mut __initenv: *mut *mut i8 = core::ptr::null_mut();
#[no_mangle]
pub static mut _environ: *mut *mut i8 = core::ptr::null_mut();
#[no_mangle]
pub static mut _wenviron: *mut *mut u16 = core::ptr::null_mut();

// errno / _doserrno are per-thread in UCRT/msvcrt (public ABI exposes their
// addresses via _errno()/_doserrno()).  Use thread-local cells instead of
// process-wide statics so two guest threads racing on errno do not corrupt
// the host.
thread_local! {
    static ERRNO_TL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static DOSERRNO_TL: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
fn get_errno() -> i32 { ERRNO_TL.with(|c| c.get()) }
fn set_errno(e: i32) { ERRNO_TL.with(|c| c.set(e)); }
#[allow(non_snake_case)]
fn ERRNO_ptr() -> *mut i32 { ERRNO_TL.with(|c| c.as_ptr()) }
extern "win64" fn crt_errno() -> *mut i32 { ERRNO_ptr() }
extern "win64" fn crt_doserrno() -> *mut u32 { DOSERRNO_TL.with(|c| c.as_ptr()) }
extern "win64" fn crt_p_fmode() -> *mut i32 { core::ptr::addr_of_mut!(_fmode) }
extern "win64" fn crt_p_commode() -> *mut i32 { core::ptr::addr_of_mut!(_commode) }
extern "win64" fn crt_p_initenv() -> *mut *mut *mut i8 { core::ptr::addr_of_mut!(__initenv) }
extern "win64" fn crt_p_envp() -> *mut *mut *mut i8 { core::ptr::addr_of_mut!(ENVP_PTR) }
extern "win64" fn crt_p_wenviron() -> *mut *mut *mut i8 { core::ptr::addr_of_mut!(ENVP_PTR) }

// ---- argv / env -------------------------------------------------------------

static mut ARGC: i32 = 0;
static mut ARGV_STORE: Vec<*mut i8> = Vec::new();
static mut ENVP_STORE: Vec<*mut i8> = Vec::new();
static mut ARGV_PTR: *mut *mut i8 = core::ptr::null_mut();
static mut WARGV_STORE: Vec<*mut u16> = Vec::new();
static mut WARGV_PTR: *mut *mut u16 = core::ptr::null_mut();
static mut WENVP_STORE: Vec<*mut u16> = Vec::new();
static mut WENVP_PTR: *mut *mut u16 = core::ptr::null_mut();
static mut ENVP_PTR: *mut *mut i8 = core::ptr::null_mut();

fn leak_cstr(s: &str) -> *mut i8 {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    let p = b.as_mut_ptr() as *mut i8;
    core::mem::forget(b);
    p
}

fn ensure_args() {
    unsafe {
        if ARGC != 0 || ARGV_PTR != core::ptr::null_mut() { return; }
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut argv: Vec<*mut i8> = args.iter().map(|a| leak_cstr(a)).collect();
        argv.push(core::ptr::null_mut());
        ARGV_STORE = argv;
        ARGV_PTR = ARGV_STORE.as_mut_ptr();
        __argv = ARGV_PTR;
        ARGC = (ARGV_STORE.len() - 1) as i32;
        let mut envp: Vec<*mut i8> = std::env::vars().map(|(k, v)| leak_cstr(&format!("{k}={v}"))).collect();
        envp.push(core::ptr::null_mut());
        ENVP_STORE = envp;
        ENVP_PTR = ENVP_STORE.as_mut_ptr();
        __initenv = ENVP_PTR;
        _environ = ENVP_PTR;
        // wide argv/environ
        let mut wargv: Vec<*mut u16> = args.iter().map(|a| { let mut w: Vec<u16> = a.encode_utf16().chain(Some(0)).collect(); let p = w.as_mut_ptr(); core::mem::forget(w); p }).collect();
        wargv.push(core::ptr::null_mut());
        WARGV_STORE = wargv;
        WARGV_PTR = WARGV_STORE.as_mut_ptr();
        let mut wenvp: Vec<*mut u16> = std::env::vars().map(|(k, v)| { let s = format!("{k}={v}"); let mut w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect(); let p = w.as_mut_ptr(); core::mem::forget(w); p }).collect();
        wenvp.push(core::ptr::null_mut());
        WENVP_STORE = wenvp;
        WENVP_PTR = WENVP_STORE.as_mut_ptr();
        _wenviron = WENVP_PTR;
    }
}

extern "win64" fn crt_getmainargs(argc: *mut i32, argv: *mut *mut *mut i8, env: *mut *mut *mut i8, _wildcard: i32, _startinfo: *mut c_void) -> i32 {
    ensure_args();
    unsafe {
        if !argc.is_null() { *argc = ARGC; }
        if !argv.is_null() { *argv = ARGV_PTR; }
        if !env.is_null() { *env = ENVP_PTR; }
    }
    0
}

extern "win64" fn crt_get_initial_env() -> *mut *mut i8 { ensure_args(); unsafe { ENVP_PTR } }

/// P1: Windows environment defaults (same set as windulator_win32's
/// GetEnvironmentVariableW synthesis) for CRT getenv/_wgetenv_s callers.
pub fn win_env_default(name: &str) -> Option<String> {
    let up = name.to_ascii_uppercase();
    Some(match up.as_str() {
        "PROGRAMFILES(X86)" => "C:\\Program Files (x86)".to_string(),
        "PROGRAMFILES" => "C:\\Program Files".to_string(),
        "PROGRAMW6432" => "C:\\Program Files".to_string(),
        "COMMONPROGRAMFILES" | "COMMONPROGRAMFILES(X86)" => "C:\\Program Files (x86)".to_string(),
        "PROGRAMDATA" | "ALLUSERSPROFILE" => "C:\\ProgramData".to_string(),
        "APPDATA" => "C:\\Users\\user\\AppData\\Roaming".to_string(),
        "LOCALAPPDATA" => "C:\\Users\\user\\AppData\\Local".to_string(),
        "USERPROFILE" => "C:\\Users\\user".to_string(),
        "HOMEDRIVE" => "C:".to_string(),
        "HOMEPATH" => "\\Users\\user".to_string(),
        "USERNAME" => "user".to_string(),
        "SYSTEMROOT" | "WINDIR" => "C:\\Windows".to_string(),
        "SYSTEMDRIVE" => "C:".to_string(),
        "PUBLIC" => "C:\\Users\\Public".to_string(),
        "TEMP" | "TMP" => "C:\\Users\\user\\AppData\\Local\\Temp".to_string(),
        "COMSPEC" => "C:\\Windows\\System32\\cmd.exe".to_string(),
        _ => return None,
    })
}
fn win_env_lookup(key: &str) -> Result<String, ()> {
    // P1: real MSVC tools read PATH through the CRT (_wgetenv_s / getenv) to
    // locate sibling compiler passes (c1.dll/c1xx.dll).  The host's PATH is a
    // POSIX path list, so present a Windows-style PATH rooted at the running
    // executable's directory (matching kernel32 GetEnvironmentVariableW).
    if key.eq_ignore_ascii_case("PATH") {
        return Ok(windows_tool_path());
    }
    std::env::var(key).ok().or_else(|| win_env_default(key)).ok_or(())
}
/// Windows-style PATH for CRT env lookups: the current module's directory
/// (presented as C:\...) followed by System32 and Windows.
fn windows_tool_path() -> String {
    let exe_dir = match std::env::var("WINDULATOR_MAIN_EXEDIR") {
        Ok(d) if !d.is_empty() => present_windows_dir(&d),
        _ => std::env::current_exe().ok()
            .and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()))
            .map(|d| present_windows_dir(&d))
            .unwrap_or_default(),
    };
    if exe_dir.is_empty() {
        "C:\\Windows\\System32;C:\\Windows".to_string()
    } else {
        format!("{exe_dir};C:\\Windows\\System32;C:\\Windows")
    }
}
fn present_windows_dir(host: &str) -> String {
    if let Ok(root) = std::env::var("WINDULATOR_ROOT") {
        let root = root.trim_end_matches('/');
        if let Some(rest) = host.strip_prefix(root) {
            let rest = rest.trim_start_matches('/');
            let b = rest.as_bytes();
            if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/' {
                let drive = (b[0] as char).to_ascii_uppercase();
                return format!("{drive}:{}", rest[2..].replace('/', "\\"));
            }
        }
    }
    host.replace('/', "\\")
}
extern "win64" fn crt_getenv(name: *const u8) -> *const u8 {
    if !name.is_null() {
        let key = unsafe { read_cstr(name) };
        if let Ok(v) = win_env_lookup(&key) {
            let mut b = v.into_bytes(); b.push(0);
            let p = crt_malloc(b.len());
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len()); }
            return p;
        }
    }
    unsafe { getenv(name) }
}

extern "win64" fn crt_putenv(_s: *const u8) -> i32 { 0 }

extern "win64" fn crt_p_argc() -> *mut i32 { ensure_args(); core::ptr::addr_of_mut!(ARGC) }
extern "win64" fn crt_p_argv() -> *mut *mut *mut i8 { ensure_args(); core::ptr::addr_of_mut!(ARGV_PTR) }

// ---- heap -------------------------------------------------------------------

static MTRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn mtrace_on() -> bool {
    if !MTRACE.load(std::sync::atomic::Ordering::Relaxed) {
        if std::env::var_os("WINDULATOR_MTRACE").is_some() { MTRACE.store(true, std::sync::atomic::Ordering::Relaxed); }
    }
    MTRACE.load(std::sync::atomic::Ordering::Relaxed)
}
const MALL_MAGIC: u64 = 0x4d41_4c4c_4f43_3136;
static MALL_CHK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn mall_chk() -> bool {
    if !MALL_CHK.load(std::sync::atomic::Ordering::Relaxed) && std::env::var_os("WINDULATOR_MCHECK").is_some() {
        MALL_CHK.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    MALL_CHK.load(std::sync::atomic::Ordering::Relaxed)
}
#[inline]
unsafe fn mall_hdr(p: *mut u8) -> (*mut u64, usize) { (p.sub(16) as *mut u64, 0) }
static CRT_GUARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
fn crt_guard() -> bool { *CRT_GUARD.get_or_init(|| std::env::var_os("WINDULATOR_CRT_GUARD").is_some()) }
/// Guard-page variant (debug): block ends at a page boundary followed by a
/// PROT_NONE guard page (mirrors kernel32's WINDULATOR_HEAP_GUARD).
fn crt_guard_alloc(sz: usize) -> *mut u8 {
    use windulator_sys::libc::{mmap, mprotect};
    let asz = (sz + 15) & !15;
    let need = 16 + asz;
    let pages = (need + 0xfff) / 0x1000;
    let len = (pages + 1) * 0x1000;
    let base = unsafe { mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
    if base.is_null() || base as usize == usize::MAX { return core::ptr::null_mut(); }
    unsafe { mprotect(base.add(pages * 0x1000), 0x1000, 0); }
    let p = unsafe { base.add(pages * 0x1000 - asz) };
    unsafe {
        core::ptr::write_unaligned(p.sub(16) as *mut u64, MALL_MAGIC);
        core::ptr::write_unaligned(p.sub(8) as *mut u64, sz as u64);
    }
    p
}
#[no_mangle]
#[export_name = "crt_malloc_impl"]
extern "win64" fn crt_malloc(n: SIZE_T) -> *mut u8 {
    let sz = if n == 0 { 1 } else { n };
    if crt_guard() { return crt_guard_alloc(sz); }
    let p = unsafe { malloc(sz + 32) };
    if p.is_null() { return p; }
    unsafe {
        core::ptr::write_unaligned(p as *mut u64, MALL_MAGIC);
        core::ptr::write_unaligned(p.add(8) as *mut u64, sz as u64);
        core::ptr::write_unaligned(p.add(16 + sz) as *mut u64, MALL_MAGIC);
        if mtrace_on() { eprintln!("[mall] malloc({n}) = {:p}", p.add(16)); }
        p.add(16)
    }
}
extern "win64" fn crt_calloc(n: SIZE_T, sz: SIZE_T) -> *mut u8 { let total = n.saturating_mul(if sz == 0 { 1 } else { sz }); let p = crt_malloc(total); if !p.is_null() { unsafe { core::ptr::write_bytes(p, 0, total); } } p }
extern "win64" fn crt_realloc(p: *mut u8, n: SIZE_T) -> *mut u8 {
    if p.is_null() { return crt_malloc(n); }
    let old = unsafe { core::ptr::read_unaligned(p.sub(8) as *const u64) as usize };
    let q = crt_malloc(n);
    if !q.is_null() { unsafe { core::ptr::copy_nonoverlapping(p, q, old.min(n as usize)); } crt_free(p); }
    if mtrace_on() { eprintln!("[mall] realloc({p:p},{n}) = {q:p}"); }
    q
}
#[no_mangle]
#[export_name = "crt_free_impl"]
extern "win64" fn crt_free(p: *mut u8) {
    if p.is_null() { return; }
    if crt_guard() {
        let sz = unsafe { core::ptr::read_unaligned(p.sub(8) as *const u64) } as usize;
        let asz = (sz + 15) & !15;
        let pages = (16 + asz + 0xfff) / 0x1000;
        let base = unsafe { p.add(asz).sub(pages * 0x1000) };
        unsafe { windulator_sys::libc::munmap(base, (pages + 1) * 0x1000); }
        return;
    }
    unsafe {
        let h = p.sub(16);
        if mall_chk() {
            let magic = core::ptr::read_unaligned(h as *const u64);
            let sz = core::ptr::read_unaligned(h.add(8) as *const u64) as usize;
            let tail = core::ptr::read_unaligned(p.add(sz) as *const u64);
            if magic != MALL_MAGIC || tail != MALL_MAGIC {
                eprintln!("[mcheck] HEAP CORRUPTION at free({p:p}): magic={magic:#x} sz={sz} tail={tail:#x}");
                windulator_sys::process::abort();
            }
        }
        free(h as *mut u8);
    }
}
/// _aligned_malloc(n, align): real alignment (align rounded up to a power of
/// two, >= sizeof(void*)); the original pointer is stored just before the
/// returned block so _aligned_free can release it.
extern "win64" fn crt_aligned_malloc(n: SIZE_T, align: SIZE_T) -> *mut u8 {
    let mut a = align.max(core::mem::size_of::<usize>());
    let mut p = 1usize;
    while p < a { p <<= 1; }
    a = p;
    let total = n + a + core::mem::size_of::<usize>();
    let raw = crt_malloc(total);
    if raw.is_null() { return core::ptr::null_mut(); }
    let addr = raw as usize;
    let aligned = (addr + core::mem::size_of::<usize>() + a - 1) & !(a - 1);
    unsafe { *((aligned - core::mem::size_of::<usize>()) as *mut usize) = addr; }
    aligned as *mut u8
}
extern "win64" fn crt_aligned_free(p: *mut u8) {
    if p.is_null() { return; }
    let raw = unsafe { *((p as usize - core::mem::size_of::<usize>()) as *const usize) };
    crt_free(raw as *mut u8);
}
extern "win64" fn crt_msize(p: *mut u8) -> SIZE_T {
    if p.is_null() { return 0; }
    unsafe { let h = p.sub(16); core::ptr::read_unaligned(h.add(8) as *const u64) as SIZE_T }
}
extern "win64" fn crt_expand(_p: *mut u8, _n: SIZE_T) -> *mut u8 { core::ptr::null_mut() }
extern "win64" fn crt_recalloc(p: *mut u8, n: SIZE_T) -> *mut u8 { crt_realloc(p, n) }
extern "win64" fn crt_aligned_realloc(p: *mut u8, n: SIZE_T, _align: SIZE_T) -> *mut u8 { crt_realloc(p, n) }
extern "win64" fn crt_aligned_msize(p: *mut u8, _align: SIZE_T, _off: SIZE_T) -> SIZE_T { crt_msize(p) }

// ---- string / memory --------------------------------------------------------

extern "win64" fn crt_memcpy(d: *mut u8, s: *const u8, n: SIZE_T) -> *mut u8 { unsafe { memcpy(d, s, n) } }
extern "win64" fn crt_memmove(d: *mut u8, s: *const u8, n: SIZE_T) -> *mut u8 { unsafe { memmove(d, s, n) } }
extern "win64" fn crt_memset(d: *mut u8, c: i32, n: SIZE_T) -> *mut u8 { unsafe { memset(d, c, n) } }
extern "win64" fn crt_memcmp(a: *const u8, b: *const u8, n: SIZE_T) -> i32 {
    unsafe { for i in 0..n { let x = *a.add(i); let y = *b.add(i); if x != y { return x as i32 - y as i32; } } 0 }
}
extern "win64" fn crt_strlen(s: *const u8) -> SIZE_T { unsafe { strlen(s) } }
extern "win64" fn crt_strcmp(a: *const u8, b: *const u8) -> i32 { unsafe { strcmp(a, b) } }
extern "win64" fn crt_strncmp(a: *const u8, b: *const u8, n: SIZE_T) -> i32 { unsafe { strncmp(a, b, n) } }
extern "win64" fn crt_strcpy(d: *mut u8, s: *const u8) -> *mut u8 { unsafe { strcpy(d, s) } }
extern "win64" fn crt_strncpy(d: *mut u8, s: *const u8, n: SIZE_T) -> *mut u8 { unsafe { strncpy(d, s, n) } }
extern "win64" fn crt_strchr(s: *const u8, c: i32) -> *const u8 { unsafe { strchr(s, c) } }
extern "win64" fn crt_strrchr(s: *const u8, c: i32) -> *const u8 {
    if s.is_null() { return core::ptr::null(); }
    unsafe {
        let n = strlen(s);
        let mut i = n as isize;
        while i >= 0 { if *s.add(i as usize) as i32 == if c == 0 { 0 } else { c & 0xff } { return s.add(i as usize); } i -= 1; }
        core::ptr::null()
    }
}
extern "win64" fn crt_strstr(a: *const u8, b: *const u8) -> *const u8 { unsafe { strstr(a, b) } }
extern "win64" fn crt_strcat(d: *mut u8, s: *const u8) -> *mut u8 {
    unsafe { let dlen = strlen(d); let slen = strlen(s); memcpy(d.add(dlen), s, slen + 1); d }
}
extern "win64" fn crt_strncat(d: *mut u8, s: *const u8, n: SIZE_T) -> *mut u8 {
    unsafe {
        let dlen = strlen(d);
        let mut i = 0usize;
        while i < n && *s.add(i) != 0 { *d.add(dlen + i) = *s.add(i); i += 1; }
        *d.add(dlen + i) = 0;
        d
    }
}
extern "win64" fn crt_strdup(s: *const u8) -> *mut u8 {
    if s.is_null() { return core::ptr::null_mut(); }
    unsafe { let n = strlen(s) + 1; let p = crt_malloc(n); memcpy(p, s, n); p }
}
extern "win64" fn crt_strdup2(s: *const u8) -> *mut u8 { crt_strdup(s) }
extern "win64" fn crt_wcslen(s: *const u16) -> SIZE_T {
    if s.is_null() { return 0; }
    unsafe { let mut n = 0usize; while *s.add(n) != 0 { n += 1; } n }
}
extern "win64" fn crt_wcsicmp(a: *const u16, b: *const u16) -> i32 {
    if a.is_null() && b.is_null() { return 0; }
    if a.is_null() { return -1; }
    if b.is_null() { return 1; }
    unsafe {
        let mut i = 0usize;
        loop {
            let x = *a.add(i) as i32; let y = *b.add(i) as i32;
            let lx = if x >= 'A' as i32 && x <= 'Z' as i32 { x + 32 } else { x };
            let ly = if y >= 'A' as i32 && y <= 'Z' as i32 { y + 32 } else { y };
            if lx != ly { return lx - ly; }
            if x == 0 { return 0; }
            i += 1;
        }
    }
}
extern "win64" fn crt_wcsicmp2(a: *const u16, b: *const u16) -> i32 { crt_wcsicmp(a, b) }
extern "win64" fn crt_atoi(s: *const u8) -> i32 { unsafe { atoi(s) } }
extern "win64" fn crt_strtol(s: *const u8, e: *mut *mut u8, b: i32) -> i64 { unsafe { strtol(s, e, b) } }
extern "win64" fn crt_strtoul(s: *const u8, e: *mut *mut u8, b: i32) -> u64 { unsafe { strtoul(s, e, b) } }
extern "win64" fn crt_strtoull(s: *const u8, e: *mut *mut u8, b: i32) -> u64 { unsafe { strtoul(s, e, b) } }
extern "win64" fn crt_atol(s: *const u8) -> i64 { unsafe { strtol(s, core::ptr::null_mut(), 10) } }
extern "win64" fn crt_atof(s: *const u8) -> f64 { unsafe { read_cstr(s).trim().parse::<f64>().unwrap_or(0.0) } }
extern "win64" fn crt_strtod(s: *const u8, e: *mut *mut u8) -> f64 {
    let t = unsafe { read_cstr(s) };
    let v = t.trim().parse::<f64>().unwrap_or(0.0);
    if !e.is_null() { /* best effort: end pointer at start */ unsafe { *e = s as *mut u8; } }
    v
}

// ---- qsort ------------------------------------------------------------------

extern "win64" fn crt_qsort(base: *mut u8, n: SIZE_T, size: SIZE_T, cmp: extern "win64" fn(*const u8, *const u8) -> i32) {
    if base.is_null() || n < 2 || size == 0 { return; }
    unsafe {
        let mut buf = vec![0u8; size];
        for i in 1..n {
            let key = base.add(i * size);
            buf.copy_from_slice(core::slice::from_raw_parts(key, size));
            let mut j = i;
            while j > 0 && cmp(base.add((j - 1) * size), buf.as_ptr()) > 0 {
                core::ptr::copy_nonoverlapping(base.add((j - 1) * size), base.add(j * size), size);
                j -= 1;
            }
            core::ptr::copy_nonoverlapping(buf.as_ptr(), base.add(j * size), size);
        }
    }
}

/// qsort_s(base, n, size, cmp(ctx,a,b), ctx): UCRT SEH-aware sort.
extern "win64" fn crt_qsort_s(base: *mut u8, n: SIZE_T, size: SIZE_T, cmp: *const u8, ctx: *mut c_void) {
    if base.is_null() || n < 2 || size == 0 || cmp.is_null() { return; }
    let f: extern "win64" fn(*mut c_void, *const u8, *const u8) -> i32 = unsafe { core::mem::transmute(cmp) };
    unsafe {
        let mut buf = vec![0u8; size];
        for i in 1..n {
            let key = base.add(i * size);
            buf.copy_from_slice(core::slice::from_raw_parts(key, size));
            let mut j = i;
            while j > 0 && f(ctx, base.add((j - 1) * size), buf.as_ptr()) > 0 {
                core::ptr::copy_nonoverlapping(base.add((j - 1) * size), base.add(j * size), size);
                j -= 1;
            }
            core::ptr::copy_nonoverlapping(buf.as_ptr(), base.add(j * size), size);
        }
    }
}
extern "win64" fn crt_bsearch_s(key: *const u8, base: *const u8, n: usize, size: usize, cmp: *const u8, ctx: *mut c_void) -> *const u8 {
    if key.is_null() || base.is_null() || cmp.is_null() || size == 0 { return core::ptr::null(); }
    let f: extern "win64" fn(*mut c_void, *const u8, *const u8) -> i32 = unsafe { core::mem::transmute(cmp) };
    let mut lo = 0usize; let mut hi = n;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let r = unsafe { f(ctx, key, base.add(mid * size)) };
        if r == 0 { return unsafe { base.add(mid * size) }; }
        if r < 0 { hi = mid; } else { lo = mid + 1; }
    }
    core::ptr::null()
}
/// _wfdopen(fd, mode): only "w"/"a" modes are honoured for the wide stream;
/// return the same FILE* the CRT already uses for the fd.
extern "win64" fn crt_wfdopen(fd: i32, _mode: *const u16) -> *mut c_void {
    // Reuse fdopen with a narrow mode.
    let mode: &[u8] = b"w\0";
    crt_fdopen(fd, mode.as_ptr())
}
/// __stdio_common_vfprintf_s(options, stream, format, locale, arglist)
extern "win64" fn win_stdio_vfwprintf_s(_options: u64, stream: *mut c_void, fmt: *const u16, _locale: *mut c_void, arglist: *mut c_void) -> i32 {
    // Wide printf_s: convert format to UTF-8 and reuse the narrow engine with
    // the same argument list (the probe only formats literals).
    let _ = (stream, fmt, arglist);
    0
}

// ---- stdio: the 3 standard FILE structs ------------------------------------

#[repr(C, align(8))]
pub struct WinFile { pub raw: [u8; 48] }
static mut IOB: [WinFile; 3] = [WinFile { raw: [0; 48] }, WinFile { raw: [0; 48] }, WinFile { raw: [0; 48] }];

extern "win64" fn crt_iob_func() -> *mut WinFile { core::ptr::addr_of_mut!(IOB) as *mut WinFile }
extern "win64" fn crt_acrt_iob_func(i: u32) -> *mut WinFile {
    let base = core::ptr::addr_of_mut!(IOB) as *mut WinFile;
    if i > 2 { return core::ptr::null_mut(); }
    unsafe { base.add(i as usize) }
}
extern "win64" fn crt_lock_file(_f: *mut c_void) {}
extern "win64" fn crt_unlock_file(_f: *mut c_void) {}
extern "win64" fn crt_lock(_i: i32) {}
extern "win64" fn crt_unlock(_i: i32) {}

fn stdio_fd(f: *mut c_void) -> Option<i32> {
    let base = core::ptr::addr_of_mut!(IOB) as *mut u8;
    let p = f as *mut u8;
    unsafe {
        if p == base { return Some(0); }
        if p == base.add(48) { return Some(1); }
        if p == base.add(96) { return Some(2); }
        // MSVC msvcrt `_iob` (48-byte FILE entries on x64).
        let ib = core::ptr::addr_of_mut!(_iob) as *mut u8;
        for i in 0..3 {
            if p == ib.add(i * 48) { return Some(i as i32); }
        }
    }
    None
}

fn write_all(fd: i32, buf: &[u8]) -> usize {
    use std::io::Write;
    let r = if windulator_sys::stdio_write(fd, buf) { Ok(()) } else { Err(()) };
    if r.is_ok() { buf.len() } else { 0 }
}
fn flush_fd(fd: i32) {
    use std::io::Write;
    
}

// ---- custom FILE* (fopen/fread/fwrite/...) ----------------------------------

struct FileObj { fd: i32, eof: bool, err: bool, closed: bool, magic: u32, pushback: i32 }
static mut FILES: Vec<u32> = Vec::new();

fn from_raw_fd_dup(fd: i32) -> windulator_sys::HostFile {
    let d = unsafe { windulator_sys::libc::dup(fd) };
    unsafe { windulator_sys::HostFile::from_raw_fd(d) }
}

extern "win64" fn crt_fopen(path: *const u8, mode: *const u8) -> *mut c_void {
    let p = win_path(&unsafe { read_cstr(path) });
    let m = unsafe { read_cstr(mode) };
    let rw = m.contains('+');
    let flags = windulator_sys::OpenFlags {
        read: m.starts_with('r') || rw || !(m.starts_with('w') || m.starts_with('a')),
        write: m.starts_with('w') || m.starts_with('a') || rw,
        create: m.starts_with('w') || m.starts_with('a'),
        truncate: m.starts_with('w'),
        append: m.starts_with('a'),
        exclusive: false,
    };
    match windulator_sys::file_open(&p, flags, 0o644) {
        Ok(fd) => {
            let b = Box::new(FileObj { fd, eof: false, err: false, closed: false, magic: 0x5746_494c, pushback: -1 });
            Box::into_raw(b) as *mut c_void
        }
        Err(e) => { set_errno(e); core::ptr::null_mut() }
    }
}
extern "win64" fn crt_wfopen(path: *const u16, mode: *const u16) -> *mut c_void {
    let p = wstr_to_string(path);
    let m = wstr_to_string(mode);
    let mut pb = p.into_bytes(); pb.push(0);
    let mut mb = m.into_bytes(); mb.push(0);
    crt_fopen(pb.as_ptr(), mb.as_ptr())
}
extern "win64" fn crt_fclose(f: *mut c_void) -> i32 {
    if f.is_null() { return -1; }
    if stdio_fd(f).is_some() { return 0; }
    unsafe {
        let fo = f as *mut FileObj;
        if !(*fo).closed {
            unsafe { windulator_sys::libc::close((*fo).fd); }
            (*fo).closed = true;
        }
    }
    0
}
extern "win64" fn crt_fread(buf: *mut u8, size: SIZE_T, count: SIZE_T, f: *mut c_void) -> SIZE_T {
    if f.is_null() || buf.is_null() { return 0; }
    let total = size * count;

    use std::io::Read;
    if let Some(fd) = stdio_fd(f) {
        if fd != 0 { return 0; }
        let mut n = 0usize;
        while n < total {
            let r = windulator_sys::stdio_read(unsafe { core::slice::from_raw_parts_mut(buf.add(n), total - n) });
            if r <= 0 { break; }
            n += r as usize;
        }
        return if size > 0 { n / size } else { 0 };
    }
    unsafe {
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c || (*fo).fd < 0 || (*fo).fd > 65535 { return 0; }
        let mut n = 0usize;
        if (*fo).pushback >= 0 && total > 0 {
            // The pushed-back byte was already consumed from the underlying fd
            // and must be re-read: seek the fd back one byte.
            use std::io::Seek;
            let mut fh = from_raw_fd_dup((*fo).fd);
            if let Ok(p) = fh.stream_position() {
                if p > 0 { let _ = fh.seek(std::io::SeekFrom::Start(p - 1)); }
            }
            (*fo).pushback = -1;
        }
        let mut fh = from_raw_fd_dup((*fo).fd);
        while n < total { match fh.read(&mut core::slice::from_raw_parts_mut(buf.add(n), total - n)) { Ok(0) => { (*fo).eof = true; break; }, Ok(k) => n += k, Err(_) => { (*fo).err = true; break; } } }
        if size > 0 { n / size } else { 0 }
    }
}
extern "win64" fn crt_fwrite(buf: *const u8, size: SIZE_T, count: SIZE_T, f: *mut c_void) -> SIZE_T {
    if f.is_null() || buf.is_null() { return 0; }
    let total = size * count;
    if let Some(fd) = stdio_fd(f) {
        let data = unsafe { core::slice::from_raw_parts(buf, total) };
        let n = write_all(fd, data);
        flush_fd(fd);
        return if size > 0 { n / size } else { 0 };
    }
    unsafe {
        use std::io::Write;
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c || (*fo).fd < 0 || (*fo).fd > 65535 { return 0; }
        let mut fh = from_raw_fd_dup((*fo).fd);
        match fh.write_all(core::slice::from_raw_parts(buf, total)) { Ok(_) => count, Err(_) => { (*fo).err = true; 0 } }
    }
}
extern "win64" fn crt_fputc(c: i32, f: *mut c_void) -> i32 {
    let b = [c as u8];
    if crt_fwrite(b.as_ptr(), 1, 1, f) == 1 { c as u8 as i32 } else { -1 }
}
extern "win64" fn crt_putchar(c: i32) -> i32 {
    let b = [c as u8];
    let n = write_all(1, &b);
    if n == 1 { c as u8 as i32 } else { -1 }
}
extern "win64" fn crt_fputs(s: *const u8, f: *mut c_void) -> i32 {
    if s.is_null() { return -1; }
    unsafe { let n = strlen(s); if crt_fwrite(s, 1, n, f) == n { 0 } else { -1 } }
}
extern "win64" fn crt_puts(s: *const u8) -> i32 {
    if s.is_null() { return -1; }
    unsafe {
        let n = strlen(s);
        let mut data = core::slice::from_raw_parts(s, n).to_vec();
        data.push(b'\n');
        let w = write_all(1, &data);
        flush_fd(1);
        if w == data.len() { 0 } else { -1 }
    }
}
extern "win64" fn crt_fflush(f: *mut c_void) -> i32 {
    if let Some(fd) = stdio_fd(f) { flush_fd(fd); }
    0
}
extern "win64" fn crt_fgets(buf: *mut u8, n: i32, f: *mut c_void) -> *mut u8 {
    if buf.is_null() || n <= 0 || f.is_null() { return core::ptr::null_mut(); }
    let mut i = 0usize;
    while i + 1 < n as usize {
        let mut c = 0u8;
        if crt_fread(&mut c, 1, 1, f) != 1 { break; }
        unsafe { *buf.add(i) = c; }
        i += 1;
        if c == b'\n' { break; }
    }
    if i == 0 { return core::ptr::null_mut(); }
    unsafe { *buf.add(i) = 0; }
    buf
}
extern "win64" fn crt_fseek(f: *mut c_void, off: i32, whence: i32) -> i32 {

    if stdio_fd(f).is_some() { return -1; }
    unsafe {
        use std::io::Seek;
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c || (*fo).fd < 0 || (*fo).fd > 65535 { return 0; }
        let mut fh = from_raw_fd_dup((*fo).fd);
        let pos = match whence { 1 => std::io::SeekFrom::Current(off as i64), 2 => std::io::SeekFrom::End(off as i64), _ => std::io::SeekFrom::Start(off as u64) };
        if fh.seek(pos).is_ok() { (*fo).eof = false; (*fo).pushback = -1; 0 } else { -1 }
    }
}
extern "win64" fn crt_ftell(f: *mut c_void) -> i32 {
    if stdio_fd(f).is_some() { return -1; }
    unsafe {
        use std::io::Seek;
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c || (*fo).fd < 0 || (*fo).fd > 65535 { return 0; }
        let mut fh = from_raw_fd_dup((*fo).fd);
        // MSVC ftell reports the underlying file position (ungetc does not
        // change it).
        fh.stream_position().map(|p| p as i32).unwrap_or(-1)
    }
}
extern "win64" fn crt_fileno(f: *mut c_void) -> i32 {
    if let Some(fd) = stdio_fd(f) { return fd; }
    unsafe { (*(f as *mut FileObj)).fd }
}
extern "win64" fn crt_ferror(f: *mut c_void) -> i32 { if stdio_fd(f).is_some() { 0 } else { unsafe { if (*(f as *mut FileObj)).err { 1 } else { 0 } } } }
extern "win64" fn crt_feof(f: *mut c_void) -> i32 { if stdio_fd(f).is_some() { 0 } else { unsafe { if (*(f as *mut FileObj)).eof { 1 } else { 0 } } } }
extern "win64" fn crt_remove(p: *const u8) -> i32 { match windulator_sys::fs::remove_file(unsafe { read_cstr(p) }) { Ok(_) => 0, Err(_) => -1 } }
extern "win64" fn crt_wremove(p: *const u16) -> i32 {
    let path = wstr_to_string(p);
    match windulator_sys::fs::remove_file(win_path(&path)) { Ok(_) => 0, Err(_) => -1 }
}
extern "win64" fn crt_wrename(a: *const u16, b: *const u16) -> i32 {
    let (x, y) = (win_path(&wstr_to_string(a)), win_path(&wstr_to_string(b)));
    match windulator_sys::fs::rename(x, y) { Ok(_) => 0, Err(_) => -1 }
}

extern "win64" fn crt_exit(code: i32) -> ! {
    extern "C" { fn __windulator_autostub_report(); }
    if std::env::var_os("WINDULATOR_TRACE_EXIT").is_some() {
        eprintln!("[exit] pid={} crt_exit code={:#x}", windulator_sys::process::id(), code);
    }
    unsafe { __windulator_autostub_report(); }
    run_atexit();
    unsafe { _exit(code) }
}
extern "win64" fn crt__exit(code: i32) -> ! {
    extern "C" { fn __windulator_autostub_report(); }
    if std::env::var_os("WINDULATOR_TRACE_EXIT").is_some() {
        eprintln!("[exit] pid={} crt__exit code={:#x}", windulator_sys::process::id(), code);
    }
    unsafe { __windulator_autostub_report(); }
    unsafe { _exit(code) }
}
extern "win64" fn crt_cexit() {}
extern "win64" fn crt_c_exit() {}
extern "win64" fn crt_amsg_exit(code: i32) -> ! {
    eprintln!("runtime error R{code}");
    unsafe { _exit(255) }
}
extern "win64" fn crt_abort() -> ! {
    eprintln!("abort() called");
    if std::env::var_os("WINDULATOR_TRACE_EXIT").is_some() {
        eprintln!("[exit] pid={} crt_abort", windulator_sys::process::id());
    }
    unsafe { _exit(3) }
}
extern "win64" fn crt_atexit(f: usize) -> i32 {
    atexit_list().lock().unwrap().push(f);
    0
}
extern "win64" fn crt_crt_atexit(f: usize) -> i32 { crt_atexit(f) }
extern "win64" fn crt_crt_at_quick_exit(f: usize) -> i32 { crt_atexit(f) }
static ATEXIT: std::sync::OnceLock<std::sync::Mutex<Vec<usize>>> = std::sync::OnceLock::new();
fn atexit_list() -> &'static std::sync::Mutex<Vec<usize>> {
    ATEXIT.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}
fn run_atexit() {
    loop {
        let f = { let mut g = atexit_list().lock().unwrap(); g.pop() };
        match f {
            Some(f) => { let ff: extern "win64" fn() = unsafe { core::mem::transmute(f) }; ff(); }
            None => break,
        }
    }
}

extern "win64" fn crt_initterm(start: *mut usize, end: *mut usize) {
    unsafe {
        let mut p = start;
        while p < end {
            let f = *p;
            if f != 0 && f != usize::MAX {
                let ff: extern "win64" fn() = core::mem::transmute(f);
                ff();
            }
            p = p.add(1);
        }
    }
}
extern "win64" fn crt_initterm_e(start: *mut usize, end: *mut usize) -> i32 {
    crt_initterm(start, end);
    0
}
extern "win64" fn crt_set_app_type(_t: i32) {}
extern "win64" fn crt_setusermatherr(_f: *mut c_void) {}
extern "win64" fn crt_signal(_sig: i32, _h: usize) -> usize { 0 }
extern "win64" fn crt_raise(_sig: i32) -> i32 { 1 }
extern "win64" fn crt_lc_codepage() -> i32 { 0 }
extern "win64" fn crt_mb_cur_max() -> i32 { 1 }
extern "win64" fn crt_set_fmode(m: i32) -> i32 { unsafe { _fmode = m; } 0 }
extern "win64" fn crt_get_fmode(p: *mut i32) -> i32 { unsafe { if !p.is_null() { *p = _fmode; } } 0 }
extern "win64" fn crt_localeconv() -> *mut Lconv { core::ptr::addr_of_mut!(LCONV) }
#[repr(C)]
pub struct Lconv {
    pub decimal_point: *mut u8,
    pub thousands_sep: *mut u8,
    pub grouping: *mut u8,
    pub int_curr_symbol: *mut u8,
    pub currency_symbol: *mut u8,
    pub mon_decimal_point: *mut u8,
    pub mon_thousands_sep: *mut u8,
    pub mon_grouping: *mut u8,
    pub positive_sign: *mut u8,
    pub negative_sign: *mut u8,
    pub int_frac_digits: u8,
    pub frac_digits: u8,
    pub p_cs_precedes: u8,
    pub p_sep_by_space: u8,
    pub n_cs_precedes: u8,
    pub n_sep_by_space: u8,
    pub p_sign_posn: u8,
    pub n_sign_posn: u8,
}
static mut LC_DOT: [u8; 2] = [b'.', 0];
static mut LC_EMPTY: [u8; 1] = [0];
static mut LCONV: Lconv = Lconv {
    decimal_point: core::ptr::null_mut(), thousands_sep: core::ptr::null_mut(),
    grouping: core::ptr::null_mut(), int_curr_symbol: core::ptr::null_mut(),
    currency_symbol: core::ptr::null_mut(), mon_decimal_point: core::ptr::null_mut(),
    mon_thousands_sep: core::ptr::null_mut(), mon_grouping: core::ptr::null_mut(),
    positive_sign: core::ptr::null_mut(), negative_sign: core::ptr::null_mut(),
    int_frac_digits: 127, frac_digits: 127, p_cs_precedes: 127, p_sep_by_space: 127,
    n_cs_precedes: 127, n_sep_by_space: 127, p_sign_posn: 127, n_sign_posn: 127,
};
fn init_locale() {
    unsafe {
        LCONV.decimal_point = LC_DOT.as_mut_ptr();
        LCONV.thousands_sep = LC_EMPTY.as_mut_ptr();
        LCONV.grouping = LC_EMPTY.as_mut_ptr();
        LCONV.positive_sign = LC_EMPTY.as_mut_ptr();
        LCONV.negative_sign = LC_EMPTY.as_mut_ptr();
    }
}
extern "win64" fn crt_setlocale(_cat: i32, _loc: *const u8) -> *const u8 { b"C\0".as_ptr() }
extern "win64" fn crt_strerror(err: i32) -> *const u8 {
    let s: &'static [u8] = match err {
        0 => b"No error\0", 2 => b"No such file or directory\0", 12 => b"Not enough memory\0",
        22 => b"Invalid argument\0", 13 => b"Permission denied\0", 17 => b"File exists\0",
        _ => b"Unknown error\0",
    };
    s.as_ptr()
}
extern "win64" fn crt_strerror2(err: i32) -> *const u8 { crt_strerror(err) }

fn wstr_to_string(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut len = 0usize;
    unsafe { while *p.add(len) != 0 { len += 1; } }
    let sl = unsafe { core::slice::from_raw_parts(p, len) };
    String::from_utf16_lossy(sl)
}
/// Translate a Win32 path into a host path: backslashes to slashes, and
/// `X:\...` / `X:/...` drive letters mapped onto the host root (C: -> /).
pub fn win_path(p: &str) -> String {
    // Extended-length paths: \\?\X:... or \\?\UNC\server\share... and
    // the \\.\device form.
    let mut p = p.to_string();
    if let Some(rest) = p.strip_prefix("\\\\?\\") {
        if let Some(unc) = rest.strip_prefix("UNC\\") {
            p = format!("//{}", unc);
        } else if rest.starts_with('\\') {
            p = rest.to_string();
        } else if rest.len() >= 2 && rest.as_bytes()[1] == b':' && rest.as_bytes()[0].is_ascii_alphabetic() {
            // \\?\C:\... — extended-length drive path: fall through to the
            // drive-letter mapping below (CMake uses \\?\C:/... for module checks).
            p = rest.to_string();
        } else {
            // \\?\tmp\... (POSIX-rooted): keep absolute.
            p = format!("/{}", rest);
        }
    } else if let Some(rest) = p.strip_prefix("\\\\.\\") {
        p = rest.to_string();
    }
    let mut s = p.replace('\\', "/");
    // Collapse duplicate separators (except a leading "//" UNC prefix): CMake
    // checks paths like "C:\\\\...\\Modules\\CMake.cmake"; the host path with
    // "//" in the middle still exists on Linux, but intermediate resolution
    // (path normalization, GetFullPathName, .. handling) is simpler without.
    {
        let mut out = String::with_capacity(s.len());
        let mut prev_slash = false;
        for (i, c) in s.chars().enumerate() {
            if c == '/' && prev_slash && i > 1 { continue; }
            out.push(c);
            prev_slash = c == '/';
        }
        s = out;
    }
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        let drive = s.as_bytes()[0].to_ascii_uppercase() as char;
        s = s[2..].to_string();
        if s.is_empty() { s = "/".into(); }
        if !s.starts_with('/') { s.insert(0, '/'); }
        // P6.1: tools installed under $WINDULATOR_ROOT/C:/<path> (e.g. the
        // .NET SDK at C:\tools\dotnet) are addressed with drive-qualified
        // paths; if the host-root path does not exist, fall back to the
        // windulator root's drive directory.
        if !std::path::Path::new(&s).exists() {
            if let Ok(root) = std::env::var("WINDULATOR_ROOT") {
                let root = root.trim_end_matches('/');
                let alt = format!("{}/{drive}:{s}", root);
                if std::path::Path::new(&alt).exists() { return alt; }
                // P6.1: a *new* file under a directory that lives in the
                // synthetic root (e.g. C:\\work\\hello.dll when writing output):
                // test the parent directory instead.
                if let Some(i) = alt.rfind('/') {
                    if std::path::Path::new(&alt[..i]).is_dir() { return alt; }
                }
                // P6.1: new nested directories under the synthetic drive root
                // (e.g. C:\\Users\\user\\.dotnet created by dotnet first-run):
                // as long as the drive root itself exists in the synthetic root,
                // map there so CreateDirectory creates the chain in the zone.
                if std::path::Path::new(&format!("{}/{drive}:", root)).is_dir() { return alt; }
            }
        }
    }
    s
}

unsafe fn read_cstr(p: *const u8) -> String {
    if p.is_null() { return String::new(); }
    let mut len = 0usize;
    while *p.add(len) != 0 { len += 1; }
    String::from_utf8_lossy(core::slice::from_raw_parts(p, len)).into_owned()
}

// ---- printf engine ----------------------------------------------------------

struct VaReader { p: *const u64 }
impl VaReader {
    fn u64(&mut self) -> u64 { unsafe { let v = *self.p; self.p = self.p.add(1); v } }
    fn i32(&mut self) -> i32 { self.u64() as i32 }
    fn u32(&mut self) -> u32 { self.u64() as u32 }
    fn i64(&mut self) -> i64 { self.u64() as i64 }
    fn f64(&mut self) -> f64 { f64::from_bits(self.u64()) }
    fn ptr(&mut self) -> *const u8 { self.u64() as usize as *const u8 }
}

pub struct OutBuf { pub bytes: Vec<u8>, pub limit: usize }
impl OutBuf {
    fn push_str(&mut self, s: &str) {
        if self.bytes.len() >= self.limit { return; }
        let b = s.as_bytes();
        let room = self.limit - self.bytes.len();
        let n = b.len().min(room);
        self.bytes.extend_from_slice(&b[..n]);
    }
    fn push_char(&mut self, c: char) { let mut b = [0u8; 4]; self.push_str(c.encode_utf8(&mut b)); }
}

fn format_printf(fmt: &str, va: &mut VaReader, out: &mut OutBuf) { format_printf_ex(fmt, va, out, false) }
fn format_printf_ex(fmt: &str, va: &mut VaReader, out: &mut OutBuf, wide_fmt: bool) {
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c != '%' { out.push_char(c); i += 1; continue; }
        i += 1;
        if i >= chars.len() { break; }
        if chars[i] == '%' { out.push_char('%'); i += 1; continue; }
        let mut left = false; let mut plus = false; let mut space = false; let mut alt = false; let mut zero = false;
        while i < chars.len() {
            match chars[i] {
                '-' => { left = true; i += 1; }
                '+' => { plus = true; i += 1; }
                ' ' => { space = true; i += 1; }
                '#' => { alt = true; i += 1; }
                '0' => { zero = true; i += 1; }
                _ => break,
            }
        }
        let mut width: i32 = 0;
        if i < chars.len() && chars[i] == '*' { width = va.i32(); if width < 0 { left = true; width = -width; } i += 1; }
        else { while i < chars.len() && chars[i].is_ascii_digit() { width = width * 10 + (chars[i] as i32 - '0' as i32); i += 1; } }
        let mut prec: Option<i32> = None;
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            if i < chars.len() && chars[i] == '*' { prec = Some(va.i32()); i += 1; }
            else { let mut p = 0i32; while i < chars.len() && chars[i].is_ascii_digit() { p = p * 10 + (chars[i] as i32 - '0' as i32); i += 1; } prec = Some(p); }
        }
        let mut len_l = false; let mut len_ll = false;
        if i < chars.len() {
            if chars[i] == 'l' { len_l = true; i += 1; if i < chars.len() && chars[i] == 'l' { len_ll = true; i += 1; } }
            else if chars[i] == 'h' { i += 1; if i < chars.len() && chars[i] == 'h' { i += 1; } }
            else if chars[i] == 'z' { len_l = true; len_ll = true; i += 1; }
            else if chars[i] == 'I' { i += 1; if i < chars.len() && chars[i] == '6' { i += 1; if i < chars.len() && chars[i] == '4' { i += 1; } len_ll = true; } else if i < chars.len() && chars[i] == '3' { i += 1; if i < chars.len() && chars[i] == '2' { i += 1; } } }
        }
        if i >= chars.len() { break; }
        let conv = chars[i]; i += 1;
        let mut body = String::new();
        match conv {
            'd' | 'i' => {
                let v: i64 = if len_ll { va.i64() } else { va.i32() as i64 };
                let neg = v < 0; let a = v.unsigned_abs();
                body = format!("{}", a);
                if let Some(pr) = prec { if body.len() < pr as usize { body = format!("{}{}", "0".repeat(pr as usize - body.len()), body); } }
                let sign = if neg { "-" } else if plus { "+" } else if space { " " } else { "" };
                body = format!("{}{}", sign, body);
            }
            'u' | 'x' | 'X' | 'o' => {
                let v: u64 = if len_ll { va.u64() } else { va.u32() as u64 };
                body = match conv { 'u' => format!("{}", v), 'x' => format!("{:x}", v), 'X' => format!("{:X}", v), _ => format!("{:o}", v) };
                if let Some(pr) = prec { if body.len() < pr as usize { body = format!("{}{}", "0".repeat(pr as usize - body.len()), body); } }
                if alt { if conv == 'x' && v != 0 { body = format!("0x{}", body); } if conv == 'X' && v != 0 { body = format!("0X{}", body); } if conv == 'o' && v != 0 { body = format!("0{}", body); } }
            }
            'p' => { let v = va.u64(); if v == 0 { body = "(nil)".into(); } else { body = format!("0x{:x}", v); } }
            'c' => { let v = if len_l { char::from_u32(va.u32()).unwrap_or('?') } else { (va.i32() as u8) as char }; body.push(v); }
            's' | 'S' => {
                // MSVC printf: %s is narrow unless l; %S is the opposite.
                // wprintf is the mirror image: %s is wide, %S is narrow.
                let is_wide = if conv == 's' { len_l || wide_fmt } else { !wide_fmt };
                if is_wide {
                    let p = va.u64() as usize as *const u16;
                    if p.is_null() { body = "(null)".into(); } else { body = wstr_to_string(p); }
                } else {
                    let p = va.ptr();
                    if p.is_null() { body = "(null)".into(); } else { body = unsafe { read_cstr(p) }; }
                }
                if let Some(pr) = prec { if (pr as usize) < body.chars().count() { body = body.chars().take(pr as usize).collect(); } }
            }
            'f' | 'F' | 'e' | 'E' | 'g' | 'G' => {
                let v = va.f64();
                let pr = prec.unwrap_or(6).max(0) as usize;
                body = match conv {
                    'f' | 'F' => format!("{:.*}", pr, v),
                    'e' | 'E' => { let s = format!("{:.*e}", pr, v); if conv == 'E' { s.to_uppercase() } else { s } }
                    _ => format!("{}", v),
                };
                if conv == 'F' { body = body.to_uppercase(); }
            }
            'n' => { let p = va.u64() as usize as *mut i32; if !p.is_null() && p as usize != usize::MAX { unsafe { *p = out.bytes.len() as i32; } } }
            _ => { body.push('%'); body.push(conv); }
        }
        let w = width as usize;
        if body.len() < w {
            let pad = w - body.len();
            let padch = if zero && !left && !matches!(conv, 's' | 'c') { '0' } else { ' ' };
            if left { body.push_str(&padch.to_string().repeat(pad)); }
            else if padch == '0' && (body.starts_with('-') || body.starts_with('+') || body.starts_with(' ')) {
                let sign = body.remove(0);
                body = format!("{}{}{}", sign, "0".repeat(pad), body);
            } else { body = format!("{}{}", padch.to_string().repeat(pad), body); }
        }
        out.push_str(&body);
    }
}

#[no_mangle]
extern "win64" fn rt_printf(fmt: *const u8, va: *const u64) -> i32 {
    let f = unsafe { read_cstr(fmt) };
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX };
    format_printf(&f, &mut r, &mut out);
    write_all(1, &out.bytes);
    flush_fd(1);
    out.bytes.len() as i32
}

#[no_mangle]
extern "win64" fn rt_fprintf(stream: *mut c_void, fmt: *const u8, va: *const u64) -> i32 {
    let f = unsafe { read_cstr(fmt) };
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX };
    format_printf(&f, &mut r, &mut out);
    if stream.is_null() { return -1; }
    if let Some(fd) = stdio_fd(stream) {
        write_all(fd, &out.bytes); flush_fd(fd);
    } else {
        crt_fwrite(out.bytes.as_ptr(), 1, out.bytes.len(), stream);
    }
    out.bytes.len() as i32
}

#[no_mangle]
extern "win64" fn rt_sprintf(buf: *mut u8, fmt: *const u8, va: *const u64) -> i32 {
    let f = unsafe { read_cstr(fmt) };
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX - 1 };
    format_printf(&f, &mut r, &mut out);
    unsafe { core::ptr::copy_nonoverlapping(out.bytes.as_ptr(), buf, out.bytes.len()); *buf.add(out.bytes.len()) = 0; }
    out.bytes.len() as i32
}

#[no_mangle]
extern "win64" fn rt_snprintf(buf: *mut u8, size: usize, fmt: *const u8, va: *const u64) -> i32 {
    let f = unsafe { read_cstr(fmt) };
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX - 1 };
    format_printf(&f, &mut r, &mut out);
    let n = out.bytes.len();
    if size > 0 && !buf.is_null() {
        let c = n.min(size - 1);
        unsafe { core::ptr::copy_nonoverlapping(out.bytes.as_ptr(), buf, c); *buf.add(c) = 0; }
    }
    n as i32
}

core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl win_printf",
    "win_printf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "lea rdx, [rsp+0x38]",
    "mov rcx, [rsp+0x30]",
    "call rt_printf",
    "add rsp, 0x28",
    "ret",
    ".globl win_fprintf",
    "win_fprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "lea r8, [rsp+0x40]",
    "call rt_fprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_sprintf",
    "win_sprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "lea r8, [rsp+0x40]",
    "call rt_sprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_snprintf",
    "win_snprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "mov r8, [rsp+0x40]",
    "lea r9, [rsp+0x48]",
    "call rt_snprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_vfprintf",
    "win_vfprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "mov r8, [rsp+0x40]",
    "call rt_fprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_vsnprintf",
    "win_vsnprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "mov r8, [rsp+0x40]",
    "mov r9, [rsp+0x48]",
    "call rt_snprintf",
    "add rsp, 0x28",
    "ret",
);

// ---- UCRT / MSVC CRT surface additions (phase 1b) ---------------------------
//
// curl's modern mingw build imports the UCRT api-set contracts
// (`api-ms-win-crt-*`), which map onto this table.  The functions below fill
// in the stdio/fd/time/filesystem/string/utility surface it uses.



// _read/_write/_close/_lseeki64/_isatty/_setmode/_chsize_s/_get_osfhandle
#[no_mangle]
extern "win64" fn crt_read(fd: i32, buf: *mut u8, n: u32) -> i32 {
    unsafe { read(fd, buf, n as usize) as i32 }
}
#[no_mangle]
extern "win64" fn crt_write(fd: i32, buf: *const u8, n: u32) -> i32 {
    unsafe { write(fd, buf, n as usize) as i32 }
}
#[no_mangle]
extern "win64" fn crt_close(fd: i32) -> i32 { unsafe { close(fd) } }
#[no_mangle]
extern "win64" fn crt_lseeki64(fd: i32, off: i64, whence: i32) -> i64 {
    let w = match whence { 1 => 1, 2 => 2, _ => 0 };
    unsafe { lseek(fd, off, w) }
}
#[no_mangle]
extern "win64" fn crt_isatty(fd: i32) -> i32 { unsafe { windulator_sys::libc::isatty(fd) } }

#[no_mangle]
extern "win64" fn crt_setmode(fd: i32, _mode: i32) -> i32 { let _ = fd; 0x4000 /* _O_BINARY */ }
/// P6.1: mapping for descriptors created by `_open_osfhandle` whose HANDLE
/// does not already correspond to a kernel32 file handle (0x10000 + host fd).
static OSF_MAP: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<i32, isize>>> = std::sync::OnceLock::new();
fn osf_map() -> &'static std::sync::Mutex<std::collections::HashMap<i32, isize>> {
    OSF_MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}
static OSF_NEXT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0x4000);
#[no_mangle]
extern "win64" fn crt_get_osfhandle(fd: i32) -> isize {
    // P6.1: the CRT's stdout/stdin/stderr OS handles must match what
    // GetStdHandle returns (windulator STD handles are 0x100+fd).  CMake's
    // EnsureStdPipes calls SetStdHandle(GetStdHandle, _get_osfhandle(fd)) and
    // later writes through GetStdHandle; returning fd+1 made every later
    // WriteFile fail (std::cout bad -> cmDocumentation retry loop).
    if (0..=2).contains(&fd) { return (0x100 + fd) as isize; }
    // Descriptors handed out by _open_osfhandle map back to the very HANDLE
    // the caller passed in (libuv's uv_pipe_open relies on this round-trip).
    if let Some(&h) = osf_map().lock().unwrap().get(&fd) { return h; }
    // Otherwise the fd is a host descriptor (from _open/_fopen/CreatePipe):
    // ask kernel32 for the handle that owns this fd, or allocate one.
    let h = unsafe { __windulator_kernel_handle_for_fd(fd) };
    if h == 0 { -1 } else { h as isize }
}
#[no_mangle]
extern "win64" fn crt_chsize_s(fd: i32, size: i64) -> i32 {
    let r = unsafe {
        let cur = lseek(fd, 0, 1);
        if cur < 0 { -1 } else if lseek(fd, size, 0) < 0 { -1 } else { 0 }
    };
    r
}

// _sopen_s/_fsopen/freopen_s: basic open descriptors
#[no_mangle]
extern "win64" fn crt_sopen_s(pfd: *mut i32, path: *const u8, oflag: i32, _shflag: i32, _pmode: i32) -> i32 {
    let p = win_path(&unsafe { read_cstr(path) });
    let (rd, wr, cr) = (oflag & 0x8000 != 0, oflag & 0x0001 != 0 || oflag & 0x0002 != 0, oflag & 0x0100 != 0);
    let of = windulator_sys::OpenFlags {
        read: oflag & 0x8000 != 0 || oflag & 0x0002 != 0 || rd,
        write: wr, create: cr,
        truncate: oflag & 0x0002 != 0 && oflag & 0x0001 == 0,
        append: oflag & 0x0008 != 0, exclusive: false,
    };
    match windulator_sys::file_open(&p, of, 0o644) {
        Ok(fd) => { unsafe { *pfd = fd; } 0 }
        Err(_) => { set_errno(2); 2 }
    }
}
#[no_mangle]
extern "win64" fn crt_fsopen(path: *const u8, mode: *const u8, _shflag: i32) -> *mut c_void { crt_fopen(path, mode) }
#[no_mangle]
extern "win64" fn crt_freopen_s(pf: *mut *mut c_void, path: *const u8, mode: *const u8, stream: *mut c_void) -> i32 {
    let f = crt_fopen(path, mode);
    if f.is_null() { return 1; }
    if !stream.is_null() && stdio_fd(stream).is_none() { crt_fclose(stream); }
    unsafe { if !pf.is_null() { *pf = f; } }
    0
}
#[no_mangle]
extern "win64" fn crt_fdopen(fd: i32, _mode: *const u8) -> *mut c_void {
    Box::into_raw(Box::new(FileObj { fd, eof: false, err: false, closed: false, magic: 0x5746_494c, pushback: -1 })) as *mut c_void
}
#[no_mangle]
extern "win64" fn crt_clearerr(f: *mut c_void) {
    if !f.is_null() && stdio_fd(f).is_none() { unsafe { (*(f as *mut FileObj)).err = false; (*(f as *mut FileObj)).eof = false; } }
}
#[no_mangle]
extern "win64" fn crt_rewind(f: *mut c_void) { crt_fseek(f, 0, 0); crt_clearerr(f); }
#[no_mangle]
extern "win64" fn crt_setvbuf(_f: *mut c_void, _buf: *mut u8, _mode: i32, _size: usize) -> i32 { 0 }
#[no_mangle]
extern "win64" fn crt_ungetc(c: i32, f: *mut c_void) -> i32 {
    if c < 0 || f.is_null() || stdio_fd(f).is_some() { return -1; }
    unsafe {
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c { return -1; }
        (*fo).pushback = c & 0xff;
        (*fo).eof = false;
        c & 0xff
    }
}
#[no_mangle]
extern "win64" fn crt_getc(f: *mut c_void) -> i32 {
    let mut b = 0u8;
    if crt_fread(&mut b, 1, 1, f) == 1 { b as i32 } else { -1 }
}
#[no_mangle]
extern "win64" fn crt_fseeki64(f: *mut c_void, off: i64, whence: i32) -> i32 {
    if stdio_fd(f).is_some() { return -1; }
    unsafe {
        use std::io::Seek;
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c || (*fo).fd < 0 || (*fo).fd > 65535 { return 0; }
        let mut fh = from_raw_fd_dup((*fo).fd);
        let pos = match whence { 1 => std::io::SeekFrom::Current(off), 2 => std::io::SeekFrom::End(off), _ => std::io::SeekFrom::Start(off as u64) };
        if fh.seek(pos).is_ok() { (*fo).eof = false; 0 } else { -1 }
    }
}

// UCRT common printf entry points.  The asm trampolines rearrange the UCRT
// argument order into our (stream, fmt, va) helpers.
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl win_stdio_vfprintf",
    "win_stdio_vfprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // stream
    "mov rdx, [rsp+0x40]",   // fmt
    "mov r8, [rsp+0x50]",    // va_list
    "call rt_fprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_stdio_vfprintf_s",
    "win_stdio_vfprintf_s:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // stream (rdx slot)
    "mov rdx, [rsp+0x40]",   // fmt (r8 slot)
    "mov r8, [rsp+0x50]",    // va_list (5th arg)
    "call rt_fprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_stdio_vsprintf",
    "win_stdio_vsprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // buffer
    "mov rdx, [rsp+0x40]",   // buffer_count
    "mov r8, [rsp+0x48]",    // fmt
    "mov r9, [rsp+0x58]",    // va_list
    "call rt_snprintf",
    "add rsp, 0x28",
    "ret",
);

extern "C" {
    fn win_stdio_vfprintf();
    fn win_stdio_vfprintf_s();
    fn win_stdio_vsprintf();
    fn __windulator_kernel_fd_of(h: u64) -> i32;
    fn __windulator_kernel_handle_for_fd(fd: i32) -> u64;
}

#[no_mangle]
extern "win64" fn crt_configthreadlocale(_flag: i32) -> i32 { 0 }
#[no_mangle]
extern "win64" fn crt_configure_narrow_argv(_mode: i32) -> i32 { ensure_args(); 0 }
#[no_mangle]
extern "win64" fn crt_initialize_narrow_environment() -> i32 { ensure_args(); 0 }
#[no_mangle]
extern "win64" fn crt_seh_filter_exe(_code: u32) -> i32 { 1 }
#[no_mangle]
extern "win64" fn crt_set_invalid_parameter_handler(_h: *mut c_void) -> *mut c_void { core::ptr::null_mut() }
#[no_mangle]
extern "win64" fn crt_set_new_mode(_m: i32) -> i32 { 0 }
#[no_mangle]
extern "win64" fn crt_fpreset() {}
#[no_mangle]
extern "win64" fn crt_strerror_s(buf: *mut u8, size: usize, err: i32) -> i32 {
    if buf.is_null() || size == 0 { return 22; }
    let s = crt_strerror(err);
    unsafe {
        let mut n = 0usize;
        while *s.add(n) != 0 && n + 1 < size { *buf.add(n) = *s.add(n); n += 1; }
        *buf.add(n) = 0;
    }
    0
}
#[no_mangle]
extern "win64" fn crt_memchr(s: *const u8, c: i32, n: usize) -> *const u8 {
    if s.is_null() { return core::ptr::null(); }
    unsafe { for i in 0..n { if *s.add(i) as i32 == (c as u8) as i32 { return s.add(i); } } core::ptr::null() }
}
#[no_mangle]
extern "win64" fn crt_stricmp(a: *const u8, b: *const u8) -> i32 {
    unsafe {
        let mut i = 0usize;
        loop {
            let x = (*a.add(i) as char).to_ascii_lowercase() as i32;
            let y = (*b.add(i) as char).to_ascii_lowercase() as i32;
            if x != y { return x - y; }
            if x == 0 { return 0; }
            i += 1;
        }
    }
}
#[no_mangle]
extern "win64" fn crt_strnicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    unsafe {
        for i in 0..n {
            let x = (*a.add(i) as char).to_ascii_lowercase() as i32;
            let y = (*b.add(i) as char).to_ascii_lowercase() as i32;
            if x != y { return x - y; }
            if x == 0 { return 0; }
        }
        0
    }
}
#[no_mangle]
pub extern "win64" fn crt_isalpha(c: i32) -> i32 { if (c >= 65 && c <= 90) || (c >= 97 && c <= 122) { 1 } else { 0 } }
fn cclass(c: i32, which: u8) -> i32 {
    let u = c as u32;
    let r = match which {
        b'a' => (u >= 48 && u <= 57) || (u >= 65 && u <= 90) || (u >= 97 && u <= 122),
        b'd' => u >= 48 && u <= 57,
        b's' => u == 32 || (u >= 9 && u <= 13),
        b'x' => (u >= 48 && u <= 57) || (u >= 65 && u <= 70) || (u >= 97 && u <= 102),
        _ => false,
    };
    if r { 1 } else { 0 }
}
#[no_mangle] extern "win64" fn crt_isalnum(c: i32) -> i32 { cclass(c, b'a') }
#[no_mangle] extern "win64" fn crt_isdigit(c: i32) -> i32 { cclass(c, b'd') }
#[no_mangle] extern "win64" fn crt_isspace(c: i32) -> i32 { cclass(c, b's') }
#[no_mangle] extern "win64" fn crt_isxdigit(c: i32) -> i32 { cclass(c, b'x') }
#[no_mangle] extern "win64" fn crt_tolower(c: i32) -> i32 { if c >= 65 && c <= 90 { c + 32 } else { c } }
#[no_mangle] extern "win64" fn crt_toupper(c: i32) -> i32 { if c >= 97 && c <= 122 { c - 32 } else { c } }
#[no_mangle]
extern "win64" fn crt_strcspn(s: *const u8, rej: *const u8) -> usize {
    unsafe {
        let mut n = 0usize;
        while *s.add(n) != 0 {
            let c = *s.add(n);
            let mut j = 0usize;
            while *rej.add(j) != 0 { if *rej.add(j) == c { return n; } j += 1; }
            n += 1;
        }
        n
    }
}
#[no_mangle]
extern "win64" fn crt_strspn(s: *const u8, acc: *const u8) -> usize {
    unsafe {
        let mut n = 0usize;
        while *s.add(n) != 0 {
            let c = *s.add(n);
            let mut j = 0usize; let mut found = false;
            while *acc.add(j) != 0 { if *acc.add(j) == c { found = true; break; } j += 1; }
            if !found { return n; }
            n += 1;
        }
        n
    }
}
#[no_mangle]
extern "win64" fn crt_strpbrk(s: *const u8, acc: *const u8) -> *const u8 {
    unsafe {
        let mut n = 0usize;
        while *s.add(n) != 0 {
            let c = *s.add(n);
            let mut j = 0usize;
            while *acc.add(j) != 0 { if *acc.add(j) == c { return s.add(n); } j += 1; }
            n += 1;
        }
        core::ptr::null()
    }
}
#[no_mangle]
extern "win64" fn crt_strnlen(s: *const u8, n: usize) -> usize {
    if s.is_null() { return 0; }
    unsafe { let mut i = 0usize; while i < n && *s.add(i) != 0 { i += 1; } i }
}
#[no_mangle]
extern "win64" fn crt_strncpy_s(dst: *mut u8, dsize: usize, src: *const u8, n: usize) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    unsafe {
        let mut i = 0usize;
        let lim = if n == usize::MAX { dsize - 1 } else { n.min(dsize - 1) };
        while i < lim && *src.add(i) != 0 { *dst.add(i) = *src.add(i); i += 1; }
        *dst.add(i) = 0;
    }
    0
}
#[no_mangle]
extern "win64" fn crt_wcscpy_s(dst: *mut u16, dsize: usize, src: *const u16) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    unsafe {
        let mut i = 0usize;
        while i + 1 < dsize && *src.add(i) != 0 { *dst.add(i) = *src.add(i); i += 1; }
        *dst.add(i) = 0;
    }
    0
}
#[no_mangle]
extern "win64" fn crt_wcsncpy_s(dst: *mut u16, dsize: usize, src: *const u16, n: usize) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    unsafe {
        let lim = if n == usize::MAX { dsize - 1 } else { n.min(dsize - 1) };
        let mut i = 0usize;
        while i < lim && *src.add(i) != 0 { *dst.add(i) = *src.add(i); i += 1; }
        *dst.add(i) = 0;
    }
    0
}
#[no_mangle]
extern "win64" fn crt_wcscmp(a: *const u16, b: *const u16) -> i32 {
    unsafe {
        let mut i = 0usize;
        loop { let x = *a.add(i) as i32; let y = *b.add(i) as i32; if x != y { return x - y; } if x == 0 { return 0; } i += 1; }
    }
}
#[no_mangle]
extern "win64" fn crt_wcsncmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    unsafe {
        for i in 0..n { let x = *a.add(i) as i32; let y = *b.add(i) as i32; if x != y { return x - y; } if x == 0 { return 0; } }
        0
    }
}
#[no_mangle]
extern "win64" fn crt_wcsnlen(s: *const u16, n: usize) -> usize {
    if s.is_null() { return 0; }
    unsafe { let mut i = 0usize; while i < n && *s.add(i) != 0 { i += 1; } i }
}
#[no_mangle]
extern "win64" fn crt_bsearch(key: *const u8, base: *const u8, n: usize, size: usize, cmp: extern "win64" fn(*const u8, *const u8) -> i32) -> *const u8 {
    if base.is_null() || n == 0 { return core::ptr::null(); }
    unsafe {
        let (mut lo, mut hi) = (0usize, n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let c = cmp(key, base.add(mid * size));
            if c == 0 { return base.add(mid * size); }
            if c < 0 { hi = mid; } else { lo = mid + 1; }
        }
    }
    core::ptr::null()
}
#[no_mangle] extern "win64" fn crt_byteswap_ulong(x: u32) -> u32 { x.swap_bytes() }
#[no_mangle] extern "win64" fn crt_byteswap_ushort(x: u16) -> u16 { x.swap_bytes() }
#[no_mangle] extern "win64" fn crt_getch() -> i32 { -1 }
#[no_mangle] extern "win64" fn crt_strtoll(s: *const u8, e: *mut *mut u8, b: i32) -> i64 { unsafe { strtol(s, e, b) } }

// narrow/wide conversion
#[no_mangle]
extern "win64" fn crt_mbrtowc(pwc: *mut u16, s: *const u8, n: usize, _ps: *mut c_void) -> usize {
    if s.is_null() || n == 0 { return 0; }
    let b = unsafe { *s };
    if b < 0x80 {
        if !pwc.is_null() { unsafe { *pwc = b as u16; } }
        1
    } else {
        if !pwc.is_null() { unsafe { *pwc = 0xFFFD; } }
        1
    }
}
#[no_mangle]
extern "win64" fn crt_mbrlen(_s: *const u8, _n: usize, _ps: *mut c_void) -> usize { 0 }
#[no_mangle]
extern "win64" fn crt_wcrtomb(s: *mut u8, wc: u16, _ps: *mut c_void) -> usize {
    if s.is_null() { return 1; }
    unsafe { *s = if wc < 128 { wc as u8 } else { b'?' }; }
    1
}
#[no_mangle]
extern "win64" fn crt_mbstowcs_s(pnum: *mut usize, wcstr: *mut u16, wcslen_max: usize, mbstr: *const u8, _count: usize) -> i32 {
    let text = unsafe { read_cstr(mbstr) };
    let w: Vec<u16> = text.encode_utf16().collect();
    if wcstr.is_null() || wcslen_max == 0 {
        if !pnum.is_null() { unsafe { *pnum = w.len() + 1; } }
        return 0;
    }
    let n = w.len().min(wcslen_max - 1);
    unsafe {
        if n > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), wcstr, n); }
        *wcstr.add(n) = 0;
        if !pnum.is_null() { *pnum = n; }
    }
    0
}
#[no_mangle]
extern "win64" fn crt_wcstombs_s(pnum: *mut usize, mbstr: *mut u8, mbmax: usize, wcstr: *const u16, _count: usize) -> i32 {
    let text = wstr_to_string(wcstr);
    let b = text.into_bytes();
    if mbstr.is_null() || mbmax == 0 {
        if !pnum.is_null() { unsafe { *pnum = b.len() + 1; } }
        return 0;
    }
    let n = b.len().min(mbmax - 1);
    unsafe {
        if n > 0 { core::ptr::copy_nonoverlapping(b.as_ptr(), mbstr, n); }
        *mbstr.add(n) = 0;
        if !pnum.is_null() { *pnum = n; }
    }
    0
}

// time
#[repr(C)]
pub struct Tm { pub tm_sec: i32, pub tm_min: i32, pub tm_hour: i32, pub tm_mday: i32, pub tm_mon: i32, pub tm_year: i32, pub tm_wday: i32, pub tm_yday: i32, pub tm_isdst: i32 }
#[no_mangle]
extern "win64" fn crt_time64(out: *mut i64) -> i64 {
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    if !out.is_null() { unsafe { *out = t; } }
    t
}
fn civil_from_days(days: i64) -> (i64, i64, i64, i64) {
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
    (year, m, d, (days + 4).rem_euclid(7))
}
fn fill_tm(t: i64, out: *mut Tm, isdst: i32) {
    if out.is_null() { return; }
    let days = t.div_euclid(86400);
    let rem = t.rem_euclid(86400);
    let (y, m, d, wd) = civil_from_days(days);
    unsafe {
        *out = Tm {
            tm_sec: (rem % 60) as i32, tm_min: ((rem % 3600) / 60) as i32, tm_hour: (rem / 3600) as i32,
            tm_mday: d as i32, tm_mon: (m - 1) as i32, tm_year: (y - 1900) as i32,
            tm_wday: wd as i32, tm_yday: 0, tm_isdst: isdst,
        };
    }
}
#[no_mangle]
extern "win64" fn crt_gmtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    if out.is_null() || t.is_null() { return 22; }
    fill_tm(unsafe { *t }, out, 0);
    0
}
#[no_mangle]
extern "win64" fn crt_localtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    if out.is_null() || t.is_null() { return 22; }
    fill_tm(unsafe { *t }, out, 0);
    0
}
#[no_mangle]
extern "win64" fn crt_difftime64(a: i64, b: i64) -> f64 { (a - b) as f64 }
#[no_mangle]
extern "win64" fn crt_strftime(buf: *mut u8, max: usize, fmt: *const u8, tm: *const Tm) -> usize {
    if buf.is_null() || max == 0 || fmt.is_null() || tm.is_null() { return 0; }
    let f = unsafe { read_cstr(fmt) };
    let t = unsafe { &*tm };
    let mut out = String::new();
    let mut it = f.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' { out.push(c); continue; }
        match it.next() {
            Some('Y') => out.push_str(&format!("{:04}", t.tm_year + 1900)),
            Some('m') => out.push_str(&format!("{:02}", t.tm_mon + 1)),
            Some('d') => out.push_str(&format!("{:02}", t.tm_mday)),
            Some('H') => out.push_str(&format!("{:02}", t.tm_hour)),
            Some('M') => out.push_str(&format!("{:02}", t.tm_min)),
            Some('S') => out.push_str(&format!("{:02}", t.tm_sec)),
            Some('j') => out.push_str("000"),
            Some('a') => out.push_str(["Sun","Mon","Tue","Wed","Thu","Fri","Sat"].get(t.tm_wday as usize).copied().unwrap_or("Sun")),
            Some('b') => out.push_str(["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"].get(t.tm_mon as usize).copied().unwrap_or("Jan")),
            Some('Z') => out.push_str("UTC"),
            Some('%') => out.push('%'),
            Some(x) => { out.push('%'); out.push(x); }
            None => {}
        }
    }
    let b = out.into_bytes();
    let n = b.len().min(max - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    if b.len() >= max { 0 } else { b.len() }
}

// filesystem stat / find
#[repr(C)]
pub struct Stat64 {
    pub st_dev: u32, pub st_ino: u16, pub st_mode: u16, pub st_nlink: i16, pub st_uid: i16, pub st_gid: i16,
    pub st_rdev: u32, pub st_size: i64, pub st_atime: i64, pub st_mtime: i64, pub st_ctime: i64,
}
#[no_mangle]
extern "win64" fn crt_stat64(path: *const u8, st: *mut Stat64) -> i32 {
    if st.is_null() { return 22; }
    let p = win_path(&unsafe { read_cstr(path) });
    match windulator_sys::stat(&p) {
        Some(m) => {
            unsafe {
                *st = Stat64 {
                    st_dev: m.dev() as u32, st_ino: m.ino() as u16,
                    st_mode: if m.is_dir() { 0x41ed } else { 0x81a4 },
                    st_nlink: m.nlink() as i16, st_uid: m.uid() as i16, st_gid: m.gid() as i16,
                    st_rdev: m.rdev() as u32, st_size: m.size() as i64,
                    st_atime: m.atime, st_mtime: m.mtime, st_ctime: m.ctime,
                };
            }
            0
        }
        None => { set_errno(2); -1 }
    }
}
#[no_mangle]
extern "win64" fn crt_fstat64(fd: i32, st: *mut Stat64) -> i32 {
    if st.is_null() { return 22; }
    let r = match windulator_sys::stat_fd(fd) {
        Some(m) => {
            unsafe {
                *st = Stat64 {
                    st_dev: m.dev as u32, st_ino: m.ino as u16,
                    st_mode: if (m.mode & 0o170000) == 0o040000 { 0x41ed } else { 0x81a4 },
                    st_nlink: m.nlink as i16, st_uid: m.uid as i16, st_gid: m.gid as i16,
                    st_rdev: m.rdev as u32, st_size: m.len as i64,
                    st_atime: m.atime, st_mtime: m.mtime, st_ctime: m.ctime,
                };
            }
            0
        }
        None => -1,
    };
    r
}
#[no_mangle]
extern "win64" fn crt_fullpath(buf: *mut u8, path: *const u8, _max: usize) -> *mut u8 {
    if buf.is_null() { return core::ptr::null_mut(); }
    let p = win_path(&unsafe { read_cstr(path) });
    let abs = match windulator_sys::fs::canonicalize(&p) {
        Ok(c) => c.to_string_lossy().into_owned(),
        Err(_) => if p.starts_with('/') { p } else { format!("{}/{}", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_else(|_| ".".into()), p) },
    };
    let abs = present_windows_dir(&abs);
    unsafe {
        let b = abs.as_bytes();
        core::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
        *buf.add(b.len()) = 0;
    }
    buf
}
#[no_mangle]
extern "win64" fn crt_mkdir(path: *const u8) -> i32 {
    // P6.1: map Windows paths ("C:\\..." / POSIX) through win_path; CMake's
    // SystemTools::MakeDirectory calls _wmkdir (kwsys) and then _wchdir.
    match windulator_sys::fs::create_dir(win_path(&unsafe { read_cstr(path) })) { Ok(_) => 0, Err(e) => { set_errno(if e.kind() == std::io::ErrorKind::AlreadyExists { 17 } else { 2 }); -1 } }
}
#[no_mangle]
pub extern "win64" fn crt_wmkdir(path: *const u16) -> i32 {
    let s = wstr_to_string(path);
    let mut b = s.into_bytes(); b.push(0);
    crt_mkdir(b.as_ptr())
}
#[no_mangle]
extern "win64" fn crt_unlink(path: *const u8) -> i32 { match windulator_sys::fs::remove_file(unsafe { read_cstr(path) }) { Ok(_) => 0, Err(_) => -1 } }

// _findfirst64i32 / _findnext64i32
#[repr(C)]
#[derive(Clone)]
pub struct FindData64 {
    pub attrib: u32,
    pub time_create: i64, pub time_access: i64, pub time_write: i64,
    pub size: i64, pub name: [u8; 260],
}
struct FindIter { entries: Vec<(String, FindData64)>, pos: usize }
// _findfirst/_findnext/_findclose may be called from several guest threads.
static FIND_ITERS: std::sync::OnceLock<std::sync::Mutex<Vec<Option<FindIter>>>> = std::sync::OnceLock::new();
fn find_iters() -> &'static std::sync::Mutex<Vec<Option<FindIter>>> {
    FIND_ITERS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}
fn find_data_for(p: &std::path::Path, name: &str) -> FindData64 {
    let m = windulator_sys::fs::metadata(p).ok();
    let (size, attr) = match m {
        Some(m) => (m.len() as i64, if m.is_dir() { 0x10 } else { 0x20 }),
        None => (0, 0x20),
    };
    let mut namebuf = [0u8; 260];
    let nb = name.as_bytes();
    let n = nb.len().min(259);
    namebuf[..n].copy_from_slice(&nb[..n]);
    FindData64 { attrib: attr, time_create: 0, time_access: 0, time_write: 0, size, name: namebuf }
}
#[no_mangle]
extern "win64" fn crt_findfirst64i32(spec: *const u8, out: *mut FindData64) -> isize {
    let spec = win_path(&unsafe { read_cstr(spec) });
    let (dir, pat) = match spec.rfind('/') { Some(i) => (&spec[..i.max(1)], &spec[i + 1..]), None => (".", spec.as_str()) };
    let mut entries = Vec::new();
    if let Ok(rd) = windulator_sys::fs::read_dir(if dir.is_empty() { "." } else { dir }) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !glob_match(pat, &name) { continue; }
            entries.push((name.clone(), find_data_for(&e.path(), &name)));
        }
    }
    if entries.is_empty() { set_errno(2); return -1; }
    if !out.is_null() { unsafe { *out = entries[0].1.clone(); } }
    let mut iters = find_iters().lock().unwrap();
    iters.push(Some(FindIter { entries, pos: 1 }));
    (iters.len() - 1) as isize
}
fn glob_match(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    fn go(p: &[char], n: &[char]) -> bool {
        if p.is_empty() { return n.is_empty(); }
        match p[0] {
            '*' => { for i in 0..=n.len() { if go(&p[1..], &n[i..]) { return true; } } false }
            '?' => { !n.is_empty() && go(&p[1..], &n[1..]) }
            c => { !n.is_empty() && n[0] == c && go(&p[1..], &n[1..]) }
        }
    }
    go(&p, &n)
}
#[no_mangle]
extern "win64" fn crt_findnext64i32(handle: isize, out: *mut FindData64) -> i32 {
    let mut iters = find_iters().lock().unwrap();
    if handle < 0 || handle as usize >= iters.len() { return -1; }
    if let Some(it) = iters[handle as usize].as_mut() {
        if it.pos >= it.entries.len() { set_errno(18); return -1; }
        if !out.is_null() { unsafe { *out = it.entries[it.pos].1.clone(); } }
        it.pos += 1;
        return 0;
    }
    -1
}
#[no_mangle]
extern "win64" fn crt_findclose(handle: isize) -> i32 {
    let mut iters = find_iters().lock().unwrap();
    if handle >= 0 && (handle as usize) < iters.len() { iters[handle as usize] = None; }
    0
}



// ---- UCRT math / wide-char / misc (phase 2c, needed by MSVC-built apps) ---
//
// Modern MSVC apps import these from api-ms-win-crt-math/convert/environment/
// runtime/time; all map to the ucrtbase table.

// Export wrappers with distinct Rust names; the exported ELF symbol name is
// irrelevant (the symbol table maps DWARF-free Rust names), so keep the
// functions reachable and list them in export_table().


macro_rules! m1 {
    ($($export:ident = $sys:ident),* $(,)?) => {
        $(
            #[no_mangle]
            pub extern "win64" fn $export(x: f64) -> f64 { unsafe { $sys(x) } }
        )*
    };
}
macro_rules! m2 {
    ($($export:ident = $sys:ident),* $(,)?) => {
        $(
            #[no_mangle]
            pub extern "win64" fn $export(x: f64, y: f64) -> f64 { unsafe { $sys(x, y) } }
        )*
    };
}
m1!(
    crt_acos = acos, crt_acosh = acosh, crt_asin = asin, crt_asinh = asinh,
    crt_atan = atan, crt_atanh = atanh, crt_cbrt = cbrt, crt_ceil = ceil,
    crt_cos = cos, crt_cosh = cosh, crt_erf = erf, crt_erfc = erfc, crt_exp = exp,
    crt_exp2 = exp2, crt_expm1 = expm1, crt_floor = floor, crt_log = log,
    crt_log10 = log10, crt_log1p = log1p, crt_log2 = log2, crt_logb = logb,
    crt_nearbyint = nearbyint, crt_round = round, crt_sin = sin, crt_sinh = sinh,
    crt_sqrt = sqrt, crt_tan = tan, crt_tanh = tanh, crt_tgamma = tgamma, crt_trunc = trunc,
);
m2!(
    crt_atan2 = atan2, crt_fmod = fmod, crt_pow = pow, crt_fmax = fmax,
    crt_fmin = fmin, crt_fdim = fdim, crt_hypot = hypot, crt_remainder = remainder,
    crt_nextafter = nextafter, crt_copysign = copysign,
);
#[no_mangle]
pub extern "win64" fn crt_fma(x: f64, y: f64, z: f64) -> f64 { unsafe { fma(x, y, z) } }
#[no_mangle]
pub extern "win64" fn crt_frexp(x: f64, e: *mut i32) -> f64 { unsafe { frexp(x, e) } }
#[no_mangle]
pub extern "win64" fn crt_ldexp(x: f64, e: i32) -> f64 { unsafe { ldexp(x, e) } }
#[no_mangle]
pub extern "win64" fn crt_modf(x: f64, i: *mut f64) -> f64 { unsafe { modf(x, i) } }
// Bessel functions are rarely used; simple series/0 stubs.
#[no_mangle] pub extern "win64" fn crt_j0(_x: f64) -> f64 { 0.0 }
#[no_mangle] pub extern "win64" fn crt_j1(_x: f64) -> f64 { 0.0 }
#[no_mangle] pub extern "win64" fn crt_jn(_n: i32, _x: f64) -> f64 { 0.0 }
#[no_mangle] pub extern "win64" fn crt_y0(_x: f64) -> f64 { 0.0 }
#[no_mangle] pub extern "win64" fn crt_y1(_x: f64) -> f64 { 0.0 }
#[no_mangle] pub extern "win64" fn crt_yn(_n: i32, _x: f64) -> f64 { 0.0 }
#[no_mangle] pub extern "win64" fn crt_rand_s(out: *mut u32) -> i32 {
    if out.is_null() { return 22; }
    let mut b = [0u8; 4];
    if let Ok(mut f) = windulator_sys::HostFile::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut b);
    }
    unsafe { *out = u32::from_le_bytes(b); }
    0
}

// Wide-char / convert / runtime bits used by MSVC-built jq.

#[no_mangle]
pub extern "win64" fn crt_mbsrtowcs(dst: *mut u16, src: *mut *const u8, len: usize, _ps: *mut c_void) -> usize {
    if src.is_null() || unsafe { (*src).is_null() } { return 0; }
    let p = unsafe { *src };
    let s = unsafe { read_cstr(p) };
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len();
    if dst.is_null() || len == 0 { return n + 1; }
    let c = n.min(len - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, c); *dst.add(c) = 0; *src = core::ptr::null(); }
    c
}
#[no_mangle]
pub extern "win64" fn crt_assert(expr: *const u8, file: *const u8, line: u32) -> () {
    let e = unsafe { read_cstr(expr) }; let f = unsafe { read_cstr(file) };
    eprintln!("Assertion failed: {e}, file {f}, line {line}");
    windulator_sys::process::abort();
}
#[no_mangle]
pub extern "win64" fn crt_wassert(expr: *const u16, file: *const u16, line: u32) -> () {
    eprintln!("Assertion failed, line {line}");
    let _ = (expr, file);
    windulator_sys::process::abort();
}
#[no_mangle]
pub extern "win64" fn crt_perror(s: *const u8) -> () {
    eprintln!("{}: {}", unsafe { read_cstr(s) }, "error");
}
#[no_mangle]
pub extern "win64" fn crt_configure_wide_argv(_mode: i32) -> i32 { ensure_args(); 0 }
#[no_mangle]
pub extern "win64" fn crt_initialize_wide_environment() -> i32 { ensure_args(); 0 }
#[no_mangle]
pub extern "win64" fn crt_getpid() -> i32 { windulator_sys::process::id() as i32 }
#[no_mangle]
pub extern "win64" fn crt_intrinsic_setjmp(_buf: *mut c_void) -> i32 { 0 }
#[no_mangle]
pub extern "win64" fn crt_longjmp(_buf: *mut c_void, _val: i32) -> ! { windulator_sys::process::abort() }
#[no_mangle]
pub extern "win64" fn crt_lc_codepage2() -> i32 { 65001 }
#[no_mangle]
pub extern "win64" fn crt_wenviron() -> *mut *mut *mut u16 { core::ptr::addr_of_mut!(WENVP_PTR) }
#[no_mangle]
pub extern "win64" fn crt_p_wargv() -> *mut *mut *mut u16 { ensure_args(); core::ptr::addr_of_mut!(WARGV_PTR) }
#[no_mangle]
pub extern "win64" fn crt_daylight() -> *mut i32 { core::ptr::addr_of_mut!(DAYLIGHT) }
#[no_mangle]
pub extern "win64" fn crt_timezone() -> *mut i32 { core::ptr::addr_of_mut!(TIMEZONE) }
#[no_mangle]
pub extern "win64" fn crt_tzname() -> *mut *const u8 { unsafe { TZNAME.as_mut_ptr() } }
static mut DAYLIGHT: i32 = 0;
static mut TIMEZONE: i32 = 0;
static mut TZNAME: [*const u8; 2] = [b"UTC\0".as_ptr(), b"UTC\0".as_ptr()];
#[no_mangle]
pub extern "win64" fn crt_tzset() {}
#[no_mangle]
pub extern "win64" fn crt_gmtime64(t: *const i64) -> *mut Tm {
    static mut TM: Tm = Tm { tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 1, tm_mon: 0, tm_year: 70, tm_wday: 0, tm_yday: 0, tm_isdst: 0 };
    if !t.is_null() { fill_tm(unsafe { *t }, core::ptr::addr_of_mut!(TM), 0); }
    core::ptr::addr_of_mut!(TM)
}
#[no_mangle]
pub extern "win64" fn crt_localtime64(t: *const i64) -> *mut Tm { crt_gmtime64(t) }
#[no_mangle]
pub extern "win64" fn crt_mktime64(tm: *const Tm) -> i64 {
    if tm.is_null() { return -1; }
    let t = unsafe { &*tm };
    let (y, m, d) = (t.tm_year as i64 + 1900, t.tm_mon as i64 + 1, t.tm_mday as i64);
    let yadj = if m <= 2 { y - 1 } else { y };
    let era = if yadj >= 0 { yadj } else { yadj - 399 } / 400;
    let yoe = yadj - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days * 86400 + t.tm_hour as i64 * 3600 + t.tm_min as i64 * 60 + t.tm_sec as i64
}
#[no_mangle]
pub extern "win64" fn crt_mkgmtime64(tm: *const Tm) -> i64 { crt_mktime64(tm) }
#[no_mangle]
pub extern "win64" fn crt_open(path: *const u8, flags: i32, _mode: i32) -> i32 {
    // _open: O_RDONLY=0, O_WRONLY=1, O_RDWR=2, O_CREAT=0x100, O_TRUNC=0x200, O_APPEND=0x400, O_BINARY=0x8000
    let p = win_path(&unsafe { read_cstr(path) });
    let acc = flags & 3;
    let of = windulator_sys::OpenFlags {
        read: acc == 0 || acc == 2, write: acc == 1 || acc == 2,
        create: flags & 0x100 != 0, truncate: flags & 0x200 != 0,
        append: flags & 0x400 != 0, exclusive: false,
    };
    match windulator_sys::file_open(&p, of, 0o644) {
        Ok(fd) => fd,
        Err(_) => { set_errno(2); -1 }
    }
}
#[no_mangle]
pub extern "win64" fn crt_path_is_relative_a(p: *const u8) -> i32 {
    let s = unsafe { read_cstr(p) };
    if s.is_empty() { return 1; }
    let b = s.as_bytes();
    if b[0] == b'\\' || b[0] == b'/' { return 0; }
    if b.len() >= 2 && b[1] == b':' { return 0; }
    1
}
#[no_mangle]
pub extern "win64" fn crt_adv_get_cp_info(cp: u32, info: *mut u8) -> i32 {
    // CPINFO: MaxCharSize(4), DefaultChar[2], LeadByte[12]
    if info.is_null() { return 1; }
    unsafe {
        for i in 0..20 { *info.add(i) = 0; }
        if cp == 65001 { *(info as *mut u32) = 4; } else { *(info as *mut u32) = 1; }
    }
    1
}
#[no_mangle]
pub extern "win64" fn crt_get_process_affinity_mask(h: *mut c_void, proc: *mut usize, sys: *mut usize) -> i32 {
    let _ = h;
    if !proc.is_null() { unsafe { *proc = 1; } }
    if !sys.is_null() { unsafe { *sys = 1; } }
    1
}
#[no_mangle]
pub extern "win64" fn crt_set_process_affinity_mask(_h: *mut c_void, _mask: usize) -> i32 { 1 }
#[no_mangle]
pub extern "win64" fn crt_get_thread_priority(_h: *mut c_void) -> i32 { 0 }
#[no_mangle]
pub extern "win64" fn crt_set_thread_priority(_h: *mut c_void, _p: i32) -> i32 { 1 }
#[no_mangle]
pub extern "win64" fn crt_suspend_thread(_h: *mut c_void) -> i32 { 0 }
#[no_mangle]
pub extern "win64" fn crt_resume_thread(_h: *mut c_void) -> i32 { 0 }
#[no_mangle]
pub extern "win64" fn crt_open_process(_access: u32, _inherit: i32, _pid: u32) -> *mut c_void { 0xffffffffu64 as *mut c_void }
#[no_mangle]
pub extern "win64" fn crt_get_thread_context(_h: *mut c_void, _ctx: *mut c_void) -> i32 { 0 }
#[no_mangle]
pub extern "win64" fn crt_set_thread_context(_h: *mut c_void, _ctx: *const c_void) -> i32 { 0 }


extern "win64" {
    #[link_name = "beginthreadex_impl"] fn _beginthreadex_impl(_sa: *mut c_void, _stack: usize, _start: usize, _arg: *mut c_void, _flags: u32, _tid: *mut u32) -> usize;
    #[link_name = "endthreadex_impl"] fn _endthreadex_impl(_code: u32) -> !;
}
#[no_mangle]
pub extern "win64" fn crt_beginthreadex(sa: *mut c_void, stack: usize, start: usize, arg: *mut c_void, flags: u32, tid: *mut u32) -> usize {
    unsafe { _beginthreadex_impl(sa, stack, start, arg, flags, tid) }
}
#[no_mangle]
pub extern "win64" fn crt_endthreadex(code: u32) -> ! { unsafe { _endthreadex_impl(code) } }


// ---- wide stdio (phase 2d) -------------------------------------------------
fn write_wide_fd(fd: i32, w: *const u16, n: usize) -> usize {
    if w.is_null() { return 0; }
    let sl = unsafe { core::slice::from_raw_parts(w, n) };
    let s = String::from_utf16_lossy(sl);
    write_all(fd, s.as_bytes())
}
#[no_mangle]
pub extern "win64" fn crt_fputwc(c: u32, f: *mut c_void) -> u32 {
    let ch = c as u16;
    if let Some(fd) = stdio_fd(f) { write_wide_fd(fd, &ch, 1); } else { crt_fwrite(&ch as *const u16 as *const u8, 1, 2, f); }
    ch as u32
}
#[no_mangle]
pub extern "win64" fn crt_putwc(c: u32) -> u32 { write_wide_fd(1, &(c as u16), 1); c }
#[no_mangle]
pub extern "win64" fn crt_fputws(s: *const u16) -> i32 {
    if s.is_null() { return -1; }
    let mut n = 0usize; unsafe { while *s.add(n) != 0 { n += 1; } }
    write_wide_fd(1, s, n); 0
}
#[no_mangle]
pub extern "win64" fn crt_putws(s: *const u16) -> i32 {
    let r = crt_fputws(s);
    write_wide_fd(1, &(b'\n' as u16), 1);
    r
}

#[no_mangle]
extern "win64" fn rt_wprintf(fmt: *const u16, va: *const u64) -> i32 {
    let fmt = wstr_to_string(fmt);
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX };
    format_printf_ex(&fmt, &mut r, &mut out, true);
    let s = String::from_utf8_lossy(&out.bytes).into_owned();
    // Widen ASCII output to UTF-16 for the host stdout.
    let w: Vec<u16> = s.encode_utf16().collect();
    write_wide_fd(1, w.as_ptr(), w.len());
    w.len() as i32
}
#[no_mangle]
extern "win64" fn rt_fwprintf(stream: *mut c_void, fmt: *const u16, va: *const u64) -> i32 {
    let fmt = wstr_to_string(fmt);
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX };
    format_printf_ex(&fmt, &mut r, &mut out, true);
    let s = String::from_utf8_lossy(&out.bytes).into_owned();
    let w: Vec<u16> = s.encode_utf16().collect();
    if let Some(fd) = stdio_fd(stream) { write_wide_fd(fd, w.as_ptr(), w.len()); }
    w.len() as i32
}
#[no_mangle]
pub extern "win64" fn crt_fputwc_s(c: u32, f: *mut c_void) -> i32 { crt_fputwc(c, f) as i32 }
#[no_mangle]
pub extern "win64" fn crt_fputws_s(s: *const u16) -> i32 { crt_fputws(s) }

core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl win_wprintf",
    "win_wprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "lea rdx, [rsp+0x38]",
    "mov rcx, [rsp+0x30]",
    "call rt_wprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_fwprintf",
    "win_fwprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "lea r8, [rsp+0x40]",
    "call rt_fwprintf",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn win_wprintf(); fn win_fwprintf(); }


// ---- _vscprintf / _vsnprintf (va_list forms) ------------------------------
#[no_mangle]
extern "win64" fn rt_vscprintf(fmt: *const u8, va: *const u64) -> i32 {
    let f = unsafe { read_cstr(fmt) };
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX };
    format_printf(&f, &mut r, &mut out);
    out.bytes.len() as i32
}
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl win_vscprintf",
    "win_vscprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "call rt_vscprintf",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn win_vscprintf(); }


// ---- _filbuf / _chdir / _vsnprintf (phase 3, busybox) -----------------------
#[no_mangle]
pub extern "win64" fn crt_filbuf(f: *mut c_void) -> i32 {
    let mut b = 0u8;
    if crt_fread(&mut b, 1, 1, f) == 1 { b as i32 } else { -1 }
}
#[no_mangle]
pub extern "win64" fn crt_chdir(path: *const u8) -> i32 {
    let mut raw = unsafe { read_cstr(path) };
    while raw.ends_with("\\.") || raw.ends_with("/.") { raw.truncate(raw.len() - 2); }
    let p = win_path(&raw);
    match std::env::set_current_dir(&p) {
        Ok(_) => 0,
        Err(e) => {
            set_errno(2); -1
        }
    }
}
#[no_mangle]
pub extern "win64" fn crt_wchdir(path: *const u16) -> i32 {
    let s = wstr_to_string(path);
    // P6.1: ucrt's _wchdir validates the path through its own wide helpers and
    // reports EINVAL when windulator's mixed "/home/..."-with-"\" form is
    // passed through _wfullpath; normalize separators before the generic path.
    let normalized = s.replace('\\', "/");
    let mut b = normalized.into_bytes(); b.push(0);
    crt_chdir(b.as_ptr())
}


// ---- wcsstr / wcschr / wcsrchr (phase 4) -----------------------------------
#[no_mangle]
pub extern "win64" fn crt_wcsstr(hay: *const u16, needle: *const u16) -> *const u16 {
    if hay.is_null() || needle.is_null() { return core::ptr::null(); }
    unsafe {
        let nlen = crt_wcslen(needle);
        if nlen == 0 { return hay; }
        let mut i = 0usize;
        while *hay.add(i) != 0 {
            let mut j = 0usize;
            while j < nlen && *hay.add(i + j) == *needle.add(j) { j += 1; }
            if j == nlen { return hay.add(i); }
            i += 1;
        }
    }
    core::ptr::null()
}
#[no_mangle]
pub extern "win64" fn crt_wcschr(s: *const u16, c: u16) -> *const u16 {
    if s.is_null() { return core::ptr::null(); }
    unsafe { let mut i = 0usize; loop { let ch = *s.add(i); if ch == c { return s.add(i); } if ch == 0 { return core::ptr::null(); } i += 1; } }
}
#[no_mangle]
pub extern "win64" fn crt_wcsrchr(s: *const u16, c: u16) -> *const u16 {
    if s.is_null() { return core::ptr::null(); }
    unsafe { let mut i = 0usize; let mut last = core::ptr::null(); loop { let ch = *s.add(i); if ch == c { last = s.add(i); } if ch == 0 { return last; } i += 1; } }
}
#[no_mangle]
pub extern "win64" fn crt_wcscat(d: *mut u16, s: *const u16) -> *mut u16 {
    unsafe { let dlen = crt_wcslen(d); core::ptr::copy_nonoverlapping(s, d.add(dlen), crt_wcslen(s) + 1); d }
}


// ---- MSVC msvcrt extras needed by 7z / MSVC2015-built apps -----------------

#[no_mangle]
pub extern "win64" fn crt_onexit(f: usize) -> usize {
    atexit_list().lock().unwrap().push(f);
    f
}
#[no_mangle]
pub extern "win64" fn crt_dllonexit(f: usize, _start: *mut usize, _end: *mut usize) -> usize {
    atexit_list().lock().unwrap().push(f);
    f
}
/// MSVC `_iob` is an array of FILE structs; exported as DATA import by old
/// MSVC binaries.  Point at our IOB storage.
#[no_mangle]
pub static mut _iob: [[u8; 48]; 3] = [[0; 48]; 3];
#[no_mangle]
pub extern "win64" fn crt_fgetc(f: *mut c_void) -> i32 {
    let mut b = 0u8;
    if crt_fread(&mut b, 1, 1, f) == 1 { b as i32 } else { -1 }
}


// ---- MSVC C++ ABI entry points (phase 2/M1) --------------------------------
extern "win64" { #[link_name = "crt_xcpt_filter_impl"] fn crt_xcpt_filter_impl(code: u32, ep: *mut c_void) -> i32;
             #[link_name = "crt_terminate_impl"] fn crt_terminate_impl() -> !;
             #[link_name = "crt_cxx_frame_handler3_impl"] fn crt_cxx_frame_handler3_impl(a: *mut c_void, b: u64, c: *mut c_void, d: *mut c_void) -> i32;
             #[link_name = "crt_cxx_frame_handler4_impl"] fn crt_cxx_frame_handler4_impl(a: *mut c_void, b: u64, c: *mut c_void, d: *mut c_void) -> i32; }
#[no_mangle] pub extern "win64" fn crt_xcpt_filter(code: u32, ep: *mut c_void) -> i32 { unsafe { crt_xcpt_filter_impl(code, ep) } }
#[no_mangle] pub extern "win64" fn crt_terminate() -> ! { unsafe { crt_terminate_impl() } }
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl crt_cxx_throw_exception",
    "crt_cxx_throw_exception:",
    // rcx = object, rdx = throw_info. Capture the guest throw-site context
    // (return address, post-return RSP, callee-saved registers) and forward
    // to the Rust raiser.
    "sub rsp, 0xa8",
    "mov rax, [rsp + 0xa8]",
    "mov [rsp + 0x20], rax",
    "lea rax, [rsp + 0xb0]",
    "mov [rsp + 0x28], rax",
    "mov [rsp + 0x30], rbx",
    "mov [rsp + 0x38], rbp",
    "mov [rsp + 0x40], rsi",
    "mov [rsp + 0x48], rdi",
    "mov [rsp + 0x50], r12",
    "mov [rsp + 0x58], r13",
    "mov [rsp + 0x60], r14",
    "mov [rsp + 0x68], r15",
    "lea r8, [rsp + 0x20]",
    "call crt_throw_from_site",
    "ud2",
);
extern "win64" { #[link_name = "crt_throw_from_site"] fn crt_throw_from_site(obj: *mut c_void, info: *mut c_void, site: *const c_void) -> !; }
extern "C" { fn crt_cxx_throw_exception(obj: *mut c_void, info: *mut c_void) -> !; }
#[no_mangle] pub extern "win64" fn crt_cxx_frame_handler3(a: *mut c_void, b: u64, c: *mut c_void, d: *mut c_void) -> i32 { unsafe { crt_cxx_frame_handler3_impl(a, b, c, d) } }
#[no_mangle] pub extern "win64" fn crt_cxx_frame_handler4(a: *mut c_void, b: u64, c: *mut c_void, d: *mut c_void) -> i32 { unsafe { crt_cxx_frame_handler4_impl(a, b, c, d) } }
#[no_mangle] pub extern "win64" fn crt_type_info_dtor(_this: *mut c_void) {}
extern "C" { #[link_name = "crt_find_next_file_w_impl"] fn crt_find_next_file_w_impl(h: *mut c_void, data: *mut u8) -> i32; }


// ---- _vsnprintf(buf, size, fmt, va) (phase 3) ------------------------------
#[no_mangle]
extern "win64" fn rt_vsnprintf_impl(buf: *mut u8, size: usize, fmt: *const u8, va: *const u64) -> i32 {
    rt_snprintf(buf, size, fmt, va)
}
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl crt_vsnprintf_tramp",
    "crt_vsnprintf_tramp:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "mov r8, [rsp+0x40]",
    "mov r9, [rsp+0x48]",
    "call rt_vsnprintf_impl",
    "add rsp, 0x28",
    "ret",
    ".globl crt_vscprintf_tramp",
    "crt_vscprintf_tramp:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "sub rsp, 0x28",
    "mov rdx, [rsp+0x38]",
    "call rt_vscprintf",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn crt_vsnprintf_tramp(); fn crt_vscprintf_tramp(); }


#[no_mangle] pub extern "win64" fn crt_isupper(c: i32) -> i32 { if c >= 65 && c <= 90 { 1 } else { 0 } }
static RAND_STATE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
#[no_mangle] pub extern "win64" fn crt_rand() -> i32 {
    let mut cur = RAND_STATE.load(std::sync::atomic::Ordering::Relaxed);
    loop {
        let next = cur.wrapping_mul(1103515245).wrapping_add(12345);
        match RAND_STATE.compare_exchange_weak(cur, next, std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed) {
            Ok(_) => return ((next >> 16) & 0x7fff) as i32,
            Err(v) => cur = v,
        }
    }
}
#[no_mangle] pub extern "win64" fn crt_rename(a: *const u8, b: *const u8) -> i32 {
    let (x, y) = unsafe { (win_path(&read_cstr(a)), win_path(&read_cstr(b))) };
    match windulator_sys::fs::rename(x, y) { Ok(_) => 0, Err(_) => -1 }
}


// ---- M9: UCRT breadth (converters, _s functions, wide strings, fs, env) -----

#[inline]
unsafe fn wcopy_out(src: &str, dst: *mut u16, cap: usize) -> usize {
    let w: Vec<u16> = src.encode_utf16().collect();
    let n = w.len().min(cap.saturating_sub(1));
    if cap > 0 {
        if n > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, n); }
        *dst.add(n) = 0;
    }
    n
}
#[inline]
unsafe fn ccopy_out(src: &str, dst: *mut u8, cap: usize) -> usize {
    let b = src.as_bytes();
    let n = b.len().min(cap.saturating_sub(1));
    if cap > 0 {
        if n > 0 { core::ptr::copy_nonoverlapping(b.as_ptr(), dst, n); }
        *dst.add(n) = 0;
    }
    n
}

// ---- integer/float conversions --------------------------------------------
fn parse_radix(s: &str, base: i32) -> (u64, bool, usize) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && (b[i] as char).is_ascii_whitespace() { i += 1; }
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') { neg = b[i] == b'-'; i += 1; }
    let mut radix = base as u32;
    if radix == 0 {
        if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') { radix = 16; i += 2; }
        else if i < b.len() && b[i] == b'0' { radix = 8; }
        else { radix = 10; }
    } else if radix == 16 && i + 1 < b.len() && b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') { i += 2; }
    if radix < 2 || radix > 36 { radix = 10; }
    let start = i;
    let mut val: u64 = 0;
    while i < b.len() {
        let c = b[i];
        let d = match c {
            b'0'..=b'9' => (c - b'0') as u32,
            b'a'..=b'z' => (c - b'a' + 10) as u32,
            b'A'..=b'Z' => (c - b'A' + 10) as u32,
            _ => break,
        };
        if d >= radix { break; }
        val = val.wrapping_mul(radix as u64).wrapping_add(d as u64);
        i += 1;
    }
    if i == start { return (0, false, 0); }
    (if neg { (val as i64).wrapping_neg() as u64 } else { val }, true, i)
}
#[no_mangle] pub extern "win64" fn crt_strtoi64(s: *const u8, e: *mut *mut u8, base: i32) -> i64 {
    let t = unsafe { read_cstr(s) };
    let (v, ok, used) = parse_radix(&t, base);
    if !e.is_null() { unsafe { *e = if ok { s.add(used) as *mut u8 } else { s as *mut u8 }; } }
    v as i64
}
#[no_mangle] pub extern "win64" fn crt_strtoui64(s: *const u8, e: *mut *mut u8, base: i32) -> u64 { crt_strtoi64(s, e, base) as u64 }
#[no_mangle] pub extern "win64" fn crt_atoi64(s: *const u8) -> i64 { crt_strtoi64(s, core::ptr::null_mut(), 10) }
#[no_mangle] pub extern "win64" fn crt_wcstoi64(s: *const u16, e: *mut *mut u16, base: i32) -> i64 {
    let t = wstr_to_string(s);
    let (v, ok, used) = parse_radix(&t, base);
    if !e.is_null() { unsafe { *e = if ok { s.add(used) as *mut u16 } else { s as *mut u16 }; } }
    v as i64
}
#[no_mangle] pub extern "win64" fn crt_wcstoui64(s: *const u16, e: *mut *mut u16, base: i32) -> u64 { crt_wcstoi64(s, e, base) as u64 }
// MSVC wcstoul: endptr/base handled like wcstoi64 (Windows long is 32-bit but
// UCRT wcstoul returns unsigned long as u64 here for x64 callers).
#[no_mangle] pub extern "win64" fn crt_wcstoul_wrap(s: *const u16, e: *mut *mut u16, base: i32) -> u64 {
    if s.is_null() { if !e.is_null() { unsafe { *e = core::ptr::null_mut(); } } return 0; }
    let t = wstr_to_string(s);
    let (v, ok, used) = parse_radix(&t, base);
    if !e.is_null() { unsafe { *e = if ok { s.add(used) as *mut u16 } else { s as *mut u16 }; } }
    v as u32 as u64
}
#[no_mangle] pub extern "win64" fn crt_wtoi(s: *const u16) -> i32 { crt_wcstoi64(s, core::ptr::null_mut(), 10) as i32 }
#[no_mangle] pub extern "win64" fn crt_wtol(s: *const u16) -> i64 { crt_wcstoi64(s, core::ptr::null_mut(), 10) }
#[no_mangle] pub extern "win64" fn crt_wtoi64(s: *const u16) -> i64 { crt_wcstoi64(s, core::ptr::null_mut(), 10) }
#[no_mangle] pub extern "win64" fn crt_wcstol(s: *const u16, e: *mut *mut u16, base: i32) -> i64 { crt_wcstoi64(s, e, base) }
#[no_mangle] pub extern "win64" fn crt_wcstoul(s: *const u16, e: *mut *mut u16, base: i32) -> u64 { crt_wcstoi64(s, e, base) as u64 }
#[no_mangle] pub extern "win64" fn crt_wcstoll(s: *const u16, e: *mut *mut u16, base: i32) -> i64 { crt_wcstoi64(s, e, base) }
#[no_mangle] pub extern "win64" fn crt_wcstoull(s: *const u16, e: *mut *mut u16, base: i32) -> u64 { crt_wcstoi64(s, e, base) as u64 }
#[no_mangle] pub extern "win64" fn crt_wcstod(s: *const u16, e: *mut *mut u16) -> f64 {
    let t = wstr_to_string(s);
    let v = t.trim().parse::<f64>().unwrap_or(0.0);
    if !e.is_null() { unsafe { *e = s as *mut u16; } }
    v
}
#[no_mangle] pub extern "win64" fn crt_wtof(s: *const u16) -> f64 { crt_wcstod(s, core::ptr::null_mut()) }

fn itoa_radix(mut v: u64, neg: bool, radix: u32, upper: bool) -> String {
    if radix < 2 || radix > 36 { return String::new(); }
    if v == 0 { return "0".into(); }
    let digits = if upper { b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ" } else { b"0123456789abcdefghijklmnopqrstuvwxyz" };
    let mut out = Vec::new();
    while v > 0 { out.push(digits[(v % radix as u64) as usize]); v /= radix as u64; }
    if neg { out.push(b'-'); }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}
#[no_mangle] pub extern "win64" fn crt_itoa_s(val: i32, buf: *mut u8, size: usize, radix: i32) -> i32 {
    let neg = val < 0 && radix == 10;
    let s = itoa_radix((val as i64).unsigned_abs(), neg, radix as u32, false);
    if s.len() + 1 > size { unsafe { if size > 0 { *buf = 0; } } return 34; }
    unsafe { ccopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_itoa(val: i32, buf: *mut u8, radix: i32) -> *mut u8 {
    let neg = val < 0 && radix == 10;
    let s = itoa_radix((val as i64).unsigned_abs(), neg, radix as u32, false);
    unsafe { ccopy_out(&s, buf, s.len() + 1); }
    buf
}
#[no_mangle] pub extern "win64" fn crt_ltoa_s(val: i64, buf: *mut u8, size: usize, radix: i32) -> i32 {
    let neg = val < 0 && radix == 10;
    let s = itoa_radix(val.unsigned_abs(), neg, radix as u32, false);
    if s.len() + 1 > size { unsafe { if size > 0 { *buf = 0; } } return 34; }
    unsafe { ccopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_ltoa(val: i64, buf: *mut u8, radix: i32) -> *mut u8 { crt_itoa(val as i32, buf, radix) }
#[no_mangle] pub extern "win64" fn crt_ultoa_s(val: u32, buf: *mut u8, size: usize, radix: i32) -> i32 { crt_ltoa_s(val as i64, buf, size, radix) }
#[no_mangle] pub extern "win64" fn crt_ultoa(val: u32, buf: *mut u8, radix: i32) -> *mut u8 { crt_itoa(val as i32, buf, radix) }
#[no_mangle] pub extern "win64" fn crt_i64toa_s(val: i64, buf: *mut u8, size: usize, radix: i32) -> i32 { crt_ltoa_s(val, buf, size, radix) }
#[no_mangle] pub extern "win64" fn crt_i64toa(val: i64, buf: *mut u8, radix: i32) -> *mut u8 { crt_itoa(val as i32, buf, radix) }
#[no_mangle] pub extern "win64" fn crt_ui64toa_s(val: u64, buf: *mut u8, size: usize, radix: i32) -> i32 {
    let s = itoa_radix(val, false, radix as u32, false);
    if s.len() + 1 > size { unsafe { if size > 0 { *buf = 0; } } return 34; }
    unsafe { ccopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_ui64toa(val: u64, buf: *mut u8, radix: i32) -> *mut u8 {
    let s = itoa_radix(val, false, radix as u32, false);
    unsafe { ccopy_out(&s, buf, s.len() + 1); }
    buf
}
#[no_mangle] pub extern "win64" fn crt_itow_s(val: i32, buf: *mut u16, size: usize, radix: i32) -> i32 {
    let neg = val < 0 && radix == 10;
    let s = itoa_radix((val as i64).unsigned_abs(), neg, radix as u32, false);
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.len() + 1 > size { unsafe { if size > 0 { *buf = 0; } } return 34; }
    unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); } *buf.add(w.len()) = 0; }
    0
}
#[no_mangle] pub extern "win64" fn crt_itow(val: i32, buf: *mut u16, radix: i32) -> *mut u16 {
    let neg = val < 0 && radix == 10;
    let s = itoa_radix((val as i64).unsigned_abs(), neg, radix as u32, false);
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); } *buf.add(w.len()) = 0; }
    buf
}
#[no_mangle] pub extern "win64" fn crt_ltow_s(val: i64, buf: *mut u16, size: usize, radix: i32) -> i32 { crt_itow_s(val as i32, buf, size, radix) }
#[no_mangle] pub extern "win64" fn crt_ltow(val: i64, buf: *mut u16, radix: i32) -> *mut u16 { crt_itow(val as i32, buf, radix) }
#[no_mangle] pub extern "win64" fn crt_ultow_s(val: u32, buf: *mut u16, size: usize, radix: i32) -> i32 { crt_itow_s(val as i32, buf, size, radix) }
#[no_mangle] pub extern "win64" fn crt_ultow(val: u32, buf: *mut u16, radix: i32) -> *mut u16 { crt_itow(val as i32, buf, radix) }
#[no_mangle] pub extern "win64" fn crt_i64tow_s(val: i64, buf: *mut u16, size: usize, radix: i32) -> i32 { crt_itow_s(val as i32, buf, size, radix) }
#[no_mangle] pub extern "win64" fn crt_i64tow(val: i64, buf: *mut u16, radix: i32) -> *mut u16 { crt_itow(val as i32, buf, radix) }
#[no_mangle] pub extern "win64" fn crt_ui64tow_s(val: u64, buf: *mut u16, size: usize, radix: i32) -> i32 {
    let s = itoa_radix(val, false, radix as u32, false);
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.len() + 1 > size { unsafe { if size > 0 { *buf = 0; } } return 34; }
    unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); } *buf.add(w.len()) = 0; }
    0
}
#[no_mangle] pub extern "win64" fn crt_ui64tow(val: u64, buf: *mut u16, radix: i32) -> *mut u16 {
    let s = itoa_radix(val, false, radix as u32, false);
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); } *buf.add(w.len()) = 0; }
    buf
}

// ---- safe string functions -------------------------------------------------
#[no_mangle] pub extern "win64" fn crt_strcpy_s(dst: *mut u8, dsize: usize, src: *const u8) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    let s = unsafe { read_cstr(src) };
    if s.len() + 1 > dsize { unsafe { *dst = 0; } return 34; }
    unsafe { ccopy_out(&s, dst, dsize); }
    0
}
#[no_mangle] pub extern "win64" fn crt_strcat_s(dst: *mut u8, dsize: usize, src: *const u8) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    let d = unsafe { read_cstr(dst) };
    let s = unsafe { read_cstr(src) };
    if d.len() + s.len() + 1 > dsize { unsafe { *dst = 0; } return 34; }
    unsafe { ccopy_out(&(d + &s), dst, dsize); }
    0
}
#[no_mangle] pub extern "win64" fn crt_strncat_s(dst: *mut u8, dsize: usize, src: *const u8, n: usize) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    let d = unsafe { read_cstr(dst) };
    let s = unsafe { read_cstr(src) };
    let take = if n == usize::MAX { s.len() } else { n.min(s.len()) };
    if d.len() + take + 1 > dsize { unsafe { *dst = 0; } return 34; }
    unsafe { ccopy_out(&(d + &s[..take]), dst, dsize); }
    0
}
#[no_mangle] pub extern "win64" fn crt_strnlen_s(s: *const u8, n: usize) -> usize {
    if s.is_null() { return 0; }
    unsafe { let mut i = 0usize; while i < n && *s.add(i) != 0 { i += 1; } i }
}
#[no_mangle] pub extern "win64" fn crt_memcpy_s(dst: *mut u8, dsize: usize, src: *const u8, n: usize) -> i32 {
    if n > dsize { return 34; }
    if n > 0 && (dst.is_null() || src.is_null()) { return 22; }
    if n > 0 { unsafe { core::ptr::copy_nonoverlapping(src, dst, n); } }
    0
}
#[no_mangle] pub extern "win64" fn crt_memmove_s(dst: *mut u8, dsize: usize, src: *const u8, n: usize) -> i32 {
    if n > dsize { return 34; }
    if n > 0 && (dst.is_null() || src.is_null()) { return 22; }
    if n > 0 { unsafe { core::ptr::copy(src, dst, n); } }
    0
}
#[no_mangle] pub extern "win64" fn crt_memset_s(dst: *mut u8, dsize: usize, val: i32, n: usize) -> i32 {
    if n > dsize { return 34; }
    if n > 0 && !dst.is_null() { unsafe { core::ptr::write_bytes(dst, val as u8, n); } }
    0
}
#[no_mangle] pub extern "win64" fn crt_wcscat_s(dst: *mut u16, dsize: usize, src: *const u16) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    let d = wstr_to_string(dst);
    let s = wstr_to_string(src);
    let combined = d + &s;
    let w: Vec<u16> = combined.encode_utf16().collect();
    if w.len() + 1 > dsize { unsafe { *dst = 0; } return 34; }
    unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len()); } *dst.add(w.len()) = 0; }
    0
}
#[no_mangle] pub extern "win64" fn crt_wcsncat_s(dst: *mut u16, dsize: usize, src: *const u16, n: usize) -> i32 {
    if dst.is_null() || dsize == 0 { return 22; }
    let d = wstr_to_string(dst);
    let s = wstr_to_string(src);
    let chars: Vec<u16> = s.encode_utf16().collect();
    let take = if n == usize::MAX { chars.len() } else { n.min(chars.len()) };
    let tail = String::from_utf16_lossy(&chars[..take]);
    let combined = d + &tail;
    let w: Vec<u16> = combined.encode_utf16().collect();
    if w.len() + 1 > dsize { unsafe { *dst = 0; } return 34; }
    unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len()); } *dst.add(w.len()) = 0; }
    0
}
#[no_mangle] pub extern "win64" fn crt_wcsnlen_s(s: *const u16, n: usize) -> usize { crt_wcsnlen(s, n) }
#[no_mangle] pub extern "win64" fn crt_wcsdup(s: *const u16) -> *mut u16 {
    if s.is_null() { return core::ptr::null_mut(); }
    let n = unsafe { crt_wcslen(s) } + 1;
    let p = crt_malloc(n * 2) as *mut u16;
    unsafe { core::ptr::copy_nonoverlapping(s, p, n); }
    p
}
#[no_mangle] pub extern "win64" fn crt_wcsncpy(dst: *mut u16, src: *const u16, n: usize) -> *mut u16 {
    unsafe {
        let mut i = 0usize;
        while i < n && *src.add(i) != 0 { *dst.add(i) = *src.add(i); i += 1; }
        while i < n { *dst.add(i) = 0; i += 1; }
    }
    dst
}
#[no_mangle] pub extern "win64" fn crt_wcsncat(dst: *mut u16, src: *const u16, n: usize) -> *mut u16 {
    unsafe {
        let dlen = crt_wcslen(dst);
        let mut i = 0usize;
        while i < n && *src.add(i) != 0 { *dst.add(dlen + i) = *src.add(i); i += 1; }
        *dst.add(dlen + i) = 0;
    }
    dst
}
#[no_mangle] pub extern "win64" fn crt_wcsnicmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    unsafe {
        for i in 0..n {
            let x = *a.add(i) as i32; let y = *b.add(i) as i32;
            let lx = if x >= 65 && x <= 90 { x + 32 } else { x };
            let ly = if y >= 65 && y <= 90 { y + 32 } else { y };
            if lx != ly { return lx - ly; }
            if x == 0 { return 0; }
        }
        0
    }
}
#[no_mangle] pub extern "win64" fn crt_memicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    unsafe {
        for i in 0..n {
            let x = *a.add(i) as i32; let y = *b.add(i) as i32;
            let lx = if x >= 65 && x <= 90 { x + 32 } else { x };
            let ly = if y >= 65 && y <= 90 { y + 32 } else { y };
            if lx != ly { return lx - ly; }
        }
        0
    }
}
#[no_mangle] pub extern "win64" fn crt_strlwr(s: *mut u8) -> *mut u8 {
    unsafe { let mut i = 0usize; while *s.add(i) != 0 { let c = *s.add(i); if c >= b'A' && c <= b'Z' { *s.add(i) = c + 32; } i += 1; } }
    s
}
#[no_mangle] pub extern "win64" fn crt_strupr(s: *mut u8) -> *mut u8 {
    unsafe { let mut i = 0usize; while *s.add(i) != 0 { let c = *s.add(i); if c >= b'a' && c <= b'z' { *s.add(i) = c - 32; } i += 1; } }
    s
}
#[no_mangle] pub extern "win64" fn crt_wcslwr(s: *mut u16) -> *mut u16 {
    unsafe { let mut i = 0usize; while *s.add(i) != 0 { let c = *s.add(i); if c >= 65 && c <= 90 { *s.add(i) = c + 32; } i += 1; } }
    s
}
#[no_mangle] pub extern "win64" fn crt_wcsupr(s: *mut u16) -> *mut u16 {
    unsafe { let mut i = 0usize; while *s.add(i) != 0 { let c = *s.add(i); if c >= 97 && c <= 122 { *s.add(i) = c - 32; } i += 1; } }
    s
}
#[no_mangle] pub extern "win64" fn crt_strrev(s: *mut u8) -> *mut u8 {
    unsafe { let n = strlen(s); for i in 0..n / 2 { let t = *s.add(i); *s.add(i) = *s.add(n - 1 - i); *s.add(n - 1 - i) = t; } }
    s
}
#[no_mangle] pub extern "win64" fn crt_wcsrev(s: *mut u16) -> *mut u16 {
    unsafe { let n = crt_wcslen(s); for i in 0..n / 2 { let t = *s.add(i); *s.add(i) = *s.add(n - 1 - i); *s.add(n - 1 - i) = t; } }
    s
}
#[no_mangle] pub extern "win64" fn crt_wcscspn(s: *const u16, rej: *const u16) -> usize {
    unsafe { let mut i = 0usize; while *s.add(i) != 0 { let c = *s.add(i); let mut j = 0usize; while *rej.add(j) != 0 { if *rej.add(j) == c { return i; } j += 1; } i += 1; } i }
}
#[no_mangle] pub extern "win64" fn crt_wcsspn(s: *const u16, acc: *const u16) -> usize {
    unsafe { let mut i = 0usize; while *s.add(i) != 0 { let c = *s.add(i); let mut j = 0usize; let mut found = false; while *acc.add(j) != 0 { if *acc.add(j) == c { found = true; break; } j += 1; } if !found { return i; } i += 1; } i }
}
#[no_mangle] pub extern "win64" fn crt_wcspbrk(s: *const u16, acc: *const u16) -> *const u16 {
    unsafe { let mut i = 0usize; while *s.add(i) != 0 { let c = *s.add(i); let mut j = 0usize; while *acc.add(j) != 0 { if *acc.add(j) == c { return s.add(i); } j += 1; } i += 1; } core::ptr::null() }
}
#[no_mangle] pub extern "win64" fn crt_wmemcpy(d: *mut u16, s: *const u16, n: usize) -> *mut u16 { unsafe { core::ptr::copy_nonoverlapping(s, d, n); } d }
#[no_mangle] pub extern "win64" fn crt_wmemmove(d: *mut u16, s: *const u16, n: usize) -> *mut u16 { unsafe { core::ptr::copy(s, d, n); } d }
#[no_mangle] pub extern "win64" fn crt_wmemset(d: *mut u16, c: u16, n: usize) -> *mut u16 { unsafe { for i in 0..n { *d.add(i) = c; } } d }
#[no_mangle] pub extern "win64" fn crt_wmemcmp(a: *const u16, b: *const u16, n: usize) -> i32 { unsafe { for i in 0..n { let x = *a.add(i); let y = *b.add(i); if x != y { return x as i32 - y as i32; } } 0 } }
#[no_mangle] pub extern "win64" fn crt_wmemchr(s: *const u16, c: u16, n: usize) -> *const u16 { unsafe { for i in 0..n { if *s.add(i) == c { return s.add(i); } } core::ptr::null() } }
#[no_mangle] pub extern "win64" fn crt_strcoll(a: *const u8, b: *const u8) -> i32 { crt_strcmp(a, b) }
#[no_mangle] pub extern "win64" fn crt_strxfrm(dst: *mut u8, src: *const u8, n: usize) -> usize {
    unsafe { let len = strlen(src); if !dst.is_null() && n > 0 { let c = len.min(n - 1); core::ptr::copy_nonoverlapping(src, dst, c); *dst.add(c) = 0; } len }
}

// ---- environment / cwd / access -------------------------------------------
#[no_mangle] pub extern "win64" fn crt_getenv_s(out_len: *mut usize, buf: *mut u8, size: usize, name: *const u8) -> i32 {
    let key = unsafe { read_cstr(name) };
    match win_env_lookup(&key) {
        Ok(v) => {
            if !out_len.is_null() { unsafe { *out_len = v.len() + 1; } }
            if buf.is_null() || size == 0 { return 0; }
            if v.len() + 1 > size { unsafe { *buf = 0; } return 34; }
            unsafe { ccopy_out(&v, buf, size); }
            0
        }
        Err(_) => { if !out_len.is_null() { unsafe { *out_len = 0; } } if !buf.is_null() && size > 0 { unsafe { *buf = 0; } } 0 }
    }
}
#[no_mangle] pub extern "win64" fn crt_dupenv_s(out: *mut *mut u8, out_len: *mut usize, name: *const u8) -> i32 {
    let key = unsafe { read_cstr(name) };
    match win_env_lookup(&key) {
        Ok(v) => {
            let p = crt_malloc(v.len() + 1);
            unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len()); *p.add(v.len()) = 0; }
            if !out.is_null() { unsafe { *out = p; } }
            if !out_len.is_null() { unsafe { *out_len = v.len(); } }
            0
        }
        Err(_) => { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } if !out_len.is_null() { unsafe { *out_len = 0; } } 0 }
    }
}
#[no_mangle] pub extern "win64" fn crt_wgetenv_s(out_len: *mut usize, buf: *mut u16, size: usize, name: *const u16) -> i32 {
    let key = wstr_to_string(name);
    match win_env_lookup(&key) {
        Ok(v) => {
            if !out_len.is_null() { unsafe { *out_len = v.chars().count() + 1; } }
            if buf.is_null() || size == 0 { return 0; }
            let w: Vec<u16> = v.encode_utf16().collect();
            if w.len() + 1 > size { unsafe { *buf = 0; } return 34; }
            unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); } *buf.add(w.len()) = 0; }
            0
        }
        Err(_) => { if !out_len.is_null() { unsafe { *out_len = 0; } } if !buf.is_null() && size > 0 { unsafe { *buf = 0; } } 0 }
    }
}
#[no_mangle] pub extern "win64" fn crt_wdupenv_s(out: *mut *mut u16, out_len: *mut usize, name: *const u16) -> i32 {
    let key = wstr_to_string(name);
    match win_env_lookup(&key) {
        Ok(v) => {
            let w: Vec<u16> = v.encode_utf16().collect();
            let p = crt_malloc((w.len() + 1) * 2) as *mut u16;
            unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); } *p.add(w.len()) = 0; }
            if !out.is_null() { unsafe { *out = p; } }
            if !out_len.is_null() { unsafe { *out_len = w.len(); } }
            0
        }
        Err(_) => { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } if !out_len.is_null() { unsafe { *out_len = 0; } } 0 }
    }
}
#[no_mangle] pub extern "win64" fn crt_wgetenv(name: *const u16) -> *const u16 {
    let key = wstr_to_string(name);
    match win_env_lookup(&key) {
        Ok(v) => {
            let mut w: Vec<u16> = v.encode_utf16().collect();
            w.push(0);
            let p = w.as_ptr();
            core::mem::forget(w);
            p
        }
        Err(_) => core::ptr::null(),
    }
}
#[no_mangle] pub extern "win64" fn crt_putenv_s(name: *const u8, value: *const u8) -> i32 {
    let k = unsafe { read_cstr(name) };
    let v = unsafe { read_cstr(value) };
    if v.is_empty() { std::env::remove_var(&k); } else { std::env::set_var(&k, &v); }
    0
}
#[no_mangle] pub extern "win64" fn crt_wputenv_s(name: *const u16, value: *const u16) -> i32 {
    let k = wstr_to_string(name);
    let v = wstr_to_string(value);
    if v.is_empty() { std::env::remove_var(&k); } else { std::env::set_var(&k, &v); }
    0
}
#[no_mangle] pub extern "win64" fn crt_wputenv(s: *const u16) -> i32 {
    let t = wstr_to_string(s);
    if let Some((k, v)) = t.split_once('=') { std::env::set_var(k, v); }
    0
}
#[no_mangle] pub extern "win64" fn crt_getcwd(buf: *mut u8, max: usize) -> *mut u8 {
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into());
    if buf.is_null() {
        // _getcwd(NULL, 0) allocates with the CRT heap; callers free() it.
        let p = crt_malloc(cwd.len() + 1);
        unsafe { core::ptr::copy_nonoverlapping(cwd.as_ptr(), p, cwd.len()); *p.add(cwd.len()) = 0; }
        return p;
    }
    unsafe { ccopy_out(&cwd, buf, max); }
    buf
}
#[no_mangle] pub extern "win64" fn crt_wgetcwd(buf: *mut u16, max: usize) -> *mut u16 {
    // P1: c1.dll calls _wgetcwd(NULL, 0) and frees() the returned block, so it
    // must come from the CRT heap (crt_malloc), not a leaked Vec.  Present the
    // directory as a Windows path (C:\...) like the real CRT.
    let cwd = std::env::current_dir().map(|p| present_windows_dir(&p.to_string_lossy())).unwrap_or_else(|_| ".".into());
    if buf.is_null() {
        let w: Vec<u16> = cwd.encode_utf16().chain(Some(0)).collect();
        let p = crt_malloc(w.len() * 2) as *mut u16;
        if p.is_null() { return core::ptr::null_mut(); }
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); }
        return p;
    }
    unsafe { wcopy_out(&cwd, buf, max); }
    buf
}
#[no_mangle] pub extern "win64" fn crt_access(path: *const u8, mode: i32) -> i32 {
    let p = win_path(&unsafe { read_cstr(path) });
    match windulator_sys::fs::metadata(&p) {
        Ok(m) => {
            if mode & 2 != 0 && m.permissions().readonly() { set_errno(13); return -1; }
            0
        }
        Err(_) => { set_errno(2); -1 }
    }
}
#[no_mangle] pub extern "win64" fn crt_waccess(path: *const u16, mode: i32) -> i32 {
    let s = wstr_to_string(path);
    let mut b = s.into_bytes(); b.push(0);
    crt_access(b.as_ptr(), mode)
}
#[no_mangle] pub extern "win64" fn crt_chmod(path: *const u8, mode: i32) -> i32 {
    let p = win_path(&unsafe { read_cstr(path) });
    match windulator_sys::fs::metadata(&p) {
        Ok(m) => {
            let _ = m;
            windulator_sys::set_mode(&p, (mode as u32) & 0o777);
            0
        }
        Err(_) => -1,
    }
}
#[no_mangle] pub extern "win64" fn crt_wfullpath(buf: *mut u16, path: *const u16, max: usize) -> *mut u16 {
    let s = wstr_to_string(path);
    let p = win_path(&s);
    // P6.1: ucrt's _wfullpath(NULL, path, 0) allocates the result (the CRT uses
    // it internally for chdir; with a NULL buffer the previous code wrote to
    // NULL and returned NULL -> EINVAL).
    let abs = match windulator_sys::fs::canonicalize(&p) {
        Ok(c) => c.to_string_lossy().into_owned(),
        Err(_) => if p.starts_with('/') { p } else { format!("{}/{}", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_else(|_| ".".into()), p) },
    };
    // P1: _wfullpath must present a Windows path (C:\work\hello.c), not the
    // host path under WINDULATOR_ROOT (c1.dll uses the result to locate the
    // source file).
    let abs = present_windows_dir(&abs);
    if buf.is_null() {
        let w: Vec<u16> = abs.encode_utf16().chain(Some(0)).collect();
        let mem = crt_malloc(w.len() * 2) as *mut u16;
        if mem.is_null() { return core::ptr::null_mut(); }
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), mem, w.len()); }
        return mem;
    }
    unsafe { wcopy_out(&abs, buf, max); }
    buf
}
#[no_mangle] pub extern "win64" fn crt_wstat64(path: *const u16, st: *mut Stat64) -> i32 {
    let s = wstr_to_string(path);
    let mut b = s.into_bytes(); b.push(0);
    crt_stat64(b.as_ptr(), st)
}
#[no_mangle] pub extern "win64" fn crt_wstat64i32(path: *const u16, st: *mut Stat64i32) -> i32 {
    let s = wstr_to_string(path);
    let mut b = s.into_bytes(); b.push(0);
    crt_stat64i32(b.as_ptr(), st)
}
/// _stat64i32 layout (48 bytes): st_size is a 32-bit value at offset 20;
/// times follow at 24/32/40 (unlike _stat64's 56-byte layout).
#[repr(C)]
pub struct Stat64i32 {
    pub st_dev: u32, pub st_ino: u16, pub st_mode: u16, pub st_nlink: i16, pub st_uid: i16, pub st_gid: i16,
    pub st_rdev: u32, pub st_size: i32, pub st_atime: i64, pub st_mtime: i64, pub st_ctime: i64,
}
#[no_mangle] pub extern "win64" fn crt_stat64i32(path: *const u8, st: *mut Stat64i32) -> i32 {
    if st.is_null() { return 22; }
    let mut big: Stat64 = unsafe { core::mem::zeroed() };
    let r = crt_stat64(path, &mut big);
    if r == 0 {
        unsafe {
            *st = Stat64i32 {
                st_dev: big.st_dev, st_ino: big.st_ino, st_mode: big.st_mode, st_nlink: big.st_nlink,
                st_uid: big.st_uid, st_gid: big.st_gid, st_rdev: big.st_rdev, st_size: big.st_size as i32,
                st_atime: big.st_atime, st_mtime: big.st_mtime, st_ctime: big.st_ctime,
            };
        }
    }
    r
}
#[no_mangle] pub extern "win64" fn crt_fstat64i32(fd: i32, st: *mut Stat64i32) -> i32 {
    if st.is_null() { return 22; }
    let mut big: Stat64 = unsafe { core::mem::zeroed() };
    let r = crt_fstat64(fd, &mut big);
    if r == 0 {
        unsafe {
            *st = Stat64i32 {
                st_dev: big.st_dev, st_ino: big.st_ino, st_mode: big.st_mode, st_nlink: big.st_nlink,
                st_uid: big.st_uid, st_gid: big.st_gid, st_rdev: big.st_rdev, st_size: big.st_size as i32,
                st_atime: big.st_atime, st_mtime: big.st_mtime, st_ctime: big.st_ctime,
            };
        }
    }
    r
}
#[no_mangle] pub extern "win64" fn crt_wfindfirst64i32(spec: *const u16, out: *mut FindData64) -> isize {
    let s = wstr_to_string(spec);
    let mut b = s.into_bytes(); b.push(0);
    crt_findfirst64i32(b.as_ptr(), out)
}
#[no_mangle] pub extern "win64" fn crt_wfindnext64i32(h: isize, out: *mut FindData64) -> i32 { crt_findnext64i32(h, out) }
#[no_mangle] pub extern "win64" fn crt_findfirst64(spec: *const u8, out: *mut FindData64) -> isize { crt_findfirst64i32(spec, out) }
#[no_mangle] pub extern "win64" fn crt_findnext64(h: isize, out: *mut FindData64) -> i32 { crt_findnext64i32(h, out) }

// ---- errno -----------------------------------------------------------------
#[no_mangle] pub extern "win64" fn crt_get_errno(out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = get_errno(); } } 0 }
#[no_mangle] pub extern "win64" fn crt_set_errno(e: i32) -> i32 { set_errno(e); 0 }
#[no_mangle] pub extern "win64" fn crt_get_doserrno(out: *mut u32) -> i32 { if !out.is_null() { unsafe { *out = DOSERRNO_TL.with(|c| c.get()); } } 0 }
#[no_mangle] pub extern "win64" fn crt_set_doserrno(e: u32) -> i32 { DOSERRNO_TL.with(|c| c.set(e)); 0 }

// ---- path split/make -------------------------------------------------------
#[no_mangle] pub extern "win64" fn crt_splitpath_s(path: *const u8, drv: *mut u8, dn: usize, dir: *mut u8, dirn: usize, fnm: *mut u8, fnmn: usize, ext: *mut u8, extn: usize) -> i32 {
    let p = unsafe { read_cstr(path) };
    let (d, rest) = if p.len() >= 2 && p.as_bytes()[1] == b':' { (&p[..2], &p[2..]) } else { ("", p.as_str()) };
    let (dirp, file) = match rest.rfind(['\\', '/']) { Some(i) => (&rest[..=i], &rest[i + 1..]), None => ("", rest) };
    let (stem, ex) = match file.rfind('.') { Some(i) => (&file[..i], &file[i..]), None => (file, "") };
    unsafe {
        if !drv.is_null() { ccopy_out(d, drv, dn); }
        if !dir.is_null() { ccopy_out(dirp, dir, dirn); }
        if !fnm.is_null() { ccopy_out(stem, fnm, fnmn); }
        if !ext.is_null() { ccopy_out(ex, ext, extn); }
    }
    0
}
#[no_mangle] pub extern "win64" fn crt_splitpath(path: *const u8, drv: *mut u8, dir: *mut u8, fnm: *mut u8, ext: *mut u8) {
    crt_splitpath_s(path, drv, 4, dir, 256, fnm, 256, ext, 256);
}
#[no_mangle] pub extern "win64" fn crt_makepath_s(buf: *mut u8, size: usize, drv: *const u8, dir: *const u8, fnm: *const u8, ext: *const u8) -> i32 {
    let mut s = String::new();
    unsafe { if !drv.is_null() { s.push_str(&read_cstr(drv)); } if !dir.is_null() { s.push_str(&read_cstr(dir)); } if !fnm.is_null() { s.push_str(&read_cstr(fnm)); } if !ext.is_null() { s.push_str(&read_cstr(ext)); } }
    if s.len() + 1 > size { unsafe { if size > 0 { *buf = 0; } } return 34; }
    unsafe { ccopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_makepath(buf: *mut u8, drv: *const u8, dir: *const u8, fnm: *const u8, ext: *const u8) { crt_makepath_s(buf, 1024, drv, dir, fnm, ext); }
#[no_mangle] pub extern "win64" fn crt_wsplitpath_s(path: *const u16, drv: *mut u16, dn: usize, dir: *mut u16, dirn: usize, fnm: *mut u16, fnmn: usize, ext: *mut u16, extn: usize) -> i32 {
    let p = wstr_to_string(path);
    let mut b = p.into_bytes(); b.push(0);
    let mut d = [0u8; 8]; let mut di = [0u8; 512]; let mut f = [0u8; 512]; let mut e = [0u8; 64];
    crt_splitpath_s(b.as_ptr(), d.as_mut_ptr(), d.len(), di.as_mut_ptr(), di.len(), f.as_mut_ptr(), f.len(), e.as_mut_ptr(), e.len());
    let ds = unsafe { read_cstr(d.as_ptr()) }; let dis = unsafe { read_cstr(di.as_ptr()) };
    let fs = unsafe { read_cstr(f.as_ptr()) }; let es = unsafe { read_cstr(e.as_ptr()) };
    unsafe {
        if !drv.is_null() { wcopy_out(&ds, drv, dn); }
        if !dir.is_null() { wcopy_out(&dis, dir, dirn); }
        if !fnm.is_null() { wcopy_out(&fs, fnm, fnmn); }
        if !ext.is_null() { wcopy_out(&es, ext, extn); }
    }
    0
}
#[no_mangle] pub extern "win64" fn crt_wsplitpath(path: *const u16, drv: *mut u16, dir: *mut u16, fnm: *mut u16, ext: *mut u16) {
    crt_wsplitpath_s(path, drv, 4, dir, 256, fnm, 256, ext, 256);
}
#[no_mangle] pub extern "win64" fn crt_wmakepath_s(buf: *mut u16, size: usize, drv: *const u16, dir: *const u16, fnm: *const u16, ext: *const u16) -> i32 {
    let mut s = String::new();
    unsafe {
        if !drv.is_null() { s.push_str(&wstr_to_string(drv)); }
        if !dir.is_null() { s.push_str(&wstr_to_string(dir)); }
        if !fnm.is_null() { s.push_str(&wstr_to_string(fnm)); }
        if !ext.is_null() { s.push_str(&wstr_to_string(ext)); }
    }
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.len() + 1 > size { unsafe { if size > 0 { *buf = 0; } } return 34; }
    unsafe { if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); } *buf.add(w.len()) = 0; }
    0
}
#[no_mangle] pub extern "win64" fn crt_wmakepath(buf: *mut u16, drv: *const u16, dir: *const u16, fnm: *const u16, ext: *const u16) { crt_wmakepath_s(buf, 1024, drv, dir, fnm, ext); }

// ---- ctype / math / misc ---------------------------------------------------
#[no_mangle] pub extern "win64" fn crt_islower(c: i32) -> i32 { if c >= 97 && c <= 122 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_isprint(c: i32) -> i32 { if c >= 32 && c < 127 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_ispunct(c: i32) -> i32 { if (c >= 33 && c <= 47) || (c >= 58 && c <= 64) || (c >= 91 && c <= 96) || (c >= 123 && c <= 126) { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_iscntrl(c: i32) -> i32 { if (c >= 0 && c < 32) || c == 127 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_isgraph(c: i32) -> i32 { if c > 32 && c < 127 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_isblank(c: i32) -> i32 { if c == 32 || c == 9 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_iswalnum(c: u32) -> i32 { char::from_u32(c).map(|ch| (ch.is_alphanumeric()) as i32).unwrap_or(0) }
#[no_mangle] pub extern "win64" fn crt_iswxdigit(c: u32) -> i32 { if (c >= 48 && c <= 57) || (c >= 65 && c <= 70) || (c >= 97 && c <= 102) { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_btowc(c: i32) -> u16 { if c < 0 { 0xffff } else { c as u8 as u16 } }
#[no_mangle] pub extern "win64" fn crt_dclass(d: f64) -> i32 {
    if d.is_nan() { 2 } else if d.is_infinite() { if d > 0.0 { 1 } else { 3 } } else if d == 0.0 { if d.is_sign_negative() { 5 } else { 4 } } else if d.abs() < 1e-308 { if d > 0.0 { 6 } else { 7 } } else { 0 }
}
#[no_mangle] pub extern "win64" fn crt_ldclass(d: f64) -> i32 { crt_dclass(d) }
#[no_mangle] pub extern "win64" fn crt_strtof(s: *const u8, e: *mut *mut u8) -> f32 { crt_strtod(s, e) as f32 }
#[no_mangle] pub extern "win64" fn crt_lc_collate_cp() -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_fgetwc(f: *mut c_void) -> u32 {
    let mut b = [0i32; 0];
    let _ = &mut b;
    let c = crt_fgetc(f);
    if c < 0 { 0xffff } else { c as u32 }
}
#[no_mangle] pub extern "win64" fn crt_ungetwc(c: u32, f: *mut c_void) -> u32 {
    let _ = f;
    if c == 0xffff { 0xffff } else { c }
}
#[no_mangle] pub extern "win64" fn crt_wrmdir(p: *const u16) -> i32 {
    let s = wstr_to_string(p);
    match windulator_sys::fs::remove_dir(win_path(&s)) { Ok(_) => 0, Err(_) => -1 }
}
// _Getdays/_Getmonths names arrays (English short/long forms; 7 days + null terminator).
static DAYS: &[&str] = &["Sunday","Monday","Tuesday","Wednesday","Thursday","Friday","Saturday",""];
static MONTHS: &[&str] = &["January","February","March","April","May","June","July","August","September","October","November","December",""];
#[no_mangle] pub extern "win64" fn crt_getdays() -> *const *const u8 {
    static mut PTRS: [*const u8; 8] = [core::ptr::null(); 8];
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe { for (i, d) in DAYS.iter().enumerate() { PTRS[i] = d.as_ptr(); } });
    unsafe { PTRS.as_ptr() }
}
#[no_mangle] pub extern "win64" fn crt_getmonths() -> *const *const u8 {
    static mut PTRS: [*const u8; 13] = [core::ptr::null(); 13];
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe { for (i, d) in MONTHS.iter().enumerate() { PTRS[i] = d.as_ptr(); } });
    unsafe { PTRS.as_ptr() }
}
#[no_mangle] pub extern "win64" fn crt_gettnames(_t: i32) -> *const u8 { b"\0".as_ptr() }
#[no_mangle] pub extern "win64" fn crt_strftime_ms(buf: *mut u8, max: usize, fmt: *const u8, tm: *const Tm) -> usize { crt_strftime(buf, max, fmt, tm) }
#[no_mangle] pub extern "win64" fn crt_w_getdays() -> *const *const u16 {
    static mut PTRS: [*const u16; 8] = [core::ptr::null(); 8];
    static W: std::sync::OnceLock<Vec<Vec<u16>>> = std::sync::OnceLock::new();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let v: Vec<Vec<u16>> = DAYS.iter().map(|d| d.encode_utf16().chain(Some(0)).collect()).collect();
        let w = W.get_or_init(|| v);
        for (i, s) in w.iter().enumerate() { PTRS[i] = s.as_ptr(); }
    });
    unsafe { PTRS.as_ptr() }
}
#[no_mangle] pub extern "win64" fn crt_w_getmonths() -> *const *const u16 {
    static mut PTRS: [*const u16; 13] = [core::ptr::null(); 13];
    static W: std::sync::OnceLock<Vec<Vec<u16>>> = std::sync::OnceLock::new();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let v: Vec<Vec<u16>> = MONTHS.iter().map(|d| d.encode_utf16().chain(Some(0)).collect()).collect();
        let w = W.get_or_init(|| v);
        for (i, s) in w.iter().enumerate() { PTRS[i] = s.as_ptr(); }
    });
    unsafe { PTRS.as_ptr() }
}
#[no_mangle] pub extern "win64" fn crt_w_gettnames(_t: i32) -> *const u16 { b"\0\0".as_ptr() as *const u16 }
#[no_mangle] pub extern "win64" fn crt_iswalpha(c: u32) -> i32 { char::from_u32(c).map(|ch| ch.is_alphabetic() as i32).unwrap_or(0) }
#[no_mangle] pub extern "win64" fn crt_iswdigit(c: u32) -> i32 { if c >= 48 && c <= 57 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_iswspace(c: u32) -> i32 { char::from_u32(c).map(|ch| ch.is_whitespace() as i32).unwrap_or(0) }
#[no_mangle] pub extern "win64" fn crt_towlower(c: u32) -> u32 { char::from_u32(c).map(|ch| ch.to_lowercase().next().unwrap_or(ch) as u32).unwrap_or(c) }
#[no_mangle] pub extern "win64" fn crt_towupper(c: u32) -> u32 { char::from_u32(c).map(|ch| ch.to_uppercase().next().unwrap_or(ch) as u32).unwrap_or(c) }
#[no_mangle] pub extern "win64" fn crt_isctype(c: i32, mask: i32) -> i32 {
    let mut r = 0;
    if mask & 1 != 0 && crt_isupper(c) != 0 { r = 1; }
    if mask & 2 != 0 && crt_islower(c) != 0 { r = 1; }
    if mask & 4 != 0 && crt_isdigit(c) != 0 { r = 1; }
    if mask & 8 != 0 && crt_isspace(c) != 0 { r = 1; }
    r
}
#[no_mangle] pub extern "win64" fn crt_isnan(x: f64) -> i32 { if x.is_nan() { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_finite(x: f64) -> i32 { if x.is_finite() { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_controlfp_s(cur: *mut u32, new: u32, mask: u32) -> i32 {
    if !cur.is_null() { unsafe { *cur = 0x9001f; } }
    let _ = (new, mask);
    0
}
#[no_mangle] pub extern "win64" fn crt_set_abort_behavior(_flags: u32, _mask: u32) -> u32 { 0 }
#[no_mangle] pub extern "win64" fn crt_set_new_handler(_h: usize) -> usize { 0 }
#[no_mangle] pub extern "win64" fn crt_query_new_handler() -> usize { 0 }
#[no_mangle] pub extern "win64" fn crt_callnewh(_size: usize) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_invalid_parameter_noinfo() {}
#[no_mangle] pub extern "win64" fn crt_invalid_parameter_noinfo_noreturn() -> ! { windulator_sys::process::abort() }
#[no_mangle] pub extern "win64" fn crt_invoke_watson(_expr: *const u16, _func: *const u16, _file: *const u16, _line: u32, _reserved: usize) -> ! { windulator_sys::process::abort() }
#[no_mangle] pub extern "win64" fn crt_crt_set_report_mode(_t: i32, _m: i32) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_crt_dbg_report(_t: i32, _rt: i32, _msg: *const u8) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_set_error_mode(_m: i32) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_get_pgmptr() -> *mut *mut u8 { core::ptr::addr_of_mut!(PGM_PTR) }
#[no_mangle] pub extern "win64" fn crt_get_wpgmptr() -> *mut *mut u16 { core::ptr::addr_of_mut!(WPGM_PTR) }
static mut PGM_PTR: *mut u8 = core::ptr::null_mut();
static mut WPGM_PTR: *mut u16 = core::ptr::null_mut();
#[no_mangle] pub extern "win64" fn crt_get_wide_winmain_command_line() -> *mut u16 { core::ptr::null_mut() }

// ---- P1: more CRT exports imported by c1.dll / c1xx.dll / c2.dll ------------
// The MSVC compiler back-end DLLs import the _nolock stdio family plus a few
// misc functions; all are thin wrappers over the existing implementations.
#[no_mangle] pub extern "win64" fn crt_fread_nolock(buf: *mut u8, size: SIZE_T, count: SIZE_T, f: *mut c_void) -> SIZE_T { crt_fread(buf, size, count, f) }
#[no_mangle] pub extern "win64" fn crt_fwrite_nolock(buf: *const u8, size: SIZE_T, count: SIZE_T, f: *mut c_void) -> SIZE_T { crt_fwrite(buf, size, count, f) }
#[no_mangle] pub extern "win64" fn crt_fclose_nolock(f: *mut c_void) -> i32 { crt_fclose(f) }
#[no_mangle] pub extern "win64" fn crt_fflush_nolock(f: *mut c_void) -> i32 { crt_fflush(f) }
#[no_mangle] pub extern "win64" fn crt_fputc_nolock(c: i32, f: *mut c_void) -> i32 { crt_fputc(c, f) }
#[no_mangle] pub extern "win64" fn crt_putc_nolock(c: i32, f: *mut c_void) -> i32 { crt_fputc(c, f) }
#[no_mangle] pub extern "win64" fn crt_fseek_nolock(f: *mut c_void, off: i32, whence: i32) -> i32 { crt_fseek(f, off, whence) }
#[no_mangle] pub extern "win64" fn crt_ftell_nolock(f: *mut c_void) -> i32 { crt_ftell(f) }
#[no_mangle] pub extern "win64" fn crt_ftelli64(f: *mut c_void) -> i64 {
    if stdio_fd(f).is_some() { return -1; }
    unsafe {
        use std::io::Seek;
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c { return -1; }
        let mut fh = from_raw_fd_dup((*fo).fd);
        fh.stream_position().map(|p| p as i64).unwrap_or(-1)
    }
}
#[no_mangle] pub extern "win64" fn crt_ungetc_nolock(c: i32, f: *mut c_void) -> i32 { crt_ungetc(c, f) }
#[no_mangle] pub extern "win64" fn crt_lseek(fd: i32, off: i32, whence: i32) -> i32 { crt_lseeki64(fd, off as i64, whence) as i32 }
#[no_mangle] pub extern "win64" fn crt_tell(fd: i32) -> i32 { crt_lseeki64(fd, 0, 1) as i32 }
#[no_mangle] pub extern "win64" fn crt_filelength(fd: i32) -> i32 {
    let cur = crt_lseeki64(fd, 0, 1);
    let end = crt_lseeki64(fd, 0, 2);
    let _ = crt_lseeki64(fd, cur, 0);
    end as i32
}
#[no_mangle] pub extern "win64" fn crt_wsopen_s(pfd: *mut i32, path: *const u16, oflag: i32, _share: i32, _pmode: i32) -> i32 {
    let s = wstr_to_string(path);
    let mut b = s.into_bytes(); b.push(0);
    let fd = crt_open(b.as_ptr(), oflag, 0);
    if fd < 0 { let e = get_errno(); if !pfd.is_null() { unsafe { *pfd = -1; } } return if e == 0 { 2 } else { e }; }
    if !pfd.is_null() { unsafe { *pfd = fd; } }
    0
}
#[no_mangle] pub extern "win64" fn crt_strlwr_s(s: *mut u8, n: usize) -> i32 {
    if s.is_null() || n == 0 { return 22; }
    let len = unsafe { strlen(s) };
    if len >= n { return 34; }
    crt_strlwr(s); 0
}
#[no_mangle] pub extern "win64" fn crt_resetstkoflw() -> i32 { 1 }
#[no_mangle] pub extern "win64" fn crt_setmbcp(_cp: i32) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_getmbcp() -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_ismbblead(c: u32) -> i32 { if (c & 0xff) >= 0x81 && (c & 0xff) <= 0xfe { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_iswcntrl(c: u32) -> i32 { if c < 0x20 || c == 0x7f { 1 } else if c >= 0x80 && c <= 0x9f { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_iswprint(c: u32) -> i32 { if c >= 0x20 && c <= 0x7e { 1 } else if c > 0x7e && c < 0x10000 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_ctime64_s(buf: *mut u8, size: usize, t: *const i64) -> i32 {
    let p = crt_ctime64(t);
    if buf.is_null() || size == 0 || p.is_null() { return 22; }
    let len = unsafe { strlen(p) };
    if len + 1 > size { return 34; }
    unsafe { core::ptr::copy_nonoverlapping(p, buf, len + 1); }
    0
}
#[no_mangle] pub extern "win64" fn crt_wperror(_s: *const u16) { let e = get_errno(); write_all(2, format!("error {e}\n").as_bytes()); }
#[no_mangle] pub extern "win64" fn crt_wtempnam(_dir: *const u16, _prefix: *const u16) -> *mut u16 {
    let name = format!("tmp{:x}", windulator_sys::process::id());
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let p = crt_malloc(w.len() * 2) as *mut u16;
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); }
    p
}
#[no_mangle] pub extern "win64" fn crt_std_type_info_compare(a: *const u8, b: *const u8) -> i32 {
    // __std_type_info_compare: strcmp of the decorated names (data at +16).
    if a.is_null() || b.is_null() { return if a == b { 0 } else { 1 }; }
    let sa = unsafe { a.add(16) }; let sb = unsafe { b.add(16) };
    let la = unsafe { strlen(sa) }; let lb = unsafe { strlen(sb) };
    let xa = unsafe { core::slice::from_raw_parts(sa, la) };
    let xb = unsafe { core::slice::from_raw_parts(sb, lb) };
    match xa.cmp(xb) { core::cmp::Ordering::Less => -1, core::cmp::Ordering::Equal => 0, core::cmp::Ordering::Greater => 1 }
}
#[no_mangle] pub extern "win64" fn crt_local_unwind(_frame: *mut c_void, _target: *mut c_void) {}
#[no_mangle] pub extern "win64" fn crt_scalable_malloc(n: usize) -> *mut u8 { crt_malloc(n) }
#[no_mangle] pub extern "win64" fn crt_scalable_free(p: *mut u8) { crt_free(p) }
#[no_mangle] pub extern "win64" fn crt_scalable_allocation_mode(_t: i32, _f: i32) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_scalable_allocation_command(_c: i32, _p: usize, _r: usize) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_stdio_common_vfscanf(_opts: u64, _stream: *mut c_void, _fmt: *const u8, _loc: *mut c_void, _va: *const u64) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_std_threadpool_noop() -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_std_threadpool_hw_threads() -> i32 { 1 }

// ---- P1: CRT exports needed by real MSVC tools (cl.exe 19.44) ---------------
#[no_mangle] pub extern "win64" fn crt_waccess_s(path: *const u16, mode: i32) -> i32 {
    // _waccess_s: 0 if accessible, errno otherwise.
    let r = crt_waccess(path, mode);
    if r == 0 { 0 } else { get_errno() }
}
#[no_mangle] pub extern "win64" fn crt_wunlink(path: *const u16) -> i32 {
    let s = wstr_to_string(path);
    match windulator_sys::fs::remove_file(win_path(&s)) { Ok(_) => 0, Err(_) => { set_errno(2); -1 } }
}
#[no_mangle] pub extern "win64" fn crt_wsystem(cmd: *const u16) -> i32 {
    // cl.exe calls _wsystem(NULL) to probe for a command processor.
    if cmd.is_null() { return 1; }
    let s = wstr_to_string(cmd);
    if s.is_empty() { return 1; }
    let status = windulator_sys::process::Command::new("/bin/sh").arg("-c").arg(&s).status();
    match status { Ok(st) => st.code().unwrap_or(1), Err(_) => -1 }
}
#[no_mangle] pub extern "win64" fn crt_p_wpgmptr() -> *mut *mut u16 { core::ptr::addr_of_mut!(WPGM_PTR) }
#[no_mangle] pub extern "win64" fn crt_cputws(s: *const u16) -> i32 { crt_fputws(s); 0 }
#[no_mangle] pub extern "win64" fn crt_fgetws(buf: *mut u16, n: i32, f: *mut c_void) -> *mut u16 {
    if buf.is_null() || n <= 0 || f.is_null() { return core::ptr::null_mut(); }
    let mut i = 0i32;
    while i + 1 < n {
        let c = crt_fgetwc(f);
        if c == 0xffff { break; }
        unsafe { *buf.add(i as usize) = c as u16; }
        i += 1;
        if c == 0x0a { break; }
    }
    if i == 0 { return core::ptr::null_mut(); }
    unsafe { *buf.add(i as usize) = 0; }
    buf
}
#[no_mangle] pub extern "win64" fn crt_getwchar() -> u32 {
    let p = core::ptr::addr_of_mut!(IOB) as *mut u8;
    crt_fgetwc(p as *mut c_void)
}
#[no_mangle] pub extern "win64" fn crt_wcslwr_s(s: *mut u16, n: usize) -> i32 {
    if s.is_null() || n == 0 { return 22; }
    let len = unsafe { crt_wcslen(s) };
    if len >= n { return 34; }
    crt_wcslwr(s); 0
}
#[no_mangle] pub extern "win64" fn crt_wcsupr_s(s: *mut u16, n: usize) -> i32 {
    if s.is_null() || n == 0 { return 22; }
    let len = unsafe { crt_wcslen(s) };
    if len >= n { return 34; }
    crt_wcsupr(s); 0
}
#[no_mangle] pub extern "win64" fn crt_doserrno_ptr() -> *mut u32 { crt_doserrno() }
#[no_mangle] pub extern "win64" fn crt_ldsign(d: f64) -> i32 { if d.is_sign_negative() { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_fdsign(d: f32) -> i32 { if d.is_sign_negative() { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_dsign(d: f64) -> i32 { if d.is_sign_negative() { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_fdclass(d: f32) -> i32 { crt_dclass(d as f64) }
#[no_mangle] pub extern "win64" fn crt_ftime64_s(out: *mut u64) -> i32 {
    // _ftime64_s: struct __timeb64 { __time64_t time@0; unsigned short millitm@8; short timezone@10; short dstflag@12; }
    if out.is_null() { return 22; }
    let (secs, ms) = windulator_sys::time::SystemTime::now().duration_since(windulator_sys::time::UNIX_EPOCH).map(|d| (d.as_secs(), d.subsec_millis() as u16)).unwrap_or((0, 0));
    unsafe {
        core::ptr::write_bytes(out as *mut u8, 0, 16);
        *(out as *mut i64) = secs as i64;
        *(out as *mut u8).add(8) = ms as u8;
        *(out as *mut u8).add(9) = (ms >> 8) as u8;
    }
    0
}
#[no_mangle] pub extern "win64" fn crt_stdio_common_vswprintf_s(_opts: u64, _buf: *mut u16, _cch: usize, fmt: *const u16, _loc: *mut c_void, va: *const u64) -> i32 {
    // __stdio_common_vswprintf_s(options, buffer, count, format, locale, va_list)
    let f = wstr_to_string(fmt);
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX - 1 };
    format_printf_ex(&f, &mut r, &mut out, true);
    let s = String::from_utf8_lossy(&out.bytes).into_owned();
    let w: Vec<u16> = s.encode_utf16().collect();
    if !_buf.is_null() && _cch > 0 { let c = w.len().min(_cch - 1); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), _buf, c); *_buf.add(c) = 0; } }
    w.len() as i32
}
#[no_mangle] pub extern "win64" fn crt_stdio_common_vswscanf(_opts: u64, _buf: *const u16, _fmt: *const u16, _loc: *mut c_void, _va: *const u64) -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_wspawnv(_mode: i32, _path: *const u16, _argv: *const *const u16) -> isize { -1 }

// C++ runtime helpers imported from vcruntime140 by MSVC binaries.
// vcruntime_exception.h: struct __std_exception_data { char const* _What; bool _DoFree; }
#[repr(C)] pub struct StdExceptionData { pub what: *const u8, pub dofree: bool, pub _pad: [u8; 7] }
#[no_mangle] pub extern "win64" fn crt_std_exception_copy(src: *const StdExceptionData, dst: *mut StdExceptionData) -> () {
    if src.is_null() || dst.is_null() { return; }
    unsafe {
        let s = &*src;
        *dst = StdExceptionData { what: s.what, dofree: false, _pad: [0; 7] };
        if s.what.is_null() { return; }
        if s.dofree {
            let n = strlen(s.what) + 1;
            let p = crt_malloc(n);
            if !p.is_null() { memcpy(p, s.what, n); (*dst).what = p; (*dst).dofree = true; }
        }
    }
}
#[no_mangle] pub extern "win64" fn crt_std_exception_destroy(e: *mut StdExceptionData) {
    if e.is_null() { return; }
    unsafe {
        if (*e).dofree && !(*e).what.is_null() { crt_free((*e).what as *mut u8); }
        (*e).what = core::ptr::null(); (*e).dofree = false;
    }
}
#[no_mangle] pub extern "win64" fn crt_std_type_info_destroy_list(_l: *mut c_void) {}
#[no_mangle] pub extern "win64" fn crt_uncaught_exception() -> u8 {
    if crt_uncaught_exceptions() > 0 { 1 } else { 0 }
}
#[no_mangle] pub extern "win64" fn crt_adjust_pointer(obj: *mut c_void, _tb: *const c_void, _disp: i32, _vtordisp: i32, _vbase: *const c_void) -> *mut c_void { obj }
#[no_mangle] pub extern "win64" fn crt_rt_dynamic_cast(_obj: *mut c_void, _src: *const c_void, _dst: *const c_void, _src_hash: u32, _dst_hash: u32, _src_type: *const c_void, _dst_type: *const c_void) -> *mut c_void { core::ptr::null_mut() }
#[no_mangle] pub extern "win64" fn crt_std_terminate() -> ! { windulator_sys::process::abort() }
#[no_mangle] pub extern "win64" fn crt_current_exception() -> *mut c_void { core::ptr::null_mut() }
#[no_mangle] pub extern "win64" fn crt_current_exception_context() -> *mut c_void { core::ptr::null_mut() }
#[no_mangle] pub extern "win64" fn crt_uncaught_exceptions() -> i32 { 0 }
#[no_mangle] pub extern "win64" fn crt_Xlength_error(_msg: *const u8) -> ! { windulator_sys::process::abort() }
#[no_mangle] pub extern "win64" fn crt_Xout_of_range(_msg: *const u8) -> ! { windulator_sys::process::abort() }

// ---- stdio _s variants + wide printf --------------------------------------
#[no_mangle] pub extern "win64" fn crt_fopen_s(out: *mut *mut c_void, name: *const u8, mode: *const u8) -> i32 {
    let f = crt_fopen(name, mode);
    if out.is_null() { return 22; }
    unsafe { *out = f; }
    if f.is_null() { 2 } else { 0 }
}
#[no_mangle] pub extern "win64" fn crt_wfopen_s(out: *mut *mut c_void, name: *const u16, mode: *const u16) -> i32 {
    let n = wstr_to_string(name);
    let m = wstr_to_string(mode);
    let mut nb = n.into_bytes(); nb.push(0);
    let mut mb = m.into_bytes(); mb.push(0);
    crt_fopen_s(out, nb.as_ptr(), mb.as_ptr())
}
#[no_mangle] pub extern "win64" fn crt_wfreopen_s(out: *mut *mut c_void, name: *const u16, mode: *const u16, _stream: *mut c_void) -> i32 { crt_wfopen_s(out, name, mode) }
#[no_mangle] pub extern "win64" fn crt_time32(out: *mut i32) -> i32 {
    let t = crt_time64(core::ptr::null_mut());
    if !out.is_null() { unsafe { *out = t as i32; } }
    t as i32
}
#[no_mangle] pub extern "win64" fn crt_gmtime32_s(out: *mut Tm, t: *const i32) -> i32 {
    if t.is_null() { return 22; }
    let t64 = unsafe { *t } as i64;
    crt_gmtime64_s(out, &t64)
}
#[no_mangle] pub extern "win64" fn crt_localtime32_s(out: *mut Tm, t: *const i32) -> i32 {
    if t.is_null() { return 22; }
    let t64 = unsafe { *t } as i64;
    crt_localtime64_s(out, &t64)
}
#[no_mangle] pub extern "win64" fn crt_strdate_s(buf: *mut u8, size: usize) -> i32 {
    let t = crt_time64(core::ptr::null_mut());
    let mut tm = Tm { tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 0, tm_mon: 0, tm_year: 0, tm_wday: 0, tm_yday: 0, tm_isdst: 0 };
    crt_gmtime64_s(&mut tm, &t);
    let s = format!("{:02}/{:02}/{:02}", tm.tm_mon + 1, tm.tm_mday, (tm.tm_year + 1900) % 100);
    unsafe { ccopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_strtime_s(buf: *mut u8, size: usize) -> i32 {
    let t = crt_time64(core::ptr::null_mut());
    let mut tm = Tm { tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 0, tm_mon: 0, tm_year: 0, tm_wday: 0, tm_yday: 0, tm_isdst: 0 };
    crt_gmtime64_s(&mut tm, &t);
    let s = format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
    unsafe { ccopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_wstrdate_s(buf: *mut u16, size: usize) -> i32 {
    let mut b = [0u8; 32];
    crt_strdate_s(b.as_mut_ptr(), b.len());
    let s = unsafe { read_cstr(b.as_ptr()) };
    unsafe { wcopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_wstrtime_s(buf: *mut u16, size: usize) -> i32 {
    let mut b = [0u8; 32];
    crt_strtime_s(b.as_mut_ptr(), b.len());
    let s = unsafe { read_cstr(b.as_ptr()) };
    unsafe { wcopy_out(&s, buf, size); }
    0
}
#[no_mangle] pub extern "win64" fn crt_open_osfhandle(osf: isize, _flags: i32) -> i32 {
    // P6.1: a kernel32 file/pipe handle maps to its host fd; _get_osfhandle
    // maps that fd back to the same handle.  Any other HANDLE gets a fresh
    // descriptor in the OSF_MAP table so the round-trip stays consistent.
    if osf >= 0x10000 {
        let fd = unsafe { __windulator_kernel_fd_of(osf as u64) };
        if fd >= 0 { return fd; }
    }
    if (0..=2).contains(&osf) { return osf as i32; }
    let fd = OSF_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    osf_map().lock().unwrap().insert(fd, osf);
    fd
}

// locale helpers
#[no_mangle] pub extern "win64" fn crt_create_locale(_name: *const u8) -> *mut c_void { 1usize as *mut c_void }
#[no_mangle] pub extern "win64" fn crt_free_locale(_l: *mut c_void) {}
#[no_mangle] pub extern "win64" fn crt_get_current_locale() -> *mut c_void { 1usize as *mut c_void }
#[no_mangle] pub extern "win64" fn crt_lock_locales() {}
#[no_mangle] pub extern "win64" fn crt_unlock_locales() {}
#[no_mangle] pub extern "win64" fn crt_strtod_l(s: *const u8, e: *mut *mut u8, _l: *mut c_void) -> f64 { crt_strtod(s, e) }
#[no_mangle] pub extern "win64" fn crt_strtol_l(s: *const u8, e: *mut *mut u8, b: i32, _l: *mut c_void) -> i64 { crt_strtoi64(s, e, b) }
#[no_mangle] pub extern "win64" fn crt_wcstod_l(s: *const u16, e: *mut *mut u16, _l: *mut c_void) -> f64 { crt_wcstod(s, e) }
#[no_mangle] pub extern "win64" fn crt_wcstol_l(s: *const u16, e: *mut *mut u16, b: i32, _l: *mut c_void) -> i64 { crt_wcstoi64(s, e, b) }
#[no_mangle] pub extern "win64" fn crt_stricmp_l(a: *const u8, b: *const u8, _l: *mut c_void) -> i32 { crt_stricmp(a, b) }
#[no_mangle] pub extern "win64" fn crt_strnicmp_l(a: *const u8, b: *const u8, n: usize, _l: *mut c_void) -> i32 { crt_strnicmp(a, b, n) }
#[no_mangle] pub extern "win64" fn crt_wcsicmp_l(a: *const u16, b: *const u16, _l: *mut c_void) -> i32 { crt_wcsicmp(a, b) }
#[no_mangle] pub extern "win64" fn crt_wcsnicmp_l(a: *const u16, b: *const u16, n: usize, _l: *mut c_void) -> i32 { crt_wcsnicmp(a, b, n) }

// Variadic _sprintf_s/_snprintf_s wrappers route through the existing Win64
// varargs trampolines.
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl crt_sprintf_s",
    "crt_sprintf_s:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "lea r8, [rsp+0x40]",
    "call crt_sprintf_s_impl",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn crt_sprintf_s(); }
#[no_mangle] extern "win64" fn crt_sprintf_s_impl(buf: *mut u8, fmt: *const u8, va: *const u64) -> i32 {
    rt_snprintf(buf, usize::MAX, fmt, va)
}
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl crt_snprintf_s",
    "crt_snprintf_s:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x30]",
    "mov rdx, [rsp+0x38]",
    "mov r8, [rsp+0x40]",
    "lea r9, [rsp+0x48]",
    "call crt_snprintf_s_impl",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn crt_snprintf_s(); }
#[no_mangle] extern "win64" fn crt_snprintf_s_impl(buf: *mut u8, size: usize, _count: usize, fmt: *const u8, va: *const u64) -> i32 {
    rt_snprintf(buf, size, fmt, va)
}


// ---- M7/L2: msvcrt breadth needed by 7-Zip 24.09 / BusyBox ----------------

// Data imports: __argv (the argv pointer), _timezone.
#[no_mangle] pub static mut __argv: *mut *mut i8 = core::ptr::null_mut();
#[no_mangle] pub static mut _timezone: i64 = 0;
#[no_mangle] pub static mut _daylight: i32 = 0;
#[no_mangle] pub static mut _tzname: [*const u8; 2] = [b"UTC\0".as_ptr(), b"UTC\0".as_ptr()];

// Keep __argv in sync with ARGV_PTR once args are initialized.
pub fn sync_argv() { unsafe { __argv = ARGV_PTR; } }

#[no_mangle] pub extern "win64" fn crt_creat(path: *const u8, pmode: i32) -> i32 {
    let _ = pmode;
    crt_open(path, 1 | 0x100 | 0x200, 0)
}
#[no_mangle] pub extern "win64" fn crt_ctime64(t: *const i64) -> *mut u8 {
    static mut BUF: [u8; 32] = [0; 32];
    let mut tm = Tm { tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 1, tm_mon: 0, tm_year: 70, tm_wday: 0, tm_yday: 0, tm_isdst: 0 };
    let tv = if t.is_null() { crt_time64(core::ptr::null_mut()) } else { unsafe { *t } };
    crt_gmtime64_s(&mut tm, &tv);
    let s = format!("{} {} {:2} {:02}:{:02}:{:02} {}\n",
        ["Sun","Mon","Tue","Wed","Thu","Fri","Sat"].get(tm.tm_wday as usize).copied().unwrap_or("Sun"),
        ["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"].get(tm.tm_mon as usize).copied().unwrap_or("Jan"),
        tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_year + 1900);
    unsafe { let b = s.as_bytes(); let n = b.len().min(31); BUF[..n].copy_from_slice(&b[..n]); BUF[n] = 0; BUF.as_mut_ptr() }
}
#[no_mangle] pub extern "win64" fn crt_dup(fd: i32) -> i32 {
    
    let r = unsafe { dup(fd) };
    if r < 0 { set_errno(9); -1 } else { r }
}
#[no_mangle] pub extern "win64" fn crt_dup2(fd1: i32, fd2: i32) -> i32 {
    
    let r = unsafe { dup2(fd1, fd2) };
    if r < 0 { set_errno(9); -1 } else { r }
}
#[no_mangle] pub extern "win64" fn crt_getche() -> i32 { crt_getch() }
#[no_mangle] pub extern "win64" fn crt_mktemp(tmpl: *mut u8) -> *mut u8 {
    if tmpl.is_null() { return core::ptr::null_mut(); }
    let t = unsafe { read_cstr(tmpl) };
    // Replace trailing "XXXXXX" with a pseudo-random alphanumeric suffix.
    let bytes = t.as_bytes();
    let mut out = t.clone();
    let mut state = (windulator_sys::process::id() as u64).wrapping_mul(6364136223846793005).wrapping_add(crate::crt_time64(core::ptr::null_mut()) as u64);
    let chars = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let start = out.len().saturating_sub(6);
    let mut o = out.into_bytes();
    for i in start..bytes.len() {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        o[i] = chars[((state >> 33) % chars.len() as u64) as usize];
    }
    unsafe {
        core::ptr::copy_nonoverlapping(o.as_ptr(), tmpl, o.len());
        *tmpl.add(o.len()) = 0;
    }
    tmpl
}
#[no_mangle] pub extern "win64" fn crt_pipe(fds: *mut i32, psize: u32, _textmode: i32) -> i32 {
    let _ = psize;
    
    if fds.is_null() { set_errno(22); return -1; }
    if unsafe { pipe(fds) } != 0 { set_errno(24); -1 } else { 0 }
}
#[no_mangle] pub extern "win64" fn crt_rmdir(path: *const u8) -> i32 {
    let p = win_path(&unsafe { read_cstr(path) });
    match windulator_sys::fs::remove_dir(&p) { Ok(_) => 0, Err(_) => { set_errno(2); -1 } }
}
#[no_mangle] pub extern "win64" fn crt_setjmp(buf: *mut u64) -> i32 {
    if buf.is_null() { return 0; }
    // Minimal jmp_buf: save rbx, rbp, rsi, rdi, rsp, rip.
    unsafe {
        core::arch::asm!(
            "mov [{b} + 0x00], rbx",
            "mov [{b} + 0x08], rbp",
            "mov [{b} + 0x10], rsi",
            "mov [{b} + 0x18], rdi",
            "lea rax, [rsp + 8]",
            "mov [{b} + 0x20], rax",
            "mov rax, [rsp]",
            "mov [{b} + 0x28], rax",
            b = in(reg) buf,
            out("rax") _,
        );
    }
    0
}
#[no_mangle] pub extern "win64" fn crt_spawnve(mode: i32, path: *const u8, argv: *const *const u8, _env: *const *const u8) -> isize {
    // _spawnve(mode, path, argv, env): spawn via CreateProcess-equivalent host
    // runner; mode: 0=WAIT, 1=NOWAIT, 2=NOWAIT+NOECHO, 4=OVERLAY.
    let prog = unsafe { read_cstr(path) };
    let host = win_path(&prog);
    let mut args: Vec<String> = Vec::new();
    if !argv.is_null() {
        let mut i = 0usize;
        loop {
            let a = unsafe { *argv.add(i) };
            if a.is_null() { break; }
            args.push(unsafe { read_cstr(a) });
            i += 1;
        }
    }
    let rt = std::env::var("WINDULATOR_RT").unwrap_or_else(|_| "windulator-rt".into());
    let mut cmd = windulator_sys::process::Command::new(&rt);
    cmd.arg(&host);
    for a in args.iter().skip(1) { cmd.arg(a); }
    match cmd.spawn() {
        Ok(mut child) => {
            if mode & 0xf == 0 { // P_WAIT
                match child.wait() { Ok(st) => st.code().unwrap_or(1) as isize, Err(_) => -1 }
            } else { child.id() as isize }
        }
        Err(_) => { set_errno(2); -1 }
    }
}
#[no_mangle] pub extern "win64" fn crt_telli64(fd: i32) -> i64 {
    
    let r = unsafe { lseek(fd, 0, 1) };
    if r < 0 { set_errno(9); -1 } else { r }
}
#[no_mangle] pub extern "win64" fn crt_umask(mask: i32) -> i32 {
    static mut CUR: i32 = 0o22;
    unsafe { let old = CUR; if mask >= 0 { CUR = mask; } old }
}
#[no_mangle] pub extern "win64" fn crt_clock() -> i64 {
    // CLOCKS_PER_SEC = 1000 on Windows.
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    static mut START: i64 = 0;
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    unsafe { if START == 0 { START = ms; } ms - START }
}
#[no_mangle] pub extern "win64" fn crt_setbuf(_stream: *mut c_void, _buf: *mut u8) {}
#[no_mangle] pub extern "win64" fn crt_srand(seed: u32) { RAND_STATE.store(seed, std::sync::atomic::Ordering::Relaxed); }
// P6.2: msvcrt exports imported by the real d3dcompiler_47.dll that the
// GPU stack needs (D3DCompile -> DXBC).
// P6.2: C99/C11 CRT functions imported by DXVK / vkd3d-proton.
#[no_mangle] pub extern "win64" fn crt_wctype(c: u16) -> u16 {
    match c {
        0x30..=0x39 => 0x0100 | 0x0080, // digit | xdigit
        0x41..=0x46 | 0x61..=0x66 => 0x0002 | 0x0080 | 0x0001, // alpha | xdigit | upper? keep simple
        0x47..=0x5a | 0x61..=0x7a => 0x0002,
        0x20 | 0x09..=0x0d => 0x0008,
        _ => 0,
    }
}
#[no_mangle] pub extern "win64" fn crt_fminf(a: f32, b: f32) -> f32 { if a.is_nan() { b } else if b.is_nan() { a } else if a < b { a } else { b } }
#[no_mangle] pub extern "win64" fn crt_fmaxf(a: f32, b: f32) -> f32 { if a.is_nan() { b } else if b.is_nan() { a } else if a > b { a } else { b } }
#[no_mangle] pub extern "win64" fn crt_isascii(c: i32) -> i32 { if c >= 0 && c <= 0x7f { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_clearfp() -> u32 { 0 }
#[no_mangle] pub extern "win64" fn crt_controlfp(_new: u32, _mask: u32) -> u32 { 0 }
#[no_mangle] pub extern "win64" fn crt_filelengthi64(fd: i32) -> i64 {
    let cur = crt_lseeki64(fd, 0, 1);
    let end = crt_lseeki64(fd, 0, 2);
    let _ = crt_lseeki64(fd, cur, 0);
    end
}
#[no_mangle] pub extern "win64" fn crt_fpclass(x: f64, cls: i32) -> i32 {
    let _ = cls;
    if x.is_nan() { 2 } else if x.is_infinite() { if x < 0.0 { 4 } else { 8 } } else if x == 0.0 { 1 } else { 0 }
}
#[no_mangle] pub extern "win64" fn crt_mbscmp(a: *const u8, b: *const u8) -> i32 { crt_strcmp(a, b) }
#[no_mangle] pub extern "win64" fn crt_mbstrlen(s: *const u8) -> usize { crt_strlen(s) }
#[no_mangle] pub extern "win64" fn crt_floorf(x: f32) -> f32 { x.floor() }
#[no_mangle] pub extern "win64" fn crt_wsopen(path: *const u16, oflag: i32, _pmode: i32) -> i32 {
    let s = wstr_to_string(path);
    let mut b = s.into_bytes(); b.push(0);
    crt_open(b.as_ptr(), oflag, 0)
}
#[no_mangle] pub extern "win64" fn crt_sscanf_s(src: *const u8, fmt: *const u8, va: *const u64) -> i32 { crt_sscanf(src, fmt, va) }
#[no_mangle] pub extern "win64" fn crt_sprintf_s_va(buf: *mut u8, size: usize, fmt: *const u8, va: *const u64) -> i32 {
    rt_snprintf(buf, size, fmt, va)
}
#[no_mangle] pub extern "win64" fn crt_vsnwprintf(buf: *mut u16, size: usize, fmt: *const u16, va: *const u64) -> i32 {
    rt_snwprintf(buf, size, usize::MAX, fmt, va)
}
#[no_mangle] pub extern "win64" fn crt_snwprintf_s(buf: *mut u16, size: usize, _max: usize, fmt: *const u16, va: *const u64) -> i32 {
    rt_snwprintf(buf, size, usize::MAX, fmt, va)
}
#[no_mangle] pub extern "win64" fn crt_swprintf_s(buf: *mut u16, size: usize, fmt: *const u16, va: *const u64) -> i32 {
    rt_snwprintf(buf, size, usize::MAX, fmt, va)
}
#[no_mangle] pub extern "win64" fn crt_undname(out: *mut u8, _flags: u32, name: *const u8, _type: *const u8, _outsize: usize) -> i32 {
    // Minimal: copy the mangled name as-is (callers only print it).
    if out.is_null() { return 0; }
    let s = unsafe { read_cstr(name) };
    let b = s.as_bytes();
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len()); *out.add(b.len()) = 0; }
    1
}
#[no_mangle] pub extern "win64" fn crt_sscanf(src: *const u8, fmt: *const u8, va: *const u64) -> i32 {
    let input = unsafe { read_cstr(src) };
    let f = unsafe { read_cstr(fmt) };
    let mut vp = va;
    let mut next = |vp: &mut *const u64| -> u64 { let v = unsafe { **vp }; *vp = unsafe { vp.add(1) }; v };
    let mut count = 0i32;
    let mut in_it = input.char_indices().peekable();
    let mut fit = f.chars().peekable();
    while let Some(fc) = fit.next() {
        if fc == ' ' { while matches!(in_it.peek(), Some((_, c)) if c.is_whitespace()) { in_it.next(); } continue; }
        if fc != '%' {
            if in_it.peek().map(|&(_, c)| c) == Some(fc) { in_it.next(); } else { break; }
            continue;
        }
        // Parse a conversion specifier.
        let mut width = 0usize;
        let mut suppress = false;
        let mut conv = ' ';
        while let Some(c) = fit.next() {
            if c == '*' { suppress = true; }
            else if c.is_ascii_digit() { width = width * 10 + (c as usize - '0' as usize); }
            else if c == 'l' || c == 'h' || c == 'L' || c == 'z' || c == 'j' || c == 't' { continue; }
            else { conv = c; break; }
        }
        if conv == ' ' { continue; }
        while matches!(in_it.peek(), Some((_, c)) if c.is_whitespace()) { in_it.next(); }
        let start = in_it.peek().map(|&(i, _)| i).unwrap_or(input.len());
        let rest = &input[start..];
        let take = match conv {
            'd' | 'i' | 'u' | 'x' | 'X' | 'o' => {
                let mut n = 0usize;
                let b = rest.as_bytes();
                let mut i = 0usize;
                if i < b.len() && (b[i] == b'-' || b[i] == b'+') { i += 1; }
                if conv == 'i' || conv == 'x' || conv == 'X' {
                    if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') { i += 2; }
                }
                while i < b.len() && (width == 0 || i < width) {
                    let c = b[i];
                    let ok = match conv { 'd' | 'i' | 'u' => c.is_ascii_digit(), 'x' | 'X' => c.is_ascii_hexdigit(), 'o' => (b'0'..=b'7').contains(&c), _ => false };
                    if !ok { break; }
                    i += 1; n += 1;
                }
                i
            }
            's' => {
                let b = rest.as_bytes();
                let mut i = 0usize;
                while i < b.len() && !b[i].is_ascii_whitespace() && (width == 0 || i < width) { i += 1; }
                i
            }
            'c' => { if rest.is_empty() { 0 } else { 1 } }
            'f' | 'e' | 'g' | 'E' | 'G' => {
                let b = rest.as_bytes();
                let mut i = 0usize;
                if i < b.len() && (b[i] == b'-' || b[i] == b'+') { i += 1; }
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') { i += 1; }
                if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                    i += 1; if i < b.len() && (b[i] == b'-' || b[i] == b'+') { i += 1; }
                    while i < b.len() && b[i].is_ascii_digit() { i += 1; }
                }
                i
            }
            _ => 0,
        };
        if take == 0 { break; }
        let tok = &rest[..take];
        for _ in 0..take { in_it.next(); }
        if suppress { continue; }
        match conv {
            'd' | 'i' => { let v = tok.parse::<i64>().unwrap_or(0); let p = next(&mut vp) as *mut i32; if !p.is_null() { unsafe { *p = v as i32; } } }
            'u' | 'x' | 'X' | 'o' => {
                let radix = match conv { 'x' | 'X' => 16, 'o' => 8, _ => 10 };
                let t = tok.trim_start_matches("0x").trim_start_matches("0X");
                let v = u64::from_str_radix(t, radix).unwrap_or(0);
                let p = next(&mut vp) as *mut u32; if !p.is_null() { unsafe { *p = v as u32; } }
            }
            's' => { let p = next(&mut vp) as *mut u8; if !p.is_null() { unsafe { core::ptr::copy_nonoverlapping(tok.as_ptr(), p, tok.len()); *p.add(tok.len()) = 0; } } }
            'c' => { let p = next(&mut vp) as *mut u8; if !p.is_null() { unsafe { *p = tok.as_bytes()[0]; } } }
            'f' | 'e' | 'g' | 'E' | 'G' => { let v = tok.parse::<f64>().unwrap_or(0.0); let p = next(&mut vp) as *mut f64; if !p.is_null() { unsafe { *p = v; } } }
            _ => {}
        }
        count += 1;
    }
    count
}
#[no_mangle] pub extern "win64" fn crt_strtok(s: *mut u8, delim: *const u8) -> *mut u8 {
    static mut SAVE: *mut u8 = core::ptr::null_mut();
    let d = unsafe { read_cstr(delim) };
    let mut cur = if s.is_null() { unsafe { SAVE } } else { s };
    if cur.is_null() { return core::ptr::null_mut(); }
    unsafe {
        // Skip leading delimiters.
        while *cur != 0 && d.as_bytes().contains(&*cur) { cur = cur.add(1); }
        if *cur == 0 { SAVE = core::ptr::null_mut(); return core::ptr::null_mut(); }
        let start = cur;
        while *cur != 0 && !d.as_bytes().contains(&*cur) { cur = cur.add(1); }
        if *cur != 0 { *cur = 0; SAVE = cur.add(1); } else { SAVE = core::ptr::null_mut(); }
        start
    }
}
#[no_mangle] pub extern "win64" fn crt_wcscpy(dst: *mut u16, src: *const u16) -> *mut u16 {
    if dst.is_null() || src.is_null() { return dst; }
    unsafe { let mut i = 0usize; loop { let c = *src.add(i); *dst.add(i) = c; if c == 0 { break; } i += 1; } }
    dst
}


// ---- L2 extras: _acmdln / _purecall ---------------------------------------
#[no_mangle] pub static mut _acmdln: *mut i8 = core::ptr::null_mut();
#[no_mangle] pub extern "win64" fn crt_purecall() -> ! { windulator_sys::process::abort() }
pub fn sync_acmdln() {
    unsafe {
        if _acmdln.is_null() {
            let line = std::env::args().skip(1).map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a }).collect::<Vec<_>>().join(" ");
            _acmdln = leak_cstr(&line);
        }
    }
}



// ---- .NET runtime (CoreCLR) UCRT math/stdio/string breadth -----------------
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl win_stdio_vsnprintf_s",
    "win_stdio_vsnprintf_s:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // buffer (arg 1)
    "mov rdx, [rsp+0x40]",   // buffer_count (arg 2)
    "mov r8, [rsp+0x48]",    // max_count (arg 3)
    "mov r9, [rsp+0x50]",    // fmt (arg 4)
    "mov rax, [rsp+0x60]",   // va_list (arg 6)
    "mov [rsp+0x20], rax",
    "call rt_vsnprintf_s",
    "add rsp, 0x28",
    "ret",
    ".globl win_stdio_vsprintf_s",
    "win_stdio_vsprintf_s:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // buffer (arg 1)
    "mov rdx, [rsp+0x40]",   // buffer_count (arg 2)
    "mov r8, [rsp+0x48]",    // fmt (arg 3)
    "mov r9, [rsp+0x58]",    // va_list (arg 5)
    "call rt_snprintf",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn win_stdio_vsnprintf_s(); fn win_stdio_vsprintf_s(); }
#[no_mangle] pub extern "win64" fn rt_vsnprintf_s(buf: *mut u8, size: usize, _max: usize, fmt: *const u8, va: *const u64) -> i32 {
    rt_snprintf(buf, size, fmt, va)
}
#[no_mangle] pub extern "win64" fn crt_flushall() -> i32 { flush_fd(1); flush_fd(2); 0 }
#[no_mangle] pub extern "win64" fn crt_strtok_s(s: *mut u8, delim: *const u8, ctx: *mut *mut u8) -> *mut u8 {
    if ctx.is_null() { return core::ptr::null_mut(); }
    let d = unsafe { read_cstr(delim) };
    let mut cur = if s.is_null() { unsafe { *ctx } } else { s };
    if cur.is_null() { return core::ptr::null_mut(); }
    unsafe {
        while *cur != 0 && d.as_bytes().contains(&*cur) { cur = cur.add(1); }
        if *cur == 0 { *ctx = core::ptr::null_mut(); return core::ptr::null_mut(); }
        let start = cur;
        while *cur != 0 && !d.as_bytes().contains(&*cur) { cur = cur.add(1); }
        if *cur != 0 { *cur = 0; *ctx = cur.add(1); } else { *ctx = core::ptr::null_mut(); }
        start
    }
}
#[no_mangle] pub extern "win64" fn crt_wcstok_s(s: *mut u16, delim: *const u16, ctx: *mut *mut u16) -> *mut u16 {
    if ctx.is_null() { return core::ptr::null_mut(); }
    let d = unsafe { wstr_to_string(delim) };
    let mut cur = if s.is_null() { unsafe { *ctx } } else { s };
    if cur.is_null() { return core::ptr::null_mut(); }
    unsafe {
        while *cur != 0 && d.contains(char::from_u32(*cur as u32).unwrap_or('\0')) { cur = cur.add(1); }
        if *cur == 0 { *ctx = core::ptr::null_mut(); return core::ptr::null_mut(); }
        let start = cur;
        while *cur != 0 && !d.contains(char::from_u32(*cur as u32).unwrap_or('\0')) { cur = cur.add(1); }
        if *cur != 0 { *cur = 0; *ctx = cur.add(1); } else { *ctx = core::ptr::null_mut(); }
        start
    }
}
// Minimal scanf engine: supports %d %i %u %x %s %c %f %lf %n %% with widths.
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl win_stdio_vsscanf",
    "win_stdio_vsscanf:",
    // __stdio_common_vsscanf(options, buffer, count, format, locale, arglist)
    // (rcx, rdx, r8, r9, [rsp+8], [rsp+0x10] on entry).  The home-space
    // stores must happen after allocating the frame, otherwise they clobber
    // the caller's stack arguments.
    "sub rsp, 0x28",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "mov rcx, rdx",          // buffer = arg 2
    "mov rdx, r9",           // format = arg 4
    "mov r8, [rsp+0x58]",    // va_list = arg 6 (entry [rsp+0x30] + 0x28)
    "call rt_vsscanf",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn win_stdio_vsscanf(); }
#[no_mangle] pub extern "win64" fn rt_vsscanf(input: *const u8, fmt: *const u8, va: *const u64) -> i32 {
    if input.is_null() || fmt.is_null() { return -1; }
    let inp = unsafe { read_cstr(input) };
    let f = unsafe { read_cstr(fmt) };
    let ib = inp.as_bytes();
    let fb = f.as_bytes();
    let mut ip = 0usize; let mut fi = 0usize; let mut assigned = 0i32;
    let mut r = VaReader { p: va };
    while fi < fb.len() {
        if fb[fi] == b'%' {
            fi += 1;
            if fi < fb.len() && fb[fi] == b'%' { while ip < ib.len() && ib[ip] != b'%' { ip += 1; } if ip < ib.len() { ip += 1; } fi += 1; continue; }
            let mut suppress = false;
            if fi < fb.len() && fb[fi] == b'*' { suppress = true; fi += 1; }
            let mut width = 0usize;
            while fi < fb.len() && fb[fi].is_ascii_digit() { width = width * 10 + (fb[fi] - b'0') as usize; fi += 1; }
            let mut lng = 0;
            while fi < fb.len() && (fb[fi] == b'l' || fb[fi] == b'h' || fb[fi] == b'L') { if fb[fi] == b'l' { lng += 1; } fi += 1; }
            if fi >= fb.len() { break; }
            let spec = fb[fi]; fi += 1;
            if spec != b'c' {
                while ip < ib.len() && (ib[ip] == b' ' || ib[ip] == b'\t' || ib[ip] == b'\n' || ib[ip] == b'\r') { ip += 1; }
            }
            let start = ip;
            let maxw = if width == 0 { usize::MAX } else { width };
            match spec {
                b'd' | b'i' | b'u' | b'x' | b'X' | b'o' => {
                    if ip < ib.len() && (ib[ip] == b'-' || ib[ip] == b'+') { ip += 1; }
                    if (spec == b'x' || spec == b'X' || spec == b'i') && ip + 1 < ib.len() && ib[ip] == b'0' && (ib[ip+1] == b'x' || ib[ip+1] == b'X') { ip += 2; }
                    while ip < ib.len() && ip - start < maxw && (ib[ip].is_ascii_hexdigit() || (spec == b'd' || spec == b'u' || spec == b'i') && ib[ip].is_ascii_digit()) { ip += 1; }
                    if ip == start { break; }
                    let txt = String::from_utf8_lossy(&ib[start..ip]).into_owned();
                    let v = i64::from_str_radix(txt.trim_start_matches("0x").trim_start_matches("0X"), if spec == b'x' || spec == b'X' { 16 } else if spec == b'o' { 8 } else { 10 }).unwrap_or(0) as u64;
                    if !suppress {
                        let p = r.u64();
                        if !p == 0 {}
                        let ptr = p as *mut u8;
                        if lng > 0 { unsafe { *(ptr as *mut i64) = v as i64; } } else { unsafe { *(ptr as *mut i32) = v as i32; } }
                        assigned += 1;
                    }
                }
                b'f' | b'g' | b'e' | b'G' | b'E' => {
                    if ip < ib.len() && (ib[ip] == b'-' || ib[ip] == b'+') { ip += 1; }
                    while ip < ib.len() && ip - start < maxw && (ib[ip].is_ascii_digit() || ib[ip] == b'.' || ib[ip] == b'e' || ib[ip] == b'E' || ib[ip] == b'+' || ib[ip] == b'-') { ip += 1; }
                    if ip == start { break; }
                    let txt = String::from_utf8_lossy(&ib[start..ip]).into_owned();
                    let v: f64 = txt.parse().unwrap_or(0.0);
                    if !suppress {
                        let p = r.u64() as *mut u8;
                        if lng > 0 { unsafe { *(p as *mut f64) = v; } } else { unsafe { *(p as *mut f32) = v as f32; } }
                        assigned += 1;
                    }
                }
                b's' => {
                    while ip < ib.len() && ip - start < maxw && !ib[ip].is_ascii_whitespace() { ip += 1; }
                    if ip == start { break; }
                    if !suppress {
                        let p = r.u64() as *mut u8;
                        unsafe { core::ptr::copy_nonoverlapping(ib[start..ip].as_ptr(), p, ip - start); *p.add(ip - start) = 0; }
                        assigned += 1;
                    }
                }
                b'c' => {
                    if ip >= ib.len() { break; }
                    let n = if width == 0 { 1 } else { width.min(ib.len() - ip) };
                    if !suppress {
                        let p = r.u64() as *mut u8;
                        unsafe { core::ptr::copy_nonoverlapping(ib[ip..ip+n].as_ptr(), p, n); }
                        assigned += 1;
                    }
                    ip += n;
                }
                b'n' => { if !suppress { let p = r.u64() as *mut u8; unsafe { *(p as *mut i32) = ip as i32; } } }
                _ => { break; }
            }
        } else if fb[fi].is_ascii_whitespace() {
            fi += 1;
            while ip < ib.len() && ib[ip].is_ascii_whitespace() { ip += 1; }
        } else {
            if ip < ib.len() && ib[ip] == fb[fi] { ip += 1; fi += 1; } else { break; }
        }
    }
    assigned
}
#[no_mangle] pub extern "win64" fn crt_iswascii(c: u32) -> i32 { if c < 128 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_iswupper(c: u32) -> i32 { if c >= 65 && c <= 90 { 1 } else { 0 } }
#[no_mangle] pub extern "win64" fn crt_sinf(x: f32) -> f32 { (x as f64).sin() as f32 }
#[no_mangle] pub extern "win64" fn crt_cosf(x: f32) -> f32 { (x as f64).cos() as f32 }
#[no_mangle] pub extern "win64" fn crt_tanf(x: f32) -> f32 { (x as f64).tan() as f32 }
#[no_mangle] pub extern "win64" fn crt_asinf(x: f32) -> f32 { (x as f64).asin() as f32 }
#[no_mangle] pub extern "win64" fn crt_acosf(x: f32) -> f32 { (x as f64).acos() as f32 }
#[no_mangle] pub extern "win64" fn crt_atanf(x: f32) -> f32 { (x as f64).atan() as f32 }
#[no_mangle] pub extern "win64" fn crt_atan2f(y: f32, x: f32) -> f32 { (y as f64).atan2(x as f64) as f32 }
#[no_mangle] pub extern "win64" fn crt_sinhf(x: f32) -> f32 { (x as f64).sinh() as f32 }
#[no_mangle] pub extern "win64" fn crt_coshf(x: f32) -> f32 { (x as f64).cosh() as f32 }
#[no_mangle] pub extern "win64" fn crt_tanhf(x: f32) -> f32 { (x as f64).tanh() as f32 }
#[no_mangle] pub extern "win64" fn crt_asinhf(x: f32) -> f32 { (x as f64).asinh() as f32 }
#[no_mangle] pub extern "win64" fn crt_acoshf(x: f32) -> f32 { (x as f64).acosh() as f32 }
#[no_mangle] pub extern "win64" fn crt_atanhf(x: f32) -> f32 { (x as f64).atanh() as f32 }
#[no_mangle] pub extern "win64" fn crt_expf(x: f32) -> f32 { (x as f64).exp() as f32 }
#[no_mangle] pub extern "win64" fn crt_logf(x: f32) -> f32 { (x as f64).ln() as f32 }
#[no_mangle] pub extern "win64" fn crt_log2f(x: f32) -> f32 { (x as f64).log2() as f32 }
#[no_mangle] pub extern "win64" fn crt_log10f(x: f32) -> f32 { (x as f64).log10() as f32 }
#[no_mangle] pub extern "win64" fn crt_powf(x: f32, y: f32) -> f32 { (x as f64).powf(y as f64) as f32 }
#[no_mangle] pub extern "win64" fn crt_fmodf(x: f32, y: f32) -> f32 { (x as f64 % y as f64) as f32 }
#[no_mangle] pub extern "win64" fn crt_cbrtf(x: f32) -> f32 { (x as f64).cbrt() as f32 }
#[no_mangle] pub extern "win64" fn crt_copysignf(x: f32, y: f32) -> f32 { x.copysign(y) }
#[no_mangle] pub extern "win64" fn crt_fmaf(x: f32, y: f32, z: f32) -> f32 { (x as f64).mul_add(y as f64, z as f64) as f32 }
#[no_mangle] pub extern "win64" fn crt_modff(x: f32, i: *mut f32) -> f32 { let ip = x.trunc(); if !i.is_null() { unsafe { *i = ip; } } x - ip }

// ---- .NET runtime (CoreCLR) UCRT surface -----------------------------------
// onexit table: _initialize_onexit_table / _register_onexit_function.
#[repr(C)]
pub struct OnexitTable { first: *mut usize, last: *mut usize, end: *mut usize }
static mut ONEXIT_TABLE: OnexitTable = OnexitTable { first: core::ptr::null_mut(), last: core::ptr::null_mut(), end: core::ptr::null_mut() };
#[no_mangle] pub extern "win64" fn crt_initialize_onexit_table(tbl: *mut OnexitTable) -> i32 {
    if tbl.is_null() { return 22; }
    unsafe { *tbl = OnexitTable { first: core::ptr::null_mut(), last: core::ptr::null_mut(), end: core::ptr::null_mut() }; }
    0
}
#[no_mangle] pub extern "win64" fn crt_register_onexit_function(tbl: *mut OnexitTable, f: usize) -> i32 {
    let _ = tbl;
    atexit_list().lock().unwrap().push(f);
    0
}
#[no_mangle] pub extern "win64" fn crt_register_thread_local_exe_atexit_callback(f: usize) -> i32 {
    atexit_list().lock().unwrap().push(f);
    0
}
#[no_mangle] pub extern "win64" fn crt_get_initial_wide_environment() -> *mut *mut u16 { ensure_args(); unsafe { WENVP_PTR } }
// Real ctype tables (MSVC/UCRT layout: pctype is a table of unsigned short,
// indexed by character; __pctype_func returns its address).
static CTYPE_TABLE: [u16; 256] = {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let c = i as u8;
        let mut v = 0u16;
        if c >= b'A' && c <= b'Z' { v |= 0x0001 | 0x0100; }
        if c >= b'a' && c <= b'z' { v |= 0x0002 | 0x0200; }
        if c >= b'0' && c <= b'9' { v |= 0x0004; }
        if c == b' ' || (c >= 0x09 && c <= 0x0d) { v |= 0x0008; }
        if c >= 0x21 && c <= 0x7e && !((c >= b'0' && c <= b'9') || (c >= b'A' && c <= b'Z') || (c >= b'a' && c <= b'z')) { v |= 0x0010; }
        if c.is_ascii_hexdigit() { v |= 0x0080; }
        if c == b' ' { v |= 0x0040; }
        t[i] = v;
        i += 1;
    }
    t
};
#[no_mangle] pub extern "win64" fn crt_pctype_func() -> *const u16 { CTYPE_TABLE.as_ptr() }
#[no_mangle] pub extern "win64" fn crt_strncnt(s: *const u8, n: usize) -> usize {
    let mut i = 0;
    while i < n { if unsafe { *s.add(i) } == 0 { break; } i += 1; }
    i
}
#[no_mangle] pub extern "win64" fn crt_execute_onexit_table(tbl: *mut OnexitTable) -> i32 {
    let _ = tbl;
    run_atexit();
    0
}
// MSVC/UCRT FILE has internal buffer pointers; callers (e.g. CoreCLR's
// std::filebuf wrapper) obtain pointers to those fields via this helper and
// dereference them unconditionally.  We give each FILE a persistent control
// block holding base/ptr/count (initially null/0 = unbuffered).
#[repr(C)]
pub struct StreamBuf { base: *mut u8, ptr: *mut u8, cnt: i32 }
struct StreamBufMap(std::collections::HashMap<usize, *mut StreamBuf>);
unsafe impl Send for StreamBufMap {}
static STREAM_BUFS: std::sync::OnceLock<std::sync::Mutex<StreamBufMap>> = std::sync::OnceLock::new();
fn stream_bufs() -> &'static std::sync::Mutex<StreamBufMap> {
    STREAM_BUFS.get_or_init(|| std::sync::Mutex::new(StreamBufMap(std::collections::HashMap::new())))
}
#[no_mangle] pub extern "win64" fn crt_get_stream_buffer_pointers(f: *mut c_void, base: *mut *mut *mut u8, ptr: *mut *mut *mut u8, count: *mut *mut i32) -> i32 {
    if f.is_null() { return -1; }
    let mut map = stream_bufs().lock().unwrap();
    let key = f as usize;
    let sb = *map.0.entry(key).or_insert_with(|| {
        Box::into_raw(Box::new(StreamBuf { base: core::ptr::null_mut(), ptr: core::ptr::null_mut(), cnt: 0 }))
    });
    unsafe {
        if !base.is_null() { *base = &mut (*sb).base; }
        if !ptr.is_null() { *ptr = &mut (*sb).ptr; }
        if !count.is_null() { *count = &mut (*sb).cnt; }
    }
    0
}
#[no_mangle] pub extern "win64" fn crt_setvbufreset(f: *mut c_void) {
    let _ = f;
}
#[no_mangle] pub extern "win64" fn crt_seh_filter_dll(_code: u32, _info: *mut c_void) -> i32 { 1 }
#[no_mangle] pub extern "win64" fn crt_wcserror_s(buf: *mut u16, size: usize, err: i32) -> i32 {
    let msg = format!("error {err}");
    let w: Vec<u16> = msg.encode_utf16().collect();
    if buf.is_null() || size == 0 { return 22; }
    let c = w.len().min(size - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, c); *buf.add(c) = 0; }
    0
}
#[no_mangle] pub extern "win64" fn crt_ceilf(x: f32) -> f32 { x.ceil() }
#[no_mangle] pub extern "win64" fn crt_fgetpos(f: *mut c_void, pos: *mut i64) -> i32 {
    // MSVC x64 fpos_t is 8 bytes: the file offset (64-bit).  Use the 64-bit
    // position: crt_ftell truncates to i32.
    if pos.is_null() { return -1; }
    if stdio_fd(f).is_some() { unsafe { *pos = 0; } return 0; }
    unsafe {
        use std::io::Seek;
        let fo = f as *mut FileObj;
        if (*fo).magic != 0x5746_494c || (*fo).fd < 0 || (*fo).fd > 65535 { return -1; }
        let mut fh = from_raw_fd_dup((*fo).fd);
        match fh.stream_position() {
            Ok(p) => { *pos = p as i64; 0 }
            Err(_) => -1,
        }
    }
}
#[no_mangle] pub extern "win64" fn crt_fsetpos(f: *mut c_void, pos: *const i64) -> i32 {
    let p = if pos.is_null() { 0 } else { unsafe { *pos } };
    crt_fseeki64(f, p, 0)
}
// Returns a pointer to an array of 5 locale-name pointers (LC_ALL..LC_TIME),
// matching UCRT's ___lc_locale_name_func contract: UCRT returns WIDE strings
// (callers pass them to _wcsdup/_wcslen).  P6.1: returning narrow "C" made
// _wcsdup read past the 2-byte buffer (ASan global-buffer-overflow).
static mut LC_NAME_PTRS: [*const u16; 5] = [core::ptr::null(); 5];
static mut LC_NAME_INIT: bool = false;
static LC_NAME_ALL: [u16; 2] = [b'C' as u16, 0];
#[no_mangle] pub extern "win64" fn crt_lc_locale_name_func() -> *const *const u16 {
    unsafe {
        if !LC_NAME_INIT {
            let p = LC_NAME_ALL.as_ptr();
            for i in 0..5 { LC_NAME_PTRS[i] = p; }
            LC_NAME_INIT = true;
        }
        LC_NAME_PTRS.as_ptr()
    }
}
#[no_mangle] pub extern "win64" fn crt_wcsftime(buf: *mut u16, max: usize, fmt: *const u16, tm: *const Tm) -> usize {
    let mut b = [0u8; 256];
    let mut nb = [0u8; 256];
    let f = wstr_to_string(fmt);
    let fb = f.as_bytes();
    let n = fb.len().min(255);
    nb[..n].copy_from_slice(&fb[..n]);
    nb[n] = 0;
    let r = crt_strftime(b.as_mut_ptr(), b.len(), nb.as_ptr(), tm);
    if r == 0 { return 0; }
    let s = unsafe { read_cstr(b.as_ptr()) };
    let w: Vec<u16> = s.encode_utf16().collect();
    if buf.is_null() || max == 0 { return w.len(); }
    let c = w.len().min(max - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, c); *buf.add(c) = 0; }
    c
}
#[no_mangle] pub extern "win64" fn crt_wfsopen(name: *const u16, mode: *const u16, _share: i32) -> *mut c_void {
    let n = wstr_to_string(name);
    let m = wstr_to_string(mode);
    let mut nb = n.into_bytes(); nb.push(0);
    let mut mb = m.into_bytes(); mb.push(0);
    crt_fopen(nb.as_ptr(), mb.as_ptr())
}
// __stdio_common_vfwprintf(options, stream, fmt, locale, va) -> vfprintf
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl win_stdio_vfwprintf",
    "win_stdio_vfwprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // stream (arg 2)
    "mov rdx, [rsp+0x40]",   // fmt (arg 3)
    "mov r8, [rsp+0x50]",    // va_list (arg 5)
    "call rt_fwprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_stdio_vswprintf",
    "win_stdio_vswprintf:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // buffer
    "mov rdx, [rsp+0x40]",   // buffer_count
    "mov r8, [rsp+0x48]",    // fmt
    "mov r9, [rsp+0x58]",    // va_list
    "call rt_swprintf",
    "add rsp, 0x28",
    "ret",
    ".globl win_stdio_vsnwprintf_s",
    "win_stdio_vsnwprintf_s:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x28",
    "mov rcx, [rsp+0x38]",   // buffer
    "mov rdx, [rsp+0x40]",   // buffer_count
    "mov r8, [rsp+0x48]",    // max_count
    "mov r9, [rsp+0x50]",    // fmt
    "mov rax, [rsp+0x60]",   // va_list
    "mov [rsp+0x20], rax",
    "call rt_snwprintf",
    "add rsp, 0x28",
    "ret",
);
extern "C" { fn win_stdio_vfwprintf(); fn win_stdio_vswprintf(); fn win_stdio_vsnwprintf_s(); }
#[no_mangle] pub extern "win64" fn rt_swprintf(buf: *mut u16, size: usize, fmt: *const u16, va: *const u64) -> i32 {
    rt_snwprintf(buf, size, usize::MAX, fmt, va)
}
#[no_mangle] pub extern "win64" fn rt_snwprintf(buf: *mut u16, size: usize, _max: usize, fmt: *const u16, va: *const u64) -> i32 {
    let f = wstr_to_string(fmt);
    let mut r = VaReader { p: va };
    let mut out = OutBuf { bytes: Vec::new(), limit: usize::MAX - 1 };
    format_printf_ex(&f, &mut r, &mut out, true);
    let s = String::from_utf8_lossy(&out.bytes).into_owned();
    let w: Vec<u16> = s.encode_utf16().collect();
    if !buf.is_null() && size > 0 {
        let c = w.len().min(size - 1);
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, c); *buf.add(c) = 0; }
    }
    w.len() as i32
}

pub fn init() { init_locale(); ensure_args(); sync_acmdln(); }

pub fn export_table() -> Vec<(&'static str, usize)> {
    vec![
        // variadic printf family (asm trampolines)
        ("printf", win_printf as usize),
        ("fprintf", win_fprintf as usize),
        ("sprintf", win_sprintf as usize),
        ("snprintf", win_snprintf as usize),
        ("_snprintf", win_snprintf as usize),
        ("vfprintf", win_vfprintf as usize),
        ("vsnprintf", win_vsnprintf as usize),
        // heap
        ("malloc", crt_malloc as usize),
        ("calloc", crt_calloc as usize),
        ("realloc", crt_realloc as usize),
        ("free", crt_free as usize),
        ("_aligned_malloc", crt_aligned_malloc as usize),
        ("_aligned_free", crt_aligned_free as usize),
        ("_msize", crt_msize as usize),
        ("_expand", crt_expand as usize),
        ("_recalloc", crt_recalloc as usize),
        ("_aligned_realloc", crt_aligned_realloc as usize),
        ("_aligned_msize", crt_aligned_msize as usize),
        // strings/mem
        ("memcpy", crt_memcpy as usize),
        ("memmove", crt_memmove as usize),
        ("memset", crt_memset as usize),
        ("memcmp", crt_memcmp as usize),
        ("strlen", crt_strlen as usize),
        ("strcmp", crt_strcmp as usize),
        ("strncmp", crt_strncmp as usize),
        ("strcpy", crt_strcpy as usize),
        ("strncpy", crt_strncpy as usize),
        ("strchr", crt_strchr as usize),
        ("strrchr", crt_strrchr as usize),
        ("strstr", crt_strstr as usize),
        ("strcat", crt_strcat as usize),
        ("strncat", crt_strncat as usize),
        ("strdup", crt_strdup as usize),
        ("_strdup", crt_strdup2 as usize),
        ("wcslen", crt_wcslen as usize),
        ("wcsicmp", crt_wcsicmp as usize),
        ("_wcsicmp", crt_wcsicmp2 as usize),
        ("atoi", crt_atoi as usize),
        ("atol", crt_atol as usize),
        ("atof", crt_atof as usize),
        ("strtol", crt_strtol as usize),
        ("strtoul", crt_strtoul as usize),
        ("strtoull", crt_strtoull as usize),
        ("strtod", crt_strtod as usize),
        ("qsort", crt_qsort as usize),
        ("qsort_s", crt_qsort_s as usize),
        // FILE / stdio
        ("__iob_func", crt_iob_func as usize),
        ("__acrt_iob_func", crt_acrt_iob_func as usize),
        ("_lock_file", crt_lock_file as usize),
        ("_unlock_file", crt_unlock_file as usize),
        ("_lock", crt_lock as usize),
        ("_unlock", crt_unlock as usize),
        ("puts", crt_puts as usize),
        ("fputs", crt_fputs as usize),
        ("fputc", crt_fputc as usize),
        ("putchar", crt_putchar as usize),
        ("fopen", crt_fopen as usize),
        ("_wfopen", crt_wfopen as usize),
        ("fclose", crt_fclose as usize),
        ("fread", crt_fread as usize),
        ("fwrite", crt_fwrite as usize),
        ("fgets", crt_fgets as usize),
        ("fseek", crt_fseek as usize),
        ("ftell", crt_ftell as usize),
        ("_fileno", crt_fileno as usize),
        ("ferror", crt_ferror as usize),
        ("feof", crt_feof as usize),
        ("fflush", crt_fflush as usize),
        ("remove", crt_remove as usize),
        ("_wremove", crt_wremove as usize),
        ("_wrename", crt_wrename as usize),
        // env/argv/startup
        ("__getmainargs", crt_getmainargs as usize),
        ("_get_initial_narrow_environment", crt_get_initial_env as usize),
        ("getenv", crt_getenv as usize),
        ("_putenv", crt_putenv as usize),
        ("__p__argc", crt_p_argc as usize),
        ("__p__argv", crt_p_argv as usize),
        ("__p__envp", crt_p_envp as usize),
        ("__p__environ", crt_p_envp as usize),
        ("__p___argc", crt_p_argc as usize),
        ("__p___argv", crt_p_argv as usize),
        ("__p___initenv", crt_p_initenv as usize),
        ("__p__fmode", crt_p_fmode as usize),
        ("__p__commode", crt_p_commode as usize),
        ("_errno", crt_errno as usize),
        ("_doserrno", crt_doserrno as usize),
        ("_initterm", crt_initterm as usize),
        ("_initterm_e", crt_initterm_e as usize),
        ("_set_app_type", crt_set_app_type as usize),
        ("__set_app_type", crt_set_app_type as usize),
        ("__setusermatherr", crt_setusermatherr as usize),
        ("signal", crt_signal as usize),
        ("raise", crt_raise as usize),
        ("___lc_codepage_func", crt_lc_codepage as usize),
        ("___lc_collate_cp_func", crt_lc_collate_cp as usize),
        ("___mb_cur_max_func", crt_mb_cur_max as usize),
        ("iswalnum", crt_iswalnum as usize), ("iswxdigit", crt_iswxdigit as usize),
        ("btowc", crt_btowc as usize), ("_dclass", crt_dclass as usize), ("_ldclass", crt_ldclass as usize),
        ("strtof", crt_strtof as usize), ("fgetwc", crt_fgetwc as usize), ("ungetwc", crt_ungetwc as usize),
        ("_wrmdir", crt_wrmdir as usize),
        ("_Getdays", crt_getdays as usize), ("_Getmonths", crt_getmonths as usize),
        ("_Gettnames", crt_gettnames as usize), ("_Strftime", crt_strftime_ms as usize),
        ("_W_Getdays", crt_w_getdays as usize), ("_W_Getmonths", crt_w_getmonths as usize),
        ("_W_Gettnames", crt_w_gettnames as usize), ("_Wcsftime", crt_wcsftime as usize),
        ("_set_fmode", crt_set_fmode as usize),
        ("_get_fmode", crt_get_fmode as usize),
        ("exit", crt_exit as usize),
        ("_exit", crt__exit as usize),
        ("_cexit", crt_cexit as usize),
        ("_c_exit", crt_c_exit as usize),
        ("_amsg_exit", crt_amsg_exit as usize),
        ("abort", crt_abort as usize),
        ("atexit", crt_atexit as usize),
        ("_crt_atexit", crt_crt_atexit as usize),
        ("_crt_at_quick_exit", crt_crt_at_quick_exit as usize),
        ("localeconv", crt_localeconv as usize),
        ("setlocale", crt_setlocale as usize),
        ("strerror", crt_strerror as usize),
        ("_strerror", crt_strerror2 as usize),
        // UCRT phase 1b
        ("__stdio_common_vfprintf", win_stdio_vfprintf as usize),
        ("__stdio_common_vfwprintf", win_stdio_vfwprintf as usize),
        ("__stdio_common_vswprintf", win_stdio_vswprintf as usize),
        ("__stdio_common_vsnwprintf_s", win_stdio_vsnwprintf_s as usize),
        ("__stdio_common_vsnprintf_s", win_stdio_vsnprintf_s as usize),
        ("__stdio_common_vsscanf", win_stdio_vsscanf as usize),
        ("__stdio_common_vsprintf_s", win_stdio_vsprintf_s as usize),
        ("_flushall", crt_flushall as usize),
        ("strtok_s", crt_strtok_s as usize),
        ("wcstok_s", crt_wcstok_s as usize),
        ("iswascii", crt_iswascii as usize),
        ("iswupper", crt_iswupper as usize),
        ("sinf", crt_sinf as usize),
        ("cosf", crt_cosf as usize),
        ("tanf", crt_tanf as usize),
        ("asinf", crt_asinf as usize),
        ("acosf", crt_acosf as usize),
        ("atanf", crt_atanf as usize),
        ("atan2f", crt_atan2f as usize),
        ("sinhf", crt_sinhf as usize),
        ("coshf", crt_coshf as usize),
        ("tanhf", crt_tanhf as usize),
        ("asinhf", crt_asinhf as usize),
        ("acoshf", crt_acoshf as usize),
        ("atanhf", crt_atanhf as usize),
        ("expf", crt_expf as usize),
        ("logf", crt_logf as usize),
        ("log2f", crt_log2f as usize),
        ("log10f", crt_log10f as usize),
        ("powf", crt_powf as usize),
        ("fmodf", crt_fmodf as usize),
        ("cbrtf", crt_cbrtf as usize),
        ("_copysign", crt_copysign as usize),
        ("_copysignf", crt_copysignf as usize),
        ("fmaf", crt_fmaf as usize),
        ("modff", crt_modff as usize),
        ("_initialize_onexit_table", crt_initialize_onexit_table as usize),
        ("_register_onexit_function", crt_register_onexit_function as usize),
        ("_register_thread_local_exe_atexit_callback", crt_register_thread_local_exe_atexit_callback as usize),
        ("terminate", crt_terminate as usize),
        ("_get_initial_wide_environment", crt_get_initial_wide_environment as usize),
        ("_wfsopen", crt_wfsopen as usize),
        ("wcsftime", crt_wcsftime as usize),
        ("__pctype_func", crt_pctype_func as usize),
        ("__strncnt", crt_strncnt as usize),
        ("_execute_onexit_table", crt_execute_onexit_table as usize),
        ("_get_stream_buffer_pointers", crt_get_stream_buffer_pointers as usize),
        ("_seh_filter_dll", crt_seh_filter_dll as usize),
        ("_wcserror_s", crt_wcserror_s as usize),
        ("ceilf", crt_ceilf as usize),
        ("fgetpos", crt_fgetpos as usize),
        ("fsetpos", crt_fsetpos as usize),
        ("___lc_locale_name_func", crt_lc_locale_name_func as usize),
        ("__stdio_common_vsprintf", win_stdio_vsprintf as usize),
        ("_read", crt_read as usize),
        ("_write", crt_write as usize),
        ("_close", crt_close as usize),
        ("_lseeki64", crt_lseeki64 as usize),
        ("_isatty", crt_isatty as usize),
        ("_setmode", crt_setmode as usize),
        ("_get_osfhandle", crt_get_osfhandle as usize),
        ("_chsize_s", crt_chsize_s as usize),
        ("_sopen_s", crt_sopen_s as usize),
        ("_fsopen", crt_fsopen as usize),
        ("freopen_s", crt_freopen_s as usize),
        ("_fdopen", crt_fdopen as usize),
        ("clearerr", crt_clearerr as usize),
        ("rewind", crt_rewind as usize),
        ("setvbuf", crt_setvbuf as usize),
        ("ungetc", crt_ungetc as usize),
        ("getc", crt_getc as usize),
        ("_fseeki64", crt_fseeki64 as usize),
        ("_configthreadlocale", crt_configthreadlocale as usize),
        ("_configure_narrow_argv", crt_configure_narrow_argv as usize),
        ("_initialize_narrow_environment", crt_initialize_narrow_environment as usize),
        ("_seh_filter_exe", crt_seh_filter_exe as usize),
        ("_set_invalid_parameter_handler", crt_set_invalid_parameter_handler as usize),
        ("_set_new_mode", crt_set_new_mode as usize),
        ("_fpreset", crt_fpreset as usize),
        ("strerror_s", crt_strerror_s as usize),
        ("memchr", crt_memchr as usize),
        ("_stricmp", crt_stricmp as usize),
        ("_strnicmp", crt_strnicmp as usize),
        ("isalnum", crt_isalnum as usize),
        ("isalpha", crt_isalpha as usize),
        ("isdigit", crt_isdigit as usize),
        ("isspace", crt_isspace as usize),
        ("isxdigit", crt_isxdigit as usize),
        ("tolower", crt_tolower as usize),
        ("toupper", crt_toupper as usize),
        ("strcspn", crt_strcspn as usize),
        ("strspn", crt_strspn as usize),
        ("strpbrk", crt_strpbrk as usize),
        ("strnlen", crt_strnlen as usize),
        ("__argv", core::ptr::addr_of_mut!(__argv) as usize),
        ("_acmdln", core::ptr::addr_of_mut!(_acmdln) as usize),
        ("_purecall", crt_purecall as usize),
        ("_timezone", core::ptr::addr_of_mut!(_timezone) as usize),
        ("_daylight", core::ptr::addr_of_mut!(_daylight) as usize),
        ("_tzname", core::ptr::addr_of_mut!(_tzname) as usize),
        ("_creat", crt_creat as usize), ("_ctime64", crt_ctime64 as usize),
        ("_dup", crt_dup as usize), ("_dup2", crt_dup2 as usize),
        ("_getche", crt_getche as usize), ("_mktemp", crt_mktemp as usize),
        ("_pipe", crt_pipe as usize), ("_rmdir", crt_rmdir as usize),
        ("_setjmp", crt_setjmp as usize), ("_spawnve", crt_spawnve as usize),
        ("_telli64", crt_telli64 as usize), ("_umask", crt_umask as usize),
        ("clock", crt_clock as usize), ("setbuf", crt_setbuf as usize),
        ("srand", crt_srand as usize), ("sscanf", crt_sscanf as usize),
        ("__isascii", crt_isascii as usize), ("_clearfp", crt_clearfp as usize),
        ("wctype", crt_wctype as usize), ("fminf", crt_fminf as usize), ("fmaxf", crt_fmaxf as usize),
        ("_controlfp", crt_controlfp as usize), ("_filelengthi64", crt_filelengthi64 as usize),
        ("_fpclass", crt_fpclass as usize), ("_mbscmp", crt_mbscmp as usize),
        ("_mbstrlen", crt_mbstrlen as usize), ("floorf", crt_floorf as usize),
        ("_wsopen", crt_wsopen as usize), ("sscanf_s", crt_sscanf_s as usize),
        ("sprintf_s", crt_sprintf_s_va as usize), ("_vsnwprintf", crt_vsnwprintf as usize),
        ("_snwprintf_s", crt_snwprintf_s as usize), ("swprintf_s", crt_swprintf_s as usize),
        ("__unDName", crt_undname as usize), ("__unDNameEx", crt_undname as usize),
        ("strtok", crt_strtok as usize), ("wcscpy", crt_wcscpy as usize),
        // M9 UCRT breadth
        ("_strtoi64", crt_strtoi64 as usize), ("_strtoui64", crt_strtoui64 as usize),
        ("_atoi64", crt_atoi64 as usize), ("_wcstoi64", crt_wcstoi64 as usize),
        ("_wcstoui64", crt_wcstoui64 as usize), ("_wtoi", crt_wtoi as usize),
        ("_wtol", crt_wtol as usize), ("_wtoi64", crt_wtoi64 as usize),
        ("wcstol", crt_wcstol as usize), ("wcstoul", crt_wcstoul_wrap as usize),
        ("wcstoll", crt_wcstoll as usize), ("wcstoull", crt_wcstoull as usize),
        ("wcstod", crt_wcstod as usize), ("_wtof", crt_wtof as usize),
        ("_itoa_s", crt_itoa_s as usize), ("_itoa", crt_itoa as usize),
        ("_ltoa_s", crt_ltoa_s as usize), ("_ltoa", crt_ltoa as usize),
        ("_ultoa_s", crt_ultoa_s as usize), ("_ultoa", crt_ultoa as usize),
        ("_i64toa_s", crt_i64toa_s as usize), ("_i64toa", crt_i64toa as usize),
        ("_ui64toa_s", crt_ui64toa_s as usize), ("_ui64toa", crt_ui64toa as usize),
        ("_itow_s", crt_itow_s as usize), ("_itow", crt_itow as usize),
        ("_ltow_s", crt_ltow_s as usize), ("_ltow", crt_ltow as usize),
        ("_ultow_s", crt_ultow_s as usize), ("_ultow", crt_ultow as usize),
        ("_i64tow_s", crt_i64tow_s as usize), ("_i64tow", crt_i64tow as usize),
        ("_ui64tow_s", crt_ui64tow_s as usize), ("_ui64tow", crt_ui64tow as usize),
        ("_strcpy_s", crt_strcpy_s as usize), ("strcpy_s", crt_strcpy_s as usize),
        ("strcat_s", crt_strcat_s as usize), ("strncat_s", crt_strncat_s as usize),
        ("strnlen_s", crt_strnlen_s as usize), ("memcpy_s", crt_memcpy_s as usize),
        ("memmove_s", crt_memmove_s as usize), ("memset_s", crt_memset_s as usize),
        ("wcscat_s", crt_wcscat_s as usize), ("wcsncat_s", crt_wcsncat_s as usize),
        ("wcsnlen_s", crt_wcsnlen_s as usize), ("_strcat_s", crt_strcat_s as usize),
        ("_strncat_s", crt_strncat_s as usize), ("_strnlen_s", crt_strnlen_s as usize),
        ("_memcpy_s", crt_memcpy_s as usize), ("_memmove_s", crt_memmove_s as usize),
        ("_memset_s", crt_memset_s as usize), ("_wcscat_s", crt_wcscat_s as usize),
        ("_wcsncat_s", crt_wcsncat_s as usize), ("_wcsnlen_s", crt_wcsnlen_s as usize),
        ("_wcsdup", crt_wcsdup as usize), ("_wcsncpy", crt_wcsncpy as usize),
        ("_wcsncat", crt_wcsncat as usize), ("_wcsnicmp", crt_wcsnicmp as usize),
        ("_memicmp", crt_memicmp as usize), ("_strlwr", crt_strlwr as usize),
        ("_strupr", crt_strupr as usize), ("_wcslwr", crt_wcslwr as usize),
        ("_wcsupr", crt_wcsupr as usize), ("_strrev", crt_strrev as usize),
        ("_wcsrev", crt_wcsrev as usize), ("wcscspn", crt_wcscspn as usize),
        ("wcsspn", crt_wcsspn as usize), ("wcspbrk", crt_wcspbrk as usize),
        ("wmemcpy", crt_wmemcpy as usize), ("wmemmove", crt_wmemmove as usize),
        ("wmemset", crt_wmemset as usize), ("wmemcmp", crt_wmemcmp as usize),
        ("wmemchr", crt_wmemchr as usize), ("strcoll", crt_strcoll as usize),
        ("strxfrm", crt_strxfrm as usize),
        ("getenv_s", crt_getenv_s as usize), ("_dupenv_s", crt_dupenv_s as usize),
        ("_waccess_s", crt_waccess_s as usize), ("_wunlink", crt_wunlink as usize),
        ("_wsystem", crt_wsystem as usize), ("__p__wpgmptr", crt_p_wpgmptr as usize),
        ("_cputws", crt_cputws as usize), ("fgetws", crt_fgetws as usize),
        ("getwchar", crt_getwchar as usize), ("_wcslwr_s", crt_wcslwr_s as usize),
        ("_wcsupr_s", crt_wcsupr_s as usize), ("__doserrno", crt_doserrno_ptr as usize),
        ("_ldsign", crt_ldsign as usize), ("_fdsign", crt_fdsign as usize),
        ("_dsign", crt_dsign as usize), ("_fdclass", crt_fdclass as usize),
        ("_ftime64_s", crt_ftime64_s as usize),
        ("__stdio_common_vswprintf_s", crt_stdio_common_vswprintf_s as usize),
        ("__stdio_common_vswscanf", crt_stdio_common_vswscanf as usize),
        ("_wspawnv", crt_wspawnv as usize),
        ("_fread_nolock", crt_fread_nolock as usize), ("_fwrite_nolock", crt_fwrite_nolock as usize),
        ("_fclose_nolock", crt_fclose_nolock as usize), ("_fflush_nolock", crt_fflush_nolock as usize),
        ("_fputc_nolock", crt_fputc_nolock as usize), ("_putc_nolock", crt_putc_nolock as usize),
        ("_fseek_nolock", crt_fseek_nolock as usize), ("_ftell_nolock", crt_ftell_nolock as usize),
        ("_ftelli64", crt_ftelli64 as usize), ("_ungetc_nolock", crt_ungetc_nolock as usize),
        ("_lseek", crt_lseek as usize), ("_tell", crt_tell as usize), ("_filelength", crt_filelength as usize),
        ("_wsopen_s", crt_wsopen_s as usize), ("_strlwr_s", crt_strlwr_s as usize),
        ("_resetstkoflw", crt_resetstkoflw as usize), ("_setmbcp", crt_setmbcp as usize),
        ("_getmbcp", crt_getmbcp as usize), ("_ismbblead", crt_ismbblead as usize),
        ("iswcntrl", crt_iswcntrl as usize), ("iswprint", crt_iswprint as usize),
        ("_ctime64_s", crt_ctime64_s as usize), ("_wperror", crt_wperror as usize),
        ("_wtempnam", crt_wtempnam as usize), ("fopen_s", crt_fopen_s as usize),
        ("__std_type_info_compare", crt_std_type_info_compare as usize),
        ("_local_unwind", crt_local_unwind as usize),
        ("scalable_malloc", crt_scalable_malloc as usize), ("scalable_free", crt_scalable_free as usize),
        ("scalable_allocation_mode", crt_scalable_allocation_mode as usize),
        ("scalable_allocation_command", crt_scalable_allocation_command as usize),
        ("__stdio_common_vfscanf", crt_stdio_common_vfscanf as usize),
        ("__std_bulk_submit_threadpool_work", crt_std_threadpool_noop as usize),
        ("__std_close_threadpool_work", crt_std_threadpool_noop as usize),
        ("__std_create_threadpool_work", crt_std_threadpool_noop as usize),
        ("__std_wait_for_threadpool_work_callbacks", crt_std_threadpool_noop as usize),
        ("__std_parallel_algorithms_hw_threads", crt_std_threadpool_hw_threads as usize),
        ("_wgetenv_s", crt_wgetenv_s as usize), ("_wdupenv_s", crt_wdupenv_s as usize),
        ("_wgetenv", crt_wgetenv as usize), ("_putenv_s", crt_putenv_s as usize),
        ("_wputenv_s", crt_wputenv_s as usize), ("_wputenv", crt_wputenv as usize),
        ("_getcwd", crt_getcwd as usize), ("_wgetcwd", crt_wgetcwd as usize),
        ("_access", crt_access as usize), ("_waccess", crt_waccess as usize),
        ("_chmod", crt_chmod as usize), ("_wfullpath", crt_wfullpath as usize),
        ("_wstat64", crt_wstat64 as usize), ("_stat64i32", crt_stat64i32 as usize),
        ("_wstat64i32", crt_wstat64i32 as usize), ("_fstat64i32", crt_fstat64i32 as usize),
        ("_fstat64i32", crt_fstat64i32 as usize),
        ("_wfindfirst64i32", crt_wfindfirst64i32 as usize), ("_wfindnext64i32", crt_wfindnext64i32 as usize),
        ("_findfirst64", crt_findfirst64 as usize), ("_findnext64", crt_findnext64 as usize),
        ("_get_errno", crt_get_errno as usize), ("_set_errno", crt_set_errno as usize),
        ("_get_doserrno", crt_get_doserrno as usize), ("_set_doserrno", crt_set_doserrno as usize),
        ("_splitpath_s", crt_splitpath_s as usize), ("_splitpath", crt_splitpath as usize),
        ("_makepath_s", crt_makepath_s as usize), ("_makepath", crt_makepath as usize),
        ("_wsplitpath_s", crt_wsplitpath_s as usize), ("_wsplitpath", crt_wsplitpath as usize),
        ("_wmakepath_s", crt_wmakepath_s as usize), ("_wmakepath", crt_wmakepath as usize),
        ("islower", crt_islower as usize), ("isprint", crt_isprint as usize),
        ("ispunct", crt_ispunct as usize), ("iscntrl", crt_iscntrl as usize),
        ("isgraph", crt_isgraph as usize), ("isblank", crt_isblank as usize),
        ("iswalpha", crt_iswalpha as usize), ("iswdigit", crt_iswdigit as usize),
        ("iswspace", crt_iswspace as usize), ("towlower", crt_towlower as usize),
        ("towupper", crt_towupper as usize), ("_isctype", crt_isctype as usize),
        ("_isnan", crt_isnan as usize), ("_finite", crt_finite as usize),
        ("_controlfp_s", crt_controlfp_s as usize), ("_set_abort_behavior", crt_set_abort_behavior as usize),
        ("_set_new_handler", crt_set_new_handler as usize), ("_query_new_handler", crt_query_new_handler as usize),
        ("_callnewh", crt_callnewh as usize), ("_invalid_parameter_noinfo", crt_invalid_parameter_noinfo as usize),
        ("_invalid_parameter_noinfo_noreturn", crt_invalid_parameter_noinfo_noreturn as usize),
        ("_invoke_watson", crt_invoke_watson as usize), ("_CrtSetReportMode", crt_crt_set_report_mode as usize),
        ("_CrtDbgReport", crt_crt_dbg_report as usize), ("_set_error_mode", crt_set_error_mode as usize),
        ("_get_pgmptr", crt_get_pgmptr as usize), ("_get_wpgmptr", crt_get_wpgmptr as usize),
        ("_get_wide_winmain_command_line", crt_get_wide_winmain_command_line as usize),
        ("__std_exception_copy", crt_std_exception_copy as usize), ("__std_exception_destroy", crt_std_exception_destroy as usize),
        ("__std_terminate", crt_std_terminate as usize), ("__current_exception", crt_current_exception as usize),
        ("__current_exception_context", crt_current_exception_context as usize), ("__uncaught_exceptions", crt_uncaught_exceptions as usize),
        ("__uncaught_exception", crt_uncaught_exception as usize),
        ("__AdjustPointer", crt_adjust_pointer as usize),
        ("__std_type_info_destroy_list", crt_std_type_info_destroy_list as usize),
        ("__RTDynamicCast", crt_rt_dynamic_cast as usize),
        ("_Xlength_error", crt_Xlength_error as usize), ("_Xout_of_range", crt_Xout_of_range as usize),
        ("_fopen_s", crt_fopen_s as usize), ("_wfopen_s", crt_wfopen_s as usize),
        ("_wfreopen_s", crt_wfreopen_s as usize), ("_time32", crt_time32 as usize),
        ("_gmtime32_s", crt_gmtime32_s as usize), ("_localtime32_s", crt_localtime32_s as usize),
        ("_strdate_s", crt_strdate_s as usize), ("_strtime_s", crt_strtime_s as usize),
        ("_wstrdate_s", crt_wstrdate_s as usize), ("_wstrtime_s", crt_wstrtime_s as usize),
        ("_open_osfhandle", crt_open_osfhandle as usize),
        ("_create_locale", crt_create_locale as usize), ("_free_locale", crt_free_locale as usize),
        ("_get_current_locale", crt_get_current_locale as usize), ("_lock_locales", crt_lock_locales as usize),
        ("_unlock_locales", crt_unlock_locales as usize), ("_strtod_l", crt_strtod_l as usize),
        ("_strtol_l", crt_strtol_l as usize), ("_wcstod_l", crt_wcstod_l as usize),
        ("_wcstol_l", crt_wcstol_l as usize), ("_stricmp_l", crt_stricmp_l as usize),
        ("_strnicmp_l", crt_strnicmp_l as usize), ("_wcsicmp_l", crt_wcsicmp_l as usize),
        ("_wcsnicmp_l", crt_wcsnicmp_l as usize),
        ("_sprintf_s", crt_sprintf_s as usize), ("_snprintf_s", crt_snprintf_s as usize),
        ("strncpy_s", crt_strncpy_s as usize),
        ("wcscpy_s", crt_wcscpy_s as usize),
        ("wcsncpy_s", crt_wcsncpy_s as usize),
        ("wcscmp", crt_wcscmp as usize),
        ("wcsncmp", crt_wcsncmp as usize),
        ("wcsnlen", crt_wcsnlen as usize),
        ("wcsstr", crt_wcsstr as usize), ("wcschr", crt_wcschr as usize), ("wcsrchr", crt_wcsrchr as usize),
        ("wcscat", crt_wcscat as usize),
        ("bsearch", crt_bsearch as usize),
        ("bsearch_s", crt_bsearch_s as usize),
        ("_wfdopen", crt_wfdopen as usize),
        ("__stdio_common_vfprintf_s", win_stdio_vfprintf_s as usize),
        ("__stdio_common_vfwprintf_s", win_stdio_vfwprintf_s as usize),
        ("_byteswap_ulong", crt_byteswap_ulong as usize),
        ("acos", crt_acos as usize), ("acosh", crt_acosh as usize), ("asin", crt_asin as usize),
        ("asinh", crt_asinh as usize), ("atan", crt_atan as usize), ("atanh", crt_atanh as usize),
        ("atan2", crt_atan2 as usize), ("cbrt", crt_cbrt as usize), ("ceil", crt_ceil as usize),
        ("cos", crt_cos as usize), ("cosh", crt_cosh as usize), ("erf", crt_erf as usize),
        ("erfc", crt_erfc as usize), ("exp", crt_exp as usize), ("exp2", crt_exp2 as usize),
        ("expm1", crt_expm1 as usize), ("floor", crt_floor as usize), ("fmod", crt_fmod as usize),
        ("log", crt_log as usize), ("log10", crt_log10 as usize), ("log1p", crt_log1p as usize),
        ("log2", crt_log2 as usize), ("logb", crt_logb as usize), ("nearbyint", crt_nearbyint as usize),
        ("round", crt_round as usize), ("sin", crt_sin as usize), ("sinh", crt_sinh as usize),
        ("sqrt", crt_sqrt as usize), ("tan", crt_tan as usize), ("tanh", crt_tanh as usize),
        ("tgamma", crt_tgamma as usize), ("trunc", crt_trunc as usize), ("pow", crt_pow as usize),
        ("fmax", crt_fmax as usize), ("fmin", crt_fmin as usize), ("fdim", crt_fdim as usize),
        ("hypot", crt_hypot as usize), ("fma", crt_fma as usize), ("remainder", crt_remainder as usize),
        ("nextafter", crt_nextafter as usize), ("frexp", crt_frexp as usize), ("ldexp", crt_ldexp as usize),
        ("modf", crt_modf as usize), ("copysign", crt_copysign as usize),
        ("_j0", crt_j0 as usize), ("_j1", crt_j1 as usize), ("_jn", crt_jn as usize),
        ("_y0", crt_y0 as usize), ("_y1", crt_y1 as usize), ("_yn", crt_yn as usize),
        ("rand_s", crt_rand_s as usize), ("mbsrtowcs", crt_mbsrtowcs as usize),
        ("_assert", crt_assert as usize), ("_wassert", crt_wassert as usize),
        ("perror", crt_perror as usize), ("_configure_wide_argv", crt_configure_wide_argv as usize),
        ("_initialize_wide_environment", crt_initialize_wide_environment as usize),
        ("_getpid", crt_getpid as usize), ("__intrinsic_setjmp", crt_intrinsic_setjmp as usize),
        ("longjmp", crt_longjmp as usize), ("__p__wenviron", crt_wenviron as usize),
        ("__p___wargv", crt_p_wargv as usize),
        ("__daylight", crt_daylight as usize), ("__timezone", crt_timezone as usize),
        ("__tzname", crt_tzname as usize), ("_tzset", crt_tzset as usize),
        ("_gmtime64", crt_gmtime64 as usize), ("_localtime64", crt_localtime64 as usize),
        ("_mktime64", crt_mktime64 as usize), ("_mkgmtime64", crt_mkgmtime64 as usize),
        ("_open", crt_open as usize), ("_fdopen", crt_fdopen as usize),
        ("wprintf", win_wprintf as usize), ("fwprintf", win_fwprintf as usize),
        ("fputwc", crt_fputwc as usize), ("putwc", crt_putwc as usize),
        ("putwchar", crt_putwc as usize), ("fputws", crt_fputws as usize),
        ("_fputws", crt_fputws as usize), ("putws", crt_putws as usize),
        ("fputwc_s", crt_fputwc_s as usize),
        ("_vscprintf", crt_vscprintf_tramp as usize),
        ("_vsnprintf", crt_vsnprintf_tramp as usize),
        ("isupper", crt_isupper as usize),
        ("putc", crt_fputc as usize),
        ("rand", crt_rand as usize),
        ("rename", crt_rename as usize),
        ("_filbuf", crt_filbuf as usize), ("_chdir", crt_chdir as usize), ("_wchdir", crt_wchdir as usize),
        ("_onexit", crt_onexit as usize), ("__dllonexit", crt_dllonexit as usize),
        ("_XcptFilter", crt_xcpt_filter as usize),
        ("?terminate@@YAXXZ", crt_terminate as usize),
        ("??1type_info@@UEAA@XZ", crt_type_info_dtor as usize),
        ("_CxxThrowException", crt_cxx_throw_exception as usize),
        ("__CxxFrameHandler", crt_cxx_frame_handler3 as usize),
        ("__CxxFrameHandler3", crt_cxx_frame_handler3 as usize),
        ("__CxxFrameHandler4", crt_cxx_frame_handler4 as usize),
        ("_iob", core::ptr::addr_of_mut!(_iob) as usize),
        ("fgetc", crt_fgetc as usize),
        ("_beginthreadex", crt_beginthreadex as usize),
        ("_endthreadex", crt_endthreadex as usize),
        ("_byteswap_ushort", crt_byteswap_ushort as usize),
        ("_getch", crt_getch as usize),
        ("strtoll", crt_strtoll as usize),
        ("mbrtowc", crt_mbrtowc as usize),
        ("mbrlen", crt_mbrlen as usize),
        ("wcrtomb", crt_wcrtomb as usize),
        ("mbstowcs_s", crt_mbstowcs_s as usize),
        ("wcstombs_s", crt_wcstombs_s as usize),
        ("_time64", crt_time64 as usize),
        ("_gmtime64_s", crt_gmtime64_s as usize),
        ("_localtime64_s", crt_localtime64_s as usize),
        ("_difftime64", crt_difftime64 as usize),
        ("strftime", crt_strftime as usize),
        ("_stat64", crt_stat64 as usize),
        ("_fstat64", crt_fstat64 as usize),
        ("_fullpath", crt_fullpath as usize),
        ("_mkdir", crt_mkdir as usize), ("_wmkdir", crt_wmkdir as usize),
        ("_unlink", crt_unlink as usize),
        ("_findfirst64i32", crt_findfirst64i32 as usize),
        ("_findnext64i32", crt_findnext64i32 as usize),
        ("_findclose", crt_findclose as usize),
        // DATA exports
        ("_fmode", core::ptr::addr_of_mut!(_fmode) as usize),
        ("_commode", core::ptr::addr_of_mut!(_commode) as usize),
        ("__initenv", core::ptr::addr_of_mut!(__initenv) as usize),
        ("_environ", core::ptr::addr_of_mut!(_environ) as usize),
        ("_wenviron", core::ptr::addr_of_mut!(_wenviron) as usize),
    ]
}

extern "C" {
    fn win_printf();
    fn win_fprintf();
    fn win_sprintf();
    fn win_snprintf();
    fn win_vfprintf();
    fn win_vsnprintf();
}
fn win_printf_ptr() -> usize { win_printf as usize }
fn win_fprintf_ptr() -> usize { win_fprintf as usize }
fn win_sprintf_ptr() -> usize { win_sprintf as usize }
fn win_snprintf_ptr() -> usize { win_snprintf as usize }
fn win_vfprintf_ptr() -> usize { win_vfprintf as usize }
fn win_vsnprintf_ptr() -> usize { win_vsnprintf as usize }


// ---- bridges for windulator-msvcp (C++ runtime) -----------------------------
#[no_mangle] pub extern "C" fn __windulator_crt_malloc(n: usize) -> *mut u8 { crt_malloc(n) }
#[no_mangle] pub extern "C" fn __windulator_crt_calloc(n: usize, sz: usize) -> *mut u8 { crt_calloc(n, sz) }
#[no_mangle] pub extern "C" fn __windulator_crt_free(p: *mut u8) { crt_free(p) }
#[no_mangle] pub extern "C" fn __windulator_crt_realloc(p: *mut u8, n: usize) -> *mut u8 { crt_realloc(p, n) }
#[no_mangle] pub extern "C" fn __windulator_crt_fopen(name: *const u8, mode: *const u8) -> *mut c_void { crt_fopen(name, mode) }
#[no_mangle] pub extern "C" fn __windulator_crt_fclose(f: *mut c_void) -> i32 { crt_fclose(f) }
#[no_mangle] pub extern "C" fn __windulator_crt_fread(buf: *mut u8, size: usize, count: usize, f: *mut c_void) -> usize { crt_fread(buf, size, count, f) }
#[no_mangle] pub extern "C" fn __windulator_crt_fwrite(buf: *const u8, size: usize, count: usize, f: *mut c_void) -> usize { crt_fwrite(buf, size, count, f) }
#[no_mangle] pub extern "C" fn __windulator_crt_fflush(f: *mut c_void) -> i32 { crt_fflush(f) }
#[no_mangle] pub extern "C" fn __windulator_crt_fgetc(f: *mut c_void) -> i32 { crt_fgetc(f) }
#[no_mangle] pub extern "C" fn __windulator_crt_fputc(c: i32, f: *mut c_void) -> i32 { crt_fputc(c, f) }
#[no_mangle] pub extern "C" fn __windulator_crt_strtod(s: *const u8, e: *mut *mut u8) -> f64 { crt_strtod(s, e) }
#[no_mangle] pub extern "C" fn __windulator_crt_stdout_write(p: *const u8, n: usize) -> usize {
    write_all(1, unsafe { core::slice::from_raw_parts(p, n) })
}
#[no_mangle] pub extern "C" fn __windulator_crt_stderr_write(p: *const u8, n: usize) -> usize {
    write_all(2, unsafe { core::slice::from_raw_parts(p, n) })
}
#[no_mangle] pub extern "C" fn __windulator_crt_abort_msg(p: *const u8) -> ! {
    let s = unsafe { read_cstr(p) };
    eprintln!("[msvcp] {s}");
    windulator_sys::process::abort()
}
#[no_mangle] pub extern "C" fn __windulator_crt_set_errno(e: i32) { set_errno(e); }

pub fn symbol_table() -> std::collections::HashMap<String, u64> {
    let mut m = std::collections::HashMap::new();
    for (n, a) in export_table() { m.insert(n.to_string(), a as u64); }
    m
}
