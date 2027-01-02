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

pub mod codec;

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

/// Read `/proc/self/maps` (host-OS boundary: only crates/sys may touch /proc).
pub fn proc_maps() -> Option<String> {
    std::fs::read_to_string("/proc/self/maps").ok()
}
/// True if [addr, addr+len) is fully covered by a readable (and, if `write`,
/// writable) mapping.  Used by ReadProcessMemory/WriteProcessMemory and the
/// SEH diagnostics instead of blind pointer dereferences.
pub fn mem_range_ok(addr: usize, len: usize, write: bool) -> bool {
    if addr < 0x10000 || len == 0 { return false; }
    let end = match addr.checked_add(len) { Some(e) => e, None => return false };
    if end > 0x0000_7fff_ffff_ffff { return false; }
    let Some(maps) = proc_maps() else { return false; };
    for line in maps.lines() {
        let mut it = line.split_whitespace();
        let (Some(range), Some(perms)) = (it.next(), it.next()) else { continue };
        let pb = perms.as_bytes();
        if pb.is_empty() || pb[0] != b'r' { continue; }
        if write && (pb.len() < 2 || pb[1] != b'w') { continue; }
        let mut ri = range.split('-');
        let (Some(a), Some(b)) = (ri.next(), ri.next()) else { continue };
        if let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) {
            if addr >= a && end <= b { return true; }
        }
    }
    false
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
/// Copy file contents (host-side implementation over the fd layer, so the
/// portable code does not need std::fs::copy).
pub fn fs_copy(from: &str, to: &str) -> i32 {
    let src = match file_open(from, OpenFlags { read: true, ..Default::default() }, 0) { Ok(f) => f, Err(e) => { set_last_errno(e); return -1; } };
    let dst = match file_open(to, OpenFlags { write: true, create: true, truncate: true, ..Default::default() }, 0o644) { Ok(f) => f, Err(e) => { file_close(src); set_last_errno(e); return -1; } };
    let mut buf = [0u8; 65536];
    let mut rc = 0;
    loop {
        let n = file_read(src, &mut buf);
        if n < 0 { rc = -1; break; }
        if n == 0 { break; }
        let mut off = 0usize;
        while off < n as usize {
            let w = file_write(dst, &buf[off..n as usize]);
            if w <= 0 { rc = -1; break; }
            off += w as usize;
        }
        if rc < 0 { break; }
    }
    file_close(src); file_close(dst);
    rc
}

pub fn fs_copy_old(_from: &str, _to: &str) -> i32 { 0 }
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
    /// Stdio backed by an owned host fd (dup'd; the caller keeps its handle).
    pub fn stdio_from_fd(fd: i32) -> Option<Stdio> {
        use std::os::unix::io::FromRawFd;
        let d = unsafe { super::libc::dup(fd) };
        if d < 0 { None } else { Some(unsafe { Stdio::from_raw_fd(d) }) }
    }
}

