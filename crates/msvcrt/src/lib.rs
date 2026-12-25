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

pub type DWORD = u32;
pub type INT = i32;
pub type SIZE_T = usize;

extern "C" {
    fn malloc(n: usize) -> *mut u8;
    fn calloc(n: usize, sz: usize) -> *mut u8;
    fn realloc(p: *mut u8, n: usize) -> *mut u8;
    fn free(p: *mut u8);
    fn getenv(name: *const u8) -> *const u8;
    fn strlen(s: *const u8) -> usize;
    fn memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8;
    fn memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8;
    fn memset(dst: *mut u8, c: i32, n: usize) -> *mut u8;
    fn strcmp(a: *const u8, b: *const u8) -> i32;
    fn strncmp(a: *const u8, b: *const u8, n: usize) -> i32;
    fn strcpy(dst: *mut u8, src: *const u8) -> *mut u8;
    fn strncpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8;
    fn strchr(s: *const u8, c: i32) -> *const u8;
    fn strstr(a: *const u8, b: *const u8) -> *const u8;
    fn atoi(s: *const u8) -> i32;
    fn strtol(s: *const u8, end: *mut *mut u8, base: i32) -> i64;
    fn strtoul(s: *const u8, end: *mut *mut u8, base: i32) -> u64;
    fn _exit(code: i32) -> !;
}

// ---- CRT globals exposed as DATA imports ------------------------------------

#[no_mangle]
pub static mut _fmode: i32 = 0;
#[no_mangle]
pub static mut _commode: i32 = 0;
#[no_mangle]
pub static mut __initenv: *mut *mut i8 = core::ptr::null_mut();

static mut ERRNO: i32 = 0;
static mut DOSERRNO: u32 = 0;

extern "win64" fn crt_errno() -> *mut i32 { core::ptr::addr_of_mut!(ERRNO) }
extern "win64" fn crt_doserrno() -> *mut u32 { core::ptr::addr_of_mut!(DOSERRNO) }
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
        ARGC = (ARGV_STORE.len() - 1) as i32;
        let mut envp: Vec<*mut i8> = std::env::vars().map(|(k, v)| leak_cstr(&format!("{k}={v}"))).collect();
        envp.push(core::ptr::null_mut());
        ENVP_STORE = envp;
        ENVP_PTR = ENVP_STORE.as_mut_ptr();
        __initenv = ENVP_PTR;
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

extern "win64" fn crt_getenv(name: *const u8) -> *const u8 { unsafe { getenv(name) } }

extern "win64" fn crt_putenv(_s: *const u8) -> i32 { 0 }

extern "win64" fn crt_p_argc() -> *mut i32 { ensure_args(); core::ptr::addr_of_mut!(ARGC) }
extern "win64" fn crt_p_argv() -> *mut *mut *mut i8 { ensure_args(); core::ptr::addr_of_mut!(ARGV_PTR) }

// ---- heap -------------------------------------------------------------------

extern "win64" fn crt_malloc(n: SIZE_T) -> *mut u8 { unsafe { malloc(if n == 0 { 1 } else { n }) } }
extern "win64" fn crt_calloc(n: SIZE_T, sz: SIZE_T) -> *mut u8 { unsafe { calloc(if n == 0 { 1 } else { n }, if sz == 0 { 1 } else { sz }) } }
extern "win64" fn crt_realloc(p: *mut u8, n: SIZE_T) -> *mut u8 { unsafe { realloc(p, if n == 0 { 1 } else { n }) } }
extern "win64" fn crt_free(p: *mut u8) { unsafe { if !p.is_null() { free(p) } } }
extern "win64" fn crt_aligned_malloc(n: SIZE_T, _align: SIZE_T) -> *mut u8 { crt_malloc(n) }
extern "win64" fn crt_aligned_free(p: *mut u8) { crt_free(p) }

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
    unsafe { let n = strlen(s) + 1; let p = malloc(n); memcpy(p, s, n); p }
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
    }
    None
}

