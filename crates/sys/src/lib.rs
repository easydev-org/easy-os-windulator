//! windulator-sys — the single host-OS boundary of the Windulator Win32
//! runtime.
//!
//! Everything above this crate (ntdll, kernel32, msvcrt, win32k, ...) is
//! portable Win32 logic that must not link libc or call `std::fs` /
//! `std::process` / `std::thread` directly.  This crate is the only place
//! that knows how to talk to the host kernel:
//!
//! * on base-linux it issues raw Linux syscalls (mmap/mprotect/munmap,
//!   open/read/write/lseek/close/fstat/dup/pipe/…);
//! * on a microkernel backend (easyos / seL4) the same operations map to the
//!   kernel object protocol (Untyped → Frames → VSpace mapping, endpoints for
//!   files/console, TCBs for threads).
//!
//! The module is split by OS primitive rather than by Win32 API so that a
//! backend implements a small, fixed surface:
//!
//!   mem     – virtual memory (mmap/mprotect/munmap/madvise, page-size)
//!   file    – open/read/write/seek/close/fstat/dup/unlink/mkdir/…
//!   console – stdin/stdout/stderr byte streams
//!   time    – wall clock / performance counter / sleep
//!   proc    – process/thread primitives (spawn, wait, exit, thread suspend)
//!
//! `host_gate.py` enforces the boundary: outside `crates/sys`, direct use of
//! `std::fs` / `std::process` / `std::thread` / `extern "C"` / raw `mmap` is
//! rejected (with a shrinking baseline while migration is in progress).

#![allow(non_snake_case)]

use core::ffi::c_void;

// ---- raw Linux x86_64 syscalls ---------------------------------------------

#[inline(always)]
pub unsafe fn syscall6(n: i64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64) -> i64 {
    let ret: i64;
    core::arch::asm!(
        "syscall",
        inlateout("rax") n => ret,
        in("rdi") a1, in("rsi") a2, in("rdx") a3,
        in("r10") a4, in("r8") a5, in("r9") a6,
        lateout("rcx") _, lateout("r11") _,
        options(nostack),
    );
    ret
}

const SYS_read: i64 = 0;
const SYS_write: i64 = 1;
const SYS_open: i64 = 2;
const SYS_close: i64 = 3;
const SYS_fstat: i64 = 5;
const SYS_lseek: i64 = 8;
const SYS_mmap: i64 = 9;
const SYS_mprotect: i64 = 10;
const SYS_munmap: i64 = 11;
const SYS_madvise: i64 = 28;
const SYS_dup: i64 = 32;
const SYS_nanosleep: i64 = 35;
const SYS_getpid: i64 = 39;
const SYS_exit: i64 = 60;
const SYS_unlink: i64 = 87;
const SYS_mkdir: i64 = 83;
const SYS_getdents64: i64 = 217;

fn neg(r: i64) -> i64 { if r < 0 && r > -4096 { -r } else { 0 } }

// ---- memory ----------------------------------------------------------------

pub const PROT_NONE: i32 = 0;
pub const PROT_READ: i32 = 1;
pub const PROT_WRITE: i32 = 2;
pub const PROT_EXEC: i32 = 4;

pub const MAP_PRIVATE: i32 = 0x02;
pub const MAP_ANONYMOUS: i32 = 0x20;
pub const MAP_FIXED: i32 = 0x10;
pub const MAP_FIXED_NOREPLACE: i32 = 0x10_0000;

/// Anonymous private mapping; returns `None` on failure.
pub fn mem_map(addr: usize, len: usize, prot: i32, flags: i32) -> Option<usize> {
    let r = unsafe { syscall6(SYS_mmap, addr as u64, len as u64, prot as u64, flags as u64, !0u64, 0) };
    if r < 0 && r > -4096 { None } else { Some(r as usize) }
}