pub mod thread {
    pub use std::thread::{available_parallelism, current, sleep, spawn, yield_now, ThreadId};
    /// P6.1: spawn a thread with an explicit stack size (Win64 threads default
    /// to 8 MiB in windulator; MSBuild's scheduler needs the room).
    pub fn spawn_sized(stack_size: usize, f: impl FnOnce() + Send + 'static) -> std::io::Result<std::thread::JoinHandle<()>> {
        std::thread::Builder::new().stack_size(stack_size).spawn(f)
    }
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
        pub fn dlerror() -> *const i8;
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

// ---- minimal handle-based file layer (replaces std::fs::File) ---------------
//
// HostFile is a plain fd wrapper built on the raw syscall helpers above, so
// the portable Win32 code never depends on std::fs::File.  A microkernel
// backend can swap the fd for a channel endpoint without touching callers.

/// A host file descriptor with Read/Write/Seek (same shape as std::fs::File).
#[derive(Debug)]
pub struct HostFile { fd: i32 }
impl HostFile {
    pub fn open(path: &str) -> Result<HostFile, i32> {
        let fd = file_open(path, OpenFlags { read: true, ..Default::default() }, 0)?;
        Ok(HostFile { fd })
    }
    pub fn create(path: &str) -> Result<HostFile, i32> {
        let fd = file_open(path, OpenFlags { write: true, create: true, truncate: true, ..Default::default() }, 0o644)?;
        Ok(HostFile { fd })
    }
    pub fn fd(&self) -> i32 { self.fd }
    pub fn into_raw_fd(self) -> i32 { let fd = self.fd; core::mem::forget(self); fd }
    /// SAFETY: `fd` must be a valid open host fd; ownership is transferred.
    pub unsafe fn from_raw_fd(fd: i32) -> HostFile { HostFile { fd } }
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize, i32> {
        let n = file_read(self.fd, buf);
        if n < 0 { Err(take_last_errno().max(1)) } else { Ok(n as usize) }
    }
    pub fn read_at(&mut self, buf: &mut [u8], off: i64) -> Result<usize, i32> {
        let n = file_pread(self.fd, buf, off);
        if n < 0 { Err(take_last_errno().max(1)) } else { Ok(n as usize) }
    }
    pub fn write(&mut self, buf: &[u8]) -> Result<usize, i32> {
        let n = file_write(self.fd, buf);
        if n < 0 { Err(take_last_errno().max(1)) } else { Ok(n as usize) }
    }
    pub fn write_at(&mut self, buf: &[u8], off: i64) -> Result<usize, i32> {
        let n = file_pwrite(self.fd, buf, off);
        if n < 0 { Err(take_last_errno().max(1)) } else { Ok(n as usize) }
    }
    pub fn seek_to(&mut self, off: i64, whence: i32) -> Result<i64, i32> {
        let r = file_seek(self.fd, off, whence);
        if r < 0 { Err(take_last_errno().max(1)) } else { Ok(r) }
    }
    pub fn sync_all(&mut self) -> Result<(), i32> {
        if file_sync(self.fd) < 0 { Err(take_last_errno().max(1)) } else { Ok(()) }
    }
    pub fn set_len(&mut self, len: u64) -> Result<(), i32> {
        if file_truncate(self.fd, len as i64) < 0 { Err(take_last_errno().max(1)) } else { Ok(()) }
    }
}
impl Drop for HostFile {
    fn drop(&mut self) { let _ = file_close(self.fd); }
}
impl std::io::Read for HostFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        HostFile::read(self, buf).map_err(|e| std::io::Error::from_raw_os_error(e))
    }
}
impl std::io::Write for HostFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        HostFile::write(self, buf).map_err(|e| std::io::Error::from_raw_os_error(e))
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
impl std::io::Seek for HostFile {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        use std::io::SeekFrom;
        let (off, whence) = match pos {
            SeekFrom::Start(n) => (n as i64, SEEK_SET),
            SeekFrom::Current(n) => (n, SEEK_CUR),
            SeekFrom::End(n) => (n, SEEK_END),
        };
        HostFile::seek_to(self, off, whence).map(|v| v as u64).map_err(|e| std::io::Error::from_raw_os_error(e))
    }
}