fn write_all(fd: i32, buf: &[u8]) -> usize {
    use std::io::Write;
    let r = if fd == 2 { std::io::stderr().write_all(buf) } else { std::io::stdout().write_all(buf) };
    if r.is_ok() { buf.len() } else { 0 }
}
fn flush_fd(fd: i32) {
    use std::io::Write;
    let _ = if fd == 2 { std::io::stderr().flush() } else { std::io::stdout().flush() };
}

// ---- custom FILE* (fopen/fread/fwrite/...) ----------------------------------

struct FileObj { fd: i32, eof: bool, err: bool, closed: bool }
static mut FILES: Vec<u32> = Vec::new();

fn from_raw_fd_dup(fd: i32) -> std::fs::File {
    use std::os::unix::io::FromRawFd;
    extern "C" { fn dup(fd: i32) -> i32; }
    let d = unsafe { dup(fd) };
    unsafe { std::fs::File::from_raw_fd(d) }
}

extern "win64" fn crt_fopen(path: *const u8, mode: *const u8) -> *mut c_void {
    let p = unsafe { read_cstr(path) };
    let m = unsafe { read_cstr(mode) };
    let mut opts = std::fs::OpenOptions::new();
    let rw = m.contains('+');
    if m.starts_with('r') { opts.read(true); if rw { opts.write(true); } }
    else if m.starts_with('w') { opts.write(true).create(true).truncate(true); if rw { opts.read(true); } }
    else if m.starts_with('a') { opts.append(true).create(true); if rw { opts.read(true); } }
    else { opts.read(true); }
    match opts.open(&p) {
        Ok(f) => {
            use std::os::unix::io::IntoRawFd;
            let fd = f.into_raw_fd();
            let b = Box::new(FileObj { fd, eof: false, err: false, closed: false });
            let ptr = Box::into_raw(b) as *mut c_void;
            ptr
        }
        Err(_) => { unsafe { ERRNO = 2; } core::ptr::null_mut() }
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
            use std::os::unix::io::FromRawFd;
            drop(std::fs::File::from_raw_fd((*fo).fd));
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
        let mut stdin = std::io::stdin();
        let mut n = 0usize;
        while n < total { match stdin.read(&mut unsafe { core::slice::from_raw_parts_mut(buf.add(n), total - n) }) { Ok(0) => break, Ok(k) => n += k, Err(_) => break } }
        return if size > 0 { n / size } else { 0 };
    }
    unsafe {
        let fo = f as *mut FileObj;
        let mut fh = from_raw_fd_dup((*fo).fd);
        let mut n = 0usize;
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
        let mut fh = from_raw_fd_dup((*fo).fd);
        let pos = match whence { 1 => std::io::SeekFrom::Current(off as i64), 2 => std::io::SeekFrom::End(off as i64), _ => std::io::SeekFrom::Start(off as u64) };
        if fh.seek(pos).is_ok() { (*fo).eof = false; 0 } else { -1 }
    }
}
extern "win64" fn crt_ftell(f: *mut c_void) -> i32 {
    if stdio_fd(f).is_some() { return -1; }
    unsafe {
        use std::io::Seek;
        let fo = f as *mut FileObj;
        let mut fh = from_raw_fd_dup((*fo).fd);
        fh.stream_position().map(|p| p as i32).unwrap_or(-1)
    }
}
extern "win64" fn crt_fileno(f: *mut c_void) -> i32 {
    if let Some(fd) = stdio_fd(f) { return fd; }
    unsafe { (*(f as *mut FileObj)).fd }
}
extern "win64" fn crt_ferror(f: *mut c_void) -> i32 { if stdio_fd(f).is_some() { 0 } else { unsafe { if (*(f as *mut FileObj)).err { 1 } else { 0 } } } }
extern "win64" fn crt_feof(f: *mut c_void) -> i32 { if stdio_fd(f).is_some() { 0 } else { unsafe { if (*(f as *mut FileObj)).eof { 1 } else { 0 } } } }
extern "win64" fn crt_remove(p: *const u8) -> i32 { match std::fs::remove_file(unsafe { read_cstr(p) }) { Ok(_) => 0, Err(_) => -1 } }

