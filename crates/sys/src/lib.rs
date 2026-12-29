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