/// File metadata (pure host stat): permissions bits, type, size, mtime.
#[derive(Clone, Copy, Debug)]
pub struct Meta { pub len: u64, pub is_dir: bool, pub readonly: bool, pub mode: u32, pub mtime: i64, pub atime: i64, pub ctime: i64, pub dev: u64, pub ino: u64, pub nlink: u32, pub uid: u32, pub gid: u32, pub rdev: u64 }
impl Meta {
    pub fn is_file(&self) -> bool { !self.is_dir }
    pub fn is_symlink(&self) -> bool { (self.mode & 0o170000) == 0o120000 }
    pub fn dev(&self) -> u64 { self.dev }
    pub fn ino(&self) -> u64 { self.ino }
    pub fn nlink(&self) -> u64 { self.nlink as u64 }
    pub fn uid(&self) -> u32 { self.uid }
    pub fn gid(&self) -> u32 { self.gid }
    pub fn rdev(&self) -> u64 { self.rdev }
    pub fn size(&self) -> u64 { self.len }
    pub fn is_dir(&self) -> bool { self.is_dir }
    pub fn len(&self) -> u64 { self.len }
    pub fn permissions(&self) -> Perm { Perm { mode: self.mode } }
    pub fn modified(&self) -> std::io::Result<std::time::SystemTime> { Ok(std::time::UNIX_EPOCH + std::time::Duration::from_secs(self.mtime.max(0) as u64)) }
    pub fn accessed(&self) -> std::io::Result<std::time::SystemTime> { Ok(std::time::UNIX_EPOCH + std::time::Duration::from_secs(self.atime.max(0) as u64)) }
    pub fn created(&self) -> std::io::Result<std::time::SystemTime> { Ok(std::time::UNIX_EPOCH + std::time::Duration::from_secs(self.ctime.max(0) as u64)) }
}
#[derive(Clone, Copy, Debug)]
pub struct Perm { pub mode: u32 }
impl Perm {
    pub fn readonly(&self) -> bool { self.mode & 0o200 == 0 }
    pub fn set_readonly(&mut self, ro: bool) { if ro { self.mode &= !0o222; } else { self.mode |= 0o200; } }
}
fn stat_meta(st: &[u8; 144]) -> Meta {
    let u32_at = |o: usize| u32::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3]]);
    let i64_at = |o: usize| i64::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3], st[o+4], st[o+5], st[o+6], st[o+7]]);
    let mode = u32_at(24);
    let len = i64_at(48).max(0) as u64;
    let is_dir = (mode & 0o170000) == 0o040000;
    let u64_at = |o: usize| u64::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3], st[o+4], st[o+5], st[o+6], st[o+7]]);
    Meta { len, is_dir, readonly: mode & 0o200 == 0, mode, mtime: i64_at(88), atime: i64_at(72), ctime: i64_at(80),
           dev: u64_at(0), ino: u64_at(8), nlink: u64_at(16) as u32, uid: u32_at(28), gid: u32_at(32), rdev: u64_at(40) }
}
/// stat(2) via open+fstat; follows symlinks.
pub fn stat(path: &str) -> Option<Meta> {
    let fd = file_open(path, OpenFlags { read: true, ..Default::default() }, 0).ok()?;
    let mut st = [0u8; 144];
    let r = unsafe { syscall6(SYS_fstat, fd as u64, st.as_mut_ptr() as u64, 0, 0, 0, 0) };
    let _ = file_close(fd);
    if r < 0 { return None; }
    Some(stat_meta(&st))
}
/// Full stat(2) info for an open fd (matches the Linux struct stat fields the
/// C runtime exposes in _stat64).
#[derive(Clone, Copy, Debug, Default)]
pub struct StatInfo { pub dev: u64, pub ino: u64, pub nlink: u32, pub uid: u32, pub gid: u32, pub rdev: u64, pub len: u64, pub mtime: i64, pub atime: i64, pub ctime: i64, pub mode: u32 }
pub fn stat_fd(fd: i32) -> Option<StatInfo> {
    let mut st = [0u8; 144];
    let r = unsafe { syscall6(SYS_fstat, fd as u64, st.as_mut_ptr() as u64, 0, 0, 0, 0) };
    if r < 0 { return None; }
    let u64_at = |o: usize| u64::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3], st[o+4], st[o+5], st[o+6], st[o+7]]);
    let u32_at = |o: usize| u32::from_le_bytes([st[o], st[o+1], st[o+2], st[o+3]]);
    Some(StatInfo {
        dev: u64_at(0), ino: u64_at(8), nlink: u64_at(16) as u32, uid: u32_at(28), gid: u32_at(32),
        rdev: u64_at(40), len: u64_at(48), atime: u64_at(72) as i64, mtime: u64_at(88) as i64, ctime: u64_at(80) as i64,
        mode: u32_at(24),
    })
}
/// chmod(2) on a path.
pub fn set_mode(path: &str, mode: u32) -> i32 {
    let mut c = path.as_bytes().to_vec(); c.push(0);
    let r = unsafe { syscall6(90 /* chmod */, c.as_ptr() as u64, mode as u64, 0, 0, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { 0 }
}

// ---- fs conveniences built on the fd layer --------------------------------

pub fn fs_read_to_string(path: &str) -> Result<String, i32> {
    let fd = file_open(path, OpenFlags { read: true, ..Default::default() }, 0)?;
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file_read(fd, &mut buf);
        if n < 0 { let e = take_last_errno(); file_close(fd); return Err(e.max(1)); }
        if n == 0 { break; }
        out.extend_from_slice(&buf[..n as usize]);
        if out.len() > 64 * 1024 * 1024 { break; }
    }
    file_close(fd);
    String::from_utf8(out).map_err(|_| 22)
}
pub fn fs_write(path: &str, data: &[u8]) -> Result<(), i32> {
    let fd = file_open(path, OpenFlags { write: true, create: true, truncate: true, ..Default::default() }, 0o644)?;
    let mut off = 0usize;
    while off < data.len() {
        let n = file_write(fd, &data[off..]);
        if n <= 0 { let e = take_last_errno(); file_close(fd); return Err(e.max(1)); }
        off += n as usize;
    }
    file_close(fd);
    Ok(())
}

// ---- remaining host helpers used by Win32 layers ----------------------------

/// Write to process stdout (1) or stderr (2), flushing is the OS's job on fd writes.
pub fn stdio_write(fd: i32, data: &[u8]) -> bool {
    let mut off = 0usize;
    while off < data.len() {
        let n = file_write(if fd == 2 { 2 } else { 1 }, &data[off..]);
        if n <= 0 { return false; }
        off += n as usize;
    }
    true
}
/// Read from process stdin fd 0.
pub fn stdio_read(buf: &mut [u8]) -> isize { file_read(0, buf) }
/// Make a symbolic link `link -> target`.
pub fn fs_symlink(target: &str, link: &str) -> i32 {
    let mut a = target.as_bytes().to_vec(); a.push(0);
    let mut b = link.as_bytes().to_vec(); b.push(0);
    let r = unsafe { syscall6(88 /* symlink */, a.as_ptr() as u64, b.as_ptr() as u64, 0, 0, 0, 0) };
    if r < 0 { set_last_errno(neg(r) as i32); -1 } else { 0 }
}
/// Path of an open fd (readlink /proc/self/fd/N).
pub fn fd_path(fd: i32) -> Option<String> { fs_read_link(&format!("/proc/self/fd/{fd}")) }
/// Host loader symbol lookup (dlopen/dlsym): the microkernel backend replaces
/// this with its package/loader interface.
pub fn host_dlopen(lib: &str) -> Option<usize> {
    let mut c = lib.as_bytes().to_vec(); c.push(0);
    let h = unsafe { libc::dlopen(c.as_ptr() as *const i8, 2) };
    if h.is_null() { None } else { Some(h as usize) }
}
pub fn host_dlsym(handle: usize, sym: &str) -> Option<usize> {
    let mut c = sym.as_bytes().to_vec(); c.push(0);
    let p = unsafe { libc::dlsym(handle as *mut core::ffi::c_void, c.as_ptr() as *const i8) };
    if p.is_null() { None } else { Some(p as usize) }
}
/// dlopen with an explicit flag (RTLD_LAZY=1, RTLD_NOW=2).
pub fn host_dlopen_flags(lib: &str, flag: i32) -> Option<usize> {
    let mut c = lib.as_bytes().to_vec(); c.push(0);
    let h = unsafe { libc::dlopen(c.as_ptr() as *const i8, flag) };
    if h.is_null() { None } else { Some(h as usize) }
}
/// Last dlopen/dlsym error message (for diagnostics).
pub fn host_dlerror() -> Option<String> {
    let e = unsafe { libc::dlerror() };
    if e.is_null() { None } else { Some(unsafe { std::ffi::CStr::from_ptr(e) }.to_string_lossy().into_owned()) }
}
/// Unix-domain socket helpers for named pipes (host sockets live in sys).
/// Create a listening unix socket bound at `path` (stale socket files removed).
pub fn unix_listen(path: &str) -> Option<i32> {
    use std::os::unix::net::UnixListener;
    let _ = std::fs::remove_file(path);
    let l = UnixListener::bind(path).ok()?;
    use std::os::unix::io::IntoRawFd;
    Some(l.into_raw_fd())
}
/// Accept one connection on a listening unix socket fd (blocking).
pub fn unix_accept(lfd: i32) -> Option<i32> {
    use std::os::unix::net::UnixListener;
    use std::os::unix::io::FromRawFd;
    let l = unsafe { UnixListener::from_raw_fd(lfd) };
    let r = l.accept().ok();
    // The listener fd is consumed by the accept call; callers must not close
    // it again (we leak the listener object to avoid double close).
    std::mem::forget(l);
    r.map(|(s, _)| { use std::os::unix::io::IntoRawFd; s.into_raw_fd() })
}
/// Connect to a unix socket at `path`, returning the raw fd.
pub fn unix_connect(path: &str) -> Option<i32> {
    use std::os::unix::net::UnixStream;
    use std::os::unix::io::IntoRawFd;
    UnixStream::connect(path).ok().map(|s| s.into_raw_fd())
}
pub fn unix_close(fd: i32) { unsafe { libc::close(fd); } }

/// Debug helper: describe the unix-socket inode behind `fd` and list every
/// process/fd in /proc that currently holds the same socket inode.
pub fn socket_fd_holders(fd: i32) -> String {
    let link = match std::fs::read_link(format!("/proc/self/fd/{}", fd)) {
        Ok(l) => l.to_string_lossy().into_owned(),
        Err(_) => return format!("fd={} link=?", fd),
    };
    if !link.starts_with("socket:") { return format!("link={}", link); }
    let mut holders = String::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let p = e.path();
            if let Ok(rd2) = std::fs::read_dir(p.join("fd")) {
                for f in rd2.flatten() {
                    if let Ok(t) = std::fs::read_link(f.path()) {
                        if t.to_string_lossy() == link {
                            holders.push_str(&format!(" {}/{}", e.file_name().to_string_lossy(), f.file_name().to_string_lossy()));
                        }
                    }
                }
            }
        }
    }
    format!("ino={} holders=[{}]", link, holders.trim())
}
/// Peer credentials of a connected unix socket (SO_PEERCRED): (pid, uid, gid).
/// On Linux this is the PID of the process that called connect(2).
pub fn unix_peer_pid(fd: i32) -> Option<u32> {
    #[repr(C)]
    struct Ucred { pid: i32, uid: u32, gid: u32 }
    let mut cred = Ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = core::mem::size_of::<Ucred>() as u32;
    // SOL_SOCKET = 1, SO_PEERCRED = 17 on Linux x86_64.
    let r = unsafe { libc::getsockopt(fd, 1, 17, &mut cred as *mut Ucred as *mut core::ffi::c_void, &mut len) };
    if r == 0 && cred.pid > 0 { Some(cred.pid as u32) } else { None }
}
/// Accept with a timeout (milliseconds): polls the listener fd with `poll(2)`
/// then accepts.  Returns the client fd or None.
pub fn unix_accept_timeout(lfd: i32, timeout_ms: i32) -> Option<i32> {
    use std::os::unix::net::UnixListener;
    use std::os::unix::io::FromRawFd;
    #[repr(C)] struct PollFd { fd: i32, events: i16, revents: i16 }
    let mut p = PollFd { fd: lfd, events: 1 /* POLLIN */, revents: 0 };
    let r = unsafe { libc::poll(&mut p as *mut PollFd as *mut c_void, 1, timeout_ms) };
    if r <= 0 { return None; }
    let l = unsafe { UnixListener::from_raw_fd(lfd) };
    let c = l.accept().ok().map(|(s, _)| { use std::os::unix::io::IntoRawFd; s.into_raw_fd() });
    std::mem::forget(l);
    c
}
/// Raw host fd of a TcpStream (for TLS libraries that take an fd).
pub fn host_tcp_fd(t: &std::net::TcpStream) -> i32 {
    use std::os::unix::io::AsRawFd;
    t.as_raw_fd()
}
/// Resolve a host name + port to socket addresses (host resolver).
pub fn resolve_host(host: &str, port: u16) -> Vec<std::net::SocketAddr> {
    use std::net::ToSocketAddrs;
    (host, port).to_socket_addrs().map(|it| it.collect()).unwrap_or_default()
}