extern "win64" fn crt_exit(code: i32) -> ! {
    run_atexit();
    unsafe { _exit(code) }
}
extern "win64" fn crt__exit(code: i32) -> ! { unsafe { _exit(code) } }
extern "win64" fn crt_cexit() {}
extern "win64" fn crt_c_exit() {}
extern "win64" fn crt_amsg_exit(code: i32) -> ! {
    eprintln!("runtime error R{code}");
    unsafe { _exit(255) }
}
extern "win64" fn crt_abort() -> ! {
    eprintln!("abort() called");
    unsafe { _exit(3) }
}
extern "win64" fn crt_atexit(f: usize) -> i32 {
    unsafe { ATEXIT.push(f); }
    0
}
extern "win64" fn crt_crt_atexit(f: usize) -> i32 { crt_atexit(f) }
extern "win64" fn crt_crt_at_quick_exit(f: usize) -> i32 { crt_atexit(f) }
static mut ATEXIT: Vec<usize> = Vec::new();
fn run_atexit() {
    unsafe {
        while let Some(f) = ATEXIT.pop() {
            let ff: extern "win64" fn() = core::mem::transmute(f);
            ff();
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
extern "win64" fn crt_specific_handler(_a: *mut c_void, _b: *mut c_void, _c: *mut c_void, _d: *mut c_void) -> i32 { 0 }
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

fn format_printf(fmt: &str, va: &mut VaReader, out: &mut OutBuf) {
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
            else if chars[i] == 'z' { len_l = true; i += 1; }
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
                let v: u64 = if len_ll { va.u64() } else if len_l { va.u32() as u64 } else { va.u32() as u64 };
                body = match conv { 'u' => format!("{}", v), 'x' => format!("{:x}", v), 'X' => format!("{:X}", v), _ => format!("{:o}", v) };
                if let Some(pr) = prec { if body.len() < pr as usize { body = format!("{}{}", "0".repeat(pr as usize - body.len()), body); } }
                if alt { if conv == 'x' && v != 0 { body = format!("0x{}", body); } if conv == 'X' && v != 0 { body = format!("0X{}", body); } if conv == 'o' && v != 0 { body = format!("0{}", body); } }
            }
            'p' => { let v = va.u64(); if v == 0 { body = "(nil)".into(); } else { body = format!("0x{:x}", v); } }
            'c' => { let v = if len_l { char::from_u32(va.u32()).unwrap_or('?') } else { (va.i32() as u8) as char }; body.push(v); }
            's' => {
                if len_l {
                    let p = va.u64() as usize as *const u16;
                    if p.is_null() { body = "(null)".into(); } else { body = wstr_to_string(p); }
                } else {
                    let p = va.ptr();
                    if p.is_null() { body = "(null)".into(); } else { body = unsafe { read_cstr(p) }; }
                }
                if let Some(pr) = prec { if (pr as usize) < body.len() { body.truncate(pr as usize); } }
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

pub fn init() { init_locale(); ensure_args(); }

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
        // env/argv/startup
        ("__getmainargs", crt_getmainargs as usize),
        ("_get_initial_narrow_environment", crt_get_initial_env as usize),
        ("getenv", crt_getenv as usize),
        ("_putenv", crt_putenv as usize),
        ("__p__argc", crt_p_argc as usize),
        ("__p__argv", crt_p_argv as usize),
        ("__p__envp", crt_p_envp as usize),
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
        ("__C_specific_handler", crt_specific_handler as usize),
        ("signal", crt_signal as usize),
        ("raise", crt_raise as usize),
        ("___lc_codepage_func", crt_lc_codepage as usize),
        ("___mb_cur_max_func", crt_mb_cur_max as usize),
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
        // DATA exports
        ("_fmode", core::ptr::addr_of_mut!(_fmode) as usize),
        ("_commode", core::ptr::addr_of_mut!(_commode) as usize),
        ("__initenv", core::ptr::addr_of_mut!(__initenv) as usize),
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

pub fn symbol_table() -> std::collections::HashMap<String, u64> {
    let mut m = std::collections::HashMap::new();
    for (n, a) in export_table() { m.insert(n.to_string(), a as u64); }
    m
}