/// Change protection of `[addr, addr+len)`; returns 0 on success.
pub fn mem_protect(addr: usize, len: usize, prot: i32) -> i32 {
    let r = unsafe { syscall6(SYS_mprotect, addr as u64, len as u64, prot as u64, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}

/// Unmap `[addr, addr+len)`; returns 0 on success.
pub fn mem_unmap(addr: usize, len: usize) -> i32 {
    let r = unsafe { syscall6(SYS_munmap, addr as u64, len as u64, 0, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}

/// madvise on `[addr, addr+len)`.
pub fn mem_advise(addr: usize, len: usize, adv: i32) -> i64 {
    unsafe { syscall6(SYS_madvise, addr as u64, len as u64, adv as u64, 0, 0, 0) }
}

pub fn page_size() -> usize { 4096 }

/// Parse `/proc/self/maps` for the mapping containing `addr`; returns
/// `(start, end, prot)` where prot is PROT_READ|WRITE|EXEC bits.
pub fn mem_lookup(addr: usize) -> Option<(usize, usize, i32)> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let mut it = line.split_whitespace();
        let range = it.next()?;
        let perms = it.next()?;
        let (a, b) = range.split_once('-')?;
        let a = usize::from_str_radix(a, 16).ok()?;
        let b = usize::from_str_radix(b, 16).ok()?;
        if addr >= a && addr < b {
            let mut p = 0;
            if perms.starts_with('r') { p |= PROT_READ; }
            if perms.starts_with("rw") { p |= PROT_WRITE; }
            if perms.as_bytes().get(2) == Some(&b'x') { p |= PROT_EXEC; }
            return Some((a, b, p));
        }
    }
    None
}

// ---- files -----------------------------------------------------------------

const O_RDONLY: i32 = 0;
const O_WRONLY: i32 = 1;
const O_RDWR: i32 = 2;
const O_CREAT: i32 = 0o100;
const O_EXCL: i32 = 0o200;
const O_TRUNC: i32 = 0o1000;
const O_APPEND: i32 = 0o2000;

#[derive(Clone, Copy, Debug, Default)]
pub struct OpenFlags {
    pub read: bool,
    pub write: bool,
    pub create: bool,
    pub truncate: bool,
    pub append: bool,
    pub exclusive: bool,
}

impl OpenFlags {
    fn bits(self) -> i32 {
        let mut b = if self.read && self.write { O_RDWR } else if self.write { O_WRONLY } else { O_RDONLY };
        if self.create { b |= O_CREAT; }
        if self.exclusive { b |= O_EXCL; }
        if self.truncate { b |= O_TRUNC; }
        if self.append { b |= O_APPEND; }
        b
    }
}

/// open(2).  Returns the host fd or the negated errno as `Err(e)`.
pub fn file_open(path: &str, f: OpenFlags, mode: u32) -> Result<i32, i32> {
    let mut c = path.as_bytes().to_vec();
    c.push(0);
    let r = unsafe { syscall6(SYS_open, c.as_ptr() as u64, f.bits() as u64, mode as u64, 0, 0, 0) };
    if r < 0 { let e = neg(r) as i32; set_last_errno(e); Err(e) } else { Ok(r as i32) }
}

pub fn file_read(fd: i32, buf: &mut [u8]) -> isize {
    let r = unsafe { syscall6(SYS_read, fd as u64, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { r as isize }
}

pub fn file_write(fd: i32, buf: &[u8]) -> isize {
    let r = unsafe { syscall6(SYS_write, fd as u64, buf.as_ptr() as u64, buf.len() as u64, 0, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { r as isize }
}

pub fn file_close(fd: i32) -> i32 {
    let r = unsafe { syscall6(SYS_close, fd as u64, 0, 0, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}

pub const SEEK_SET: i32 = 0;
pub const SEEK_CUR: i32 = 1;
pub const SEEK_END: i32 = 2;

/// lseek(2); returns new offset or -1.
pub fn file_seek(fd: i32, off: i64, whence: i32) -> i64 {
    let r = unsafe { syscall6(SYS_lseek, fd as u64, off as u64, whence as u64, 0, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { r }
}

pub fn file_dup(fd: i32) -> Option<i32> {
    let r = unsafe { syscall6(SYS_dup, fd as u64, 0, 0, 0, 0, 0) };
    if r < 0 { None } else { Some(r as i32) }
}

pub fn file_unlink(path: &str) -> i32 {
    let mut c = path.as_bytes().to_vec();
    c.push(0);
    let r = unsafe { syscall6(SYS_unlink, c.as_ptr() as u64, 0, 0, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}

pub fn dir_mkdir(path: &str, mode: u32) -> i32 {
    let mut c = path.as_bytes().to_vec();
    c.push(0);
    let r = unsafe { syscall6(SYS_mkdir, c.as_ptr() as u64, mode as u64, 0, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}

/// st_size / st_mode from fstat(2).  Returns `(size, is_dir)`.
pub fn file_stat(fd: i32) -> Option<(u64, bool)> {
    let mut st = [0u8; 144];
    let r = unsafe { syscall6(SYS_fstat, fd as u64, st.as_mut_ptr() as u64, 0, 0, 0, 0) };
    if r < 0 { return None; }
    // Linux x86_64 struct stat: st_mode@24 (u32), st_size@48 (i64).
    let mode = u32::from_le_bytes([st[24], st[25], st[26], st[27]]);
    let size = i64::from_le_bytes([st[48], st[49], st[50], st[51], st[52], st[53], st[54], st[55]]);
    Some((size.max(0) as u64, (mode & 0o170000) == 0o040000))
}

/// Last raw errno from a failing syscall helper call.  This is a host-level
/// value; Win32 `GetLastError` lives above this crate.
pub fn last_errno() -> i32 { std::io::Error::last_os_error().raw_os_error().unwrap_or(0) }

/// Last errno recorded by a raw-syscall helper (thread-local).  Raw `syscall`
/// does not set libc's errno, so helpers store the negated return value here.
thread_local! {
    static LAST_ERRNO: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}
pub fn set_last_errno(e: i32) { LAST_ERRNO.with(|c| c.set(e)); }
pub fn take_last_errno() -> i32 { LAST_ERRNO.with(|c| c.replace(0)) }

// ---- console ---------------------------------------------------------------

/// UCRT fd conventions: 0=stdin, 1=stdout, 2=stderr.
pub fn console_read(fd: i32, buf: &mut [u8]) -> isize { file_read(fd, buf) }
pub fn console_write(fd: i32, buf: &[u8]) -> isize { file_write(fd, buf) }

// ---- time ------------------------------------------------------------------

/// Wall clock nanoseconds since the Unix epoch.
pub fn clock_realtime_ns() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0)
}

/// Performance counter (microseconds since the epoch; Win32 converts).
pub fn clock_monotonic_us() -> i64 { clock_realtime_ns() / 1000 }

pub fn sleep_ms(ms: u64) { std::thread::sleep(std::time::Duration::from_millis(ms.min(60_000))); }

// ---- process / thread ------------------------------------------------------

pub fn process_id() -> u32 { unsafe { syscall6(SYS_getpid, 0, 0, 0, 0, 0, 0) as u32 } }
pub fn thread_yield() { std::thread::yield_now(); }

pub fn exit_now(code: i32) -> ! {
    unsafe { syscall6(SYS_exit, code as u64, 0, 0, 0, 0, 0); }
    loop {}
}

/// Opaque handle to a host memory mapping (used by the loader's `Host`).
pub type HostFn = *mut c_void;

// ---- additional DS/process primitives used by kernel32/msvcrt -------------

/// truncate(2) to `len` bytes.
pub fn file_truncate(fd: i32, len: i64) -> i32 {
    let r = unsafe { syscall6(77 /* ftruncate */, fd as u64, len as u64, 0, 0, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { 0 }
}

/// fsync(2).
pub fn file_sync(fd: i32) -> i32 {
    let r = unsafe { syscall6(74 /* fsync */, fd as u64, 0, 0, 0, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { 0 }
}

/// posix_fadvise(2) style hint used by FlushFileBuffers / Folder enumeration;
/// no-op on the Linux path.
pub fn file_advise(_fd: i32, _offset: i64, _len: i64, _advice: i32) -> i32 { 0 }

/// Thread id (gettid) and per-thread CPU hint (sched_getcpu).
pub fn thread_id() -> u32 {
    let r = unsafe { syscall6(186 /* gettid */, 0, 0, 0, 0, 0, 0) };
    r as u32
}
pub fn cpu_index() -> i32 {
    let r = unsafe { syscall6(309 /* getcpu */, 0, 0, 0, 0, 0, 0) };
    r as i32
}

/// Spawn a host process running `exe` with `args` and redirected stdio fds
/// (None = inherit).  Returns the child pid.
pub fn process_spawn(exe: &str, args: &[String], stdin: Option<i32>, stdout: Option<i32>, stderr: Option<i32>, cwd: Option<&str>, env: &[(String, String)]) -> Result<u32, i32> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    for a in args { cmd.arg(a); }
    if let Some(d) = cwd { cmd.current_dir(d); }
    if !env.is_empty() { cmd.env_clear(); for (k, v) in env { cmd.env(k, v); } }
    unsafe {
        use std::os::unix::io::FromRawFd;
        if let Some(fd) = stdin { cmd.stdin(Stdio::from_raw_fd(dup_fd_owned(fd)?)); }
        if let Some(fd) = stdout { cmd.stdout(Stdio::from_raw_fd(dup_fd_owned(fd)?)); }
        if let Some(fd) = stderr { cmd.stderr(Stdio::from_raw_fd(dup_fd_owned(fd)?)); }
    }
    match cmd.spawn() {
        Ok(c) => { let pid = c.id(); core::mem::forget(c); Ok(pid) }
        Err(e) => Err(e.raw_os_error().unwrap_or(2)),
    }
}
unsafe fn dup_fd_owned(fd: i32) -> Result<i32, i32> {
    // `Stdio::from_raw_fd` takes ownership of `fd`; duplicate it first so the
    // caller's handle stays valid.
    let r = syscall6(SYS_dup, fd as u64, 0, 0, 0, 0, 0);
    if r < 0 { Err(neg(r) as i32) } else { Ok(r as i32) }
}

// ---- path/fs helpers (host paths, no Windows semantics) --------------------

pub fn fs_is_dir(path: &str) -> Option<bool> { std::fs::metadata(path).ok().map(|m| m.is_dir()) }
pub fn fs_len(path: &str) -> Option<u64> { std::fs::metadata(path).ok().map(|m| m.len()) }
pub fn fs_rename(from: &str, to: &str) -> i32 {
    match std::fs::rename(from, to) { Ok(_) => 0, Err(e) => { set_last_errno(e.raw_os_error().unwrap_or(2)); -1 } }
}
pub fn fs_remove_file(path: &str) -> i32 {
    match std::fs::remove_file(path) { Ok(_) => 0, Err(e) => { set_last_errno(e.raw_os_error().unwrap_or(2)); -1 } }
}
pub fn fs_remove_dir(path: &str) -> i32 {
    match std::fs::remove_dir(path) { Ok(_) => 0, Err(e) => { set_last_errno(e.raw_os_error().unwrap_or(2)); -1 } }
}
pub fn fs_create_dir(path: &str) -> i32 {
    match std::fs::create_dir(path) { Ok(_) => 0, Err(e) => { set_last_errno(e.raw_os_error().unwrap_or(2)); -1 } }
}
pub fn fs_create_dir_all(path: &str) -> i32 {
    match std::fs::create_dir_all(path) { Ok(_) => 0, Err(e) => { set_last_errno(e.raw_os_error().unwrap_or(2)); -1 } }
}
pub fn fs_copy(from: &str, to: &str) -> i32 {
    match std::fs::copy(from, to) { Ok(_) => 0, Err(e) => { set_last_errno(e.raw_os_error().unwrap_or(2)); -1 } }
}
pub fn fs_canonicalize(path: &str) -> Option<String> { std::fs::canonicalize(path).ok().map(|p| p.to_string_lossy().into_owned()) }
pub fn fs_read_link(path: &str) -> Option<String> { std::fs::read_link(path).ok().map(|p| p.to_string_lossy().into_owned()) }
/// List directory entries: (name, is_dir, size).
pub fn fs_read_dir(path: &str) -> Option<Vec<(String, bool, u64)>> {
    let rd = std::fs::read_dir(path).ok()?;
    let mut out = Vec::new();
    for e in rd.flatten() {
        let m = e.metadata().ok();
        out.push((e.file_name().to_string_lossy().into_owned(), m.as_ref().map(|m| m.is_dir()).unwrap_or(false), m.map(|m| m.len()).unwrap_or(0)));
    }
    Some(out)
}

// ---- std re-export modules: the portable "host API" -------------------------
//
// Code outside this crate uses these modules instead of `std::fs` /
// `std::process` / `std::thread` / `std::time` / `std::net`, so the host-OS
// coupling stays inside `windulator-sys` and can be swapped for a microkernel
// backend (Frames/endpoints/TCBs) without touching Win32 logic.

pub mod fs {
    pub use std::fs::{
        canonicalize, copy, create_dir, create_dir_all, hard_link, metadata, read, read_dir,
        read_link, read_to_string, remove_dir, remove_dir_all, remove_file, rename, write,
        File, Metadata, OpenOptions,
    };
    pub use std::io::{Error, ErrorKind, Read, Seek, SeekFrom, Write};
}

pub mod process {
    pub use std::process::{abort, id, exit, Child, Command, ExitStatus, Stdio};
}

pub mod thread {
    pub use std::thread::{sleep, spawn, yield_now};
}

pub mod time {
    pub use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
}

pub mod net {
    pub use std::net::*;
}

// ---- raw I/O + signals (used by threads.rs, kernel32 file/pipe paths) -----

/// pread(2): read `buf.len()` bytes at `off` without moving the fd offset.
pub fn file_pread(fd: i32, buf: &mut [u8], off: i64) -> isize {
    let r = unsafe { syscall6(17 /* pread64 */, fd as u64, buf.as_mut_ptr() as u64, buf.len() as u64, off as u64, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { r as isize }
}
/// pwrite(2).
pub fn file_pwrite(fd: i32, buf: &[u8], off: i64) -> isize {
    let r = unsafe { syscall6(18 /* pwrite64 */, fd as u64, buf.as_ptr() as u64, buf.len() as u64, off as u64, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { r as isize }
}

pub use std::ffi::c_void as CVoid;

/// Raw syscall escape hatch for host-specific blocks (signals/futex/threads).
/// Kept here so the asm stays in `crates/sys`.
pub fn raw_syscall(n: i64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64) -> i64 {
    unsafe { syscall6(n, a1, a2, a3, a4, a5, a6) }
}

/// Install a SA_SIGINFO signal handler (Linux).  Uses the libc wrapper so the
/// kernel gets a valid SA_RESTORER trampoline (raw rt_sigaction without a
/// restorer breaks signal return on x86_64).
pub fn signal_install(sig: i32, handler: extern "C" fn(i32, *const u8, *mut u8)) -> i32 {
    extern "C" {
        fn sigaction(sig: i32, act: *const u8, old: *mut u8) -> i32;
    }
    #[repr(C)]
    struct SigAction { handler: usize, mask: [u64; 16], flags: i32, _pad: i32, restorer: usize }
    let act = SigAction { handler: handler as usize, mask: [0; 16], flags: 4 /* SA_SIGINFO */ | 0x1000_0000 /* SA_RESTART */, _pad: 0, restorer: 0 };
    let r = unsafe { sigaction(sig, &act as *const _ as *const u8, core::ptr::null_mut()) };
    if r != 0 { set_last_errno(-r); -1 } else { 0 }
}
/// Send a signal to a thread in the current process (tgkill).
pub fn thread_kill(tid: u32, sig: i32) -> i32 {
    let pid = process_id();
    let r = unsafe { syscall6(234 /* tgkill */, pid as u64, tid as u64, sig as u64, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}
/// futex wait/wake (uaddr, op, val, timeout-ns pointer or 0).
pub fn futex(uaddr: &std::sync::atomic::AtomicU32, op: i32, val: u32, timeout: u64) -> i64 {
    unsafe { syscall6(202, uaddr as *const _ as u64, op as u64, val as u64, timeout, 0, 0) }
}
pub const FUTEX_WAIT: i32 = 0;
pub const FUTEX_WAKE: i32 = 1;

/// Unwinder accessors (libgcc): IP, CFA, general register `idx`, backtrace.
pub use std::ffi::c_void as UnwindVoid;
pub fn unwind_backtrace(f: extern "C" fn(*mut c_void, *mut c_void) -> i32, arg: *mut c_void) -> i32 {
    extern "C" { fn _Unwind_Backtrace(trace: extern "C" fn(*mut c_void, *mut c_void) -> i32, arg: *mut c_void) -> i32; }
    unsafe { _Unwind_Backtrace(f, arg) }
}
pub fn unwind_ip(ctx: *mut c_void) -> usize { extern "C" { fn _Unwind_GetIP(ctx: *mut c_void) -> usize; } unsafe { _Unwind_GetIP(ctx) } }
pub fn unwind_cfa(ctx: *mut c_void) -> usize { extern "C" { fn _Unwind_GetCFA(ctx: *mut c_void) -> usize; } unsafe { _Unwind_GetCFA(ctx) } }
pub fn unwind_gr(ctx: *mut c_void, idx: i32) -> usize { extern "C" { fn _Unwind_GetGR(ctx: *mut c_void, idx: i32) -> usize; } unsafe { _Unwind_GetGR(ctx, idx) } }

// ---- libc surface (the rest of the host-OS boundary) ------------------------
//
// Bindings to the C runtime the host provides (Linux glibc).  On a microkernel
// backend these are supplied by the runtime library (easyrt) instead.  No
// crate other than `windulator-sys` may declare `extern "C"` host bindings.
pub mod libc {
    pub use std::ffi::{c_char, c_int, c_long, c_void};
    #[allow(dead_code)]
    pub type size_t = usize;
    pub type ssize_t = isize;
    pub type off_t = i64;
    pub type pid_t = i32;
    pub type mode_t = u32;

    extern "C" {
        pub fn read(fd: i32, buf: *mut u8, n: usize) -> isize;
        pub fn write(fd: i32, buf: *const u8, n: usize) -> isize;
        pub fn pread(fd: i32, buf: *mut u8, n: usize, off: i64) -> isize;
        pub fn pwrite(fd: i32, buf: *const u8, n: usize, off: i64) -> isize;
        pub fn lseek(fd: i32, off: i64, whence: i32) -> i64;
        pub fn close(fd: i32) -> i32;
        pub fn dup(fd: i32) -> i32;
        pub fn dup2(from: i32, to: i32) -> i32;
        pub fn pipe(fds: *mut i32) -> i32;
        pub fn fstat(fd: i32, buf: *mut u8) -> i32;
        pub fn ftruncate(fd: i32, len: i64) -> i32;
        pub fn fsync(fd: i32) -> i32;
        pub fn futimens(fd: i32, times: *const u64) -> i32;
        pub fn fcntl(fd: i32, cmd: i32, ...) -> i32;
        pub fn ioctl(fd: i32, req: u64, ...) -> i32;
        pub fn isatty(fd: i32) -> i32;
        pub fn statvfs(path: *const i8, buf: *mut u8) -> i32;
        pub fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
        pub fn munmap(addr: *mut u8, len: usize) -> i32;
        pub fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
        pub fn malloc(n: usize) -> *mut u8;
        pub fn free(p: *mut u8);
        pub fn gettid() -> i32;
        pub fn sched_getcpu() -> i32;
        pub fn sysconf(name: i32) -> i64;
        pub fn poll(fds: *mut core::ffi::c_void, n: u64, timeout: i32) -> i32;
        pub fn dlopen(filename: *const i8, flag: i32) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const i8) -> *mut c_void;
        pub fn syscall(n: i64, ...) -> i64;
        pub fn pthread_self() -> usize;
        pub fn pthread_getattr_np(thread: usize, attr: *mut u8) -> i32;
        pub fn pthread_attr_getstack(attr: *const u8, stackaddr: *mut *mut u8, stacksize: *mut usize) -> i32;
        pub fn pthread_attr_destroy(attr: *mut u8) -> i32;
        pub fn pthread_exit(ret: *mut c_void) -> !;
        pub fn atexit(func: extern "C" fn()) -> i32;
        pub fn mbsrtowcs(dst: *mut u16, src: *mut *const i8, len: usize, ps: *mut u8) -> usize;
        pub fn _exit(code: i32) -> !;
        pub fn accept(fd: i32, addr: *mut u8, len: *mut u32) -> i32 ;
        pub fn acosh(x: f64) -> f64 ;
        pub fn asinh(x: f64) -> f64 ;
        pub fn atanh(x: f64) -> f64 ;
        pub fn atoi(s: *const u8) -> i32 ;
        pub fn bind(fd: i32, addr: *const u8, len: u32) -> i32 ;
        pub fn calloc(n: usize, sz: usize) -> *mut u8 ;
        pub fn connect(fd: i32, addr: *const u8, len: u32) -> i32 ;
        pub fn copysign(x: f64, y: f64) -> f64 ;
        pub fn cosh(x: f64) -> f64 ;
        pub fn erf(x: f64) -> f64 ;
        pub fn erfc(x: f64) -> f64 ;
        pub fn exp2(x: f64) -> f64 ;
        pub fn expm1(x: f64) -> f64 ;
        pub fn fdim(x: f64, y: f64) -> f64 ;
        pub fn fma(x: f64, y: f64, z: f64) -> f64 ;
        pub fn fmax(x: f64, y: f64) -> f64 ;
        pub fn fmin(x: f64, y: f64) -> f64 ;
        pub fn frexp(x: f64, e: *mut i32) -> f64 ;
        pub fn getpeername(fd: i32, addr: *mut u8, len: *mut u32) -> i32 ;
        pub fn getsockname(fd: i32, addr: *mut u8, len: *mut u32) -> i32 ;
        pub fn getsockopt(fd: i32, level: i32, name: i32, val: *mut c_void, len: *mut u32) -> i32 ;
        pub fn hypot(x: f64, y: f64) -> f64 ;
        pub fn ldexp(x: f64, e: i32) -> f64 ;
        pub fn listen(fd: i32, backlog: i32) -> i32 ;
        pub fn log10(x: f64) -> f64 ;
        pub fn log1p(x: f64) -> f64 ;
        pub fn log2(x: f64) -> f64 ;
        pub fn logb(x: f64) -> f64 ;
        pub fn modf(x: f64, i: *mut f64) -> f64 ;
        pub fn nearbyint(x: f64) -> f64 ;
        pub fn nextafter(x: f64, y: f64) -> f64 ;
        pub fn realloc(p: *mut u8, n: usize) -> *mut u8 ;
        pub fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize ;
        pub fn recvfrom(fd: i32, buf: *mut u8, len: usize, flags: i32, addr: *mut u8, alen: *mut u32) -> isize ;
        pub fn remainder(x: f64, y: f64) -> f64 ;
        pub fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize ;
        pub fn sendto(fd: i32, buf: *const u8, len: usize, flags: i32, addr: *const u8, alen: u32) -> isize ;
        pub fn setsockopt(fd: i32, level: i32, name: i32, val: *const c_void, len: u32) -> i32 ;
        pub fn shutdown(fd: i32, how: i32) -> i32 ;
        pub fn sinh(x: f64) -> f64 ;
        pub fn socket(domain: i32, ty: i32, proto: i32) -> i32 ;
        pub fn tanh(x: f64) -> f64 ;
        pub fn tgamma(x: f64) -> f64 ;
        pub fn getenv(name: *const u8) -> *const u8;
        pub fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        pub fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        pub fn memset(d: *mut u8, c: i32, n: usize) -> *mut u8;
        pub fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32;
        pub fn strlen(s: *const u8) -> usize;
        pub fn strcmp(a: *const u8, b: *const u8) -> i32;
        pub fn strncmp(a: *const u8, b: *const u8, n: usize) -> i32;
        pub fn strcpy(d: *mut u8, s: *const u8) -> *mut u8;
        pub fn strncpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        pub fn strchr(s: *const u8, c: i32) -> *const u8;
        pub fn strrchr(s: *const u8, c: i32) -> *const u8;
        pub fn strstr(a: *const u8, b: *const u8) -> *const u8;
        pub fn strcat(d: *mut u8, s: *const u8) -> *mut u8;
        pub fn strncat(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        pub fn strtol(s: *const u8, e: *mut *mut u8, b: i32) -> i64;
        pub fn strtoul(s: *const u8, e: *mut *mut u8, b: i32) -> u64;
        pub fn strtod(s: *const u8, e: *mut *mut u8) -> f64;
        pub fn floor(x: f64) -> f64;
        pub fn ceil(x: f64) -> f64;
        pub fn sqrt(x: f64) -> f64;
        pub fn cbrt(x: f64) -> f64;
        pub fn trunc(x: f64) -> f64;
        pub fn round(x: f64) -> f64;
        pub fn pow(x: f64, y: f64) -> f64;
        pub fn exp(x: f64) -> f64;
        pub fn log(x: f64) -> f64;
        pub fn sin(x: f64) -> f64;
        pub fn cos(x: f64) -> f64;
        pub fn tan(x: f64) -> f64;
        pub fn asin(x: f64) -> f64;
        pub fn acos(x: f64) -> f64;
        pub fn atan(x: f64) -> f64;
        pub fn atan2(y: f64, x: f64) -> f64;
        pub fn fabs(x: f64) -> f64;
        pub fn fmod(x: f64, y: f64) -> f64;
    }
    pub use super::{syscall6, FUTEX_WAIT, FUTEX_WAKE};
}
