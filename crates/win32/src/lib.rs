//! windulator-win32 — native implementations of additional Win32 DLLs.
//!
//! Phase 2: real Winsock over host sockets, BCrypt RNG/hash, plus the minimal
//! surface of crypt32/normaliz/iphlpapi/secur32/user32/wldap32 and the kernel32
//! sync/thread helpers used by real CLI programs (curl, ...).  Each DLL has a
//! symbol table keyed by its file name; unimplemented imports are reported by
//! the runner's missing-import stubs.

#![allow(non_snake_case)]
#![allow(static_mut_refs)]

pub mod seh;
pub mod threads;
pub mod dllmgr;
pub mod win32k;
pub mod scm;
pub mod rsrc;
pub mod tls;
pub mod ntdll;
pub mod winhttp;
pub mod crypto_modern;
pub mod crypto_bcrypt2;
pub mod procattr;
pub mod crypt32_modern;
pub mod com;
pub mod winrt_modern;
pub mod font;
pub mod shell;
pub mod shell_folder;
pub mod shell_modern;
pub mod shell_extra;
pub mod storage;
pub mod msvcp;
pub mod autostub;
pub mod vulkan;
pub mod seh_bridge {
    extern "win64" { #[link_name = "crt_malloc_impl"] pub fn crt_malloc(n: usize) -> *mut u8; #[link_name = "crt_free_impl"] pub fn crt_free(p: *mut u8); }
}

use std::collections::HashMap;
// host libc primitives (read/write/mmap/str*/memset/...) from the sys boundary
use windulator_sys::libc::*;
use std::sync::Mutex;

use std::sync::OnceLock;
use core::ffi::c_void;

pub type HANDLE = *mut c_void;
pub type BOOL = i32;
pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;
pub type DWORD = u32;
pub type INT = i32;
pub type UINT = u32;
pub type LPCSTR = *const u8;
pub type LPSTR = *mut u8;
pub type LPCWSTR = *const u16;
pub type LPWSTR = *mut u16;
pub type SOCKET = usize;

pub unsafe fn cstr(p: *const u8) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    while *p.add(n) != 0 { n += 1; }
    String::from_utf8_lossy(core::slice::from_raw_parts(p, n)).into_owned()
}
pub unsafe fn wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    while *p.add(n) != 0 { n += 1; }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
}
pub fn write_cstr(dst: *mut u8, s: &str) {
    if dst.is_null() { return; }
    let b = s.as_bytes();
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), dst, b.len()); *dst.add(b.len()) = 0; }
}
pub fn write_wstr(dst: *mut u16, s: &str) {
    if dst.is_null() { return; }
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len()); *dst.add(w.len()) = 0; }
}

// ============================================================================
// ws2_32 — real Winsock over host sockets
// ============================================================================

static WSA_LAST: Mutex<i32> = Mutex::new(0);
fn wsa_set_err(e: i32) { if let Ok(mut g) = WSA_LAST.lock() { *g = e; } }
fn wsa_err() -> i32 { WSA_LAST.lock().map(|g| *g).unwrap_or(0) }

// Winsock WSAE* codes mapped from std::io::ErrorKind.
fn wsa_error_from_io(e: &std::io::Error) -> i32 {
    use std::io::ErrorKind::*;
    match e.kind() {
        ConnectionRefused => 10061,
        ConnectionReset => 10054,
        ConnectionAborted => 10053,
        WouldBlock => 10035,
        TimedOut => 10060,
        AddrInUse => 10048,
        AddrNotAvailable => 10049,
        NotConnected => 10057,
        BrokenPipe => 10054,
        PermissionDenied => 10013,
        _ => e.raw_os_error().map(|c| if c > 0 { 10000 + 14 } else { 10022 }).unwrap_or(10022),
    }
}

const AF_INET: i32 = 2;
const AF_INET6: i32 = 23;
const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;

const FIONBIO: u32 = 0x8004667e;
const FIONREAD: u32 = 0x4004667f;

// Existing Winsock socket handles are host fd values with this tag bit set.
// (A plain host fd is also accepted for robustness.)
const SOCK_TAG: usize = 0x4000_0000_0000_0000;
fn sock_fd(s: SOCKET) -> i32 {
    if s & SOCK_TAG != 0 { (s & !SOCK_TAG) as i32 } else { s as i32 }
}

// WSADATA x64 layout: wVersion@0, wHighVersion@2, szDescription@4[257],
// szSystemStatus@261[129], iMaxSockets@390, iMaxUdpDg@392, lpVendorInfo@400.
// Total size 408 bytes.
extern "win64" fn wsa_startup(ver: u16, data: *mut u16) -> i32 {
    if data.is_null() { return 10022; }
    unsafe {
        let p = data as *mut u8;
        for i in 0..408 { *p.add(i) = 0; }
        let v = if ver == 0 { 0x0202u16 } else { ver };
        *(p as *mut u16) = v;
        *(p.add(2) as *mut u16) = 0x0202;
        let d = b"windulator winsock";
        for (i, b) in d.iter().enumerate() { *p.add(4 + i) = *b; }
        let s = b"Running";
        for (i, b) in s.iter().enumerate() { *p.add(261 + i) = *b; }
        *(p.add(390) as *mut u16) = 64;
        *(p.add(392) as *mut u16) = 1472;
        *(p.add(400) as *mut u64) = 0;
    }
    0
}
extern "win64" fn wsa_cleanup() -> i32 { 0 }
extern "win64" fn wsa_get_last_error() -> i32 { wsa_err() }
extern "win64" fn wsa_set_last_error(e: i32) { wsa_set_err(e); }

// Host socket helpers.


// sockaddr_in (16) / sockaddr_in6 (28) are identical on Linux and Windows for
// the fields we use: family (host u16), port (network u16), addr (4/16 bytes).
// Linux AF_INET=2, AF_INET6=10; Windows AF_INET6=23, so translate on the way.
fn win_to_linux_sockaddr(win_family: i32, src: *const u8, len: i32, out: &mut [u8; 128], outlen: &mut u32) -> bool {
    if src.is_null() || len < 2 { return false; }
    unsafe {
        for b in out.iter_mut() { *b = 0; }
        let l = (len as usize).min(128);
        core::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), l);
        if l >= 2 {
            let fam = if win_family == AF_INET6 { 10u16 } else { 2u16 };
            *(out.as_mut_ptr() as *mut u16) = fam;
        }
        *outlen = l as u32;
    }
    true
}
fn linux_to_win_sockaddr(src: *const u8, srclen: u32, dst: *mut u8, dstlen: *mut i32) {
    if dst.is_null() || dstlen.is_null() { return; }
    unsafe {
        let cap = (*dstlen).max(0) as usize;
        let n = (srclen as usize).min(cap).min(128);
        if !src.is_null() && n > 0 {
            core::ptr::copy_nonoverlapping(src, dst, n);
            if n >= 2 {
                let fam = *(dst as *const u16);
                *(dst as *mut u16) = if fam == 10 { AF_INET6 as u16 } else { AF_INET as u16 };
            }
        }
        *dstlen = n as i32;
    }
}

extern "win64" fn wsa_socket(af: i32, ty: i32, proto: i32) -> SOCKET {
    let (laf, lty, lproto) = match af {
        AF_INET => (2, if ty == SOCK_DGRAM { 2 } else { 1 }, if proto == 0 { if ty == SOCK_DGRAM { 17 } else { 6 } } else { proto }),
        AF_INET6 => (10, if ty == SOCK_DGRAM { 2 } else { 1 }, if proto == 0 { if ty == SOCK_DGRAM { 17 } else { 6 } } else { proto }),
        _ => { wsa_set_err(10047); return usize::MAX; }
    };
    let fd = unsafe { socket(laf, lty, lproto) };
    if fd < 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); usize::MAX }
    else { SOCK_TAG | fd as usize }
}
extern "win64" fn wsa_closesocket(s: SOCKET) -> i32 {
    let fd = sock_fd(s);
    if fd < 0 { wsa_set_err(10038); return -1; }
    unsafe { if close(fd) == 0 { 0 } else { wsa_set_err(10038); -1 } }
}
extern "win64" fn wsa_bind(s: SOCKET, addr: *const u8, len: i32) -> i32 {
    if addr.is_null() || len < 2 { wsa_set_err(10022); return -1; }
    let fam = unsafe { *(addr as *const u16) as i32 };
    let mut sa = [0u8; 128]; let mut sl = 0u32;
    win_to_linux_sockaddr(fam, addr, len, &mut sa, &mut sl);
    let r = unsafe { bind(sock_fd(s), sa.as_ptr(), sl) };
    if r == 0 { 0 } else { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
}
extern "win64" fn wsa_listen(s: SOCKET, backlog: i32) -> i32 {
    let r = unsafe { listen(sock_fd(s), if backlog <= 0 { 1 } else { backlog }) };
    if r == 0 { 0 } else { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
}
extern "win64" fn wsa_accept(s: SOCKET, addr: *mut u8, len: *mut i32) -> SOCKET {
    let mut sa = [0u8; 128]; let mut sl = 128u32;
    let fd = unsafe { accept(sock_fd(s), if addr.is_null() { core::ptr::null_mut() } else { sa.as_mut_ptr() }, if addr.is_null() { core::ptr::null_mut() } else { &mut sl }) };
    if fd < 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); return usize::MAX; }
    if !addr.is_null() { linux_to_win_sockaddr(sa.as_ptr(), sl, addr, len); }
    SOCK_TAG | fd as usize
}
extern "win64" fn wsa_connect(s: SOCKET, addr: *const u8, len: i32) -> i32 {
    if addr.is_null() || len < 2 { wsa_set_err(10022); return -1; }
    let fam = unsafe { *(addr as *const u16) as i32 };
    let mut sa = [0u8; 128]; let mut sl = 0u32;
    win_to_linux_sockaddr(fam, addr, len, &mut sa, &mut sl);
    let r = unsafe { connect(sock_fd(s), sa.as_ptr(), sl) };
    if r == 0 { 0 } else { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
}
extern "win64" fn wsa_send(s: SOCKET, buf: *const u8, len: i32, flags: i32) -> i32 {
    let r = unsafe { send(sock_fd(s), buf, len.max(0) as usize, flags) };
    if r < 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 } else { r as i32 }
}
extern "win64" fn wsa_recv(s: SOCKET, buf: *mut u8, len: i32, flags: i32) -> i32 {
    let r = unsafe { recv(sock_fd(s), buf, len.max(0) as usize, flags) };
    if r < 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 } else { r as i32 }
}
extern "win64" fn wsa_sendto(s: SOCKET, buf: *const u8, len: i32, flags: i32, addr: *const u8, alen: i32) -> i32 {
    let mut sa = [0u8; 128]; let mut sl = 0u32;
    let fam = if addr.is_null() { 2 } else { unsafe { *(addr as *const u16) as i32 } };
    win_to_linux_sockaddr(fam, addr, alen, &mut sa, &mut sl);
    let r = unsafe { sendto(sock_fd(s), buf, len.max(0) as usize, flags, if addr.is_null() { core::ptr::null() } else { sa.as_ptr() }, if addr.is_null() { 0 } else { sl }) };
    if r < 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 } else { r as i32 }
}
extern "win64" fn wsa_recvfrom(s: SOCKET, buf: *mut u8, len: i32, flags: i32, addr: *mut u8, alen: *mut i32) -> i32 {
    let mut sa = [0u8; 128]; let mut sl = 128u32;
    let r = unsafe { recvfrom(sock_fd(s), buf, len.max(0) as usize, flags, if addr.is_null() { core::ptr::null_mut() } else { sa.as_mut_ptr() }, if addr.is_null() { core::ptr::null_mut() } else { &mut sl }) };
    if r < 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
    else { if !addr.is_null() { linux_to_win_sockaddr(sa.as_ptr(), sl, addr, alen); } r as i32 }
}
extern "win64" fn wsa_shutdown(s: SOCKET, how: i32) -> i32 {
    let r = unsafe { shutdown(sock_fd(s), how) };
    if r == 0 { 0 } else { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
}
extern "win64" fn wsa_ioctlsocket(s: SOCKET, cmd: i32, argp: *mut u32) -> i32 {
    if argp.is_null() { wsa_set_err(10022); return -1; }
    let fd = sock_fd(s);
    match cmd as u32 {
        FIONBIO => {
            let on = unsafe { *argp } != 0;
            
            unsafe { ioctl(fd, FIONBIO as u64, &on as *const bool) };
            0
        }
        FIONREAD => {
            let mut avail: i32 = 0;
            
            let r = unsafe { ioctl(fd, FIONREAD as u64, &mut avail as *mut i32) };
            if r == 0 { safe_setbuf(argp, avail.max(0) as u32) } else { wsa_set_err(10045); -1 }
        }
        _ => { wsa_set_err(10045); -1 }
    }
}
fn safe_setbuf(p: *mut u32, v: u32) -> i32 { if p.is_null() { -1 } else { unsafe { *p = v; } 0 } }
// WSAIoctl: only FIONREAD is commonly needed by curl's thread resolver, which
// we do not run; report unsupported for everything else.
extern "win64" fn wsa_ioctl(s: SOCKET, code: u32, inbuf: *mut c_void, inlen: u32, outbuf: *mut c_void, outlen: u32, ret: *mut u32, _ov: *mut c_void, _done: *mut c_void) -> i32 {
    let fd = sock_fd(s);
    match code {
        c if c == FIONBIO as u32 => {
            if inbuf.is_null() || inlen < 4 { wsa_set_err(10022); return -1; }
            let on = unsafe { *(inbuf as *const u32) } != 0;
            unsafe { ioctl(fd, FIONBIO as u64, &on as *const bool) };
            0
        }
        c if c == FIONREAD as u32 => {
            let mut avail: i32 = 0;
            let r = unsafe { ioctl(fd, FIONREAD as u64, &mut avail as *mut i32) };
            if r == 0 { if !outbuf.is_null() { unsafe { *(outbuf as *mut u32) = avail.max(0) as u32; } } if !ret.is_null() { unsafe { *ret = 4; } } return 0; }
            wsa_set_err(10045); -1
        }
        // SIO_KEEPALIVE_VALS (0x98000004): { onoff u32, keepalivetime u32, keepaliveinterval u32 }
        0x9800_0004 => {
            if inbuf.is_null() || inlen < 12 { wsa_set_err(10022); return -1; }
            let onoff = unsafe { *(inbuf as *const u32) };
            let ktime = unsafe { *(inbuf.add(4) as *const u32) };
            let kint = unsafe { *(inbuf.add(8) as *const u32) };
            let on: i32 = if onoff != 0 { 1 } else { 0 };
            unsafe { setsockopt(fd, 1, 9, &on as *const i32 as *const c_void, 4) };
            if onoff != 0 {
                let t = ktime.max(1) as i32; let i = kint.max(1) as i32;
                unsafe { setsockopt(fd, 6, 18, &t as *const i32 as *const c_void, 4); setsockopt(fd, 6, 19, &i as *const i32 as *const c_void, 4); }
            }
            if !ret.is_null() { unsafe { *ret = 0; } }
            0
        }
        // SIO_GET_EXTENSION_FUNCTION_POINTER (0xC8000006): GUID -> function pointer.
        0xC800_0006 => {
            if inbuf.is_null() || inlen < 16 || outbuf.is_null() || outlen < 8 { wsa_set_err(10022); return -1; }
            // GUID layout: d1 u32 @0, d2 u16 @4, d3 u16 @6, d4 [u8;8] @8.
            let g1 = unsafe { *(inbuf as *const u32) };
            let g2 = unsafe { *(inbuf.add(4) as *const u16) };
            let g3 = unsafe { *(inbuf.add(6) as *const u16) };
            let g4 = unsafe { *(inbuf.add(8) as *const [u8; 8]) };
            let tbl = crate::winhttp::ws_ext_table();
            let ptr: usize = if g1 == 0x18C7_6F85 && g2 == 0xDC66 && g3 == 0x4964 { tbl.get("WSAPoll").copied().unwrap_or(0) as usize } // WSAID_WSAPOLL
                else { 0 };
            if ptr == 0 {
                // ACCEPTEX/CONNECTEX/WSARecvMsg/etc. are not implemented: report
                // WSAEOPNOTSUPP so callers fall back to blocking APIs.
                let _ = (g4, inlen);
                wsa_set_err(10045); return -1;
            }
            unsafe { *(outbuf as *mut usize) = ptr; }
            if !ret.is_null() { unsafe { *ret = 8; } }
            0
        }
        _ => { wsa_set_err(10045); -1 } // WSAEOPNOTSUPP
    }
}
extern "win64" fn wsa_getsockopt(s: SOCKET, level: i32, opt: i32, val: *mut c_void, len: *mut i32) -> i32 {
    if len.is_null() { wsa_set_err(10022); return -1; }
    let (ll, lo) = match (level, opt) {
        (0xffff, 0x0004) => (1, 2),          // SO_REUSEADDR
        (0xffff, 0x0008) => (1, 9),          // SO_KEEPALIVE
        (0xffff, 0x1007) => (1, 4),          // SO_ERROR (Linux 4)
        (0xffff, 0x1001) => (1, 7),          // SO_SNDBUF
        (0xffff, 0x1002) => (1, 8),          // SO_RCVBUF
        (0xffff, 0x1008) => (1, 3),          // SO_TYPE
        (0xffff, 0x0002) => (1, 30),         // SO_ACCEPTCONN
        (0xffff, 0x0080) => (1, 13),         // SO_LINGER
        (0xffff, 0x1005) => (1, 21),         // SO_SNDTIMEO
        (0xffff, 0x1006) => (1, 20),         // SO_RCVTIMEO
        (6, 1) => (6, 1),                    // IPPROTO_TCP, TCP_NODELAY
        (6, 3) => (6, 18),                   // TCP_KEEPIDLE (Windows 3 -> Linux 18)
        (6, 0x11) => (6, 19),                // TCP_KEEPINTVL (Windows 0x11 -> Linux 19)
        (6, 0x10) => (6, 20),                // TCP_KEEPCNT (Windows 0x10 -> Linux 20)
        _ => {
            if std::env::var_os("WINDULATOR_VERBOSE").is_some() { eprintln!("[windulator] getsockopt UNSUPPORTED level={level:#x} opt={opt:#x}"); }
            wsa_set_err(10042); return -1;
        }
    };
    let mut v: u32 = 0;
    let mut l: u32 = core::mem::size_of::<u32>() as u32;
    let r = unsafe { getsockopt(sock_fd(s), ll, lo, &mut v as *mut u32 as *mut c_void, &mut l) };
    if r != 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); return -1; }
    let cap = unsafe { *len }.max(0) as usize;
    let n = cap.min(core::mem::size_of::<u32>());
    unsafe { core::ptr::copy_nonoverlapping(&v as *const u32 as *const u8, val as *mut u8, n); *len = n as i32; }
    0
}
extern "win64" fn wsa_setsockopt(s: SOCKET, level: i32, opt: i32, val: *const c_void, len: i32) -> i32 {
    let (ll, lo) = match (level, opt) {
        (0xffff, 0x0004) => (1, 2),
        (0xffff, 0x0008) => (1, 9),
        (0xffff, 0x1001) => (1, 7),
        (0xffff, 0x1002) => (1, 8),
        (0xffff, 0x1005) => (1, 21),
        (0xffff, 0x1006) => (1, 20),
        (0xffff, 0x0080) => (1, 13),
        (6, 1) => (6, 1),
        (6, 3) => (6, 18),
        (6, 0x11) => (6, 19),
        (6, 0x10) => (6, 20),
        _ => {
            if std::env::var_os("WINDULATOR_VERBOSE").is_some() { eprintln!("[windulator] setsockopt ignored level={level:#x} opt={opt:#x}"); }
            return 0;
        }
    };
    let r = unsafe { setsockopt(sock_fd(s), ll, lo, val, len.max(0) as u32) };
    if r == 0 { 0 } else { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
}
extern "win64" fn wsa_getsockname(s: SOCKET, addr: *mut u8, len: *mut i32) -> i32 {
    let mut sa = [0u8; 128]; let mut sl = 128u32;
    let r = unsafe { getsockname(sock_fd(s), sa.as_mut_ptr(), &mut sl) };
    if r != 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
    else { linux_to_win_sockaddr(sa.as_ptr(), sl, addr, len); 0 }
}
extern "win64" fn wsa_getpeername(s: SOCKET, addr: *mut u8, len: *mut i32) -> i32 {
    let mut sa = [0u8; 128]; let mut sl = 128u32;
    let r = unsafe { getpeername(sock_fd(s), sa.as_mut_ptr(), &mut sl) };
    if r != 0 { wsa_set_err(wsa_error_from_io(&std::io::Error::last_os_error())); -1 }
    else { linux_to_win_sockaddr(sa.as_ptr(), sl, addr, len); 0 }
}
extern "win64" fn wsa_gethostname(buf: *mut u8, len: i32) -> i32 {
    let h = windulator_sys::fs::read_to_string("/etc/hostname").unwrap_or_else(|_| "winds".into());
    let h = h.trim().to_string();
    if buf.is_null() || len <= 0 || h.len() >= len as usize { wsa_set_err(10014); return -1; }
    write_cstr(buf, &h);
    0
}

#[repr(C)]
pub struct AddrInfo {
    pub ai_flags: i32, pub ai_family: i32, pub ai_socktype: i32, pub ai_protocol: i32,
    pub ai_addrlen: usize, pub ai_canonname: *mut u8, pub ai_addr: *mut u8, pub ai_next: *mut AddrInfo,
}

extern "win64" fn wsa_getaddrinfo(node: LPCSTR, service: LPCSTR, hints: *const AddrInfo, res: *mut *mut AddrInfo) -> i32 {
    if res.is_null() { return 10022; }
    let host = if node.is_null() { None } else { Some(unsafe { cstr(node) }) };
    let port: u16 = if service.is_null() { 0 } else {
        let s = unsafe { cstr(service) };
        s.parse::<u16>().unwrap_or(0)
    };
    let want_v6 = if hints.is_null() { false } else { unsafe { (*hints).ai_family == AF_INET6 } };
    let sockty = if hints.is_null() { SOCK_STREAM } else { unsafe { (*hints).ai_socktype } };
    let proto = if hints.is_null() { IPPROTO_TCP } else { unsafe { (*hints).ai_protocol } };
    let mut out: *mut AddrInfo = core::ptr::null_mut();
    let mut push = |ip: windulator_sys::net::IpAddr| {
        let (fam, bytes): (i32, Vec<u8>) = match ip {
            windulator_sys::net::IpAddr::V4(a) => (AF_INET, a.octets().to_vec()),
            windulator_sys::net::IpAddr::V6(a) => (AF_INET6, a.octets().to_vec()),
        };
        let alen = if fam == AF_INET6 { 28 } else { 16 };
        let mut sa = vec![0u8; alen];
        sa[0..2].copy_from_slice(&(fam as u16).to_le_bytes());
        sa[2..4].copy_from_slice(&port.to_be_bytes());
        if fam == AF_INET { sa[4..8].copy_from_slice(&bytes); } else { sa[8..24].copy_from_slice(&bytes); }
        let sa_box = Box::into_raw(Box::new(sa)) as *mut u8;
        let ai = Box::new(AddrInfo { ai_flags: 0, ai_family: fam, ai_socktype: sockty, ai_protocol: proto, ai_addrlen: alen, ai_canonname: core::ptr::null_mut(), ai_addr: sa_box, ai_next: out });
        out = Box::into_raw(ai);
    };
    match host {
        Some(h) if h.eq_ignore_ascii_case("localhost") => {
            if want_v6 { push(windulator_sys::net::Ipv6Addr::LOCALHOST.into()); } else { push(windulator_sys::net::Ipv4Addr::LOCALHOST.into()); }
        }
        Some(h) => {
            if let Ok(ip) = h.parse::<windulator_sys::net::IpAddr>() {
                push(ip);
            } else {
                use windulator_sys::net::ToSocketAddrs;
                let mut found = false;
                if let Ok(it) = (h.as_str(), port).to_socket_addrs() {
                    for a in it {
                        let ip = a.ip();
                        if !want_v6 && ip.is_ipv6() { continue; }
                        if want_v6 && ip.is_ipv4() { continue; }
                        push(ip); found = true;
                    }
                }
                if !found {
                    // Try host resolution without a port.
                    if let Ok(it) = (h.as_str(), 0u16).to_socket_addrs() {
                        for a in it {
                            let ip = a.ip();
                            if !want_v6 && ip.is_ipv6() { continue; }
                            push(ip); found = true;
                        }
                    }
                    if !found { return 11001; } // WSAHOST_NOT_FOUND
                }
            }
        }
        None => { if want_v6 { push(windulator_sys::net::Ipv6Addr::UNSPECIFIED.into()); } else { push(windulator_sys::net::Ipv4Addr::UNSPECIFIED.into()); } }
    }
    unsafe { *res = out; }
    0
}
extern "win64" fn wsa_inet_addr(cp: LPCSTR) -> u32 {
    if cp.is_null() { return 0xffff_ffff; }
    let s = unsafe { cstr(cp) };
    match s.parse::<windulator_sys::net::Ipv4Addr>() {
        Ok(ip) => u32::from_le_bytes(ip.octets()),
        Err(_) => 0xffff_ffff,
    }
}
extern "win64" fn wsa_inet_ntoa(addr: u32) -> *const u8 {
    static mut BUF: [u8; 32] = [0; 32];
    let b = addr.to_le_bytes();
    let s = format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
    unsafe { BUF[..s.len()].copy_from_slice(s.as_bytes()); BUF[s.len()] = 0; BUF.as_ptr() }
}
extern "win64" fn wsa_wsasocket_a(af: i32, ty: i32, proto: i32, _lp: *const c_void, _grp: u32, _flags: u32) -> SOCKET {
    wsa_socket(af, ty, proto)
}
extern "win64" fn wsa_address_to_string_a(_addr: *const u8, _len: i32, _lp: *mut c_void, text: *mut u8, text_len: *mut u32) -> i32 {
    // WSAAddressToStringA(lpsaAddress, dwAddressLength, lpProtocolInfo, lpszAddressString, lpdwAddressStringLength)
    if _addr.is_null() || text.is_null() || text_len.is_null() { return 10022; }
    let fam = unsafe { *(_addr as *const u16) };
    let s = if fam == 2 && _len >= 8 {
        let port = u16::from_be(unsafe { *(_addr.add(2) as *const u16) });
        let b = unsafe { core::slice::from_raw_parts(_addr.add(4), 4) };
        format!("{}.{}.{}.{}:{}", b[0], b[1], b[2], b[3], port)
    } else { "0.0.0.0:0".to_string() };
    let cap = unsafe { *text_len } as usize;
    if s.len() + 1 > cap { unsafe { *text_len = (s.len() + 1) as u32; } return 122; }
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), text, s.len()); *text.add(s.len()) = 0; *text_len = s.len() as u32; }
    0
}
extern "win64" fn wsa_getnameinfo(_sa: *const u8, _salen: i32, host: *mut u8, hostlen: u32, serv: *mut u8, servlen: u32, _flags: i32) -> i32 {
    if !host.is_null() && hostlen > 0 { unsafe { *host = 0; } }
    if !serv.is_null() && servlen > 0 { unsafe { *serv = 0; } }
    0
}
#[repr(C)]
struct HostEnt {
    h_name: *mut u8, h_aliases: *mut *mut u8, h_addrtype: i16, h_length: i16, h_addr_list: *mut *mut u8,
}
extern "win64" fn wsa_gethostbyaddr(addr: *const u8, len: i32, typ: i32) -> *mut HostEnt {
    let _ = (len, typ);
    static mut NAME: [u8; 16] = *b"localhost\0\0\0\0\0\0\0";
    static mut ADDR: [u8; 4] = [127, 0, 0, 1];
    static mut ADDR_LIST: [*mut u8; 2] = [core::ptr::null_mut(); 2];
    static mut ALIASES: [*mut u8; 1] = [core::ptr::null_mut()];
    static mut ENT: HostEnt = HostEnt { h_name: core::ptr::null_mut(), h_aliases: core::ptr::null_mut(), h_addrtype: 2, h_length: 4, h_addr_list: core::ptr::null_mut() };
    unsafe {
        if !addr.is_null() { ADDR.copy_from_slice(core::slice::from_raw_parts(addr, 4)); }
        ADDR_LIST[0] = ADDR.as_mut_ptr();
        ADDR_LIST[1] = core::ptr::null_mut();
        ENT.h_name = NAME.as_mut_ptr();
        ENT.h_aliases = ALIASES.as_mut_ptr();
        ENT.h_addrtype = 2;
        ENT.h_length = 4;
        ENT.h_addr_list = ADDR_LIST.as_mut_ptr();
        core::ptr::addr_of_mut!(ENT)
    }
}
extern "win64" fn wsa_freeaddrinfo(p: *mut AddrInfo) {
    unsafe {
        let mut cur = p;
        while !cur.is_null() {
            let next = (*cur).ai_next;
            if !(*cur).ai_addr.is_null() {
                let alen = (*cur).ai_addrlen;
                drop(Vec::from_raw_parts((*cur).ai_addr, alen, alen));
            }
            drop(Box::from_raw(cur));
            cur = next;
        }
    }
}
extern "win64" fn wsa_htonl(v: u32) -> u32 { v.to_be() }
extern "win64" fn wsa_htons(v: u16) -> u16 { v.to_be() }
extern "win64" fn wsa_ntohl(v: u32) -> u32 { u32::from_be(v) }
extern "win64" fn wsa_ntohs(v: u16) -> u16 { u16::from_be(v) }
extern "win64" fn wsa_inet_pton(_af: i32, src: *const u8, dst: *mut c_void) -> i32 {
    let s = unsafe { cstr(src) };
    if dst.is_null() { return 0; }
    if let Ok(ip) = s.parse::<windulator_sys::net::Ipv4Addr>() {
        unsafe { core::ptr::copy_nonoverlapping(ip.octets().as_ptr(), dst as *mut u8, 4); }
        1
    } else if let Ok(ip) = s.parse::<windulator_sys::net::Ipv6Addr>() {
        unsafe { core::ptr::copy_nonoverlapping(ip.octets().as_ptr(), dst as *mut u8, 16); }
        1
    } else { 0 }
}

// WSAEvent: a manual-reset event usable with a host poll loop.  Our runner is
// single-threaded for most CLI clients, so events just carry a signalled flag.
#[derive(Clone, Copy)]
struct WsaEvent { signalled: bool, network: i32 }
static WSA_EVENTS: Mutex<Vec<WsaEvent>> = Mutex::new(Vec::new());
fn wsa_event_new() -> HANDLE {
    let mut g = WSA_EVENTS.lock().unwrap();
    g.push(WsaEvent { signalled: false, network: 0 });
    (0x6000 + g.len() - 1) as HANDLE
}
fn wsa_event_idx(h: HANDLE) -> Option<usize> {
    let id = h as usize;
    if (0x6000..0x7000).contains(&id) { Some(id - 0x6000) } else { None }
}
extern "win64" fn wsa_create_event() -> HANDLE { wsa_event_new() }
extern "win64" fn wsa_close_event(h: HANDLE) -> i32 { if wsa_event_idx(h).is_some() { 1 } else { 0 } }
extern "win64" fn wsa_reset_event(h: HANDLE) -> i32 {
    if let Some(i) = wsa_event_idx(h) { if let Ok(mut g) = WSA_EVENTS.lock() { if i < g.len() { g[i].signalled = false; } } }
    1
}
extern "win64" fn wsa_set_event(h: HANDLE) -> i32 {
    if let Some(i) = wsa_event_idx(h) { if let Ok(mut g) = WSA_EVENTS.lock() { if i < g.len() { g[i].signalled = true; } } }
    1
}
extern "win64" fn wsa_event_select(_s: SOCKET, _e: HANDLE, _mask: i32) -> i32 { 0 }
extern "win64" fn wsa_enum_network_events(_s: SOCKET, _e: HANDLE, _n: *mut c_void) -> i32 { 0 }
extern "win64" fn wsa_get_event(h: HANDLE) -> i32 { if wsa_event_idx(h).is_some() { 1 } else { 0 } }
fn wsa_wait_impl(count: u32, events: *const HANDLE, wait_all: i32, ms: u32) -> u32 {
    if events.is_null() || count == 0 || count > 64 { return 0xffffffff; }
    let deadline = windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(if ms == 0xffffffff { 60_000 } else { ms as u64 });
    loop {
        let mut all = true; let mut any = false;
        for i in 0..count as usize {
            let h = unsafe { *events.add(i) };
            let sig = match wsa_event_idx(h) {
                Some(idx) => WSA_EVENTS.lock().ok().and_then(|g| g.get(idx).map(|e| e.signalled)).unwrap_or(false),
                None => false,
            };
            if sig { any = true; } else { all = false; }
        }
        let done = if wait_all != 0 { all } else { any };
        if done { return 0; } // WAIT_OBJECT_0
        if windulator_sys::time::Instant::now() >= deadline { return 0x102; } // WAIT_TIMEOUT
        windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(2));
    }
}
extern "win64" fn wsa_wait_for_multiple_events(count: u32, events: *const HANDLE, wait_all: i32, ms: u32, _alertable: i32) -> u32 {
    wsa_wait_impl(count, events, wait_all, ms)
}
extern "win64" fn wsa_wait_for_single_event(h: HANDLE, ms: u32) -> u32 {
    wsa_wait_impl(1, &h as *const HANDLE, 1, ms)
}
// Win64 fd_set: { u32 fd_count; SOCKET fd_array[64]; } (8-byte aligned).
#[repr(C)]
pub struct WinFdSet { pub fd_count: u32, pub fd_array: [usize; 64] }

extern "win64" fn wsa_fd_is_set(fd: SOCKET, set: *mut WinFdSet) -> i32 {
    if set.is_null() { return 0; }
    let n = unsafe { (*set).fd_count } as usize;
    for i in 0..n.min(64) {
        if unsafe { (*set).fd_array[i] } == fd { return 1; }
    }
    0
}

#[repr(C)]
pub struct TimeVal { pub tv_sec: i32, pub tv_usec: i32 }

#[repr(C)]
struct PollFd { fd: i32, events: i16, revents: i16 }


fn collect_fds(set: *const WinFdSet, kind: i16, map: &mut Vec<(i32, i16, usize)>) {
    if set.is_null() { return; }
    let n = unsafe { (*set).fd_count } as usize;
    for i in 0..n.min(64) {
        let s = unsafe { (*set).fd_array[i] };
        let fd = sock_fd(s);
        map.push((fd, kind, s));
    }
}

extern "win64" fn wsa_select(_nfds: i32, readfds: *mut WinFdSet, writefds: *mut WinFdSet, exceptfds: *mut WinFdSet, timeout: *const TimeVal) -> i32 {
    let mut map: Vec<(i32, i16, usize)> = Vec::new();
    collect_fds(readfds, 1 /* POLLIN */, &mut map);
    collect_fds(writefds, 4 /* POLLOUT */, &mut map);
    collect_fds(exceptfds, 8 /* POLLPRI */, &mut map);
    if map.is_empty() {
        if !timeout.is_null() {
            let t = unsafe { &*timeout };
            let us = (t.tv_sec as u64) * 1_000_000 + t.tv_usec.max(0) as u64;
            windulator_sys::thread::sleep(windulator_sys::time::Duration::from_micros(us));
        }
        return 0;
    }
    // poll() one fd at a time is not possible for combined readiness; use a
    // PollFd array.  Duplicate entries for the same fd get merged by mapping
    // back by socket value.
    let mut pfds: Vec<PollFd> = Vec::with_capacity(map.len());
    for (fd, ev, _s) in &map { pfds.push(PollFd { fd: *fd, events: *ev, revents: 0 }); }
    let ms: i32 = if timeout.is_null() { -1 } else {
        let t = unsafe { &*timeout };
        (t.tv_sec.saturating_mul(1000)).saturating_add(t.tv_usec / 1000).max(0)
    };
    let r = unsafe { poll(pfds.as_mut_ptr() as *mut core::ffi::c_void, pfds.len() as u64, ms) };
    if r < 0 {
        wsa_set_err(10022);
        return -1;
    }
    // Rebuild result sets.
    let mut rset = [0usize; 64]; let mut rn = 0u32;
    let mut wset = [0usize; 64]; let mut wn = 0u32;
    let mut eset = [0usize; 64]; let mut en = 0u32;
    for (i, (fd, ev, s)) in map.iter().enumerate() {
        let rev = pfds[i].revents;
        if rev == 0 { continue; }
        // A listening socket becomes readable on POLLIN; errors/hangups count
        // as readable (Winsock semantics) and for write sets as writable when
        // connected or errored.
        if *ev & 1 != 0 && (rev & (1 | 16 | 8)) != 0 { if rn < 64 { rset[rn as usize] = *s; rn += 1; } }
        if *ev & 4 != 0 && (rev & (4 | 8 | 16)) != 0 { if wn < 64 { wset[wn as usize] = *s; wn += 1; } }
        if *ev & 8 != 0 && (rev & 8) != 0 { if en < 64 { eset[en as usize] = *s; en += 1; } }
    }
    let total = rn + wn + en;
    if !readfds.is_null() { unsafe { (*readfds).fd_count = rn; for i in 0..rn as usize { (*readfds).fd_array[i] = rset[i]; } } }
    if !writefds.is_null() { unsafe { (*writefds).fd_count = wn; for i in 0..wn as usize { (*writefds).fd_array[i] = wset[i]; } } }
    if !exceptfds.is_null() { unsafe { (*exceptfds).fd_count = en; for i in 0..en as usize { (*exceptfds).fd_array[i] = eset[i]; } } }
    if total == 0 { wsa_set_err(10035); }
    total as i32
}

// ============================================================================
// bcrypt — RNG and SHA-256
// ============================================================================

extern "win64" fn bcrypt_gen_random(_alg: *mut c_void, buf: *mut u8, len: u32, _flags: u32) -> i32 {
    if buf.is_null() { return -1; }
    if let Ok(mut f) = windulator_sys::HostFile::open("/dev/urandom") {
        use std::io::Read;
        if f.read_exact(unsafe { core::slice::from_raw_parts_mut(buf, len as usize) }).is_ok() { return 0; }
    }
    let mut s = windulator_sys::time::SystemTime::now().duration_since(windulator_sys::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x12345678) | 1;
    for i in 0..len as usize { s ^= s << 13; s ^= s >> 7; s ^= s << 17; unsafe { *buf.add(i) = s as u8; } }
    0
}

// Minimal SHA-256 implementation for BCryptHashData/BCryptFinishHash.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
        0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
        0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
        0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
        0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
        0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
        0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
        0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19];
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([chunk[i*4], chunk[i*4+1], chunk[i*4+2], chunk[i*4+3]]); }
        for i in 16..64 {
            let s0 = w[i-15].rotate_right(7) ^ w[i-15].rotate_right(18) ^ (w[i-15] >> 3);
            let s1 = w[i-2].rotate_right(17) ^ w[i-2].rotate_right(19) ^ (w[i-2] >> 10);
            w[i] = w[i-16].wrapping_add(s0).wrapping_add(w[i-7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1); d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        h[0]=h[0].wrapping_add(a); h[1]=h[1].wrapping_add(b); h[2]=h[2].wrapping_add(c); h[3]=h[3].wrapping_add(d);
        h[4]=h[4].wrapping_add(e); h[5]=h[5].wrapping_add(f); h[6]=h[6].wrapping_add(g); h[7]=h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for i in 0..8 { out[i*4..i*4+4].copy_from_slice(&h[i].to_be_bytes()); }
    out
}

struct BcryptHash { data: Vec<u8>, key: Vec<u8> }
static BCRYPT_HASHES: OnceLock<Mutex<HashMap<usize, BcryptHash>>> = OnceLock::new();
fn bcrypt_hashes() -> &'static Mutex<HashMap<usize, BcryptHash>> { BCRYPT_HASHES.get_or_init(|| Mutex::new(HashMap::new())) }
static BCRYPT_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7000);

// BCRYPT_ALG_HANDLE / BCRYPT_HASH_HANDLE are opaque ids; also accept pointers
// to the algorithm name strings that callers obtain from BCryptOpenAlgorithmProvider.
const BCRYPT_SHA256_ALGORITHM: &str = "SHA256";
extern "win64" fn bcrypt_open_algorithm_provider(ph: *mut usize, alg: LPCWSTR, _impl: LPCWSTR, _flags: u32) -> i32 {
    let name = unsafe { wstr(alg) };
    if ph.is_null() { return -1; }
    unsafe {
        // Encode the algorithm name in a small leaked tag so BCryptHashData can
        // recognise SHA-256; all supported algorithms are SHA-256 today.
        let _ = name;
        let id = BCRYPT_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        bcrypt_algs().lock().unwrap().insert(id, name.encode_utf16().collect());
        bcrypt_alg_flags().lock().unwrap().insert(id, _flags);
        *ph = id;
    }
    0
}
extern "win64" fn bcrypt_close_algorithm_provider(h: usize, _flags: u32) -> i32 { bcrypt_algs().lock().unwrap().remove(&h); bcrypt_alg_flags().lock().unwrap().remove(&h); 0 }
/// True when the algorithm handle was opened with BCRYPT_ALG_HANDLE_HMAC_FLAG (0x8).

extern "win64" fn bcrypt_get_property(h: usize, prop: LPCWSTR, out: *mut u8, len: u32, outlen: *mut u32, _flags: u32) -> i32 {
    let pname = unsafe { wstr(prop) };
    let alg = bcrypt_alg_name(h).to_ascii_uppercase();
    if pname.eq_ignore_ascii_case("HashDigestLength") {
        let n: u32 = if alg.contains("SHA1") { 20 } else if alg.contains("SHA256") { 32 } else if alg.contains("SHA384") { 48 } else if alg.contains("SHA512") { 64 } else if alg.contains("MD5") { 16 } else { 32 };
        if !outlen.is_null() { unsafe { *outlen = 4; } }
        if !out.is_null() && len >= 4 { unsafe { *(out as *mut u32) = n; } }
        return 0;
    }
    if pname.eq_ignore_ascii_case("BlockLength") || pname.eq_ignore_ascii_case("BlockSizeList") {
        let n: u32 = if alg.contains("AES") { 16 } else { 64 };
        if !outlen.is_null() { unsafe { *outlen = 4; } }
        if !out.is_null() && len >= 4 { unsafe { *(out as *mut u32) = n; } }
        return 0;
    }
    if !outlen.is_null() { unsafe { *outlen = 4; } }
    0
}
extern "win64" fn bcrypt_create_hash(alg: usize, h: *mut usize, _hashobj: *mut u8, _hashobjlen: u32, secret: *mut u8, secretlen: u32, flags: u32) -> i32 {
    if let Some(r) = crypto_bcrypt2::create_hash(alg, h, secret, secretlen, flags) { return r; }
    if h.is_null() { return -1; }
    let mut g = bcrypt_hashes().lock().unwrap();
    let id = BCRYPT_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1; unsafe { *h = id; }
    let key = if !secret.is_null() && secretlen > 0 { unsafe { core::slice::from_raw_parts(secret, secretlen as usize).to_vec() } } else { Vec::new() };
    g.insert(id, BcryptHash { data: Vec::new(), key });
    0
}
extern "win64" fn bcrypt_hash_data(h: usize, data: *mut u8, len: u32, _flags: u32) -> i32 {
    if let Some(r) = crypto_bcrypt2::hash_data(h, data, len) { return r; }
    let mut g = bcrypt_hashes().lock().unwrap();
    if let Some(ent) = g.get_mut(&h) {
        if !data.is_null() && len > 0 {
            ent.data.extend_from_slice(unsafe { core::slice::from_raw_parts(data, len as usize) });
        }
        0
    } else { -1 }
}
extern "win64" fn bcrypt_finish_hash(h: usize, out: *mut u8, len: u32, _flags: u32) -> i32 {
    if let Some(r) = crypto_bcrypt2::finish_hash(h, out, len) { return r; }
    let mut g = bcrypt_hashes().lock().unwrap();
    if let Some(ent) = g.get_mut(&h) {
        if out.is_null() { return -1; }
        let d = if ent.key.is_empty() { sha256(&ent.data) } else {
            let mut k0 = [0u8; 64];
            if ent.key.len() <= 64 { k0[..ent.key.len()].copy_from_slice(&ent.key); }
            else { let h = sha256(&ent.key); k0[..32].copy_from_slice(&h); }
            let mut inner: Vec<u8> = k0.iter().map(|b| b ^ 0x36).collect();
            inner.extend_from_slice(&ent.data);
            let ih = sha256(&inner);
            let mut outer: Vec<u8> = k0.iter().map(|b| b ^ 0x5c).collect();
            outer.extend_from_slice(&ih);
            sha256(&outer)
        };
        let n = (len as usize).min(32);
        unsafe { core::ptr::copy_nonoverlapping(d.as_ptr(), out, n); }
        ent.data.clear();
        0
    } else { -1 }
}
extern "win64" fn bcrypt_destroy_hash(h: usize) -> i32 { crypto_bcrypt2::destroy_hash(h); bcrypt_hashes().lock().unwrap().remove(&h); 0 }
/// Algorithm name for a BCryptOpenAlgorithmProvider handle (as a Rust string).
pub(crate) fn bcrypt_alg_name(h: usize) -> String {
    bcrypt_algs().lock().unwrap().get(&h).map(|v| String::from_utf16_lossy(v)).unwrap_or_default()
}
// P3.9 asymmetric key wrappers over crypto_modern (RSA/ECDSA via OpenSSL).
extern "win64" fn bcrypt_generate_key_pair(alg: usize, phkey: *mut usize, length: u32, flags: u32) -> i32 { crypto_modern::generate_key_pair(alg, phkey, length, flags) }
extern "win64" fn bcrypt_finalize_key_pair(key: usize, flags: u32) -> i32 { crypto_modern::finalize_key_pair(key, flags) }
extern "win64" fn bcrypt_import_key_pair(alg: usize, keyobj: *mut c_void, blobtype: *const u16, phkey: *mut usize, input: *const u8, length: u32, flags: u32) -> i32 { crypto_modern::import_key_pair(alg, keyobj, blobtype, phkey, input, length, flags) }
extern "win64" fn bcrypt_export_key(key: usize, ex: *mut c_void, bt: *const u16, out: *mut u8, outlen: u32, result: *mut u32, flags: u32) -> i32 { crypto_modern::export_key(key, ex, bt, out, outlen, result, flags) }
extern "win64" fn bcrypt_sign_hash(key: usize, pad: *mut c_void, hash: *const u8, hashlen: u32, sig: *mut u8, siglen: u32, result: *mut u32, flags: u32) -> i32 { crypto_modern::sign_hash(key, pad, hash, hashlen, sig, siglen, result, flags) }
extern "win64" fn bcrypt_verify_signature(key: usize, pad: *mut c_void, hash: *const u8, hashlen: u32, sig: *const u8, siglen: u32, flags: u32) -> i32 { crypto_modern::verify_signature(key, pad, hash, hashlen, sig, siglen, flags) }
extern "win64" fn bcrypt_destroy_key2(h: usize) -> i32 { crypto_modern::destroy_key(h); crypto_bcrypt2::destroy_sym_key(h); bcrypt_keys().lock().unwrap().remove(&h); 0 }
extern "win64" fn bcrypt_secret_agreement(priv_key: usize, pub_key: usize, out: *mut *mut c_void, flags: u32) -> i32 { crypto_modern::secret_agreement(priv_key, pub_key, out) }
extern "win64" fn bcrypt_derive_key_ecdh(sec: *mut c_void, alg: *const u16, params: *mut c_void, out: *mut u8, outlen: u32, result: *mut u32, flags: u32) -> i32 { crypto_modern::derive_key_ecdh(sec, alg, out, outlen, result, flags) }
extern "win64" fn bcrypt_destroy_secret(sec: *mut c_void) -> i32 { crypto_modern::destroy_secret(sec); 0 }
extern "win64" fn bcrypt_derive_key_pbkdf2(halg: usize, pw: *const u8, pwlen: u32, salt: *const u8, saltlen: u32, iters: u64, out: *mut u8, outlen: u32, flags: u32) -> i32 { crypto_modern::derive_key_pbkdf2(halg, pw, pwlen, salt, saltlen, iters, out, outlen, flags) }
extern "win64" fn bcrypt_hash(alg: usize, secret: *mut u8, secretlen: u32, data: *mut u8, datalen: u32, out: *mut u8, outlen: u32) -> i32 {
    if let Some(r) = crypto_bcrypt2::hash_once(alg, secret, secretlen, data, datalen, out, outlen) { return r; }
    // P5.8: real Windows BCryptHash only accepts hash algorithm handles; a
    // non-hash handle (e.g. BCRYPT_RSA_ALGORITHM) fails with STATUS_INVALID_PARAMETER.
    let nm = bcrypt_alg_name(alg).to_ascii_uppercase();
    if !nm.is_empty() && !(nm.contains("SHA") || nm.contains("MD5")) { return 0xC000_000Du32 as i32; }
    if out.is_null() || outlen < 32 { return -1; }
    let input = if data.is_null() || datalen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(data, datalen as usize).to_vec() } };
    let d = sha256(&input);
    unsafe { core::ptr::copy_nonoverlapping(d.as_ptr(), out, 32); }
    0
}

// ---- BCrypt symmetric keys / AES-CBC --------------------------------------
struct BcryptKey { key: Vec<u8>, chaining: Vec<u16> }
static BCRYPT_KEYS: OnceLock<Mutex<HashMap<usize, BcryptKey>>> = OnceLock::new();
fn bcrypt_keys() -> &'static Mutex<HashMap<usize, BcryptKey>> { BCRYPT_KEYS.get_or_init(|| Mutex::new(HashMap::new())) }
static BCRYPT_ALGS: OnceLock<Mutex<HashMap<usize, Vec<u16>>>> = OnceLock::new();
fn bcrypt_algs() -> &'static Mutex<HashMap<usize, Vec<u16>>> { BCRYPT_ALGS.get_or_init(|| Mutex::new(HashMap::new())) }
static BCRYPT_ALG_FLAGS: OnceLock<Mutex<HashMap<usize, u32>>> = OnceLock::new();
fn bcrypt_alg_flags() -> &'static Mutex<HashMap<usize, u32>> { BCRYPT_ALG_FLAGS.get_or_init(|| Mutex::new(HashMap::new())) }
static BCRYPT_ALG_CHAIN: OnceLock<Mutex<HashMap<usize, String>>> = OnceLock::new();
fn bcrypt_alg_chain() -> &'static Mutex<HashMap<usize, String>> { BCRYPT_ALG_CHAIN.get_or_init(|| Mutex::new(HashMap::new())) }
pub(crate) fn bcrypt_alg_is_hmac(h: usize) -> bool { bcrypt_alg_flags().lock().unwrap().get(&h).map(|f| f & 8 != 0).unwrap_or(false) }
pub(crate) fn bcrypt_alg_chaining(h: usize) -> String { bcrypt_alg_chain().lock().unwrap().get(&h).cloned().unwrap_or_else(|| "ChainingModeCBC".into()) }
extern "win64" fn bcrypt_set_property(obj: usize, prop: LPCWSTR, input: *mut u8, inputlen: u32, _flags: u32) -> i32 {
    let pname = unsafe { wstr(prop) };
    if pname.eq_ignore_ascii_case("ChainingMode") {
        let val = if input.is_null() || inputlen < 2 { String::new() } else { unsafe { wstr(input as *const u16) } };
        // ChainingMode must not overwrite the algorithm-name table (used by
        // BCryptGenerateSymmetricKey/BCryptCreateHash); keep it separately.
        bcrypt_alg_chain().lock().unwrap().insert(obj, val);
        return 0;
    }
    0
}
extern "win64" fn bcrypt_generate_symmetric_key(alg: usize, phkey: *mut usize, _keyobj: *mut u8, _keyobjlen: u32, secret: *mut u8, secretlen: u32, _flags: u32) -> i32 {
    if let Some(r) = crypto_bcrypt2::generate_sym_key(alg, phkey, secret, secretlen) { return r; }
    if phkey.is_null() { return -1; }
    let key = if secret.is_null() || secretlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(secret, secretlen as usize).to_vec() } };
    let chaining: Vec<u16> = bcrypt_alg_chaining(alg).encode_utf16().collect();
    let id = BCRYPT_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    bcrypt_keys().lock().unwrap().insert(id, BcryptKey { key, chaining });
    unsafe { *phkey = id; }
    0
}
extern "win64" fn bcrypt_destroy_key(h: usize) -> i32 { bcrypt_keys().lock().unwrap().remove(&h); 0 }

// AES-256 (single key size) block cipher + CBC mode.  Pure Rust, FIPS-197.
fn aes256_expand(key: &[u8]) -> [u32; 60] {
    let mut w = [0u32; 60];
    let nk = 8usize;
    for i in 0..nk {
        let k = key.get(i * 4..i * 4 + 4).unwrap_or(&[0, 0, 0, 0]);
        w[i] = u32::from_be_bytes([k[0], k[1], k[2], k[3]]);
    }
    let mut rcon: u8 = 1;
    for i in nk..60 {
        let mut t = w[i - 1];
        if i % nk == 0 {
            t = (t << 8) | (t >> 24);
            t = (SBOX[(t >> 24) as usize] as u32) << 24 | (SBOX[((t >> 16) & 0xff) as usize] as u32) << 16
                | (SBOX[((t >> 8) & 0xff) as usize] as u32) << 8 | (SBOX[(t & 0xff) as usize] as u32);
            t ^= (rcon as u32) << 24;
            rcon = xtime(rcon);
        } else if i % nk == 4 {
            t = (SBOX[(t >> 24) as usize] as u32) << 24 | (SBOX[((t >> 16) & 0xff) as usize] as u32) << 16
                | (SBOX[((t >> 8) & 0xff) as usize] as u32) << 8 | (SBOX[(t & 0xff) as usize] as u32);
        }
        w[i] = w[i - nk] ^ t;
    }
    w
}
const SBOX: [u8; 256] = [
0x63,0x7c,0x77,0x7b,0xf2,0x6b,0x6f,0xc5,0x30,0x01,0x67,0x2b,0xfe,0xd7,0xab,0x76,
0xca,0x82,0xc9,0x7d,0xfa,0x59,0x47,0xf0,0xad,0xd4,0xa2,0xaf,0x9c,0xa4,0x72,0xc0,
0xb7,0xfd,0x93,0x26,0x36,0x3f,0xf7,0xcc,0x34,0xa5,0xe5,0xf1,0x71,0xd8,0x31,0x15,
0x04,0xc7,0x23,0xc3,0x18,0x96,0x05,0x9a,0x07,0x12,0x80,0xe2,0xeb,0x27,0xb2,0x75,
0x09,0x83,0x2c,0x1a,0x1b,0x6e,0x5a,0xa0,0x52,0x3b,0xd6,0xb3,0x29,0xe3,0x2f,0x84,
0x53,0xd1,0x00,0xed,0x20,0xfc,0xb1,0x5b,0x6a,0xcb,0xbe,0x39,0x4a,0x4c,0x58,0xcf,
0xd0,0xef,0xaa,0xfb,0x43,0x4d,0x33,0x85,0x45,0xf9,0x02,0x7f,0x50,0x3c,0x9f,0xa8,
0x51,0xa3,0x40,0x8f,0x92,0x9d,0x38,0xf5,0xbc,0xb6,0xda,0x21,0x10,0xff,0xf3,0xd2,
0xcd,0x0c,0x13,0xec,0x5f,0x97,0x44,0x17,0xc4,0xa7,0x7e,0x3d,0x64,0x5d,0x19,0x73,
0x60,0x81,0x4f,0xdc,0x22,0x2a,0x90,0x88,0x46,0xee,0xb8,0x14,0xde,0x5e,0x0b,0xdb,
0xe0,0x32,0x3a,0x0a,0x49,0x06,0x24,0x5c,0xc2,0xd3,0xac,0x62,0x91,0x95,0xe4,0x79,
0xe7,0xc8,0x37,0x6d,0x8d,0xd5,0x4e,0xa9,0x6c,0x56,0xf4,0xea,0x65,0x7a,0xae,0x08,
0xba,0x78,0x25,0x2e,0x1c,0xa6,0xb4,0xc6,0xe8,0xdd,0x74,0x1f,0x4b,0xbd,0x8b,0x8a,
0x70,0x3e,0xb5,0x66,0x48,0x03,0xf6,0x0e,0x61,0x35,0x57,0xb9,0x86,0xc1,0x1d,0x9e,
0xe1,0xf8,0x98,0x11,0x69,0xd9,0x8e,0x94,0x9b,0x1e,0x87,0xe9,0xce,0x55,0x28,0xdf,
0x8c,0xa1,0x89,0x0d,0xbf,0xe6,0x42,0x68,0x41,0x99,0x2d,0x0f,0xb0,0x54,0xbb,0x16];
const INV_SBOX: [u8; 256] = [
0x52,0x09,0x6a,0xd5,0x30,0x36,0xa5,0x38,0xbf,0x40,0xa3,0x9e,0x81,0xf3,0xd7,0xfb,
0x7c,0xe3,0x39,0x82,0x9b,0x2f,0xff,0x87,0x34,0x8e,0x43,0x44,0xc4,0xde,0xe9,0xcb,
0x54,0x7b,0x94,0x32,0xa6,0xc2,0x23,0x3d,0xee,0x4c,0x95,0x0b,0x42,0xfa,0xc3,0x4e,
0x08,0x2e,0xa1,0x66,0x28,0xd9,0x24,0xb2,0x76,0x5b,0xa2,0x49,0x6d,0x8b,0xd1,0x25,
0x72,0xf8,0xf6,0x64,0x86,0x68,0x98,0x16,0xd4,0xa4,0x5c,0xcc,0x5d,0x65,0xb6,0x92,
0x6c,0x70,0x48,0x50,0xfd,0xed,0xb9,0xda,0x5e,0x15,0x46,0x57,0xa7,0x8d,0x9d,0x84,
0x90,0xd8,0xab,0x00,0x8c,0xbc,0xd3,0x0a,0xf7,0xe4,0x58,0x05,0xb8,0xb3,0x45,0x06,
0xd0,0x2c,0x1e,0x8f,0xca,0x3f,0x0f,0x02,0xc1,0xaf,0xbd,0x03,0x01,0x13,0x8a,0x6b,
0x3a,0x91,0x11,0x41,0x4f,0x67,0xdc,0xea,0x97,0xf2,0xcf,0xce,0xf0,0xb4,0xe6,0x73,
0x96,0xac,0x74,0x22,0xe7,0xad,0x35,0x85,0xe2,0xf9,0x37,0xe8,0x1c,0x75,0xdf,0x6e,
0x47,0xf1,0x1a,0x71,0x1d,0x29,0xc5,0x89,0x6f,0xb7,0x62,0x0e,0xaa,0x18,0xbe,0x1b,
0xfc,0x56,0x3e,0x4b,0xc6,0xd2,0x79,0x20,0x9a,0xdb,0xc0,0xfe,0x78,0xcd,0x5a,0xf4,
0x1f,0xdd,0xa8,0x33,0x88,0x07,0xc7,0x31,0xb1,0x12,0x10,0x59,0x27,0x80,0xec,0x5f,
0x60,0x51,0x7f,0xa9,0x19,0xb5,0x4a,0x0d,0x2d,0xe5,0x7a,0x9f,0x93,0xc9,0x9c,0xef,
0xa0,0xe0,0x3b,0x4d,0xae,0x2a,0xf5,0xb0,0xc8,0xeb,0xbb,0x3c,0x83,0x53,0x99,0x61,
0x17,0x2b,0x04,0x7e,0xba,0x77,0xd6,0x26,0xe1,0x69,0x14,0x63,0x55,0x21,0x0c,0x7d];
fn xtime(x: u8) -> u8 { (x << 1) ^ if x & 0x80 != 0 { 0x1b } else { 0 } }
fn aes_encrypt_block(rk: &[u32; 60], block: &mut [u8; 16]) {
    let mut s = [0u8; 16];
    for i in 0..4 { let w = rk[i]; s[i*4] = (block[i*4] ^ (w >> 24) as u8); s[i*4+1] = (block[i*4+1] ^ (w >> 16) as u8); s[i*4+2] = (block[i*4+2] ^ (w >> 8) as u8); s[i*4+3] = (block[i*4+3] ^ w as u8); }
    for round in 1..14 {
        for b in s.iter_mut() { *b = SBOX[*b as usize]; }
        // ShiftRows (column-major state: index = col*4 + row)
        let t = s;
        s[1] = t[5]; s[5] = t[9]; s[9] = t[13]; s[13] = t[1];
        s[2] = t[10]; s[6] = t[14]; s[10] = t[2]; s[14] = t[6];
        s[3] = t[15]; s[7] = t[3]; s[11] = t[7]; s[15] = t[11];
        // MixColumns
        for c in 0..4 {
            let i = c * 4;
            let (a0, a1, a2, a3) = (s[i], s[i+1], s[i+2], s[i+3]);
            s[i] = xtime(a0) ^ (xtime(a1) ^ a1) ^ a2 ^ a3;
            s[i+1] = a0 ^ xtime(a1) ^ (xtime(a2) ^ a2) ^ a3;
            s[i+2] = a0 ^ a1 ^ xtime(a2) ^ (xtime(a3) ^ a3);
            s[i+3] = (xtime(a0) ^ a0) ^ a1 ^ a2 ^ xtime(a3);
        }
        for c in 0..4 {
            let w = rk[round * 4 + c];
            let i = c * 4;
            s[i] ^= (w >> 24) as u8; s[i+1] ^= (w >> 16) as u8; s[i+2] ^= (w >> 8) as u8; s[i+3] ^= w as u8;
        }
    }
    for b in s.iter_mut() { *b = SBOX[*b as usize]; }
    let t = s;
    s[1] = t[5]; s[5] = t[9]; s[9] = t[13]; s[13] = t[1];
    s[2] = t[10]; s[6] = t[14]; s[10] = t[2]; s[14] = t[6];
    s[3] = t[15]; s[7] = t[3]; s[11] = t[7]; s[15] = t[11];
    for c in 0..4 {
        let w = rk[56 + c];
        block[c*4] = s[c*4] ^ (w >> 24) as u8; block[c*4+1] = s[c*4+1] ^ (w >> 16) as u8;
        block[c*4+2] = s[c*4+2] ^ (w >> 8) as u8; block[c*4+3] = s[c*4+3] ^ w as u8;
    }
}
fn gf_mul(mut a: u8, mut b: u8) -> u8 { let mut r = 0u8; for _ in 0..8 { if b & 1 != 0 { r ^= a; } let hi = a & 0x80; a <<= 1; if hi != 0 { a ^= 0x1b; } b >>= 1; } r }
fn aes_decrypt_block(rk: &[u32; 60], block: &mut [u8; 16]) {
    let mut s = [0u8; 16];
    for c in 0..4 {
        let w = rk[56 + c];
        s[c*4] = block[c*4] ^ (w >> 24) as u8; s[c*4+1] = block[c*4+1] ^ (w >> 16) as u8;
        s[c*4+2] = block[c*4+2] ^ (w >> 8) as u8; s[c*4+3] = block[c*4+3] ^ w as u8;
    }
    for round in (1..14).rev() {
        // InvShiftRows
        let t = s;
        s[1] = t[13]; s[5] = t[1]; s[9] = t[5]; s[13] = t[9];
        s[2] = t[10]; s[6] = t[14]; s[10] = t[2]; s[14] = t[6];
        s[3] = t[7]; s[7] = t[11]; s[11] = t[15]; s[15] = t[3];
        for b in s.iter_mut() { *b = INV_SBOX[*b as usize]; }
        for c in 0..4 {
            let w = rk[round * 4 + c];
            let i = c * 4;
            s[i] ^= (w >> 24) as u8; s[i+1] ^= (w >> 16) as u8; s[i+2] ^= (w >> 8) as u8; s[i+3] ^= w as u8;
        }
        // InvMixColumns
        for c in 0..4 {
            let i = c * 4;
            let (a0, a1, a2, a3) = (s[i], s[i+1], s[i+2], s[i+3]);
            s[i] = gf_mul(a0, 14) ^ gf_mul(a1, 11) ^ gf_mul(a2, 13) ^ gf_mul(a3, 9);
            s[i+1] = gf_mul(a0, 9) ^ gf_mul(a1, 14) ^ gf_mul(a2, 11) ^ gf_mul(a3, 13);
            s[i+2] = gf_mul(a0, 13) ^ gf_mul(a1, 9) ^ gf_mul(a2, 14) ^ gf_mul(a3, 11);
            s[i+3] = gf_mul(a0, 11) ^ gf_mul(a1, 13) ^ gf_mul(a2, 9) ^ gf_mul(a3, 14);
        }
    }
    // final round
    let t = s;
    s[1] = t[13]; s[5] = t[1]; s[9] = t[5]; s[13] = t[9];
    s[2] = t[10]; s[6] = t[14]; s[10] = t[2]; s[14] = t[6];
    s[3] = t[7]; s[7] = t[11]; s[11] = t[15]; s[15] = t[3];
    for b in s.iter_mut() { *b = INV_SBOX[*b as usize]; }
    for c in 0..4 {
        let w = rk[c];
        block[c*4] = s[c*4] ^ (w >> 24) as u8; block[c*4+1] = s[c*4+1] ^ (w >> 16) as u8;
        block[c*4+2] = s[c*4+2] ^ (w >> 8) as u8; block[c*4+3] = s[c*4+3] ^ w as u8;
    }
}
extern "win64" fn bcrypt_encrypt(hkey: usize, input: *mut u8, inputlen: u32, pad: *mut c_void, iv: *mut u8, ivlen: u32, output: *mut u8, outputcap: u32, result: *mut u32, flags: u32) -> i32 {
    if flags & 4 != 0 /* BCRYPT_PAD_OAEP */ {
        if let Some(r) = crypto_bcrypt2::rsa_oaep_op(true, hkey, pad as *mut u8, input, inputlen, output, outputcap, result) { return r; }
    }
    if let Some(r) = crypto_bcrypt2::cipher_op(true, hkey, input, inputlen, iv, ivlen, output, outputcap, result, flags, pad as *mut u8) { return r; }
    if input.is_null() || output.is_null() || result.is_null() { return -1; }
    let (key, _) = { let g = bcrypt_keys().lock().unwrap(); match g.get(&hkey) { Some(k) => (k.key.clone(), ()), None => return -1 } };
    let rk = aes256_expand(&key);
    let chaining = { let g = bcrypt_keys().lock().unwrap(); g.get(&hkey).map(|k| k.chaining.clone()).unwrap_or_default() };
    let is_cbc = String::from_utf16_lossy(&chaining).contains("CBC");
    let mut prev = [0u8; 16];
    if !iv.is_null() && ivlen >= 16 { let s = unsafe { core::slice::from_raw_parts(iv, 16) }; prev.copy_from_slice(s); }
    let mut inbuf = unsafe { core::slice::from_raw_parts(input, inputlen as usize).to_vec() };
    let mut padlen = 0usize;
    if flags & 1 != 0 /* BCRYPT_BLOCK_PADDING */ {
        padlen = 16 - (inbuf.len() % 16); if padlen == 0 { padlen = 16; }
        inbuf.extend(std::iter::repeat(padlen as u8).take(padlen));
    }
    let blocks = (inbuf.len() + 15) / 16;
    let outlen = blocks * 16;
    if outputcap < outlen as u32 { return -0x3fffffe; /* STATUS_BUFFER_TOO_SMALL */ }
    let mut out = vec![0u8; outlen];
    for b in 0..blocks {
        let mut blk = [0u8; 16];
        let src_i = b * 16;
        let copy = (inbuf.len() - src_i).min(16);
        blk[..copy].copy_from_slice(&inbuf[src_i..src_i + copy]);
        if is_cbc { for i in 0..16 { blk[i] ^= prev[i]; } }
        aes_encrypt_block(&rk, &mut blk);
        if is_cbc { prev = blk; }
        out[b*16..b*16+16].copy_from_slice(&blk);
    }
    unsafe { core::ptr::copy_nonoverlapping(out.as_ptr(), output, outlen); *result = outlen as u32; }
    0
}
extern "win64" fn bcrypt_decrypt(hkey: usize, input: *mut u8, inputlen: u32, pad: *mut c_void, iv: *mut u8, ivlen: u32, output: *mut u8, outputcap: u32, result: *mut u32, flags: u32) -> i32 {
    if flags & 4 != 0 {
        if let Some(r) = crypto_bcrypt2::rsa_oaep_op(false, hkey, pad as *mut u8, input, inputlen, output, outputcap, result) { return r; }
    }
    if let Some(r) = crypto_bcrypt2::cipher_op(false, hkey, input, inputlen, iv, ivlen, output, outputcap, result, flags, pad as *mut u8) { return r; }
    if input.is_null() || output.is_null() || result.is_null() { return -1; }
    let key = { let g = bcrypt_keys().lock().unwrap(); match g.get(&hkey) { Some(k) => k.key.clone(), None => return -1 } };
    let chaining = { let g = bcrypt_keys().lock().unwrap(); g.get(&hkey).map(|k| k.chaining.clone()).unwrap_or_default() };
    let is_cbc = String::from_utf16_lossy(&chaining).contains("CBC");
    let rk = aes256_expand(&key);
    let mut prev = [0u8; 16];
    if !iv.is_null() && ivlen >= 16 { let s = unsafe { core::slice::from_raw_parts(iv, 16) }; prev.copy_from_slice(s); }
    let blocks = inputlen as usize / 16;
    let outlen = blocks * 16;
    if outputcap < outlen as u32 { return -0x3fffffe; }
    let mut out = vec![0u8; outlen];
    for b in 0..blocks {
        let mut blk = [0u8; 16];
        unsafe { core::ptr::copy_nonoverlapping(input.add(b * 16), blk.as_mut_ptr(), 16); }
        let ct = blk;
        aes_decrypt_block(&rk, &mut blk);
        if is_cbc { for i in 0..16 { blk[i] ^= prev[i]; } prev = ct; }
        out[b*16..b*16+16].copy_from_slice(&blk);
    }
    if flags & 1 != 0 {
        let mut n = outlen;
        if n > 0 { let p = out[n - 1] as usize; if p >= 1 && p <= 16 && p <= n { n -= p; } }
        unsafe { core::ptr::copy_nonoverlapping(out.as_ptr(), output, n); *result = n as u32; }
        return 0;
    }
    unsafe { core::ptr::copy_nonoverlapping(out.as_ptr(), output, outlen); *result = outlen as u32; }
    0
}

// ---- Crypt32 string conversions (BASE64 / HEX) ----------------------------
const B64C: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
extern "win64" fn crypt_binary_to_string_a(data: *const u8, len: u32, flags: u32, out: *mut u8, outlen: *mut u32) -> i32 {
    if outlen.is_null() { return 0; }
    let outlen = unsafe { &mut *outlen };
    let flags = flags & 0xfff;
    let input = if data.is_null() || len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(data, len as usize) } };
    let s = if flags == 1 /* CRYPT_STRING_BASE64 */ || flags == 0x4000_0001 {
        let mut o = String::new();
        let mut i = 0;
        while i < input.len() {
            let b0 = input[i] as u32;
            let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
            let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
            let n = (input.len() - i).min(3);
            o.push(B64C[((b0 >> 2) & 0x3f) as usize] as char);
            o.push(B64C[(((b0 << 4) | (b1 >> 4)) & 0x3f) as usize] as char);
            o.push(if n > 1 { B64C[(((b1 << 2) | (b2 >> 6)) & 0x3f) as usize] as char } else { '=' });
            o.push(if n > 2 { B64C[(b2 & 0x3f) as usize] as char } else { '=' });
            i += 3;
        }
        o
    } else if flags == 4 /* CRYPT_STRING_HEX */ || flags == 0xC {
        let mut o = String::new();
        for (i, b) in input.iter().enumerate() {
            let sep = if flags == 0xC && i > 0 { " " } else { "" };
            o.push_str(&format!("{sep}{:02X}", b));
        }
        o
    } else if flags == 2 /* CRYPT_STRING_HEXRAW */ {
        let mut o = String::new();
        for b in input { o.push_str(&format!("{:02X}", b)); }
        o
    } else {
        let mut o = String::new();
        for (i, b) in input.iter().enumerate() { if i > 0 { o.push(' '); } o.push_str(&format!("{:02X}", b)); }
        o
    };
    let sb = s.as_bytes();
    let need = (sb.len() + 1) as u32;
    if out.is_null() || *outlen < need {
        *outlen = need;
        return if !out.is_null() { 0 } else { 1 };
    }
    unsafe { core::ptr::copy_nonoverlapping(sb.as_ptr(), out, sb.len()); *out.add(sb.len()) = 0; }
    *outlen = need;
    1
}
extern "win64" fn crypt_string_to_binary_a(s: *const u8, cch: u32, flags: u32, out: *mut u8, outlen: *mut u32, skip: *mut u32, _used: *mut u32) -> i32 {
    if outlen.is_null() { return 0; }
    let outlen = unsafe { &mut *outlen };
    let text = if s.is_null() { String::new() } else {
        let raw = if cch == 0 { unsafe { cstr(s) } } else { String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(s, cch as usize) }).into_owned() };
        raw
    };
    let flags = flags & 0xfff;
    let mut outv: Vec<u8> = Vec::new();
    if flags == 1 || flags == 0x4000_0001 {
        let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        let mut vals: Vec<u8> = Vec::new();
        for &c in &clean {
            if c == b'=' { vals.push(0); continue; }
            if let Some(p) = B64C.iter().position(|&x| x == c) { vals.push(p as u8); } else { return 0; }
        }
        let mut i = 0;
        while i + 3 < vals.len() {
            outv.push((vals[i] << 2) | (vals[i+1] >> 4));
            outv.push((vals[i+1] << 4) | (vals[i+2] >> 2));
            outv.push((vals[i+2] << 6) | vals[i+3]);
            i += 4;
        }
        let pad = clean.iter().rev().take_while(|&&c| c == b'=').count();
        for _ in 0..pad { outv.pop(); }
    } else {
        let clean: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        let b = clean.as_bytes();
        let mut i = 0;
        while i + 1 < b.len() {
            let hi = (b[i] as char).to_digit(16).unwrap_or(0) as u8;
            let lo = (b[i+1] as char).to_digit(16).unwrap_or(0) as u8;
            outv.push((hi << 4) | lo);
            i += 2;
        }
    }
    if !skip.is_null() { unsafe { *skip = 0; } }
    let need = outv.len() as u32;
    if out.is_null() || *outlen < need {
        *outlen = need;
        return if out.is_null() { 1 } else { 0 };
    }
    unsafe { core::ptr::copy_nonoverlapping(outv.as_ptr(), out, outv.len()); }
    *outlen = need;
    1
}
// ============================================================================
// crypt32 — minimal certificate store stubs// ============================================================================
// crypt32 — minimal certificate store stubs
// ============================================================================
extern "win64" fn crypt_open_store(_prov: *const c_void, _enc: u32, _flags: u32, _para: *mut c_void, _name: *const c_void) -> HANDLE { 0x8000 as HANDLE }
extern "win64" fn crypt_close_store(_h: HANDLE, _flags: u32) -> BOOL { 1 }
extern "win64" fn crypt_enum_certs(_h: HANDLE, _prev: *const c_void) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn crypt_free_cert(_p: *const c_void) -> BOOL { 1 }
extern "win64" fn crypt_get_eku(_p: *const c_void, _flags: u32, _usage: *mut c_void, _size: u32) -> BOOL { 0 }
extern "win64" fn crypt_get_intended_key_usage(_p: *const c_void, _i: u32, _usage: *mut u8, _size: u32) -> BOOL { 0 }
extern "win64" fn crypt_get_name_string_a(_p: *const c_void, _type: u32, _flags: u32, _para: *mut c_void, buf: *mut u8, size: u32) -> u32 { if !buf.is_null() && size > 0 { unsafe { *buf = 0; } } 1 }

// ============================================================================
// normaliz / iphlpapi / secur32 / user32 / wldap32
// ============================================================================
extern "win64" fn normaliz_idn_to_ascii(_ver: u32, _flags: u32, _src: LPCWSTR, _dst: LPSTR, _len: *mut i32) -> BOOL { 0 }
extern "win64" fn normaliz_idn_to_unicode(_ver: u32, _flags: u32, _src: LPCWSTR, _dst: LPSTR, _len: *mut i32) -> BOOL { 0 }
extern "win64" fn iphlp_if_nametoindex(name: LPCSTR) -> u32 {
    let n = unsafe { cstr(name) };
    if n == "lo" { 1 } else { 0 }
}
extern "win64" fn secur_sspi_stub() -> i32 { 0x80090302u32 as i32 }
extern "win64" fn secur_get_user_name_ex_a(_fmt: u32, buf: *mut u8, size: *mut u32) -> i32 {
    let n = b"user\0";
    if !size.is_null() {
        if buf.is_null() || unsafe { *size } < n.len() as u32 { unsafe { *size = n.len() as u32; } return 0; }
        unsafe { core::ptr::copy_nonoverlapping(n.as_ptr(), buf, n.len()); *size = n.len() as u32 - 1; }
        return 1;
    }
    0
}
extern "win64" fn secur_get_user_name_ex_w(_fmt: u32, buf: *mut u16, size: *mut u32) -> i32 {
    let w: Vec<u16> = "user".encode_utf16().chain(Some(0)).collect();
    if !size.is_null() {
        if buf.is_null() || unsafe { *size } < w.len() as u32 { unsafe { *size = w.len() as u32; } return 0; }
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *size = w.len() as u32 - 1; }
        return 1;
    }
    0
}
extern "win64" fn secur_init_security_interface_a() -> *mut c_void {
    // curl probes for the SSPI function table and treats NULL as "unavailable".
    static mut TABLE: [usize; 32] = [0; 32];
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| unsafe {
        for i in 0..32 { TABLE[i] = secur_sspi_stub as usize; }
    });
    unsafe { TABLE.as_mut_ptr() as *mut c_void }
}
extern "win64" fn user32_find_window_a(_cls: LPCSTR, _title: LPCSTR) -> HANDLE { core::ptr::null_mut() }
extern "win64" fn user32_send_message_a(_h: HANDLE, _msg: u32, _w: usize, _l: isize) -> isize { 0 }
extern "win64" fn user32_message_box_a(_h: HANDLE, text: LPCSTR, cap: LPCSTR, _t: u32) -> i32 {
    eprintln!("{}: {}", unsafe { cstr(cap) }, unsafe { cstr(text) });
    1
}
extern "win64" fn wldap_noop1(_a: usize) -> i32 { 0 }
extern "win64" fn wldap_noop2(_a: usize, _b: usize) -> i32 { 0 }
extern "win64" fn wldap_noop3(_a: usize, _b: usize, _c: usize) -> i32 { 0 }
extern "win64" fn wldap_noop4(_a: usize, _b: usize, _c: usize, _d: usize) -> i32 { 0 }
extern "win64" fn wldap_fail3(_a: usize, _b: usize, _c: usize) -> i32 { 0x51 }
extern "win64" fn wldap_fail7(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize) -> i32 { 0x51 }
extern "win64" fn wldap_init(_host: LPCSTR, _port: u32) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn wldap_sslinit(_host: LPCSTR, _port: u32, _secure: i32) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn wldap_err2string(_err: i32) -> LPCSTR { b"windulator ldap stub\0".as_ptr() }


// ============================================================================
// advapi32 — in-memory registry (phase 2)
// ============================================================================

#[derive(Clone)]
struct RegKey { path: String, values: HashMap<String, (u32, Vec<u8>)> }
static REG_KEYS: OnceLock<Mutex<HashMap<usize, RegKey>>> = OnceLock::new();
static REG_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x1000);
fn reg_keys() -> &'static Mutex<HashMap<usize, RegKey>> { REG_KEYS.get_or_init(|| Mutex::new(HashMap::new())) }

/// Resolve an NT registry root (a handle id in our reg_keys map, or one of the
/// predefined HKEY pseudohandles) to the full registry path prefix.
pub(crate) fn reg_root_path(root: usize) -> String {
    if let Some(k) = reg_keys().lock().unwrap().get(&root) { return k.path.clone(); }
    match root as u32 {
        0x80000001 => "HKCU".to_string(),
        0x80000002 => "HKLM".to_string(),
        0x80000000 => "HKCR".to_string(),
        0x80000003 => "HKU".to_string(),
        0x80000005 => "HKCC".to_string(),
        _ => { if root == 0 { "HKCU".to_string() } else { "HKEY".to_string() } }
    }
}
/// NT-style open/create of a registry key by full path, used by the ntdll
/// Nt* registry APIs.  Returns 0 on success and writes the key id to `out`.
pub(crate) fn reg_nt_open_full(full: &str, create: bool, out: *mut usize) -> i32 {
    reg_load();
    let mut g = reg_keys().lock().unwrap();
    if let Some((id, _)) = g.iter().find(|(_, k)| k.path.eq_ignore_ascii_case(full)) {
        if !out.is_null() { unsafe { *out = *id; } }
        return 0;
    }
    if !create { return 2; /* not found */ }
    // Create the full path and all intermediate segments.
    let mut cur = String::new();
    for seg in full.split('\\').filter(|s| !s.is_empty()) {
        if cur.is_empty() { cur = seg.to_string(); }
        else { cur = format!("{cur}\\{seg}"); }
        if !g.values().any(|k| k.path.eq_ignore_ascii_case(&cur)) {
            let id = REG_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            g.insert(id, RegKey { path: cur.clone(), values: HashMap::new() });
        }
    }
    if let Some((id, _)) = g.iter().find(|(_, k)| k.path.eq_ignore_ascii_case(full)) {
        if !out.is_null() { unsafe { *out = *id; } }
        0
    } else { 2 }
}
/// Look up a registry value in the in-memory table by key id and value name.
/// `name` empty means the default value.  Returns None if absent.
pub(crate) fn reg_nt_query_value(key: usize, name: &str) -> Option<(u32, Vec<u8>)> {
    let g = reg_keys().lock().unwrap();
    let k = g.get(&key)?;
    k.values.get(name).cloned()
}
/// Set a registry value by key id and value name.
pub(crate) fn reg_nt_set_value(key: usize, name: &str, typ: u32, data: &[u8]) -> bool {
    let mut g = reg_keys().lock().unwrap();
    if let Some(k) = g.get_mut(&key) {
        k.values.insert(name.to_string(), (typ, data.to_vec()));
        drop(g); reg_save();
        true
    } else { false }
}
/// Delete a registry value by key id.
pub(crate) fn reg_nt_delete_value(key: usize, name: &str) {
    let mut g = reg_keys().lock().unwrap();
    if let Some(k) = g.get_mut(&key) { k.values.remove(name); }
}
/// Delete a registry key and its subtree.
pub(crate) fn reg_nt_delete_key_tree(key: usize) {
    let Some(base) = reg_nt_key_path(key) else { return };
    let prefix = format!("{base}\\");
    let mut g = reg_keys().lock().unwrap();
    let ids: Vec<usize> = g.iter().filter(|(_, k)| k.path.eq_ignore_ascii_case(&base) || k.path.starts_with(&prefix)).map(|(id, _)| *id).collect();
    for id in ids { g.remove(&id); }
}
/// Key path for an id (None if not a registry key).
pub(crate) fn reg_nt_key_path(key: usize) -> Option<String> {
    reg_keys().lock().unwrap().get(&key).map(|k| k.path.clone())
}
/// Value names of a key.
pub(crate) fn reg_nt_value_names(key: usize) -> Vec<String> {
    reg_keys().lock().unwrap().get(&key).map(|k| k.values.keys().cloned().collect()).unwrap_or_default()
}
/// Sub-key paths directly under a key.
pub(crate) fn reg_nt_subkeys(key: usize) -> Vec<String> {
    let Some(base) = reg_nt_key_path(key) else { return Vec::new() };
    let prefix = format!("{base}\\");
    let g = reg_keys().lock().unwrap();
    let mut out = Vec::new();
    for k in g.values() {
        if let Some(rest) = k.path.strip_prefix(&prefix) {
            if !rest.contains('\\') && !rest.is_empty() { out.push(k.path.clone()); }
        }
    }
    out.sort();
    out
}
extern "win64" fn adv_reg_open_key_ex_w(root: usize, sub: LPCWSTR, _opts: u32, _sam: u32, out: *mut usize) -> i32 {
    if out.is_null() { return 2; }
    reg_load();
    let path = unsafe { wstr(sub) };
    let prefix = match root as u32 { 0x80000001 => "HKCU", 0x80000002 => "HKLM", 0x80000000 => "HKCR", _ => "HKEY" };
    let full = if path.is_empty() { prefix.to_string() } else { format!("{prefix}\\{path}") };
    let mut g = reg_keys().lock().unwrap();
    if let Some((id, _)) = g.iter().find(|(_, k)| k.path.eq_ignore_ascii_case(&full)) {
        unsafe { *out = *id; }
        return 0;
    }
    // Roots are always open.
    if path.is_empty() || path.eq_ignore_ascii_case("Software") {
        let id = REG_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        g.insert(id, RegKey { path: full, values: HashMap::new() });
        unsafe { *out = id; }
        return 0;
    }
    2
}
extern "win64" fn adv_reg_create_key_ex_w(root: usize, sub: LPCWSTR, _reserved: u32, _class: *mut u16, _opts: u32, _sam: u32, _sa: *mut c_void, out: *mut usize, disp: *mut u32) -> i32 {
    reg_load();
    let path = unsafe { wstr(sub) };
    let prefix = match root as u32 { 0x80000001 => "HKCU", 0x80000002 => "HKLM", 0x80000000 => "HKCR", _ => "HKEY" };
    let full = if path.is_empty() { prefix.to_string() } else { format!("{prefix}\\{path}") };
    let mut g = reg_keys().lock().unwrap();
    if let Some((id, _)) = g.iter().find(|(_, k)| k.path.eq_ignore_ascii_case(&full)) {
        if !disp.is_null() { unsafe { *disp = 2; } }
        if !out.is_null() { unsafe { *out = *id; } }
        return 0;
    }
    // create parent paths too
    let mut cur = prefix.to_string();
    for seg in path.split('\\').filter(|s| !s.is_empty()) {
        cur = format!("{cur}\\{seg}");
        if !g.values().any(|k| k.path.eq_ignore_ascii_case(&cur)) {
            let id = REG_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            g.insert(id, RegKey { path: cur.clone(), values: HashMap::new() });
        }
    }
    let id = g.iter().find(|(_, k)| k.path.eq_ignore_ascii_case(&full)).map(|(id, _)| *id).unwrap();
    if !disp.is_null() { unsafe { *disp = 1; } }
    if !out.is_null() { unsafe { *out = id; } }
    0
}
extern "win64" fn adv_reg_query_value_ex_w(key: usize, name: LPCWSTR, _res: *mut u32, typ: *mut u32, data: *mut u8, len: *mut u32) -> i32 {
    let nm = if name.is_null() { String::new() } else { unsafe { wstr(name) } };
    let g = reg_keys().lock().unwrap();
    if let Some(k) = g.get(&key) {
        if let Some((vtype, v)) = k.values.get(&nm) {
            let need = v.len() as u32;
            if !typ.is_null() { unsafe { *typ = *vtype; } }
            if data.is_null() { if !len.is_null() { unsafe { *len = need; } } return 0; }
            let cap = if len.is_null() { 0 } else { unsafe { *len } } as usize;
            if cap < v.len() { if !len.is_null() { unsafe { *len = need; } } return 122; }
            unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), data, v.len()); if !len.is_null() { *len = need; } }
            return 0;
        }
        return 2;
    }
    6
}
extern "win64" fn adv_reg_set_value_ex_w(key: usize, name: LPCWSTR, _res: u32, typ: u32, data: *const u8, len: u32) -> i32 {
    let nm = if name.is_null() { String::new() } else { unsafe { wstr(name) } };
    {
        let mut g = reg_keys().lock().unwrap();
        if let Some(k) = g.get_mut(&key) {
            let v = if data.is_null() || len == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(data, len as usize).to_vec() } };
            k.values.insert(nm, (typ, v));
        } else { return 6; }
    }
    reg_save();
    0
}
/// RegCloseKey: handles are ids into the registry map itself; closing a key
/// must NOT remove the key from the registry (it stays queryable).
extern "win64" fn adv_reg_close_key(_key: usize) -> i32 { 0 }
extern "win64" fn adv_reg_delete_value_w(key: usize, name: LPCWSTR) -> i32 {
    let nm = if name.is_null() { String::new() } else { unsafe { wstr(name) } };
    let mut g = reg_keys().lock().unwrap();
    if let Some(k) = g.get_mut(&key) {
        if k.values.remove(&nm).is_some() { 0 } else { 2 }
    } else { 6 }
}
extern "win64" fn adv_reg_delete_value_a(key: usize, name: LPCSTR) -> i32 {
    let s = if name.is_null() { String::new() } else { unsafe { cstr(name) } };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    adv_reg_delete_value_w(key, w.as_ptr())
}
extern "win64" fn adv_reg_delete_key_w(root: usize, sub: LPCWSTR) -> i32 {
    let path = unsafe { wstr(sub) };
    let full = reg_full_path(root, &path);
    reg_load();
    let mut g = reg_keys().lock().unwrap();
    let before = g.len();
    g.retain(|_, k| k.path != full && !k.path.starts_with(&format!("{full}\\")));
    let changed = g.len() != before;
    drop(g);
    if changed { reg_save(); 0 } else { 2 }
}
extern "win64" fn adv_reg_delete_key_ex_w(root: usize, sub: LPCWSTR, _view: u32, _reserved: u32) -> i32 { adv_reg_delete_key_w(root, sub) }
extern "win64" fn adv_reg_delete_key_a(root: usize, sub: LPCSTR) -> i32 {
    let s = unsafe { cstr(sub) };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    adv_reg_delete_key_w(root, w.as_ptr())
}
extern "win64" fn adv_reg_enum_key_ex_w(key: usize, index: u32, name: LPWSTR, cch: *mut u32, _cls: *mut u16, _ctime: *mut u64, _reserved: *mut u32, _reserved2: *mut u32) -> i32 {
    let full = { let g = reg_keys().lock().unwrap(); g.get(&key).map(|k| k.path.clone()).unwrap_or_default() };
    if full.is_empty() { return 6; }
    let prefix = format!("{full}\\");
    let mut children: Vec<String> = {
        let g = reg_keys().lock().unwrap();
        g.values().filter_map(|k| {
            if let Some(rest) = k.path.strip_prefix(&prefix) {
                if !rest.contains('\\') { Some(rest.to_string()) } else { None }
            } else { None }
        }).collect()
    };
    children.sort();
    children.dedup();
    let Some(nm) = children.get(index as usize) else { return 259 /* ERROR_NO_MORE_ITEMS */; };
    let w: Vec<u16> = nm.encode_utf16().collect();
    let cap = if cch.is_null() { 0 } else { unsafe { *cch } } as usize;
    if name.is_null() || cap == 0 { if !cch.is_null() { unsafe { *cch = (w.len() + 1) as u32; } } return 122; }
    let n = w.len().min(cap - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), name, n); *name.add(n) = 0; if !cch.is_null() { *cch = n as u32; } }
    0
}
extern "win64" fn adv_get_user_name_w(buf: LPWSTR, len: *mut u32) -> i32 {
    let s = "user";
    let w: Vec<u16> = s.encode_utf16().collect();
    if !len.is_null() { unsafe { *len = (w.len() + 1) as u32; } }
    if !buf.is_null() {
        let cap = if len.is_null() { 0 } else { unsafe { *len } } as usize;
        if cap > w.len() { unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; } }
    }
    1
}
extern "win64" fn adv_lookup_account_name_w(_sys: LPCWSTR, name: LPCWSTR, _sid: *mut u8, _sidlen: *mut u32, _dom: LPWSTR, _domlen: *mut u32, _use: *mut u32) -> BOOL {
    // Report the requested account name as a well-known SID (minimal).
    let _ = name;
    FALSE
}
extern "win64" fn adv_lsa_open_policy(_sys: LPCWSTR, _attrs: u32, _access: u32, out: *mut usize) -> i32 {
    if !out.is_null() { unsafe { *out = 0x8800; } }
    0
}
extern "win64" fn adv_lsa_close(_h: usize) -> i32 { 0 }
extern "win64" fn adv_lsa_add_account_rights(_h: usize, _sid: *const c_void, _rights: *const c_void, _count: u32) -> i32 { 0 }

extern "win64" fn adv_reg_query_value_w(key: usize, name: LPCWSTR, _res: *mut u32, typ: *mut u32, data: *mut u8, len: *mut u32) -> i32 {
    adv_reg_query_value_ex_w(key, name, core::ptr::null_mut(), typ, data, len)
}
extern "win64" fn adv_reg_create_key_ex_a(root: usize, sub: LPCSTR, reserved: u32, class: *mut u16, opts: u32, sam: u32, sa: *mut c_void, out: *mut usize, disp: *mut u32) -> i32 {
    let s = unsafe { cstr(sub) };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    adv_reg_create_key_ex_w(root, w.as_ptr(), reserved, class, opts, sam, sa, out, disp)
}
extern "win64" fn adv_reg_delete_key_a2(root: usize, sub: LPCSTR) -> i32 {
    let s = unsafe { cstr(sub) };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    adv_reg_delete_key_w(root, w.as_ptr())
}
extern "win64" fn adv_reg_open_key_ex_a(_root: usize, sub: LPCSTR, opts: u32, sam: u32, out: *mut usize) -> i32 {
    let s = unsafe { cstr(sub) };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    adv_reg_open_key_ex_w(_root, w.as_ptr(), opts, sam, out)
}
extern "win64" fn adv_reg_query_value_ex_a(key: usize, name: LPCSTR, res: *mut u32, typ: *mut u32, data: *mut u8, len: *mut u32) -> i32 {
    let s = if name.is_null() { String::new() } else { unsafe { cstr(name) } };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    adv_reg_query_value_ex_w(key, if name.is_null() { core::ptr::null() } else { w.as_ptr() }, res, typ, data, len)
}
extern "win64" fn adv_reg_set_value_ex_a(key: usize, name: LPCSTR, res: u32, typ: u32, data: *const u8, len: u32) -> i32 {
    let s = if name.is_null() { String::new() } else { unsafe { cstr(name) } };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    adv_reg_set_value_ex_w(key, if name.is_null() { core::ptr::null() } else { w.as_ptr() }, res, typ, data, len)
}


// ---- registry persistence (phase 4/M4) --------------------------------------
// Registry keys/values are persisted to a simple text file
// ($WINDULATOR_REGISTRY or ~/.config/windulator/registry.txt):
//   [path]
//   name=type:hexbytes
// Reloaded on first use so values survive across processes.
static REG_LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn reg_file_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("WINDULATOR_REGISTRY") { return std::path::PathBuf::from(p); }
    let base = std::env::var("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|_| {
        std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
    });
    base.join("windulator").join("registry.txt")
}
fn reg_load() {
    if REG_LOADED.swap(true, std::sync::atomic::Ordering::SeqCst) { return; }
    let path = reg_file_path();
    let Ok(text) = windulator_sys::fs::read_to_string(&path) else { return };
    let mut cur_path: Option<String> = None;
    let mut g = reg_keys().lock().unwrap();
    for line in text.lines() {
        if line.starts_with('[') && line.ends_with(']') {
            let p = line[1..line.len()-1].to_string();
            let id = REG_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            g.insert(id, RegKey { path: p.clone(), values: HashMap::new() });
            cur_path = Some(p);
        } else if let Some((name, rest)) = line.split_once('=') {
            if let (Some(_), Some((typ, hex))) = (&cur_path, rest.split_once(':')) {
                let bytes: Vec<u8> = (0..hex.len()/2).filter_map(|i| u8::from_str_radix(&hex[i*2..i*2+2], 16).ok()).collect();
                let t: u32 = typ.parse().unwrap_or(1);
                if let Some(k) = g.values_mut().find(|k| k.path == cur_path.clone().unwrap()) {
                    k.values.insert(name.to_string(), (t, bytes));
                }
            }
        }
    }
}
fn reg_save() {
    let path = reg_file_path();
    if let Some(dir) = path.parent() { let _ = windulator_sys::fs::create_dir_all(dir); }
    let g = reg_keys().lock().unwrap();
    let mut out = String::new();
    let mut seen: Vec<&str> = Vec::new();
    for k in g.values() {
        if seen.contains(&k.path.as_str()) { continue; }
        seen.push(&k.path);
        out.push_str(&format!("[{}]\n", k.path));
        for (n, (t, v)) in &k.values {
            out.push_str(&format!("{}={}:{}", n, t, v.iter().map(|b| format!("{:02x}", b)).collect::<String>()));
            out.push('\n');
        }
    }
    let _ = windulator_sys::fs::write(path, out);
}
fn reg_full_path(root: usize, sub: &str) -> String {
    let prefix = match root as u32 { 0x80000001 => "HKCU", 0x80000002 => "HKLM", 0x80000000 => "HKCR", _ => "HKEY" };
    if sub.is_empty() { prefix.to_string() } else { format!("{prefix}\\{sub}") }
}
fn reg_open_path(root: usize, sub: &str) -> usize {
    reg_load();
    let prefix = match root as u32 { 0x80000001 => "HKCU", 0x80000002 => "HKLM", 0x80000000 => "HKCR", _ => "HKEY" };
    let full = if sub.is_empty() { prefix.to_string() } else { format!("{prefix}\\{sub}") };
    let mut g = reg_keys().lock().unwrap();
    if let Some((id, _)) = g.iter().find(|(_, k)| k.path == full) { return *id; }
    let id = REG_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    g.insert(id, RegKey { path: full, values: HashMap::new() });
    id
}

// ============================================================================
// shell32 / shlwapi / ole32 / version / winhttp (minimal stubs)
// ============================================================================
extern "win64" fn shell_shgetfolderpath_w(_h: usize, _csidl: i32, _tok: usize, _flags: u32, _path: LPWSTR) -> i32 { -2147467259 }
extern "win64" fn shell_shgetknownfolderpath(id: *const u8, _flags: u32, _tok: usize, path: *mut LPWSTR) -> i32 {
    if path.is_null() { return -2147024809 }
    // Map common KNOWNFOLDERID GUIDs by their first 4 bytes (the folder kind).
    let name = if id.is_null() { "profile" } else {
        let b = unsafe { core::slice::from_raw_parts(id, 16) };
        // GUIDs are stored little-endian in memory.  Match the known folders:
        //  Documents  fdd39ad0-238f-46af-adb4-6c85480369c7
        //  Desktop    b4bfcc3a-db2c-424c-b029-7fe99a87c641
        //  Downloads  374de290-123f-4565-9164-39c4925e467b
        let d0 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if d0 == 0xfdd3_9ad0 { "documents" }
        else if d0 == 0xb4bf_cc3a { "desktop" }
        else if d0 == 0x374d_e290 { "downloads" }
        else { "profile" }
    };
    let dir = windulator_desktop::known_folder(name);
    let _ = windulator_sys::fs::create_dir_all(&dir);
    let s = dir.to_string_lossy().replace('/', "\\");
    let mut w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let p = w.as_mut_ptr();
    core::mem::forget(w);
    unsafe { *path = p; }
    0
}
#[repr(C)]
struct ShellExecuteInfoW {
    cbSize: u32, fMask: u32, hwnd: u64, lpVerb: *mut u16, lpFile: *mut u16, lpParameters: *mut u16,
    lpDirectory: *mut u16, nShow: i32, _pad: u32, hInstApp: u64, lpIDList: *mut c_void,
    lpClass: *mut u16, hkeyClass: u64, dwHotKey: u32, _pad2: u32, hIcon: u64, hProcess: u64,
}
extern "win64" fn shell_execute_ex(info: *mut u8) -> i32 {
    if info.is_null() { return 0; }
    let se = unsafe { &*(info as *const ShellExecuteInfoW) };
    let file = unsafe { wstr(se.lpFile) };
    let params = if se.lpParameters.is_null() { String::new() } else { unsafe { wstr(se.lpParameters) } };
    // Resolve via the desktop shell helpers (.lnk/.wapp/plain file), then hand
    // off to the host OS if this is a real host file, or mark success.
    if let Some((exe, args)) = windulator_desktop::resolve_exec(&file, &params) {
        if let Ok(st) = windulator_sys::fs::metadata(&exe) {
            if st.is_file() {
                // If the file has machine code PE magic, report launch via the
                // runner env hook; otherwise treat as a document open.
                let _ = args;
            }
        }
    }
    1
}
extern "win64" fn shlw_path_combine_w(_out: LPWSTR, _a: LPCWSTR, _b: LPCWSTR) -> LPWSTR { core::ptr::null_mut() }
extern "win64" fn shlw_path_file_exists_w(p: LPCWSTR) -> i32 { let s = unsafe { wstr(p) }; if std::path::Path::new(&s).exists() { 1 } else { 0 } }
extern "win64" fn shlw_path_remove_file_spec_w(_p: LPWSTR) -> i32 { 0 }
extern "win64" fn shlw_path_is_relative_a(p: LPCSTR) -> i32 {
    let s = unsafe { cstr(p) };
    if s.is_empty() { return 1; }
    let b = s.as_bytes();
    if b[0] == b'\\' || b[0] == b'/' { return 0; }
    if b.len() >= 2 && b[1] == b':' { return 0; }
    1
}
extern "win64" fn shlw_char_lower_w(_p: LPWSTR) -> LPWSTR { core::ptr::null_mut() }
extern "win64" fn ole_co_initialize_ex(_r: *mut c_void, _flags: u32) -> i32 { 0 }
extern "win64" fn ole_co_uninitialize() {}
extern "win64" fn ole_co_create_instance(_clsid: *const u8, _outer: usize, _ctx: u32, _iid: *const u8, out: *mut *mut c_void) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    -2147221164 // REGDB_E_CLASSNOTREG
}
extern "win64" fn version_get_file_version_info_size_w(_file: LPCWSTR, handle: *mut u32) -> u32 {
    if !handle.is_null() { unsafe { *handle = 0x1000; } }
    0x1000
}
extern "win64" fn winhttp_open(agent: LPCWSTR, _access: u32, _proxy: LPCWSTR, _bypass: LPCWSTR, _flags: u32) -> usize {
    let _ = agent;
    0x9000
}
extern "win64" fn winhttp_connect(ses: usize, _host: LPCWSTR, _port: u16, _reserved: u32) -> usize { ses + 1 }
extern "win64" fn winhttp_open_request(_c: usize, _verb: LPCWSTR, _path: LPCWSTR, _ver: LPCWSTR, _ref: LPCWSTR, _accept: *const LPCWSTR, _flags: u32) -> usize { 0x9100 }
extern "win64" fn winhttp_send_request(_r: usize, _hdrs: LPCWSTR, _hlen: u32, _opt: *mut c_void, _olen: u32, _total: u32, _ctx: usize) -> i32 { 0 }
extern "win64" fn winhttp_receive_response(_r: usize, _ctx: *mut c_void) -> i32 { 0 }
extern "win64" fn winhttp_close_handle(_h: usize) -> i32 { 1 }


// ---- advapi32: token / crypto / security stubs (phase 4/M4) -----------------
extern "win64" fn adv_open_process_token(_proc: usize, _access: u32, out: *mut usize) -> i32 {
    if !out.is_null() { unsafe { *out = 0x7001; } }
    1
}
/// GetTokenInformation(TokenHandle, TokenInformationClass, TokenInformation,
/// TokenInformationLength, ReturnLength): P5.6 real classes — TokenElevation
/// (20: TOKEN_ELEVATION { DWORD TokenIsElevated }), TokenElevationType (18:
/// TokenElevationTypeDefault=1), TokenUser (1: TOKEN_USER { SID_AND_ATTRIBUTES
/// { PSID Sid; DWORD Attributes } } with a real SID S-1-5-21-…-1001),
/// TokenGroups (2: TOKEN_GROUPS with Everyone + Administrators SIDs),
/// TokenIntegrityLevel (25: TOKEN_MANDATORY_LABEL with Medium IL SID
/// S-1-16-8192), TokenSessionId (12), TokenType (10: TokenPrimary=1).
extern "win64" fn adv_get_token_information(tok: usize, class: u32, buf: *mut u8, len: u32, ret: *mut u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] GetTokenInformation tok={:#x} class={} buf={:?} len={}", tok, class, buf, len);
    }
    let _ = tok;
    fn sid_bytes(auth: [u8; 6], subs: &[u32]) -> Vec<u8> {
        let mut v = vec![1u8, subs.len() as u8];
        v.extend_from_slice(&auth);
        for s in subs { v.extend_from_slice(&s.to_le_bytes()); }
        v
    }
    match class {
        20 => { // TokenElevation
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 0; } // not elevated (standard user)
            1
        }
        18 => { // TokenElevationType
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 1; } // TokenElevationTypeDefault
            1
        }
        12 => { // TokenSessionId
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 1; }
            1
        }
        8 => { // TokenType (8)
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 1; } // TokenPrimary
            1
        }
        10 => { // TokenStatistics (TOKEN_STATISTICS, 56 bytes on x64)
            if !ret.is_null() { unsafe { *ret = 56; } }
            if buf.is_null() || len < 56 { crate::set_last_error_win(122); return 0; }
            unsafe {
                core::ptr::write_bytes(buf, 0, 56);
                *(buf.add(0) as *mut u64) = 0x7001; // TokenId LUID
                *(buf.add(8) as *mut u64) = 0x7001; // AuthenticationId
                *(buf.add(24) as *mut u32) = 1;     // TokenType = TokenPrimary
                *(buf.add(28) as *mut u32) = 2;     // ImpersonationLevel = SecurityImpersonation
            }
            1
        }
        4 => { // TokenOwner
            let sid = sid_bytes([0,0,0,0,0,5], &[21, 3621754260, 3154987266, 3154987266, 1001]);
            let need = 16 + sid.len() as u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            let sidp = unsafe { buf.add(16) };
            unsafe {
                core::ptr::write_bytes(buf, 0, 16);
                *(buf as *mut *mut u8) = sidp;
                core::ptr::copy_nonoverlapping(sid.as_ptr(), sidp, sid.len());
            }
            1
        }
        5 => { // TokenPrimaryGroup
            let sid = sid_bytes([0,0,0,0,0,5], &[21, 3621754260, 3154987266, 3154987266, 1001]);
            let need = 16 + sid.len() as u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            let sidp = unsafe { buf.add(16) };
            unsafe {
                core::ptr::write_bytes(buf, 0, 16);
                *(buf as *mut *mut u8) = sidp;
                core::ptr::copy_nonoverlapping(sid.as_ptr(), sidp, sid.len());
            }
            1
        }
        6 => { // TokenDefaultDacl: TOKEN_DEFAULT_DACL { PACL DefaultDacl; } (8 bytes)
            // Minimal valid ACL: revision 2, size 8, 0 ACEs.
            let need = 8u32 + 8u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            unsafe {
                core::ptr::write_bytes(buf, 0, need as usize);
                let acl = buf.add(8);
                *(buf as *mut *mut u8) = acl;
                *acl = 2; // AclRevision
                *(acl.add(2) as *mut u16) = 8; // AclSize
                *(acl.add(4) as *mut u16) = 0; // AceCount
                *(acl.add(6) as *mut u16) = 0; // Sbz2
            }
            1
        }
        7 => { // TokenSource: TOKEN_SOURCE { CHAR SourceName[8]; LUID SourceIdentifier; } = 16 bytes
            if !ret.is_null() { unsafe { *ret = 16; } }
            if buf.is_null() || len < 16 { crate::set_last_error_win(122); return 0; }
            unsafe { core::ptr::write_bytes(buf, 0, 16); core::ptr::copy_nonoverlapping(b"WINDULAT".as_ptr(), buf, 8); *(buf.add(8) as *mut u64) = 0x7001; }
            1
        }
        21 => { // TokenHasRestrictions: BOOL
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 0; }
            1
        }
        26 => { // TokenUIAccess: BOOL
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 0; }
            1
        }
        27 => { // TokenMandatoryPolicy: DWORD
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 1; } // TOKEN_MANDATORY_POLICY_NO_WRITE_UP
            1
        }
        28 => { // TokenLogonSid: TOKEN_GROUPS { GroupCount(4)+pad(4); SID_AND_ATTRIBUTES Groups[] } with S-1-5-5-X-Y
            let g = sid_bytes([0,0,0,0,0,5], &[5, 1001, 1001]);
            let need = 8 + 16 + g.len();
            if !ret.is_null() { unsafe { *ret = need as u32; } }
            if buf.is_null() || len < need as u32 { crate::set_last_error_win(122); return 0; }
            unsafe {
                core::ptr::write_bytes(buf, 0, 8 + 16);
                *(buf as *mut u32) = 1;
                let p = buf.add(8 + 16);
                *(buf.add(8) as *mut *mut u8) = p;
                *(buf.add(8 + 8) as *mut u32) = 0xc0000000; // SE_GROUP_ENABLED|SE_GROUP_LOGON_ID
                core::ptr::copy_nonoverlapping(g.as_ptr(), p, g.len());
            }
            1
        }
        3 => { // TokenPrivileges: TOKEN_PRIVILEGES { DWORD PrivilegeCount; LUID_AND_ATTRIBUTES[1] }
            // sizeof(TOKEN_PRIVILEGES) on x64 is 24 (count@0, pad, LUID@8, attrs@16).
            // Chromium's RemoveAllPrivileges rejects a buffer smaller than
            // sizeof(TOKEN_PRIVILEGES), which made the sandbox's GPU process
            // launch fail with SBOX_ERROR_CANNOT_CREATE_RESTRICTED_TOKEN (49).
            let need = 24u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            unsafe { core::ptr::write_bytes(buf, 0, need as usize); }
            1
        }
        9 => { // TokenImpersonationLevel
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = 2; }
            1
        }
        11 => { // TokenRestrictedSids: TOKEN_GROUPS, empty
            if !ret.is_null() { unsafe { *ret = 8; } }
            if buf.is_null() || len < 8 { crate::set_last_error_win(122); return 0; }
            unsafe { core::ptr::write_bytes(buf, 0, 8); }
            1
        }
        22 => { // TokenAccessInformation: TOKEN_ACCESS_INFORMATION (0x50 bytes)
            if !ret.is_null() { unsafe { *ret = 0x50; } }
            if buf.is_null() || len < 0x50 { crate::set_last_error_win(122); return 0; }
            unsafe { core::ptr::write_bytes(buf, 0, 0x50); }
            1
        }
        1 => { // TokenUser: TOKEN_USER { SID_AND_ATTRIBUTES { Sid ptr (8); Attributes (4) } } = 16 bytes + SID
            let sid = sid_bytes([0,0,0,0,0,5], &[21, 3621754260, 3154987266, 3154987266, 1001]);
            let need = 16 + sid.len() as u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            let sidp = unsafe { buf.add(16) };
            unsafe {
                core::ptr::write_bytes(buf, 0, 16);
                *(buf as *mut *mut u8) = sidp;
                core::ptr::copy_nonoverlapping(sid.as_ptr(), sidp, sid.len());
            }
            1
        }
        2 => { // TokenGroups: TOKEN_GROUPS { DWORD GroupCount; SID_AND_ATTRIBUTES Groups[] } with 2 SIDs
            let g1 = sid_bytes([0,0,0,0,0,1], &[0]);           // Everyone S-1-1-0
            let g2 = sid_bytes([0,0,0,0,0,5], &[32]);          // Administrators S-1-5-32-544? use 32
            let g2 = sid_bytes([0,0,0,0,0,5], &[32, 544]);
            // x64 layout: GroupCount@0 (4) + pad(4), Groups[]@8, each SID_AND_ATTRIBUTES 16 bytes.
            let need = 8 + 2 * 16 + g1.len() + g2.len();
            if !ret.is_null() { unsafe { *ret = need as u32; } }
            if buf.is_null() || len < need as u32 { crate::set_last_error_win(122); return 0; }
            unsafe {
                core::ptr::write_bytes(buf, 0, 8 + 2 * 16);
                *(buf as *mut u32) = 2;
                let p1 = buf.add(8 + 2 * 16);
                *(buf.add(8) as *mut *mut u8) = p1;
                *(buf.add(8 + 8) as *mut u32) = 0x4 /* SE_GROUP_ENABLED */;
                core::ptr::copy_nonoverlapping(g1.as_ptr(), p1, g1.len());
                let p2 = p1.add(g1.len());
                *(buf.add(8 + 16) as *mut *mut u8) = p2;
                *(buf.add(8 + 16 + 8) as *mut u32) = 0x4;
                core::ptr::copy_nonoverlapping(g2.as_ptr(), p2, g2.len());
            }
            1
        }
        25 => { // TokenIntegrityLevel: TOKEN_MANDATORY_LABEL { SID_AND_ATTRIBUTES Label { Sid; Attributes } } = 16 + SID S-1-16-8192
            let sid = sid_bytes([0,0,0,0,0,16], &[8192]);
            let need = 16 + sid.len() as u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            let sidp = unsafe { buf.add(16) };
            unsafe {
                core::ptr::write_bytes(buf, 0, 16);
                *(buf as *mut *mut u8) = sidp;
                *(buf.add(8) as *mut u32) = 0x20 /* SE_GROUP_INTEGRITY */;
                core::ptr::copy_nonoverlapping(sid.as_ptr(), sidp, sid.len());
            }
            1
        }
        29 => { // TokenIsAppContainer: BOOL
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = if appcontainer_active() { 1 } else { 0 }; }
            1
        }
        31 => { // TokenAppContainerSid: TOKEN_APPCONTAINER_INFORMATION { PSID TokenAppContainer }
            let sid = sid_bytes([0,0,0,0,0,15], &[2, 0x12345678, 0x9abcdef0, 0x11223344, 0x55667788]); // S-1-15-2-... (app container SID family)
            let need = 16u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            unsafe {
                core::ptr::write_bytes(buf, 0, 16);
                if appcontainer_active() {
                    let sidp = buf.add(16);
                    // store the SID inline after the pointer? caller passes only 16 bytes; keep pointer to static SID copy
                    let p = sid.as_ptr();
                    core::mem::forget(sid);
                    *(buf as *mut *mut u8) = p as *mut u8;
                }
            }
            1
        }
        30 => { // TokenCapabilities: TOKEN_GROUPS { GroupCount(4)+pad(4); Groups[] } = 8 bytes, no capabilities
            if !ret.is_null() { unsafe { *ret = 8; } }
            if buf.is_null() || len < 8 { crate::set_last_error_win(122); return 0; }
            unsafe { core::ptr::write_bytes(buf, 0, 8); }
            1
        }
        32 => { // TokenAppContainerSid length probe (TokenAppContainerSid already covered); TokenIsAppContainer variant
            if !ret.is_null() { unsafe { *ret = 4; } }
            if buf.is_null() || len < 4 { crate::set_last_error_win(122); return 0; }
            unsafe { *(buf as *mut u32) = if appcontainer_active() { 1 } else { 0 }; }
            1
        }
        // TokenUserClaimAttributes(33), TokenDeviceClaimAttributes(34),
        // TokenSecurityAttributes(39): empty claim-attribute collections.
        // Chromium's GetTokenInfo() probes with (NULL, 0): the call must fail
        // with ERROR_INSUFFICIENT_BUFFER and report a NONZERO size, otherwise
        // the sandbox token setup fails (GPU launch error_code=49).
        33 | 34 | 35 | 36 => {
            let need = 8u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            unsafe { core::ptr::write_bytes(buf, 0, need as usize); }
            1
        }
        39 => { // TokenSecurityAttributes: TOKEN_SECURITY_ATTRIBUTES_INFORMATION
            // x64: Version(WORD)@0, Reserved(WORD)@2, AttributeCount(DWORD)@4,
            // pAttributeV1(ptr)@8 -> 16 bytes.  Chromium's FindSecurityAttribute
            // checks Version == TOKEN_SECURITY_ATTRIBUTES_INFORMATION_VERSION_V1 (1)
            // and requires a buffer >= 16 bytes; a zeroed 8-byte buffer tripped
            // the DCHECK at msedge.dll +0x8d4d3cc.
            let need = 16u32;
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            unsafe {
                core::ptr::write_bytes(buf, 0, need as usize);
                *(buf as *mut u16) = 1; // Version = V1
                *(buf.add(4) as *mut u32) = 0; // AttributeCount
                *(buf.add(8) as *mut u64) = 0; // pAttributeV1
            }
            1
        }
        _ => {
            // Unknown classes: behave like Windows on the size probe.
            let need = if len > 0 { len } else { 16 };
            if !ret.is_null() { unsafe { *ret = need; } }
            if buf.is_null() || len < need { crate::set_last_error_win(122); return 0; }
            unsafe { for i in 0..len as usize { *buf.add(i) = 0; } }
            1
        }
    }
}
/// True when the process is running with an AppContainer identity (set by
/// WINDULATOR_APPCONTAINER=1 or a package identity, like a packaged app).
fn appcontainer_active() -> bool {
    std::env::var_os("WINDULATOR_APPCONTAINER").map(|v| v != "0").unwrap_or(false)
        || std::env::var("WINDULATOR_PACKAGE_FAMILY").map(|s| !s.is_empty()).unwrap_or(false)
}
extern "win64" fn adv_set_token_information(_tok: usize, _class: u32, _buf: *mut u8, _len: u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] SetTokenInformation tok={:#x} class={} len={}", _tok, _class, _len);
    }
    1
}
extern "win64" fn adv_get_user_name_a(buf: *mut u8, len: *mut u32) -> i32 {
    let s = b"user";
    if !len.is_null() { unsafe { *len = s.len() as u32; } }
    if !buf.is_null() { unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len()); } }
    1
}
/// Build a SID (revision 1) for a well-known SID type into `buf`.
///   WinNullSid(0), WinWorldSid(1) S-1-1-0, WinLocalSid(2) S-1-2-0,
///   WinNtAuthoritySid(7), WinDialupSid(8) S-1-5-1, WinNetworkSid(9) S-1-5-2,
///   WinBatchSid(10) S-1-5-3, WinInteractiveSid(11) S-1-5-4,
///   WinServiceSid(12) S-1-5-6, WinAnonymousSid(13) S-1-5-7,
///   WinAuthenticatedUserSid(17) S-1-5-11, WinRestrictedCodeSid(18) S-1-5-12,
///   WinLocalSystemSid(22) S-1-5-18, WinLocalServiceSid(23) S-1-5-19,
///   WinNetworkServiceSid(24) S-1-5-20,
///   WinBuiltinDomainSid(25) S-1-5-32,
///   WinBuiltinAdministratorsSid(26) S-1-5-32-544,
///   WinBuiltinUsersSid(27) S-1-5-32-545, WinBuiltinGuestsSid(28) S-1-5-32-546.
fn build_well_known_sid(kind: u32, sid: *mut u8, size: *mut u32) -> (bool, usize) {
    // Sub-authorities in little-endian order.
    let subs: &[u32] = match kind {
        0 => &[],                       // WinNullSid S-1-0-0 -> authority 0, no subs (valid SID S-1-0)
        1 => &[0],                      // S-1-1-0
        2 => &[0],                      // S-1-2-0 (authority 2)
        7 => &[],                       // S-1-5 (nt authority)
        8 => &[1], 9 => &[2], 10 => &[3], 11 => &[4], 12 => &[6], 13 => &[7],
        17 => &[11], 18 => &[12],
        22 => &[18], 23 => &[19], 24 => &[20],
        25 => &[32], 26 => &[32, 544], 27 => &[32, 545], 28 => &[32, 546],
        _ => return (false, 0),
    };
    let authority: [u8; 6] = match kind {
        1 => [0,0,0,0,0,1],
        2 => [0,0,0,0,0,2],
        _ => [0,0,0,0,0,5],
    };
    let len = 8 + subs.len() * 4;
    let need = len;
    if size.is_null() || sid.is_null() || (unsafe { *size } as usize) < need {
        if !size.is_null() { unsafe { *size = need as u32; } }
        return (false, need);
    }
    unsafe {
        core::ptr::write_bytes(sid, 0, len);
        *sid = 1; // revision
        *sid.add(1) = subs.len() as u8;
        // big-endian authority
        for i in 0..6 { *sid.add(2 + i) = authority[i]; }
        for (i, s) in subs.iter().enumerate() {
            let p = sid.add(8 + i * 4);
            core::ptr::copy_nonoverlapping(s.to_le_bytes().as_ptr(), p, 4);
        }
    }
    (true, need)
}
extern "win64" fn adv_create_well_known_sid(kind: u32, _domain: *mut c_void, sid: *mut u8, size: *mut u32) -> i32 {
    let (ok, _) = build_well_known_sid(kind, sid, size);
    if ok { 1 } else { set_last_error_win(122 /* ERROR_INSUFFICIENT_BUFFER */); 0 }
}
extern "win64" fn adv_cr_sid_len(subs: u8) -> u32 { 8 + subs as u32 * 4 }
extern "win64" fn adv_sid_to_string_sid(sid: *mut u8) -> *mut u16 {
    if sid.is_null() { return core::ptr::null_mut(); }
    let rev = unsafe { *sid };
    let cnt = unsafe { *sid.add(1) } as usize;
    let mut authority: u64 = 0;
    for i in 0..6 { authority = (authority << 8) | unsafe { *sid.add(2 + i) } as u64; }
    let mut out = format!("S-{rev}-{authority}");
    for i in 0..cnt {
        let ptr = unsafe { sid.add(8 + i * 4) as *const u32 };
        let sub = u32::from_le(unsafe { core::ptr::read_unaligned(ptr) });
        out.push_str(&format!("-{sub}"));
    }
    let w: Vec<u16> = out.encode_utf16().chain(Some(0)).collect();
    // Allocated with LocalAlloc (the caller frees SID strings with LocalFree).
    let p = unsafe { local_alloc_bridge(w.len() * 2) } as *mut u16;
    if p.is_null() { return core::ptr::null_mut(); }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); }
    p
}
extern "win64" fn adv_convert_sid_to_string_sid(sid: *mut u8, out: *mut *mut u16) -> i32 {
    if out.is_null() { return 0; }
    let s = adv_sid_to_string_sid(sid);
    if s.is_null() { unsafe { *out = core::ptr::null_mut(); } return 0; }
    unsafe { *out = s; }
    1
}
/// ConvertStringSecurityDescriptorToSecurityDescriptorW(StringSecurityDescriptor,
/// SDDLRevision, pSecurityDescriptor, SecurityDescriptorSize): return a
/// minimal self-relative SECURITY_DESCRIPTOR (control SE_SELF_RELATIVE=0x8000).
/// Minimal valid layout: revision 1, control SE_SELF_RELATIVE|SE_DACL_PRESENT.
extern "win64" fn adv_convert_string_security_descriptor_w(
    _sddl: *const u16, _rev: u32, out: *mut *mut c_void, size: *mut u32,
) -> i32 {
    let len: usize = 0x40;
    let p = unsafe { local_alloc_bridge(0) } as *mut u8;
    let _ = p;
    // Allocate with crt/local alloc; SECURITY_DESCRIPTOR is freed by LocalFree.
    let buf = unsafe { local_alloc_bridge(len) } as *mut u8;
    if buf.is_null() { return 0; }
    unsafe {
        core::ptr::write_bytes(buf, 0, len);
        *buf = 1; // Revision
        // Control: SE_SELF_RELATIVE (0x8000) | SE_DACL_PRESENT (0x4) — 2 bytes at +2
        core::ptr::write_unaligned(buf.add(2) as *mut u16, 0x8004);
    }
    if !out.is_null() { unsafe { *out = buf as *mut c_void; } }
    if !size.is_null() { unsafe { *size = len as u32; } }
    1
}
/// ---- ACL / security descriptor builders (advapi32) -------------------------
/// ACL header (winnt.h): Revision(1) Sbz1(1) AclSize(2) AceCount(2) Sbz2(2).
/// InitializeAcl(pAcl, nAclLength, dwAclRevision) — note the argument order:
/// length is the *second* parameter and revision the third (winnt.h).
extern "win64" fn adv_initialize_acl(acl: *mut u8, size: u32, rev: u32) -> i32 {
    if acl.is_null() || size < 8 { return 0; }
    unsafe {
        *acl = rev as u8;
        *acl.add(1) = 0;
        core::ptr::write_unaligned(acl.add(2) as *mut u16, size as u16);
        core::ptr::write_unaligned(acl.add(4) as *mut u16, 0);
        core::ptr::write_unaligned(acl.add(6) as *mut u16, 0);
    }
    1
}
/// Append an ACCESS_ALLOWED_ACE (type 0): header {AceType, AceFlags, AceSize(2)} + Mask(4) + Sid.
extern "win64" fn adv_add_access_allowed_ace(acl: *mut u8, rev: u32, mask: u32, sid: *mut u8) -> i32 {
    adv_add_ace_common(acl, rev, 0, 0, mask, sid)
}
extern "win64" fn adv_add_access_allowed_ace_ex(acl: *mut u8, rev: u32, flags: u32, mask: u32, sid: *mut u8) -> i32 {
    adv_add_ace_common(acl, rev, 0, flags, mask, sid)
}
extern "win64" fn adv_add_access_denied_ace(acl: *mut u8, rev: u32, mask: u32, sid: *mut u8) -> i32 {
    adv_add_ace_common(acl, rev, 1, 0, mask, sid)
}
/// AddAce(pAcl, dwAceRevision, dwStartingAceIndex, pAceList, nAceListLength)
extern "win64" fn adv_add_ace(acl: *mut u8, _rev: u32, _index: u32, list: *mut u8, len: u32) -> i32 {
    if acl.is_null() || list.is_null() { return 0; }
    let acl_size = unsafe { core::ptr::read_unaligned(acl.add(2) as *const u16) } as usize;
    let count = unsafe { core::ptr::read_unaligned(acl.add(4) as *const u16) };
    // Append at end of used ACL: header(8) + total ace bytes. We can only
    // append if the buffer has room (AclSize is the caller's capacity).
    let mut used = 8usize;
    for _ in 0..count {
        if used + 4 > acl_size { return 0; }
        let sz = unsafe { core::ptr::read_unaligned(acl.add(used + 2) as *const u16) } as usize;
        if sz < 4 { return 0; }
        used += sz;
    }
    if used + len as usize > acl_size { return 0; }
    unsafe { core::ptr::copy_nonoverlapping(list, acl.add(used), len as usize); }
    unsafe { core::ptr::write_unaligned(acl.add(4) as *mut u16, count.wrapping_add(1)); }
    1
}
fn adv_add_ace_common(acl: *mut u8, _rev: u32, ace_type: u8, flags: u32, mask: u32, sid: *mut u8) -> i32 {
    if acl.is_null() || sid.is_null() { return 0; }
    let sid_len = adv_get_length_sid(sid) as usize;
    let ace_len = 8 + sid_len;
    let acl_size = unsafe { core::ptr::read_unaligned(acl.add(2) as *const u16) } as usize;
    let count = unsafe { core::ptr::read_unaligned(acl.add(4) as *const u16) };
    // find the current end of the ACE list
    let mut used = 8usize;
    for _ in 0..count {
        if used + 4 > acl_size { return 0; }
        let sz = unsafe { core::ptr::read_unaligned(acl.add(used + 2) as *const u16) } as usize;
        if sz < 4 { return 0; }
        used += sz;
    }
    if used + ace_len > acl_size { return 0; }
    unsafe {
        *acl.add(used) = ace_type;
        *acl.add(used + 1) = flags as u8;
        core::ptr::write_unaligned(acl.add(used + 2) as *mut u16, ace_len as u16);
        core::ptr::write_unaligned(acl.add(used + 4) as *mut u32, mask);
        core::ptr::copy_nonoverlapping(sid, acl.add(used + 8), sid_len);
        core::ptr::write_unaligned(acl.add(4) as *mut u16, count.wrapping_add(1));
    }
    1
}
/// P7: IsValidAcl — Chromium's AccessControlList::FromPACL checks the ACL
/// header; an auto-stub returning TRUE without checking was harmless, but the
/// sandbox's SetEntriesInAcl path needed real ACL builders (below).
extern "win64" fn adv_is_valid_acl(acl: *mut u8) -> i32 {
    if acl.is_null() { return 0; }
    unsafe {
        let rev = *acl;
        let size = core::ptr::read_unaligned(acl.add(2) as *const u16);
        let count = core::ptr::read_unaligned(acl.add(4) as *const u16);
        ((2..=4).contains(&rev) && size >= 8 && size <= 0x7fff && count < 0x1000) as i32
    }
}
/// BuildTrusteeWithSidW(pTrustee, pSid): TRUSTEE_W layout on x64:
/// pMultipleTrustee(0), MultipleTrusteeOperation(8), TrusteeForm(0xc),
/// TrusteeType(0x10), ptstrName(0x18) — 0x20 bytes.
extern "win64" fn adv_build_trustee_with_sid(trustee: *mut u8, sid: *mut u8) -> () {
    if trustee.is_null() { return; }
    unsafe {
        core::ptr::write_bytes(trustee, 0, 0x20);
        core::ptr::write_unaligned(trustee.add(0xc) as *mut u32, 0 /* TRUSTEE_IS_SID */);
        core::ptr::write_unaligned(trustee.add(0x10) as *mut u32, 0 /* TRUSTEE_IS_UNKNOWN */);
        core::ptr::write_unaligned(trustee.add(0x18) as *mut *mut u8, sid);
    }
}
/// Add a raw ACE (type, flags, mask, sid) into an ACL; returns 1 on success.
fn acl_add_ace_raw(acl: *mut u8, ace_type: u8, flags: u8, mask: u32, sid: *mut u8) -> i32 {
    if acl.is_null() { return 0; }
    unsafe {
        let acl_size = core::ptr::read_unaligned(acl.add(2) as *const u16) as usize;
        let count = core::ptr::read_unaligned(acl.add(4) as *const u16);
        let sid_len = if sid.is_null() { 0 } else { adv_get_length_sid(sid) as usize };
        let ace_len = 8 + sid_len;
        let mut used = 8usize;
        for _ in 0..count {
            if used + 4 > acl_size { return 0; }
            let sz = core::ptr::read_unaligned(acl.add(used + 2) as *const u16) as usize;
            if sz < 4 { return 0; }
            used += sz;
        }
        if used + ace_len > acl_size { return 0; }
        *acl.add(used) = ace_type;
        *acl.add(used + 1) = flags;
        core::ptr::write_unaligned(acl.add(used + 2) as *mut u16, ace_len as u16);
        core::ptr::write_unaligned(acl.add(used + 4) as *mut u32, mask);
        if !sid.is_null() { core::ptr::copy_nonoverlapping(sid, acl.add(used + 8), sid_len); }
        core::ptr::write_unaligned(acl.add(4) as *mut u16, count.wrapping_add(1));
    }
    1
}
/// AddMandatoryAce(acl, rev, flags, policy, label_sid): SYSTEM_MANDATORY_LABEL_ACE
/// (type 0x11) with mask = policy.
extern "win64" fn adv_add_mandatory_ace(acl: *mut u8, _rev: u32, flags: u32, policy: u32, sid: *mut u8) -> i32 {
    acl_add_ace_raw(acl, 0x11, flags as u8, policy, sid)
}
/// AddConditionalAce(pAcl, dwAceRevision, AceFlags, AceType, AccessMask, pSid,
/// ConditionStr, ReturnLength): size-probe semantics: if the ACL has no room,
/// set ERROR_INSUFFICIENT_BUFFER and *ReturnLength = needed total.
extern "win64" fn adv_add_conditional_ace(acl: *mut u8, _rev: u32, flags: u32, ace_type: u32, mask: u32, sid: *mut u8, cond: *const u16, ret_len: *mut u32) -> i32 {
    if acl.is_null() { return 0; }
    let sid_len = if sid.is_null() { 0 } else { (unsafe { adv_get_length_sid(sid) }) as usize };
    let cond_bytes = if cond.is_null() { 0 } else { unsafe { let mut n = 0usize; while *cond.add(n) != 0 { n += 1; } (n + 1) * 2 } };
    let ace_len = 8 + sid_len + cond_bytes;
    unsafe {
        let acl_size = core::ptr::read_unaligned(acl.add(2) as *const u16) as usize;
        let count = core::ptr::read_unaligned(acl.add(4) as *const u16);
        let mut used = 8usize;
        for _ in 0..count {
            if used + 4 > acl_size { break; }
            let sz = core::ptr::read_unaligned(acl.add(used + 2) as *const u16) as usize;
            if sz < 4 { break; }
            used += sz;
        }
        if used + ace_len > acl_size {
            if !ret_len.is_null() { *ret_len = (used + ace_len) as u32; }
            crate::set_last_error_win(122 /* ERROR_INSUFFICIENT_BUFFER */);
            return 0;
        }
        if !acl_add_ace_raw(acl, ace_type as u8, flags as u8, mask, sid) != 0 {
            if !ret_len.is_null() { *ret_len = (used + ace_len) as u32; }
            return 1;
        }
        if !ret_len.is_null() { *ret_len = (used + ace_len) as u32; }
        1
    }
}
/// SetEntriesInAclW(cCount, pList, OldAcl, NewAcl): build a new ACL from
/// EXPLICIT_ACCESS_W entries (GRANT_ACCESS=1/SET_ACCESS=2 -> allow,
/// DENY_ACCESS=3 -> deny, REVOKE_ACCESS=4 -> skip).  NewAcl is LocalAlloc'd.
extern "win64" fn adv_set_entries_in_acl_w(count: u32, list: *const u8, old_acl: *mut u8, out: *mut *mut u8) -> u32 {
    if out.is_null() { return 87; }
    let mut total = 8usize;
    let old_valid = !old_acl.is_null() && unsafe { adv_is_valid_acl(old_acl) != 0 };
    if old_valid {
        let sz = unsafe { core::ptr::read_unaligned(old_acl.add(2) as *const u16) } as usize;
        total = sz.max(8);
    }
    // First pass: compute extra ACE bytes.
    let mut extra = 0usize;
    for i in 0..count as usize {
        let ea = unsafe { list.add(i * 0x30) };
        let mode = unsafe { core::ptr::read_unaligned(ea.add(4) as *const u32) };
        if mode == 4 { continue; } // REVOKE_ACCESS
        let trustee = unsafe { ea.add(0x10) };
        let form = unsafe { core::ptr::read_unaligned(trustee.add(0xc) as *const u32) };
        let pt = unsafe { core::ptr::read_unaligned(trustee.add(0x18) as *const *mut u8) };
        let sid_len = if pt.is_null() { 0 } else if form == 0 { (unsafe { adv_get_length_sid(pt) }) as usize } else { 20 };
        extra += 8 + sid_len;
    }
    total += extra;
    let new_acl = unsafe { local_alloc_bridge(total) } as *mut u8;
    if new_acl.is_null() { return 8; }
    unsafe {
        core::ptr::write_bytes(new_acl, 0, total);
        *new_acl = 2; // ACL_REVISION
        core::ptr::write_unaligned(new_acl.add(2) as *mut u16, total as u16);
        if old_valid {
            let osz = core::ptr::read_unaligned(old_acl.add(2) as *const u16) as usize;
            core::ptr::copy_nonoverlapping(old_acl, new_acl, osz);
            core::ptr::write_unaligned(new_acl.add(2) as *mut u16, total as u16);
        }
    }
    for i in 0..count as usize {
        let ea = unsafe { list.add(i * 0x30) };
        let perms = unsafe { core::ptr::read_unaligned(ea as *const u32) };
        let mode = unsafe { core::ptr::read_unaligned(ea.add(4) as *const u32) };
        let inherit = unsafe { core::ptr::read_unaligned(ea.add(8) as *const u32) };
        if mode == 4 { continue; }
        let trustee = unsafe { ea.add(0x10) };
        let form = unsafe { core::ptr::read_unaligned(trustee.add(0xc) as *const u32) };
        let pt = unsafe { core::ptr::read_unaligned(trustee.add(0x18) as *const *mut u8) };
        let ace_type = if mode == 3 { 1u8 /* ACCESS_DENIED_ACE_TYPE */ } else { 0u8 /* ACCESS_ALLOWED */ };
        let sid: *mut u8 = if pt.is_null() { core::ptr::null_mut() } else if form == 0 { pt } else {
            // Name trustee: build a synthetic user SID inline after the ACL? Use a static SID.
            static NAME_SID: [u8; 16] = [1, 2, 0,0,0,0,0,5, 32,0,0,0, 0x20,0x02,0,0];
            NAME_SID.as_ptr() as *mut u8
        };
        let flags = ((inherit & 3) << 4) as u8; // OBJECT_INHERIT/CONTAINER_INHERIT -> ACE flags 0x10/0x20
        let _ = acl_add_ace_raw(new_acl, ace_type, flags, perms, sid);
    }
    unsafe { *out = new_acl; }
    0
}
extern "win64" fn adv_set_entries_in_acl_a(count: u32, list: *const u8, old_acl: *mut u8, out: *mut *mut u8) -> u32 {
    adv_set_entries_in_acl_w(count, list, old_acl, out)
}
extern "win64" fn adv_initialize_security_descriptor(sd: *mut u8, rev: u32) -> i32 {
    if sd.is_null() { return 0; }
    unsafe { core::ptr::write_bytes(sd, 0, 0x28); *sd = rev as u8; }
    1
}
/// SetSecurityDescriptorDacl(sd, bDaclPresent, pAcl, bDaclDefaulted): the
/// pointer is stored as an absolute pointer (SE_SELF_RELATIVE not set).
extern "win64" fn adv_set_security_descriptor_dacl(sd: *mut u8, present: i32, acl: *mut u8, _defaulted: i32) -> i32 {
    if sd.is_null() { return 0; }
    unsafe {
        let ctrl = core::ptr::read_unaligned(sd.add(2) as *const u16);
        let ctrl = if present != 0 { ctrl | 0x0004 /* SE_DACL_PRESENT */ } else { ctrl & !0x0004 };
        core::ptr::write_unaligned(sd.add(2) as *mut u16, ctrl);
        core::ptr::write_unaligned(sd.add(0x10) as *mut *mut u8, acl);
    }
    1
}
extern "win64" fn adv_set_security_descriptor_owner(sd: *mut u8, owner: *mut u8, _defaulted: i32) -> i32 {
    if sd.is_null() { return 0; }
    unsafe { core::ptr::write_unaligned(sd.add(4) as *mut *mut u8, owner); }
    1
}
extern "win64" fn adv_set_security_descriptor_group(sd: *mut u8, group: *mut u8, _defaulted: i32) -> i32 {
    if sd.is_null() { return 0; }
    unsafe { core::ptr::write_unaligned(sd.add(8) as *mut *mut u8, group); }
    1
}
extern "win64" fn adv_get_security_descriptor_length(sd: *mut u8) -> u32 {
    if sd.is_null() { return 0; }
    // Minimal SD (absolute pointers): fixed header + pointed-to parts are not
    // contiguous; report the header size (0x28).
    let _ = sd;
    0x28
}
extern "win64" fn adv_initialize_sid(sid: *mut u8, authority: u8, subs: u8) -> i32 {
    if sid.is_null() { return 0; }
    unsafe {
        *sid = 1; *sid.add(1) = subs;
        for i in 0..6 { *sid.add(2 + i) = if i == 5 { authority } else { 0 }; }
        core::ptr::write_bytes(sid.add(8), 0, subs as usize * 4);
    }
    1
}
extern "win64" fn adv_get_acl_information(acl: *mut u8, _cls: u32, info: *mut u8, len: u32) -> i32 {
    if acl.is_null() || info.is_null() || len < 8 { return 0; }
    unsafe {
        // ACL_SIZE_INFORMATION { DWORD AceCount; DWORD AclBytesInUse; DWORD AclBytesFree; }
        let count = core::ptr::read_unaligned(acl.add(4) as *const u16) as u32;
        let size = core::ptr::read_unaligned(acl.add(2) as *const u16) as u32;
        core::ptr::write_unaligned(info as *mut u32, count);
        core::ptr::write_unaligned(info.add(4) as *mut u32, size);
        core::ptr::write_unaligned(info.add(8) as *mut u32, 0);
    }
    1
}
/// BuildExplicitAccessWithNameW(pExplicitAccess, pTrusteeName, AccessPermissions,
/// AccessMode, Inheritance): fill EXPLICIT_ACCESS_W (0x18 bytes header).
extern "win64" fn adv_build_explicit_access_with_name_w(ea: *mut u8, name: *const u16, perms: u32, mode: u32, inherit: u32) -> i32 {
    if ea.is_null() { return 0; }
    unsafe {
        // EXPLICIT_ACCESS_W: grfAccessPermissions(0), grfAccessMode(4), grfInheritance(8),
        // Trustee(0x10): pMultipleTrustee(0x10), MultipleTrusteeOperation(0x18), TrusteeForm(0x1c), TrusteeType(0x20), ptstrName(0x28)
        core::ptr::write_bytes(ea, 0, 0x40);
        core::ptr::write_unaligned(ea as *mut u32, perms);
        core::ptr::write_unaligned(ea.add(4) as *mut u32, mode);
        core::ptr::write_unaligned(ea.add(8) as *mut u32, inherit);
        core::ptr::write_unaligned(ea.add(0x1c) as *mut u32, 1 /* TRUSTEE_IS_NAME */);
        core::ptr::write_unaligned(ea.add(0x20) as *mut u32, 1 /* TRUSTEE_IS_USER */);
        core::ptr::write_unaligned(ea.add(0x28) as *mut *const u16, name);
    }
    1
}
/// BuildSecurityDescriptorW(pOwner, pGroup, cAccess, pAccess, cAudit, pAudit,
/// pOldSD, pSizeNewSD, pNewSD): returns a Win32 error code (0 = success) and a
/// minimal self-relative SECURITY_DESCRIPTOR backed by LocalAlloc.
extern "win64" fn adv_build_security_descriptor_w(
    _owner: *mut c_void, _group: *mut c_void, _c_access: u32, _access: *mut c_void,
    _c_audit: u32, _audit: *mut c_void, _old_sd: *mut c_void,
    out_size: *mut u32, out_sd: *mut *mut c_void,
) -> i32 {
    if out_sd.is_null() { return 87; }
    let len = 0x40usize;
    let buf = unsafe { local_alloc_bridge(len) } as *mut u8;
    if buf.is_null() { return 8; }
    unsafe {
        core::ptr::write_bytes(buf, 0, len);
        *buf = 1;
        core::ptr::write_unaligned(buf.add(2) as *mut u16, 0x8004);
    }
    unsafe { *out_sd = buf as *mut c_void; }
    if !out_size.is_null() { unsafe { *out_size = len as u32; } }
    0
}
extern "win64" fn adv_free_sid(sid: *mut c_void) -> *mut c_void { sid }
extern "win64" fn adv_allocate_and_initialize_sid(
    authority: u8, subs: u64, n: u32, d1: u32, d2: u32, d3: u32, d4: u32, d5: u32, d6: u32, d7: u32, out: *mut *mut u8,
) -> i32 {
    if out.is_null() { return 0; }
    let len = 8 + n as usize * 4;
    let layout = std::alloc::Layout::from_size_align(len, 8).unwrap();
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    if p.is_null() { return 0; }
    unsafe {
        *p = 1; *p.add(1) = n as u8;
        for i in 0..6 { *p.add(2 + i) = if i == 5 { authority } else { 0 }; }
        let vals = [d1, d2, d3, d4, d5, d6, d7, 0];
        for i in 0..n as usize { core::ptr::copy_nonoverlapping(vals[i].to_le_bytes().as_ptr(), p.add(8 + i * 4), 4); }
        *out = p;
    }
    1
}
extern "win64" fn adv_check_token_membership(_tok: usize, _sid: *mut c_void, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 1 }
extern "win64" fn adv_equal_sid(a: *const c_void, b: *const c_void) -> i32 {
    if a.is_null() || b.is_null() { return 0; }
    // SID: Revision(1), SubAuthorityCount(1), IdentifierAuthority(6),
    // SubAuthority[Count](4*Count).
    unsafe {
        let ca = *(a as *const u8).add(1) as usize;
        let cb = *(b as *const u8).add(1) as usize;
        if ca != cb { return 0; }
        let len = 8 + 4 * ca;
        core::slice::from_raw_parts(a as *const u8, len) == core::slice::from_raw_parts(b as *const u8, len)
    }.into()
}
/// Well-known local user SID S-1-5-21-0-0-0-1000 (6 sub-authorities) placed in
/// `buf` (capacity >= 8 + 6*4 = 32 bytes).
fn local_user_sid(buf: &mut [u8]) -> Option<usize> {
    if buf.len() < 32 { return None; }
    for b in buf.iter_mut().take(32) { *b = 0; }
    buf[0] = 1; buf[1] = 6;
    buf[2..8].copy_from_slice(&[0, 0, 0, 0, 0, 5]); // IdentifierAuthority = NT (5)
    let subs: [u32; 6] = [21, 0, 0, 0, 0, 1000];
    for (i, v) in subs.iter().enumerate() {
        buf[8 + i * 4..12 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    Some(32)
}
extern "win64" fn adv_get_length_sid(sid: *mut u8) -> u32 {
    if sid.is_null() { return 0; }
    unsafe { 8 + 4 * (*sid.add(1) as u32) }
}
extern "win64" fn adv_copy_sid(dst: *mut u8, dst_len: u32, src: *mut u8) -> i32 {
    if dst.is_null() || src.is_null() { return 0; }
    let len = adv_get_length_sid(src) as usize;
    if (dst_len as usize) < len { return 0; }
    unsafe { core::ptr::copy_nonoverlapping(src, dst, len); }
    1
}
extern "win64" fn adv_is_valid_sid(sid: *mut u8) -> i32 {
    if sid.is_null() { return 0; }
    unsafe { (*sid == 1 && *sid.add(1) <= 15) as i32 }
}
extern "win64" fn adv_get_sid_identifier_authority(sid: *mut u8) -> *mut u8 {
    if sid.is_null() { core::ptr::null_mut() } else { unsafe { sid.add(2) } }
}
extern "win64" fn adv_convert_string_sid_to_sid(s: *const u16, out: *mut *mut u8) -> i32 {
    // Any well-formed SID string becomes our local-user SID.
    if s.is_null() || out.is_null() { return 0; }
    let txt = unsafe { wstr(s) };
    if !txt.starts_with("S-1-") { return 0; }
    let p = unsafe { crate::seh_bridge::crt_malloc(32) };
    if p.is_null() { return 0; }
    if local_user_sid(unsafe { core::slice::from_raw_parts_mut(p, 32) }).is_some() {
        unsafe { *out = p; }
        1
    } else { 0 }
}
extern "win64" fn adv_convert_sid_to_string_sid_a(sid: *mut u8, out: *mut *mut u8) -> i32 {
    if sid.is_null() || out.is_null() { return 0; }
    let count = unsafe { *sid.add(1) } as usize;
    let mut txt = String::from("S-1-5");
    for i in 0..count {
        let v = unsafe { *(sid.add(8 + i * 4) as *const u32) };
        txt.push('-'); txt.push_str(&v.to_string());
    }
    let bytes = txt.as_bytes();
    let p = unsafe { crate::seh_bridge::crt_malloc(bytes.len() + 1) };
    if p.is_null() { return 0; }
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()); *p.add(bytes.len()) = 0; *out = p; }
    1
}
extern "win64" fn adv_lookup_account_sid_a(sid: *mut u8, name: *mut u8, name_len: *mut u32, dom: *mut u8, dom_len: *mut u32, use_: *mut i32, _sid_type: *mut i32) -> i32 {
    let _ = sid;
    let n = b"user\0"; let d = b"WINPC\0";
    if !name_len.is_null() && !name.is_null() { unsafe { *name_len = n.len() as u32; core::ptr::copy_nonoverlapping(n.as_ptr(), name, 4); } }
    if !dom_len.is_null() && !dom.is_null() { unsafe { *dom_len = d.len() as u32; core::ptr::copy_nonoverlapping(d.as_ptr(), dom, 6); } }
    if !use_.is_null() { unsafe { *use_ = 1; } } // SidTypeUser
    1
}
extern "win64" fn adv_lookup_account_name_a(name: *const u8, dom: *const u8, sid: *mut u8, sid_len: *mut u32, use_: *mut i32, _ref_dom: *mut *mut u8, _sid_type: *mut i32) -> i32 {
    let _ = (name, dom);
    if sid_len.is_null() { return 0; }
    if sid.is_null() || unsafe { (*sid_len as usize) < 32 } { unsafe { *sid_len = 32; } return 0; }
    if local_user_sid(unsafe { core::slice::from_raw_parts_mut(sid, 32) }).is_none() { return 0; }
    unsafe { *sid_len = 32; }
    if !use_.is_null() { unsafe { *use_ = 1; } }
    1
}
extern "win64" fn adv_duplicate_token(_tok: usize, _level: u32, out: *mut usize) -> i32 { if !out.is_null() { unsafe { *out = 0x7002; } } 1 }
/// DuplicateTokenEx(hExistingToken, dwDesiredAccess, lpTokenAttributes,
/// ImpersonationLevel, TokenType, phNewToken) -> BOOL.  Chromium's sandbox
/// (StartSandboxedProcess, GPU process launch) duplicates the process token
/// before restricting it; without this export it was an auto-stub that
/// returned success without writing the output handle, so the sandbox failed
/// with SBOX_ERROR_CANNOT_CREATE_RESTRICTED_TOKEN (error_code=49).
extern "win64" fn adv_duplicate_token_ex(
    _tok: usize, _access: u32, _attr: *mut c_void, _imp: u32, _ty: u32, out: *mut usize,
) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] DuplicateTokenEx tok={:#x} access={:#x}", _tok, _access);
    }
    if out.is_null() { return 0; }
    unsafe { *out = 0x7003; }
    1
}
/// CreateRestrictedToken(ExistingTokenHandle, Flags, DisableSidCount, SidsToDisable,
/// DeletePrivilegeCount, PrivilegesToDelete, RestrictedSidCount, SidsToRestrict, NewTokenHandle)
extern "win64" fn adv_create_restricted_token(_tok: usize, _flags: u32, _nd: u32, _sd: *mut c_void, _np: u32, _pd: *mut c_void, _nr: u32, _sr: *mut c_void, out: *mut usize) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] CreateRestrictedToken tok={:#x} flags={:#x} nd={} np={} nr={}", _tok, _flags, _nd, _np, _nr);
    }
    if out.is_null() { return 0; }
    unsafe { *out = 0x7002; }
    1
}
/// CreateAppContainerProfile(pszAppContainerName, pszDisplayName, pszDescription,
/// pCapabilities, dwCapabilityCount, pSidAppContainerSid)
extern "win64" fn adv_create_appcontainer_profile(_name: *const u16, _disp: *const u16, _desc: *const u16, _caps: *mut c_void, _n: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    // S-1-15-2-... app container SID
    let sid = vec![1u8, 5, 0,0,0,0,0,15, 2,0,0,0, 0x78,0x56,0x34,0x12, 0xf0,0xde,0xbc,0x9a, 0x44,0x33,0x22,0x11, 0x88,0x77,0x66,0x55];
    let b = sid.into_boxed_slice();
    unsafe { *out = Box::into_raw(b) as *mut c_void; }
    0
}
extern "win64" fn adv_delete_appcontainer_profile(_sid: *mut c_void) -> i32 { 0 }
extern "win64" fn adv_derive_appcontainer_sid(_sid: *mut c_void, _cap: u32, _caps: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let sid = vec![1u8, 5, 0,0,0,0,0,15, 2,0,0,0, 0x78,0x56,0x34,0x12, 0xf0,0xde,0xbc,0x9a, 0x44,0x33,0x22,0x11, 0x88,0x77,0x66,0x55];
    let b = sid.into_boxed_slice();
    unsafe { *out = Box::into_raw(b) as *mut c_void; }
    0
}
extern "win64" fn adv_get_appcontainer_named_object_sid(_token: usize, _cap: *mut c_void, _n: u32, _flags: u32, out: *mut *mut c_void) -> i32 {
    // GetAppContainerNamedObjectPath(Token, AppContainerSid, ObjectType, Flags, Buffer, ReturnLength)
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let sid = vec![1u8, 5, 0,0,0,0,0,15, 2,0,0,0, 0x78,0x56,0x34,0x12, 0xf0,0xde,0xbc,0x9a, 0x44,0x33,0x22,0x11, 0x88,0x77,0x66,0x55];
    let b = sid.into_boxed_slice();
    unsafe { *out = Box::into_raw(b) as *mut c_void; }
    0
}
extern "win64" fn adv_get_appcontainer_named_object_path(_token: usize, _cap: *mut c_void, _n: u32, _flags: u32, _buf: *mut u16) -> i32 {
    let _ = (_token, _cap, _n, _flags, _buf);
    0
}
extern "win64" fn adv_get_appcontainer_token(_tok: usize, out: *mut usize) -> i32 {
    if out.is_null() { return 0; }
    unsafe { *out = 0x7003; }
    1
}
extern "win64" fn adv_access_check(_sa: *mut c_void, _tok: usize, _desired: u32, _gen: *mut c_void, _privs: *mut c_void, _granted: *mut u32, _privsets: *mut u32, _status: *mut i32) -> i32 { 1 }
extern "win64" fn adv_get_security_info(_h: usize, _cls: u32, _info: u32, _owner: *mut *mut c_void, _group: *mut *mut c_void, _dacl: *mut *mut c_void, _sacl: *mut *mut c_void, _sd: *mut *mut c_void) -> u32 { 0 }
extern "win64" fn adv_system_function_036(buf: *mut u8, len: u32) -> i32 {
    if buf.is_null() { return 0; }
    if let Ok(mut f) = windulator_sys::HostFile::open("/dev/urandom") {
        use std::io::Read;
        if f.read_exact(unsafe { core::slice::from_raw_parts_mut(buf, len as usize) }).is_ok() { return 1; }
    }
    0
}
extern "win64" fn adv_crypt_acquire_context_a(prov: *mut usize, _cont: *const u8, _name: *const u8, _type: u32, _flags: u32) -> i32 {
    if !prov.is_null() { unsafe { *prov = 0x7100; } }
    1
}
extern "win64" fn adv_crypt_acquire_context_w(prov: *mut usize, _cont: *const u8, _name: *const u16, _type: u32, _flags: u32) -> i32 {
    if !prov.is_null() { unsafe { *prov = 0x7100; } }
    1
}
extern "win64" fn adv_crypt_gen_random(_h: usize, len: u32, buf: *mut u8) -> i32 {
    if buf.is_null() { return 0; }
    use std::io::Read;
    if let Ok(mut f) = windulator_sys::HostFile::open("/dev/urandom") {
        if f.read_exact(unsafe { core::slice::from_raw_parts_mut(buf, len as usize) }).is_ok() { return 1; }
    }
    0
}
extern "win64" fn adv_crypt_release_context(_h: usize, _flags: u32) -> i32 { 1 }
// CryptoAPI hashing (c1.dll hashes source/precompiled header data with
// CryptCreateHash/CryptHashData/CryptGetHashParam).  We only support the
// algorithms a compiler pass uses: CALG_MD5 (0x8003), CALG_SHA1 (0x8004),
// CALG_SHA_256 (0x800c), CALG_SHA_384/512.
static ADV_HASHES: OnceLock<Mutex<HashMap<usize, (u32, Vec<u8>)>>> = OnceLock::new();
fn adv_hashes() -> &'static Mutex<HashMap<usize, (u32, Vec<u8>)>> { ADV_HASHES.get_or_init(|| Mutex::new(HashMap::new())) }
static ADV_HASH_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x9000);
extern "win64" fn adv_crypt_create_hash(prov: usize, alg: u32, _key: usize, flags: u32, ph: *mut usize) -> i32 {
    let _ = (prov, flags);
    if ph.is_null() { return 0; }
    let id = ADV_HASH_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    adv_hashes().lock().unwrap().insert(id, (alg, Vec::new()));
    unsafe { *ph = id; }
    1
}
extern "win64" fn adv_crypt_hash_data(h: usize, data: *const u8, len: u32, flags: u32) -> i32 {
    let _ = flags;
    let mut g = adv_hashes().lock().unwrap();
    if let Some(e) = g.get_mut(&h) {
        if !data.is_null() && len > 0 { e.1.extend_from_slice(unsafe { core::slice::from_raw_parts(data, len as usize) }); }
        1
    } else { 0 }
}
extern "win64" fn adv_crypt_destroy_hash(h: usize) -> i32 { adv_hashes().lock().unwrap().remove(&h); 1 }
extern "win64" fn adv_crypt_get_hash_param(h: usize, param: u32, data: *mut u8, len: *mut u32, flags: u32) -> i32 {
    let _ = flags;
    let g = adv_hashes().lock().unwrap();
    let Some((alg, buf)) = g.get(&h) else { return 0; };
    // HP_HASHSIZE = 4 (DWORD), HP_HASHVAL = 2 (raw digest).
    let digest: Vec<u8> = match *alg {
        0x8003 => { // CALG_MD5: placeholder digest derived from SHA-256 (compilers only compare)
            let d = sha256(buf); d[..16].to_vec()
        }
        0x8004 => { let d = sha256(buf); d[..20].to_vec() }
        _ => sha256(buf).to_vec(),
    };
    if param == 4 {
        if !len.is_null() { unsafe { *len = 4; } }
        if !data.is_null() { unsafe { *(data as *mut u32) = digest.len() as u32; } }
        return 1;
    }
    if param == 2 {
        if len.is_null() { return 0; }
        let want = unsafe { *len } as usize;
        if data.is_null() || want < digest.len() { unsafe { *len = digest.len() as u32; } return 0; }
        unsafe { core::ptr::copy_nonoverlapping(digest.as_ptr(), data, digest.len()); *len = digest.len() as u32; }
        return 1;
    }
    1
}
extern "win64" fn adv_safer_create_level(_scope: u32, _level: u32, _flags: u32, out_level: *mut usize, _reserved: *mut c_void) -> i32 { if !out_level.is_null() { unsafe { *out_level = 0x1001; } } 1 }
extern "win64" fn adv_safer_compute_token_from_level(_handle: *mut usize, _level: usize, _flags: u32, out_token: *mut usize, _reserved: *mut c_void) -> i32 { if !out_token.is_null() { unsafe { *out_token = 0xE003; } } 1 }
extern "win64" fn adv_noop() -> i32 { 1 }

// ---- kernel32: console input / process memory (phase 4/M4) -------------------
// Console input queue: INPUT_RECORD (20 bytes; EventType@0, Event union@4;
// KEY_EVENT_RECORD: bKeyDown@0, wRepeatCount@4, wVirtualKeyCode@6, uChar@10,
// dwControlKeyState@12).  Filled by scripted `conkey:<vk>[:<char>]` and read
// by ReadConsoleInputW / PeekConsoleInputW / FlushConsoleInputBuffer.
static CON_INPUT: std::sync::OnceLock<std::sync::Mutex<std::collections::VecDeque<[u8; 20]>>> = std::sync::OnceLock::new();
fn con_input() -> &'static std::sync::Mutex<std::collections::VecDeque<[u8; 20]>> { CON_INPUT.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new())) }
/// Push a key-down + key-up INPUT_RECORD pair for a virtual key / char.
pub(crate) fn con_input_push_key(vk: u16, ch: u16, ctrl: u32) {
    let mut q = con_input().lock().unwrap();
    for down in [1u8, 0u8] {
        let mut rec = [0u8; 20];
        rec[0..2].copy_from_slice(&1u16.to_le_bytes()); // KEY_EVENT
        rec[4] = down;
        rec[8..10].copy_from_slice(&1u16.to_le_bytes()); // wRepeatCount
        rec[10..12].copy_from_slice(&vk.to_le_bytes());
        rec[14..16].copy_from_slice(&ch.to_le_bytes());
        rec[16..20].copy_from_slice(&ctrl.to_le_bytes());
        q.push_back(rec);
    }
}
extern "win64" fn k32_read_console_input_a(h: HANDLE, rec: *mut u8, len: DWORD, read: *mut DWORD) -> BOOL { k32_read_console_input_w(h, rec, len, read) }
extern "win64" fn k32_read_console_input_w(_h: HANDLE, rec: *mut u8, len: DWORD, read: *mut DWORD) -> BOOL {
    if rec.is_null() { return FALSE; }
    let mut q = con_input().lock().unwrap();
    let mut n = 0u32;
    while n < len && !q.is_empty() {
        let r = q.pop_front().unwrap();
        unsafe { core::ptr::copy_nonoverlapping(r.as_ptr(), rec.add(n as usize * 20), 20); }
        n += 1;
    }
    if !read.is_null() { unsafe { *read = n; } }
    TRUE
}
extern "win64" fn k32_peek_console_input_w(_h: HANDLE, rec: *mut u8, len: DWORD, read: *mut DWORD) -> BOOL {
    if rec.is_null() { return FALSE; }
    let q = con_input().lock().unwrap();
    let mut n = 0u32;
    for r in q.iter() {
        if n >= len { break; }
        unsafe { core::ptr::copy_nonoverlapping(r.as_ptr(), rec.add(n as usize * 20), 20); }
        n += 1;
    }
    if !read.is_null() { unsafe { *read = n; } }
    TRUE
}
extern "win64" fn k32_flush_console_input_buffer(_h: HANDLE) -> BOOL { con_input().lock().unwrap().clear(); TRUE }
extern "win64" fn k32_get_number_of_console_input_events(_h: HANDLE, n: *mut DWORD) -> BOOL {
    if n.is_null() { return FALSE; }
    unsafe { *n = con_input().lock().unwrap().len() as DWORD; }
    TRUE
}
fn range_readable(addr: u64, len: usize) -> bool {
    windulator_sys::mem_range_ok(addr as usize, len, false)
}
fn range_writable(addr: u64, len: usize) -> bool {
    windulator_sys::mem_range_ok(addr as usize, len, true)
}
extern "win64" fn k32_read_process_memory(_p: HANDLE, base: *const u8, buf: *mut u8, size: usize, read: *mut usize) -> BOOL {
    if buf.is_null() || base.is_null() { return FALSE; }
    if !range_readable(base as u64, size) {
        if !read.is_null() { unsafe { *read = 0; } }
        crate::set_last_error_win(299 /* ERROR_PARTIAL_COPY */);
        return FALSE;
    }
    unsafe { core::ptr::copy_nonoverlapping(base, buf, size); if !read.is_null() { *read = size; } }
    TRUE
}
/// ReadDirectoryChangesW: polling directory watcher.  A watch keeps the last
/// directory listing; each call scans the directory, reports the first change
/// (name added/removed/modified, or a size/mtime change) as a
/// FILE_NOTIFY_INFORMATION record and updates the snapshot.  The handle is a
/// directory handle opened with CreateFileW(FILE_LIST_DIRECTORY).
static DIR_WATCH: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, Vec<(String, bool, u64)>>>> = std::sync::OnceLock::new();
fn dir_watch() -> &'static std::sync::Mutex<HashMap<u64, Vec<(String, bool, u64)>>> {
    DIR_WATCH.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
fn scan_dir_entries(dir: &str) -> Vec<(String, bool, u64)> {
    let mut out: Vec<(String, bool, u64)> = Vec::new();
    if let Ok(rd) = windulator_sys::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let m = e.metadata().ok();
            out.push((name, m.as_ref().map(|m| m.is_dir()).unwrap_or(false), m.map(|m| m.len()).unwrap_or(0)));
        }
    }
    out.sort();
    out
}
extern "win64" fn k32_read_directory_changes_w(h: HANDLE, buf: *mut u8, len: DWORD, _watch: BOOL, _filter: DWORD, ret: *mut DWORD, _ov: *mut c_void, _routine: usize) -> BOOL {
    if std::env::var_os("WINDULATOR_TRACE_IOCP").is_some() {
        eprintln!("[rdc] ReadDirectoryChangesW h={:#x} buf={:#x} len={} ov={:#x}", h as u64, buf as u64, len, _ov as u64);
    }
    extern "C" { fn __windulator_file_final_path_w(h: *mut c_void, buf: *mut u16, size: u32) -> u32; }
    if buf.is_null() || len < 16 { crate::set_last_error_win(122); return FALSE; }
    let mut pathw = [0u16; 512];
    let n = unsafe { __windulator_file_final_path_w(h, pathw.as_mut_ptr(), 512) };
    if n == 0 { crate::set_last_error_win(6); return FALSE; }
    let win = String::from_utf16_lossy(&pathw[..n as usize]);
    // Map C:\... back to the host path.
    // Map C:\... back to the host path (same rule as the CRT win_path).
    let mut host = win.replace('\\', "/");
    if host.len() >= 2 && host.as_bytes()[1] == b':' { host = host[2..].to_string(); if !host.starts_with('/') { host.insert(0, '/'); } }
    let now = scan_dir_entries(&host);
    let mut w = dir_watch().lock().unwrap();
    let key = h as u64;
    let prev = match w.get(&key) {
        Some(p) => p.clone(),
        None => { w.insert(key, now.clone()); crate::set_last_error_win(997 /* ERROR_IO_PENDING */); return FALSE; }
    };
    // Find the first difference.
    let mut change: Option<(u32, String)> = None;
    for (name, isdir, size) in &now {
        match prev.iter().find(|(n, _, _)| n == name) {
            None => { change = Some((1 /* FILE_ACTION_ADDED */, name.clone())); break; }
            Some((_, _, psize)) if psize != size => { change = Some((3 /* FILE_ACTION_MODIFIED */, name.clone())); break; }
            _ => {}
        }
        let _ = isdir;
    }
    if change.is_none() {
        for (name, _, _) in &prev {
            if !now.iter().any(|(n, _, _)| n == name) { change = Some((2 /* FILE_ACTION_REMOVED */, name.clone())); break; }
        }
    }
    w.insert(key, now);
    drop(w);
    let Some((action, name)) = change else { crate::set_last_error_win(997); return FALSE; };
    // FILE_NOTIFY_INFORMATION: NextEntryOffset@0, Action@4, FileNameLength@8, FileName@12 (UTF-16).
    let wname: Vec<u16> = name.encode_utf16().collect();
    let need = 12 + wname.len() * 2;
    if (len as usize) < need { crate::set_last_error_win(122); return FALSE; }
    unsafe {
        core::ptr::write_bytes(buf, 0, need);
        *(buf as *mut u32) = 0;
        *(buf.add(4) as *mut u32) = action;
        *(buf.add(8) as *mut u32) = (wname.len() * 2) as u32;
        core::ptr::copy_nonoverlapping(wname.as_ptr() as *const u8, buf.add(12), wname.len() * 2);
    }
    if !ret.is_null() { unsafe { *ret = need as DWORD; } }
    TRUE
}
extern "win64" fn k32_set_console_active_screen_buffer(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_set_console_cp(_cp: UINT) -> BOOL { TRUE }
extern "win64" fn k32_set_console_cursor_position(_h: HANDLE, _pos: *const c_void) -> BOOL { TRUE }
extern "win64" fn k32_get_console_screen_buffer_info_ex(_h: HANDLE, info: *mut u8) -> BOOL {
    if info.is_null() { crate::set_last_error_win(87); return FALSE; }
    // CONSOLE_SCREEN_BUFFER_INFOEX (x64, 104 bytes): cbSize@0, dwSize@4,
    // dwCursorPosition@8, wAttributes@12, srWindow@14, dwMaximumWindowSize@22.
    unsafe {
        core::ptr::write_bytes(info, 0, 104);
        *(info as *mut u32) = 104;
        *(info.add(4) as *mut u16) = 120;
        *(info.add(6) as *mut u16) = 30;
        *(info.add(14) as *mut u16) = 120;
        *(info.add(16) as *mut u16) = 29;
        *(info.add(22) as *mut u16) = 120;
        *(info.add(24) as *mut u16) = 30;
        *(info.add(28) as *mut u16) = 0x0007;
        *(info.add(30) as *mut u16) = 0x0007;
    }
    TRUE
}

fn table2(entries: Vec<(&'static str, usize)>) -> HashMap<String, u64> {
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}

pub fn kernel32_extra_table() -> HashMap<String, u64> {
    let mut m = rsrc::extra_kernel32();
    for (n, a) in vec![
        ("AddVectoredExceptionHandler", seh::crt_rtl_add_vectored_exception_handler as usize),
        ("RemoveVectoredExceptionHandler", seh::crt_rtl_remove_vectored_exception_handler as usize),
        ("ReadConsoleInputA", k32_read_console_input_a as usize),
        ("ReadConsoleInputW", k32_read_console_input_w as usize),
        ("ReadProcessMemory", k32_read_process_memory as usize),
        ("ReadDirectoryChangesW", k32_read_directory_changes_w as usize),
        ("SetConsoleActiveScreenBuffer", k32_set_console_active_screen_buffer as usize),
        ("SetConsoleCP", k32_set_console_cp as usize),
        ("SetConsoleCursorPosition", k32_set_console_cursor_position as usize),
        ("GetConsoleScreenBufferInfoEx", k32_get_console_screen_buffer_info_ex as usize),
        ("WriteProcessMemory", k32_write_process_memory as usize),
        ("VirtualAllocEx", k32_virtual_alloc_ex as usize),
        ("SetFileApisToOEM", k32_set_file_apis_to_oem as usize),
        ("SetFileApisToANSI", k32_set_file_apis_to_ansi as usize),
        ("SetThreadAffinityMask", k32_set_thread_affinity_mask as usize),
        ("SetFileAttributesW", k32_set_file_attributes_w as usize),
        ("RemoveDirectoryW", k32_remove_directory_w as usize),
        ("OpenFileMappingW", k32_open_file_mapping_w as usize),
        ("MoveFileWithProgressW", k32_move_file_with_progress_w as usize),
        ("GlobalMemoryStatusEx", k32_global_memory_status_ex as usize),
        ("GetProcessTimes", k32_get_process_times as usize),
        ("GetThreadTimes", k32_get_thread_times as usize),
        ("GetLargePageMinimum", k32_get_large_page_minimum as usize),
        ("GetFileInformationByHandle", k32_get_file_information_by_handle as usize),
        ("GetDiskFreeSpaceW", k32_get_disk_free_space_w as usize),
        ("FileTimeToDosDateTime", k32_file_time_to_dos_date_time as usize),
        ("DosDateTimeToFileTime", k32_dos_date_time_to_file_time as usize),
        ("LocalFileTimeToFileTime", k32_local_file_time_to_file_time as usize),
        ("FileTimeToLocalFileTime", k32_file_time_to_local_file_time as usize),
        ("FormatMessageW", k32_format_message_w as usize),
        ("CreateHardLinkW", k32_create_hard_link_w as usize),
        ("FindNextFileW", k32_find_next_file_w as usize),
        ("FindFirstStreamW", k32_find_first_stream_w as usize),
        ("FindNextStreamW", k32_find_next_stream_w as usize),
        ("GetLogicalDriveStringsW", k32_get_logical_drive_strings_w as usize),
        ("SetFileAttributesA", k32_set_file_attributes_a as usize),
        ("IsWow64Process", k32_is_wow64_process as usize),
        ("IsValidCodePage", k32_is_valid_code_page as usize),
        ("GetVersionExA", k32_get_version_ex_a as usize),
        ("GetDynamicTimeZoneInformation", k32_get_dynamic_time_zone_information as usize),
        ("VerLanguageNameW", k32_ver_language_name_w as usize),
        ("VerLanguageNameA", k32_ver_language_name_w as usize),
        ("GetLogicalDrives", k32_get_logical_drives as usize),
        ("GetNumberOfConsoleInputEvents", k32_get_number_of_console_input_events as usize),
        ("PeekConsoleInputW", k32_peek_console_input_w as usize),
        ("PeekConsoleInputA", k32_peek_console_input_a as usize),
        ("SetConsoleOutputCP", k32_set_console_output_cp as usize),
        ("SetConsoleScreenBufferSize", k32_set_console_screen_buffer_size as usize),
        ("SetConsoleTextAttribute", k32_set_console_text_attribute as usize),
        ("SetConsoleTitleA", k32_set_console_title_a as usize),
        ("SetConsoleTitleW", k32_set_console_title_w as usize),
        ("SetSystemTime", k32_set_system_time as usize),
        ("UnlockFile", k32_unlock_file as usize),
        ("GetVolumeInformationW", k32_get_volume_information_w as usize),
        ("GetVolumeInformationByHandleW", k32_get_volume_information_by_handle_w as usize),
        ("GetVolumeInformationA", k32_get_volume_information_a as usize),
        ("GetVolumeNameForVolumeMountPointA", k32_get_volume_name_for_volume_mount_point_a as usize),
        ("GetVolumePathNamesForVolumeNameA", k32_get_volume_path_names_for_volume_name_a as usize),
        ("GetVolumePathNamesForVolumeNameW", k32_get_volume_path_names_for_volume_name_w as usize),
        ("Process32First", k32_process32_first as usize),
        ("K32EnumProcesses", k32_enum_processes as usize),
        ("K32EnumProcessModules", k32_enum_process_modules as usize),
        ("K32EnumProcessModulesEx", k32_enum_process_modules_ex as usize),
        ("K32GetModuleInformation", k32_get_module_information as usize),
        ("K32GetModuleBaseNameW", k32_get_module_base_name_w as usize),
        ("K32GetModuleBaseNameA", k32_get_module_base_name_w as usize),
        ("K32GetModuleFileNameExW", k32_get_module_file_name_ex_w as usize),
        ("K32GetModuleFileNameExA", k32_get_module_file_name_ex_w as usize),
        ("K32GetProcessImageFileNameW", k32_get_process_image_file_name_w as usize),
        ("K32GetProcessImageFileNameA", k32_get_process_image_file_name_w as usize),
        ("Process32Next", k32_process32_next as usize),
        ("Process32FirstW", k32_process32_first as usize),
        ("Process32NextW", k32_process32_next as usize),
        ("lstrlenW", k32_lstrlen_w as usize),
        ("GlobalSize", k32_global_size as usize),
        ("GetUserDefaultLangID", k32_get_user_default_lang_id as usize),
        ("GetProductInfo", k32_get_product_info as usize),
        ("RtlCaptureStackBackTrace", crate::ntdll::crt_rtl_capture_stack_back_trace as usize),
        ("DiscardVirtualMemory", k32_discard_virtual_memory as usize),
        ("GetSystemPowerStatus", k32_get_system_power_status as usize),
        ("GetProcessMitigationPolicy", k32_get_process_mitigation_policy as usize),
        ("SetProcessMitigationPolicy", k32_set_process_mitigation_policy as usize),
        ("RegisterPowerSettingNotification", k32_register_power_setting_notification as usize),
        ("RegisterSuspendResumeNotification", k32_register_suspend_resume_notification as usize),
        ("UnregisterPowerSettingNotification", k32_unregister_power_setting_notification as usize),
        ("UnregisterSuspendResumeNotification", k32_unregister_suspend_resume_notification as usize),
        ("GetUserGeoID", k32_get_user_geo_id as usize),
        ("GetGeoInfoW", k32_get_geo_info_w as usize),
        ("PrefetchVirtualMemory", k32_prefetch_virtual_memory as usize),
        ("HeapSetInformation", k32_heap_set_information as usize),
        ("SetThreadInformation", k32_set_thread_information as usize),
        ("SetProcessShutdownParameters", k32_set_process_shutdown_parameters as usize),
        ("WerRegisterCustomMetadata", k32_wer_register_custom_metadata as usize),
        ("GetSystemDefaultLangID", k32_get_system_default_lang_id as usize),
        ("SetPriorityClass", k32_set_priority_class as usize),
        ("GetPriorityClass", k32_get_priority_class as usize),
        ("CopyFileExW", k32_copy_file_ex_w as usize),
        ("ExpandEnvironmentStringsW", k32_expand_environment_strings_w as usize),
        ("FindNextChangeNotification", k32_find_next_change_notification as usize),
        ("GetCompressedFileSizeW", k32_get_compressed_file_size_w as usize),
        ("GetWindowsDirectoryW", k32_get_windows_directory_w as usize),
        ("GetDriveTypeW", k32_get_drive_type_w as usize),
        ("GlobalLock", k32_global_lock as usize),
        ("GlobalUnlock", k32_global_unlock as usize),
        ("FindFirstChangeNotificationW", k32_find_first_change_notification_w as usize),
        ("FindCloseChangeNotification", k32_find_close_change_notification as usize),
        ("UnhandledExceptionFilter", k32_unhandled_exception_filter as usize),
        ("IsDebuggerPresent", k32_is_debugger_present as usize),
        ("EncodePointer", k32_encode_pointer as usize),
        ("DecodePointer", k32_decode_pointer as usize),
        ("InitializeSListHead", k32_initialize_slist_head as usize),
        ("RtlPcToFileHeader", k32_rtl_pc_to_file_header as usize),
        ("SwitchToThread", k32_switch_to_thread as usize),
        ("SetThreadStackGuarantee", k32_set_thread_stack_guarantee as usize),
        ("GetEnvironmentStringsW", k32_get_environment_strings_w as usize),
        ("FreeEnvironmentStringsW", k32_free_environment_strings_w as usize),
        ("GetEnvironmentStrings", k32_get_environment_strings_a as usize),
        ("GetEnvironmentStringsA", k32_get_environment_strings_a as usize),
        ("FreeEnvironmentStringsA", k32_free_environment_strings_a as usize),
        ("CompareStringW", k32_compare_string_w as usize),
        ("CompareStringEx", k32_compare_string_ex as usize),
        ("CompareStringOrdinal", k32_compare_string_ordinal as usize),
        ("LCMapStringW", k32_lcmap_string_w as usize),
        ("LCMapStringEx", k32_lcmap_string_ex as usize),
        ("GetStringTypeW", k32_get_string_type_w as usize),
        ("GetOEMCP", k32_get_oem_cp as usize),
        ("GetComputerNameExW", k32_get_computer_name_ex_w as usize),
        ("GetComputerNameExA", k32_get_computer_name_ex_a as usize),
        ("FindFirstFileExW", k32_find_first_file_ex_w as usize),
        ("FindFirstFileExA", k32_find_first_file_ex_a as usize),
        ("GetModuleHandleExW", k32_get_module_handle_ex_w as usize),
        ("GetModuleHandleExA", k32_get_module_handle_ex_w as usize),
        ("GetFinalPathNameByHandleW", k32_get_final_path_name_by_handle_w as usize),
        ("GetFinalPathNameByHandleA", k32_get_final_path_name_by_handle_a as usize),
        ("WriteFileEx", k32_write_file_ex as usize),
        ("ReadFileEx", k32_read_file_ex as usize),
        ("SetFileInformationByHandle", k32_set_file_information_by_handle as usize),
        ("CreateNamedPipeW", k32_create_named_pipe_w as usize),
        ("InitializeProcThreadAttributeList", procattr::table()[0].1),
        ("UpdateProcThreadAttribute", procattr::table()[1].1),
        ("DeleteProcThreadAttributeList", procattr::table()[2].1),
        ("WaitOnAddress", k32_wait_on_address as usize),
        ("WakeByAddressAll", k32_wake_by_address_all as usize),
        ("WakeByAddressSingle", k32_wake_by_address_single as usize),
        ("ProcessPrng", k32_process_prng as usize),
        ("GetUserProfileDirectoryW", k32_get_user_profile_directory_w as usize),
        ("OutputDebugStringW", k32_output_debug_string_w as usize),
        ("OutputDebugStringA", k32_output_debug_string_w as usize),
        ("CreateActCtxW", k32_create_act_ctx_w as usize),
        ("ActivateActCtx", k32_activate_act_ctx as usize),
        ("DeactivateActCtx", k32_deactivate_act_ctx as usize),
        ("ReleaseActCtx", k32_release_act_ctx as usize),
        ("AddRefActCtx", k32_add_ref_act_ctx as usize),
        ("FlushInstructionCache", k32_flush_instruction_cache as usize),
        ("FlushProcessWriteBuffers", k32_flush_process_write_buffers as usize),
        ("DebugBreak", k32_debug_break as usize),
        ("HeapCreate", k32_heap_create as usize),
        ("HeapDestroy", k32_heap_destroy as usize),
        ("GetLocaleInfoEx", k32_get_locale_info_ex as usize),
        ("GetCalendarInfoEx", k32_get_calendar_info_ex as usize),
        ("EnumCalendarInfoExEx", k32_enum_calendar_info_ex_ex as usize),
        ("GetLocaleInfoA", k32_get_locale_info_a as usize),
        ("GetLocaleInfoW", k32_get_locale_info_a as usize),
        ("GetDateFormatA", k32_get_date_format_a as usize),
        ("CharUpperA", k32_char_upper_a as usize),
        ("lstrcmpiA", k32_lstrcmpi_a as usize),
        ("GetSystemDefaultLCID", k32_get_system_default_lcid as usize),
        ("GetUserDefaultLCID", k32_get_user_default_lcid as usize),
        ("GetUserDefaultLocaleName", k32_get_user_default_locale_name as usize),
        ("GetStringTypeExW", k32_get_string_type_ex_w as usize),
        ("GetStringTypeExA", k32_get_string_type_ex_w as usize),
        ("GetLogicalProcessorInformation", k32_get_logical_processor_information as usize),
        ("GetLogicalProcessorInformationEx", k32_get_logical_processor_information_ex as usize),
        ("GetActiveProcessorGroupCount", k32_get_active_processor_group_count as usize),
        ("GetActiveProcessorCount", k32_get_active_processor_count as usize),
        ("GetCurrentProcessorNumber", k32_get_current_processor_number as usize),
        ("GetCurrentProcessorNumberEx", k32_get_current_processor_number_ex as usize),
        ("GetNumaHighestNodeNumber", k32_get_numa_highest_node_number as usize),
        ("GetNumaProcessorNodeEx", k32_get_numa_processor_node_ex as usize),
        ("GetProcessGroupAffinity", k32_get_process_group_affinity as usize),
        ("GetThreadGroupAffinity", k32_get_thread_group_affinity as usize),
        ("SetThreadGroupAffinity", k32_set_thread_group_affinity as usize),
        ("GetThreadIdealProcessorEx", k32_get_thread_ideal_processor_ex as usize),
        ("SetThreadIdealProcessorEx", k32_set_thread_ideal_processor_ex as usize),
        ("GetEnabledXStateFeatures", k32_get_enabled_xstate_features as usize),
        ("LocateXStateFeature", k32_locate_xstate_feature as usize),
        ("InitializeContext", k32_initialize_context as usize),
        ("CopyContext", k32_copy_context as usize),
        ("SetXStateFeaturesMask", k32_set_xstate_features_mask as usize),
        ("QueueUserAPC", k32_queue_user_apc as usize),
        ("RoInitialize", k32_ro_initialize as usize),
        ("RoUninitialize", k32_ro_uninitialize as usize),
        ("SetThreadErrorMode", k32_set_thread_error_mode as usize),
        ("GetCurrentPackageId", k32_get_current_package_id as usize),
        ("GetCurrentPackageFullName", k32_get_current_package_full_name as usize),
        ("GetCurrentPackageFamilyName", k32_get_current_package_family_name as usize),
        ("GetPackageFamilyName", k32_get_package_family_name as usize),
        ("GetPackageFullName", k32_get_package_full_name as usize),
        ("GetPackagePathByFullName", k32_get_package_path_by_full_name as usize),
        ("GetCurrentApplicationUserModelId", k32_get_current_app_user_model_id as usize),
        ("AppPolicyGetWindowingModel", k32_app_policy_get_windowing_model as usize),
        ("AppPolicyGetLifecycleType", k32_app_policy_get_lifecycle as usize),
        ("IsWow64Process2", k32_is_wow64_process2 as usize),
        ("WinVerifyTrust", k32_win_verify_trust as usize),
        ("WinVerifyTrustEx", k32_win_verify_trust as usize),
        ("GetSystemTimePreciseAsFileTime", k32_get_system_time_precise_as_file_time as usize),
        ("GetTempPath2W", k32_get_temp_path2_w as usize),
        ("InitializeContext2", k32_initialize_context2 as usize),
        ("RtlDllShutdownInProgress", k32_rtl_dll_shutdown_in_progress as usize),
        ("QueueUserAPC2", k32_queue_user_apc2 as usize),
        ("SetThreadDescription", k32_set_thread_description as usize),
        ("GetThreadDescription", k32_get_thread_description as usize),
        ("EventSetInformation", k32_event_set_information as usize),
        ("GetUserPreferredUILanguages", k32_get_user_preferred_ui_languages as usize),
        ("VirtualAllocExNuma", k32_virtual_alloc_ex_numa as usize),
        ("VirtualUnlock", k32_virtual_unlock as usize),
        ("CreateSemaphoreExW", k32_create_semaphore_ex_w as usize),
        ("CreateMemoryResourceNotification", k32_create_memory_resource_notification as usize),
        ("CreateThreadpoolTimer", k32_create_threadpool_timer as usize),
        ("SetThreadpoolTimer", k32_set_threadpool_timer as usize),
        ("CloseThreadpoolTimer", k32_close_threadpool_timer as usize),
        ("ConnectNamedPipe", k32_connect_named_pipe as usize),
        ("DisconnectNamedPipe", k32_disconnect_named_pipe as usize),
        ("K32GetProcessMemoryInfo", k32_k32_get_process_memory_info as usize),
        ("RaiseFailFastException", k32_raise_fail_fast_exception as usize),
        ("AddVectoredContinueHandler", k32_add_vectored_continue_handler as usize),
        ("RemoveVectoredContinueHandler", k32_remove_vectored_continue_handler as usize),
        ("RtlRestoreContext", k32_rtl_restore_context as usize),
        ("RtlUnwind", seh::crt_rtl_unwind as usize),
        ("RtlInstallFunctionTableCallback", k32_rtl_install_function_table_callback as usize),
        ("WerRegisterRuntimeExceptionModule", k32_wer_register_runtime_exception_module as usize),
    ] { m.insert(n.to_string(), a as u64); }
    // P4.3: named pipes (unix-socket backed) override the legacy stubs.
    for (n, a) in win32k::ipc_exports() { m.insert(n.to_string(), a as u64); }
    m
}
extern "win64" fn k32_write_process_memory(_p: HANDLE, dst: *mut u8, src: *const u8, size: usize, written: *mut usize) -> BOOL {
    if dst.is_null() || src.is_null() { return FALSE; }
    if !range_readable(src as u64, size) || !range_writable(dst as u64, size) {
        if !written.is_null() { unsafe { *written = 0; } }
        crate::set_last_error_win(299 /* ERROR_PARTIAL_COPY */);
        return FALSE;
    }
    unsafe { core::ptr::copy_nonoverlapping(src, dst, size); if !written.is_null() { *written = size; } }
    TRUE
}
extern "win64" fn k32_virtual_alloc_ex(_p: HANDLE, addr: *mut c_void, size: usize, t: u32, pr: u32) -> *mut c_void {
    match crate::ntdll::nt_allocate(addr as usize, size, t, pr) {
        Ok((b, _)) => b as *mut c_void,
        Err(_) => core::ptr::null_mut(),
    }
}

// ---- user32/advapi32/kernel32 breadth for 7-Zip (phase 4/M4) -----------------
extern "win64" fn u32_char_upper_w(p: *mut u16) -> *mut u16 {
    if p.is_null() { return p; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); if c >= 97 && c <= 122 { *p.add(i) = c - 32; } i += 1; } }
    p
}
extern "win64" fn adv_lookup_privilege_value_w(_sys: LPCWSTR, _name: LPCWSTR, luid: *mut u64) -> i32 {
    if !luid.is_null() { unsafe { *luid = 0; } }
    1
}
extern "win64" fn k32_set_file_apis_to_oem() {}
extern "win64" fn k32_set_file_apis_to_ansi() {}
extern "win64" fn k32_set_thread_affinity_mask(_h: HANDLE, mask: usize) -> usize {
    // Return the previous mask; we report the host CPU set as the affinity.
    let _ = mask;
    host_cpu_mask() as usize
}
extern "win64" fn k32_open_process2(_a: u32, _i: BOOL, _p: u32) -> HANDLE { 0xffffffffffffffffu64 as HANDLE }
fn win_to_host_path(p: &str) -> String {
    let mut p = p.to_string();
    if let Some(rest) = p.strip_prefix("\\\\?\\") {
        if let Some(unc) = rest.strip_prefix("UNC\\") { p = format!("//{}", unc); }
        else if rest.starts_with('\\') { p = rest.to_string(); }
        else { p = format!("/{}", rest); }
    }
    let mut s = p.replace('\\', "/");
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        s = s[2..].to_string();
        if s.is_empty() { s = "/".into(); }
        if !s.starts_with('/') { s.insert(0, '/'); }
    }
    s
}
extern "win64" fn k32_set_file_attributes_w(path: LPCWSTR, attr: u32) -> BOOL {
    if path.is_null() { return FALSE; }
    let p = win_to_host_path(&unsafe { wstr(path) });
    match windulator_sys::fs::metadata(&p) {
        Ok(m) => {
            let _ = m;
            let mode = if attr & 1 != 0 { 0o444 } else { 0o644 };
            windulator_sys::set_mode(&p, mode);
            TRUE
        }
        Err(_) => { crate::set_last_error_win(2); FALSE }
    }
}
extern "win64" fn k32_set_file_attributes_a(path: LPCSTR, attr: u32) -> BOOL {
    let p = unsafe { cstr(path) };
    let hp = windulator_desktop::host_path(&p);
    let hp = if std::path::Path::new(&hp).exists() { hp } else { p.replace('\\', "/") };
    match windulator_sys::fs::metadata(&hp) {
        Ok(m) => {
            let _ = m;
            let mode = if attr & 1 != 0 { 0o444 } else { 0o644 };
            windulator_sys::set_mode(&p, mode);
            TRUE
        }
        Err(_) => { FALSE }
    }
}
extern "win64" fn k32_is_wow64_process(proc: HANDLE, out: *mut BOOL) -> BOOL {
    let _ = proc;
    if out.is_null() { return FALSE; }
    unsafe { *out = FALSE; }
    TRUE
}
extern "win64" fn k32_is_valid_code_page(cp: UINT) -> BOOL {
    if cp == 65001 || cp == 0 || cp == 1252 || cp == 437 || cp == 850 || cp == 932 || cp == 936 || cp == 949 || cp == 950 || cp == 1200 || cp == 1201 || cp == 20127 || cp == 28591 || cp == 28599 || cp == 54936 || cp == 20866 || cp == 21866 || cp == 28592 || cp == 28595 || cp == 28597 || cp == 28605 || cp == 10000 || cp == 10006 || cp == 10007 || cp == 10029 || cp == 10079 || cp == 10081 || cp == 10082 || cp == 1250 || cp == 1251 || cp == 1253 || cp == 1254 || cp == 1255 || cp == 1256 || cp == 1257 || cp == 1258 || cp == 874 { TRUE } else { FALSE }
}
/// GetDynamicTimeZoneInformation(pTimeZoneInformation): fills UTC (Bias 0) with
/// the dynamic daylight fields zeroed.
extern "win64" fn k32_get_dynamic_time_zone_information(info: *mut u8) -> u32 {
    if !info.is_null() { unsafe { core::ptr::write_bytes(info, 0, 172); } }
    0 // TIME_ZONE_ID_UNKNOWN
}
/// VerLanguageNameW(lang, buf, cch): "0x0409" style for the common English id.
extern "win64" fn k32_ver_language_name_w(lang: u32, buf: *mut u16, cch: u32) -> u32 {
    let name = if lang == 0x0409 { "English (United States)" } else { "English" };
    let w: Vec<u16> = name.encode_utf16().collect();
    if !buf.is_null() && cch > 0 { let n = w.len().min(cch as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); if n == cch as usize { *buf.add(n - 1) = 0; } } }
    w.len() as u32
}
extern "win64" fn k32_get_version_ex_a(info: *mut u8) -> BOOL {
    if info.is_null() { return FALSE; }
    unsafe {
        *(info.add(4) as *mut u32) = 6;    // GetVersionEx without a supportedOS manifest lies: 6.2.9200
        *(info.add(8) as *mut u32) = 2;
        *(info.add(12) as *mut u32) = 9200;
        *(info.add(16) as *mut u32) = 2;
    }
    TRUE
}
extern "win64" fn k32_get_logical_drives() -> DWORD { 0x4 /* C: */ }
extern "win64" fn k32_set_console_output_cp(cp: UINT) -> BOOL { if cp == 0 { TRUE } else { TRUE } }
extern "win64" fn k32_set_console_screen_buffer_size(_h: HANDLE, _size: u32) -> BOOL { TRUE }
extern "win64" fn k32_set_console_text_attribute(_h: HANDLE, _attr: u16) -> BOOL { TRUE }
extern "win64" fn k32_set_console_title_a(_title: LPCSTR) -> BOOL { TRUE }
extern "win64" fn k32_set_system_time(_st: *const c_void) -> BOOL { TRUE }
extern "win64" fn k32_unlock_file(_h: HANDLE, _off: DWORD, _hi: DWORD, _lo: DWORD, _n: DWORD) -> BOOL { TRUE }
extern "win64" fn k32_get_volume_information_w(_root: LPCWSTR, vol: LPWSTR, vsize: DWORD, serial: *mut DWORD, maxc: *mut DWORD, flags: *mut DWORD, fs: LPWSTR, fssize: DWORD) -> BOOL {
    if !vol.is_null() && vsize > 0 { let w: Vec<u16> = "Windulator\0".encode_utf16().collect(); let n = w.len().min(vsize as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), vol, n); } }
    if !serial.is_null() { unsafe { *serial = 0x5749_4e44; } }
    if !maxc.is_null() { unsafe { *maxc = 255; } }
    if !flags.is_null() { unsafe { *flags = 0x0004_0000 | 0x0002_0000 | 0x0001_0000; } }
    if !fs.is_null() && fssize > 0 { let w: Vec<u16> = "NTFS\0".encode_utf16().collect(); let n = w.len().min(fssize as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), fs, n); } }
    TRUE
}
extern "win64" fn k32_get_volume_information_by_handle_w(h: HANDLE, vol: LPWSTR, vsize: DWORD, serial: *mut DWORD, maxc: *mut DWORD, flags: *mut DWORD, fs: LPWSTR, fssize: DWORD) -> BOOL {
    // P1: c1.dll calls this on the opened directory handle; present the same
    // NTFS volume information as GetVolumeInformationW.
    let _ = h;
    if !vol.is_null() && vsize > 0 { let w: Vec<u16> = "Windulator\0".encode_utf16().collect(); let n = w.len().min(vsize as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), vol, n); } }
    if !serial.is_null() { unsafe { *serial = 0x5749_4e44; } }
    if !maxc.is_null() { unsafe { *maxc = 255; } }
    if !flags.is_null() { unsafe { *flags = 0x0004_0000 | 0x0002_0000 | 0x0001_0000; } }
    if !fs.is_null() && fssize > 0 { let w: Vec<u16> = "NTFS\0".encode_utf16().collect(); let n = w.len().min(fssize as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), fs, n); } }
    TRUE
}
extern "win64" fn k32_get_volume_information_a(root: LPCSTR, vol: LPSTR, vsize: DWORD, serial: *mut DWORD, maxc: *mut DWORD, flags: *mut DWORD, fs: LPSTR, fssize: DWORD) -> BOOL {
    let _ = root;
    if !vol.is_null() && vsize > 0 { let b = b"Windulator\0"; let n = b.len().min(vsize as usize); unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), vol, n); } }
    if !serial.is_null() { unsafe { *serial = 0x5749_4e44; } }
    if !maxc.is_null() { unsafe { *maxc = 255; } }
    if !flags.is_null() { unsafe { *flags = 0x0004_0000 | 0x0002_0000 | 0x0001_0000; } }
    if !fs.is_null() && fssize > 0 { let b = b"NTFS\0"; let n = b.len().min(fssize as usize); unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), fs, n); } }
    TRUE
}
extern "win64" fn k32_get_volume_name_for_volume_mount_point_a(mp: LPCSTR, name: LPSTR, len: DWORD) -> BOOL {
    let _ = mp;
    if name.is_null() || len < 50 { return FALSE; }
    let b = b"\\\\?\\Volume{57494e44-0000-0000-0000-000000000001}\\\0";
    let n = b.len().min(len as usize);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), name, n); }
    TRUE
}
extern "win64" fn k32_get_volume_path_names_for_volume_name_a(_name: LPCSTR, path: LPSTR, len: DWORD, used: *mut DWORD) -> BOOL {
    if path.is_null() || len < 4 { return FALSE; }
    let b = b"C:\\\0\0";
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), path, 4); }
    if !used.is_null() { unsafe { *used = 4; } }
    TRUE
}
/// K32EnumProcesses(lpidProcess, cb, lpcbNeeded): PSAPI process list (x64
/// kernel32 forwards it to K32EnumProcesses).  Returns the current process.
extern "win64" fn k32_enum_processes(pids: *mut u32, cb: u32, needed: *mut u32) -> BOOL {
    let pid = windulator_sys::process::id();
    let n = (cb / 4) as usize;
    if !pids.is_null() && n >= 1 { unsafe { *pids = pid; } }
    if !needed.is_null() { unsafe { *needed = 4; } }
    TRUE
}
/// K32EnumProcessModules(hProcess, lphModule, cb, lpcbNeeded): the main module.
extern "win64" fn k32_enum_process_modules(_proc: HANDLE, modules: *mut usize, cb: u32, needed: *mut u32) -> BOOL {
    // .NET EnumProcessModulesUntilSuccess loops until needed fits in the buffer
    // (it reallocates while needed > cb), so report one module of 8 bytes.
    let base = 0x140000000usize;
    let n = (cb / 8) as usize;
    if !modules.is_null() && n >= 1 { unsafe { *modules = base; } }
    if !needed.is_null() { unsafe { *needed = 8; } }
    TRUE
}
/// K32GetModuleInformation(hProcess, hModule, lpmodinfo, cb): MODULEINFO
/// { LPVOID lpBaseOfDll; DWORD SizeOfImage; LPVOID EntryPoint; } (x64: 8+4+pad+8 = 24).
extern "win64" fn k32_get_module_information(_proc: HANDLE, _modu: usize, info: *mut u8, cb: u32) -> BOOL {
    if info.is_null() || cb < 24 { return FALSE; }
    unsafe {
        core::ptr::write_bytes(info, 0, 24);
        *(info as *mut usize) = 0x140000000usize;       // lpBaseOfDll
        *(info.add(8) as *mut u32) = 0x1000_0000;       // SizeOfImage (16 MiB)
        *(info.add(16) as *mut usize) = 0x140001000usize; // EntryPoint
    }
    TRUE
}
/// K32EnumProcessModulesEx(hProcess, lphModule, cb, lpcbNeeded, dwFilterFlag)
extern "win64" fn k32_enum_process_modules_ex(proc: HANDLE, modules: *mut usize, cb: u32, needed: *mut u32, _filter: u32) -> BOOL {
    k32_enum_process_modules(proc, modules, cb, needed)
}
/// K32GetModuleBaseNameW(hProcess, hModule, lpBaseName, nSize).
extern "win64" fn k32_get_module_base_name_w(_proc: HANDLE, _modu: usize, buf: *mut u16, size: u32) -> u32 {
    let name: Vec<u16> = "windulator-rt.exe".encode_utf16().chain(Some(0)).collect();
    if buf.is_null() || size == 0 { return 0; }
    let n = name.len().min(size as usize);
    unsafe { core::ptr::copy_nonoverlapping(name.as_ptr(), buf, n); if n == size as usize { *buf.add(n - 1) = 0; } }
    (n - 1) as u32
}
/// K32GetModuleFileNameExW(hProcess, hModule, lpFilename, nSize).
extern "win64" fn k32_get_module_file_name_ex_w(_proc: HANDLE, _modu: usize, buf: *mut u16, size: u32) -> u32 {
    let name: Vec<u16> = "C:\\windulator-rt.exe".encode_utf16().chain(Some(0)).collect();
    if buf.is_null() || size == 0 { return 0; }
    let n = name.len().min(size as usize);
    unsafe { core::ptr::copy_nonoverlapping(name.as_ptr(), buf, n); if n == size as usize { *buf.add(n - 1) = 0; } }
    (n - 1) as u32
}
/// K32GetProcessImageFileNameW(hProcess, lpImageFileName, nSize).
extern "win64" fn k32_get_process_image_file_name_w(_proc: HANDLE, buf: *mut u16, size: u32) -> u32 {
    let name: Vec<u16> = "\\Device\\HarddiskVolume1\\windulator-rt.exe".encode_utf16().chain(Some(0)).collect();
    if buf.is_null() || size == 0 { return 0; }
    let n = name.len().min(size as usize);
    unsafe { core::ptr::copy_nonoverlapping(name.as_ptr(), buf, n); if n == size as usize { *buf.add(n - 1) = 0; } }
    (n - 1) as u32
}
extern "win64" fn k32_process32_first(_snap: HANDLE, entry: *mut u8) -> BOOL {
    // PROCESSENTRY32W x64: dwSize@0, cntUsage@4, th32ProcessID@8, th32DefaultHeapID@16,
    // th32ModuleID@24, cntThreads@28, th32ParentProcessID@32, pcPriClassBase@36,
    // dwFlags@40, szExeFile@44 (260 wchars).
    if entry.is_null() { return FALSE; }
    let pid = windulator_sys::process::id();
    let mut name: Vec<u16> = "windulator.exe".encode_utf16().collect();
    name.push(0);
    unsafe {
        core::ptr::write_bytes(entry, 0, 44 + 260 * 2);
        *(entry.add(8) as *mut u32) = pid;
        *(entry.add(28) as *mut u32) = 1;
        *(entry.add(32) as *mut u32) = 0;
        core::ptr::copy_nonoverlapping(name.as_ptr(), entry.add(44) as *mut u16, name.len());
    }
    TRUE
}
extern "win64" fn k32_process32_next(_snap: HANDLE, _entry: *mut u8) -> BOOL { FALSE }
extern "win64" fn k32_set_console_title_w(_title: LPCWSTR) -> BOOL { TRUE }
extern "win64" fn k32_output_debug_string_w(s: LPCWSTR) {
    let t = unsafe { wstr(s) };
    if !t.is_empty() { eprintln!("[debug] {t}"); }
}
extern "win64" fn k32_create_act_ctx_w(_act: *mut c_void) -> u64 { 0x10001 }
extern "win64" fn k32_activate_act_ctx(_h: u64, out: *mut u64) -> BOOL { if !out.is_null() { unsafe { *out = 0x20001; } } TRUE }
extern "win64" fn k32_deactivate_act_ctx(_flags: u32, _cookie: u64) -> BOOL { TRUE }
extern "win64" fn k32_release_act_ctx(_h: u64) -> BOOL { TRUE }
extern "win64" fn k32_add_ref_act_ctx(_h: u64) -> BOOL { TRUE }
extern "win64" fn adv_reg_get_value_w(root: usize, sub: LPCWSTR, value: LPCWSTR, _flags: u32, typ: *mut u32, data: *mut u8, len: *mut u32) -> i32 {
    let mut k = 0usize;
    let sub_s = if sub.is_null() { String::new() } else { unsafe { wstr(sub) } };
    let r = adv_reg_open_key_ex_w(root, sub, 0, 0x20019, &mut k as *mut usize);
    if r != 0 { return r; }
    let r2 = adv_reg_query_value_ex_w(k, value, core::ptr::null_mut(), typ, data, len);
    adv_reg_close_key(k);
    r2
}
extern "win64" fn adv_register_event_source_w(_server: LPCWSTR, _source: LPCWSTR) -> HANDLE { 0xE001 as HANDLE }
extern "win64" fn adv_deregister_event_source(h: HANDLE) -> BOOL { let _ = h; TRUE }
// P1: tbbmalloc.dll surface (link.exe links against it).
extern "win64" fn tbb_malloc(n: usize) -> *mut u8 { unsafe { __windulator_crt_malloc(n) } }
extern "win64" fn tbb_calloc(n: usize, sz: usize) -> *mut u8 { let t = n.saturating_mul(if sz == 0 { 1 } else { sz }); let p = unsafe { __windulator_crt_malloc(t) }; if !p.is_null() { unsafe { core::ptr::write_bytes(p, 0, t); } } p }
extern "win64" fn tbb_realloc(p: *mut u8, n: usize) -> *mut u8 { unsafe { __windulator_crt_realloc(p, n) } }
extern "win64" fn tbb_free(p: *mut u8) { if !p.is_null() { unsafe { __windulator_crt_free(p); } } }
extern "win64" fn tbb_aligned_malloc(size: usize, alignment: usize) -> *mut u8 {
    // oneTBB: void* scalable_aligned_malloc(size_t size, size_t alignment).
    // The CRT allocator returns 16-byte aligned blocks; Windows callers rely on
    // 16-byte alignment for SSE.  For larger alignments fall back to plain CRT
    // allocation (the guest only uses this for object storage, not aligned SIMD).
    let _ = alignment;
    unsafe { __windulator_crt_malloc(size) }
}
extern "win64" fn tbb_aligned_realloc(ptr: *mut u8, size: usize, alignment: usize) -> *mut u8 { let _ = alignment; unsafe { __windulator_crt_realloc(ptr, size) } }
extern "win64" fn tbb_aligned_free(ptr: *mut u8) { if !ptr.is_null() { unsafe { __windulator_crt_free(ptr); } } }
extern "win64" fn adv_allocate_locally_unique_id(out: *mut [u32; 2]) -> i32 {
    if out.is_null() { return 0; }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x0000_1000_0000_0001);
    let v = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    unsafe { *out = [v as u32, (v >> 32) as u32]; }
    1
}
extern "win64" fn adv_report_event_w(_h: HANDLE, _type: u16, _cat: u16, _id: u32, _strings: u32, _slen: u32, _data: *const u8, _dlen: u32, _raw: *const u8) -> BOOL { TRUE }


/// Register a named-pipe listener handle in kernel32's file/handle table so it
/// can be inherited by child processes and queried via GetFileInformationByHandleEx.
pub(crate) fn kernel_register_pipe(h: u64, fd: i32, inherit: bool, name: &str) {
    unsafe { __windulator_register_pipe(h, fd, if inherit { 1 } else { 0 }, name.as_ptr(), name.len() as u32); }
}
pub(crate) fn kernel_set_pipe_name(h: u64, name: &str) {
    unsafe { __windulator_set_pipe_name(h, name.as_ptr(), name.len() as u32); }
}
pub(crate) fn kernel_pipe_connected(h: u64, ov: *mut c_void, ok: bool) {
    unsafe { __windulator_pipe_connected(h, ov, if ok { 1 } else { 0 }); }
}
extern "C" { fn __windulator_set_last_error(e: u32); fn __windulator_register_file(h: u64, fd: i32); fn __windulator_handle_path(h: *mut c_void, buf: *mut u8, cap: u32) -> i32; fn __windulator_local_alloc(bytes: usize) -> *mut c_void; fn __windulator_crt_malloc(n: usize) -> *mut u8; fn __windulator_crt_free(p: *mut u8); fn __windulator_crt_realloc(p: *mut u8, n: usize) -> *mut u8; fn windulator_vk_tramp(); fn __windulator_create_process_w(app: *const u16, cmd: *const u16, inherit: i32, flags: u32, env: *mut c_void, cwd: *const u16, si: *mut c_void, pi: *mut u8) -> i32; fn __windulator_register_pipe(h: u64, fd: i32, inherit: i32, name: *const u8, name_len: u32); fn __windulator_set_pipe_name(h: u64, name: *const u8, name_len: u32); fn __windulator_pipe_connected(h: u64, ov: *mut c_void, ok: i32); fn madvise(addr: *mut u8, len: usize, adv: i32) -> i32; }
/// P6.2: address of the Vulkan Win64->SysV trampoline (defined in vulkan.rs).
pub(crate) fn vk_tramp_addr() -> usize { unsafe { windulator_vk_tramp as usize } }
/// Rust wrapper around the kernel32 C bridge: allocate a LocalAlloc block.
pub(crate) unsafe fn local_alloc_bridge(bytes: usize) -> *mut c_void { __windulator_local_alloc(bytes) }
pub fn set_last_error_win(e: u32) { unsafe { __windulator_set_last_error(e); } }

// ---- .NET CoreCLR kernel32 breadth ----------------------------------------
extern "win64" fn k32_flush_instruction_cache(_p: HANDLE, _base: *const c_void, _size: usize) -> BOOL { TRUE }
extern "win64" fn k32_flush_process_write_buffers() {}
extern "win64" fn k32_debug_break() { windulator_sys::process::abort() }
extern "win64" fn k32_heap_create(_opts: u32, _init: usize, _max: usize) -> HANDLE { 0x1000 as HANDLE }
extern "win64" fn k32_heap_destroy(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_get_locale_info_ex(_name: LPCWSTR, ty: u32, buf: *mut u16, cch: i32) -> i32 {
    // LOCALE_* constants used by .NET / CoreCLR globalization
    let raw = ty & !0x2000_0000; // strip LOCALE_RETURN_NUMBER
    let is_num = ty & 0x2000_0000 != 0;
    let val: &str = match raw {
        0x01 /* LOCALE_ILANGUAGE */ => "0409",
        0x02 /* LOCALE_SLANGUAGE */ => "English (United States)",
        0x03 /* LOCALE_SABBREVLANGNAME */ => "ENU",
        0x04 /* LOCALE_SNATIVELANGNAME */ => "English",
        0x05 /* LOCALE_ICOUNTRY */ => "1",
        0x06 /* LOCALE_SCOUNTRY */ => "United States",
        0x07 /* LOCALE_SABBREVCTRYNAME */ => "USA",
        0x08 /* LOCALE_SNATIVECTRYNAME */ => "United States",
        0x09 /* LOCALE_IDEFAULTLANGUAGE */ => "0409",
        0x0a /* LOCALE_IDEFAULTCOUNTRY */ => "1",
        0x0b /* LOCALE_IDEFAULTCODEPAGE */ => "437",
        0x0c /* LOCALE_SLIST */ => ",",
        0x0d /* LOCALE_IMEASURE */ => "0",
        0x0e /* LOCALE_SDECIMAL */ => ".",
        0x0f /* LOCALE_STHOUSAND */ => ",",
        0x10 /* LOCALE_SGROUPING */ => "3;0",
        0x11 /* LOCALE_IDIGITS */ => "2",
        0x12 /* LOCALE_ILZERO */ => "1",
        0x13 /* LOCALE_SNATIVEDIGITS */ => "0123456789",
        0x14 /* LOCALE_SCURRENCY */ => "$",
        0x15 /* LOCALE_SINTLSYMBOL */ => "USD",
        0x16 /* LOCALE_SMONDTHOUS */ => ",",
        0x17 /* LOCALE_SMONTDECIMAL */ => ".",
        0x18 /* LOCALE_SMONGROUPING */ => "3;0",
        0x19 /* LOCALE_ICURRENCY */ => "0",
        0x1a /* LOCALE_INEGCURR */ => "0",
        0x1d /* LOCALE_SDATE */ => "/",
        0x1e /* LOCALE_STIME */ => ":",
        0x1f /* LOCALE_SSHORTDATE */ => "M/d/yyyy",
        0x20 /* LOCALE_SLONGDATE */ => "dddd, MMMM d, yyyy",
        0x21 /* LOCALE_IDATE */ => "0",
        0x22 /* LOCALE_ILDATE */ => "0",
        0x23 /* LOCALE_ITIME */ => "0",
        0x24 /* LOCALE_ICENTURY */ => "1",
        0x25 /* LOCALE_ITLZERO */ => "1",
        0x26 /* LOCALE_IDAYLZERO */ => "1",
        0x27 /* LOCALE_IMONLZERO */ => "1",
        0x28 /* LOCALE_S1159 */ => "AM",
        0x29 /* LOCALE_S2359 */ => "PM",
        0x2a /* LOCALE_SDAYNAME1 */ => "Monday",
        0x2b /* LOCALE_SDAYNAME2 */ => "Tuesday",
        0x2c /* LOCALE_SDAYNAME3 */ => "Wednesday",
        0x2d /* LOCALE_SDAYNAME4 */ => "Thursday",
        0x2e /* LOCALE_SDAYNAME5 */ => "Friday",
        0x2f /* LOCALE_SDAYNAME6 */ => "Saturday",
        0x30 /* LOCALE_SDAYNAME7 */ => "Sunday",
        0x31 /* LOCALE_SABBREVDAYNAME1 */ => "Mon",
        0x32 /* LOCALE_SABBREVDAYNAME2 */ => "Tue",
        0x33 /* LOCALE_SABBREVDAYNAME3 */ => "Wed",
        0x34 /* LOCALE_SABBREVDAYNAME4 */ => "Thu",
        0x35 /* LOCALE_SABBREVDAYNAME5 */ => "Fri",
        0x36 /* LOCALE_SABBREVDAYNAME6 */ => "Sat",
        0x37 /* LOCALE_SABBREVDAYNAME7 */ => "Sun",
        0x38 /* LOCALE_SMONTHNAME1 */ => "January",
        0x39 /* LOCALE_SMONTHNAME2 */ => "February",
        0x3a /* LOCALE_SMONTHNAME3 */ => "March",
        0x3b /* LOCALE_SMONTHNAME4 */ => "April",
        0x3c /* LOCALE_SMONTHNAME5 */ => "May",
        0x3d /* LOCALE_SMONTHNAME6 */ => "June",
        0x3e /* LOCALE_SMONTHNAME7 */ => "July",
        0x3f /* LOCALE_SMONTHNAME8 */ => "August",
        0x40 /* LOCALE_SMONTHNAME9 */ => "September",
        0x41 /* LOCALE_SMONTHNAME10 */ => "October",
        0x42 /* LOCALE_SMONTHNAME11 */ => "November",
        0x43 /* LOCALE_SMONTHNAME12 */ => "December",
        0x44 /* LOCALE_SABBREVMONTHNAME1 */ => "Jan",
        0x45 /* LOCALE_SABBREVMONTHNAME2 */ => "Feb",
        0x46 /* LOCALE_SABBREVMONTHNAME3 */ => "Mar",
        0x47 /* LOCALE_SABBREVMONTHNAME4 */ => "Apr",
        0x48 /* LOCALE_SABBREVMONTHNAME5 */ => "May",
        0x49 /* LOCALE_SABBREVMONTHNAME6 */ => "Jun",
        0x4a /* LOCALE_SABBREVMONTHNAME7 */ => "Jul",
        0x4b /* LOCALE_SABBREVMONTHNAME8 */ => "Aug",
        0x4c /* LOCALE_SABBREVMONTHNAME9 */ => "Sep",
        0x4d /* LOCALE_SABBREVMONTHNAME10 */ => "Oct",
        0x4e /* LOCALE_SABBREVMONTHNAME11 */ => "Nov",
        0x4f /* LOCALE_SABBREVMONTHNAME12 */ => "Dec",
        0x50 /* LOCALE_SPOSITIVESIGN */ => "+",
        0x51 /* LOCALE_SNEGATIVESIGN */ => "-",
        0x52 /* LOCALE_IPOSSIGNPOSN */ => "1",
        0x53 /* LOCALE_INEGSIGNPOSN */ => "1",
        0x54 /* LOCALE_IPOSSYMPRECEDES */ => "1",
        0x55 /* LOCALE_IPOSSEPBYSPACE */ => "0",
        0x56 /* LOCALE_INEGSYMPRECEDES */ => "1",
        0x57 /* LOCALE_INEGSEPBYSPACE */ => "0",
        0x59 /* LOCALE_SISO639LANGNAME */ => "en",
        0x5a /* LOCALE_SISO3166CTRYNAME */ => "US",
        0x5c /* LOCALE_SNAME */ => "en-US",
        0x71 /* LOCALE_INEUTRAL */ => "0",
        0x7d /* LOCALE_ICONSTRUCTEDLOCALE */ => "0",
        0x1001 /* LOCALE_SENGLANGUAGE */ => "English",
        0x1002 /* LOCALE_SENGCOUNTRY */ => "United States",
        0x1003 /* LOCALE_STIMEFORMAT */ => "h:mm:ss tt",
        0x1004 /* LOCALE_IDEFAULTANSICODEPAGE */ => "1252",
        0x1006 /* LOCALE_SYEARMONTH */ => "MMMM yyyy",
        0x1009 /* LOCALE_ICALENDARTYPE */ => "1",
        0x100b /* LOCALE_IOPTIONALCALENDAR */ => "0",
        0x100c /* LOCALE_IFIRSTDAYOFWEEK */ => "6",
        0x100d /* LOCALE_IFIRSTWEEKOFYEAR */ => "0",
        0x1011 /* LOCALE_IDEFAULTMACCODEPAGE */ => "10000",
        0x1014 /* LOCALE_IDIGITSUBSTITUTION */ => "1",
        0x1017 /* LOCALE_ITIMEMARKPOSN */ => "0",
        0x1018 /* LOCALE_ICONSTRUCTEDLOCALE */ => "0",
        _ => "1",
    };
    if is_num {
        // LOCALE_RETURN_NUMBER: write a 32-bit integer (not NUL-terminated)
        let n: u32 = val.parse().unwrap_or(0);
        if !buf.is_null() && cch >= 2 {
            unsafe { *(buf as *mut u32) = n; }
            return 2;
        }
        return 2;
    }
    let w: Vec<u16> = val.encode_utf16().chain(core::iter::once(0)).collect();
    if buf.is_null() || cch == 0 { return w.len() as i32; }
    let n = w.len().min(cch as usize);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); }
    n as i32
}
extern "win64" fn k32_get_calendar_info_ex(
    _locale: LPCWSTR, calendar: u32, _reserved: *mut c_void, ty: u32,
    buf: *mut u16, cch: i32, value: *mut i32,
) -> i32 {
    // CAL_* constants (with CAL_RETURN_NUMBER=0x20000000 / CAL_RETURN_GENITIVE_NAMES=0x10000000).
    let raw = ty & !0x3000_0000;
    let is_num = ty & 0x2000_0000 != 0;
    // Text values for Gregorian (calendar id 1).  Unknown calendars fall back
    // to Gregorian strings; numbers are shared.
    let s: &str = match raw {
        0x02 /* CAL_SCALNAME */ => "Gregorian (United States)",
        0x38 /* CAL_SMONTHDAY */ => "MMMM d",
        0x04 /* CAL_SERASTRING */ => "A.D.",
        0x39 /* CAL_SABBREVERASTRING */ => "AD",
        0x05 /* CAL_SSHORTDATE */ => "M/d/yyyy",
        0x06 /* CAL_SLONGDATE */ => "dddd, MMMM d, yyyy",
        0x2f /* CAL_SYEARMONTH */ => "MMMM yyyy",
        _ => "",
    };
    let num: i32 = match raw {
        0x01 /* CAL_ICALINTVALUE */ => 1,
        0x30 /* CAL_ITWODIGITYEARMAX */ => 2029,
        _ => 0,
    };
    if is_num {
        if !value.is_null() { unsafe { *value = num; } }
        return 1;
    }
    // Day names CAL_SDAYNAME1..7 (0x0a..0x10) and abbrev (0x11..0x17),
    // month names CAL_SMONTHNAME1..13 (0x15..0x21) and abbrev (0x22..0x2e),
    // shortest day names CAL_SSHORTESTDAYNAME1..7 (0x31..0x37).
    let day_full = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let day_abbr = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let mon_full = ["January", "February", "March", "April", "May", "June", "July",
                    "August", "September", "October", "November", "December", ""];
    let mon_abbr = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug",
                    "Sep", "Oct", "Nov", "Dec", ""];
    let text: &str = if raw >= 0x0a && raw <= 0x10 {
        day_full[(raw - 0x0a) as usize]
    } else if raw >= 0x11 && raw <= 0x17 {
        day_abbr[(raw - 0x11) as usize]
    } else if raw >= 0x15 && raw <= 0x21 {
        mon_full[(raw - 0x15) as usize]
    } else if raw >= 0x22 && raw <= 0x2e {
        mon_abbr[(raw - 0x22) as usize]
    } else if raw >= 0x31 && raw <= 0x37 {
        &day_abbr[(raw - 0x31) as usize][..2]
    } else { s };
    let w: Vec<u16> = text.encode_utf16().chain(core::iter::once(0)).collect();
    if buf.is_null() || cch == 0 { return w.len() as i32; }
    let n = w.len().min(cch as usize);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); }
    n as i32
}
extern "win64" fn k32_enum_calendar_info_ex_ex(
    cb: usize, _locale: LPCWSTR, calendar: u32, _reserved: LPCWSTR, ty: u32, lparam: *mut c_void,
) -> BOOL {
    if cb == 0 { return FALSE; }
    // One callback invocation is enough for every CAL_* string we expose.
    let mut buf = [0u16; 80];
    let n = k32_get_calendar_info_ex(_locale, calendar, core::ptr::null_mut(), ty, buf.as_mut_ptr(), 80, core::ptr::null_mut());
    if n <= 0 { return FALSE; }
    let f: extern "win64" fn(*mut u16, u32, *mut c_void, *mut c_void) -> i32 = unsafe { core::mem::transmute(cb) };
    let rc = f(buf.as_mut_ptr(), calendar, core::ptr::null_mut(), lparam);
    if rc == 0 { FALSE } else { TRUE }
}
extern "win64" fn k32_get_locale_info_a(locale: u32, ty: u32, buf: *mut u8, cch: i32) -> i32 {
    let mut wbuf = [0u16; 256];
    let n = k32_get_locale_info_ex(core::ptr::null(), ty, wbuf.as_mut_ptr(), 256);
    if n <= 0 { return 0; }
    let mut s = String::new();
    for i in 0..(n as usize).saturating_sub(1) {
        if let Some(ch) = char::from_u32(wbuf[i] as u32) { s.push(ch); }
    }
    let b = s.as_bytes();
    if buf.is_null() || cch == 0 { return (b.len() + 1) as i32; }
    let m = b.len().min(cch as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, m); *buf.add(m) = 0; }
    (m + 1) as i32
}
extern "win64" fn k32_get_locale_info_w_impl(locale: u32, ty: u32, buf: *mut u16, cch: i32) -> i32 {
    let _ = locale;
    k32_get_locale_info_ex(core::ptr::null(), ty, buf, cch)
}
// GetDateFormatA/W: only the common yyyy-MM-dd pattern used by apps.
extern "win64" fn k32_get_date_format_a(
    _locale: u32, _flags: u32, st: *const u16, fmt: LPCSTR, buf: LPSTR, cch: i32,
) -> i32 {
    if st.is_null() || buf.is_null() || cch <= 0 { return 0; }
    let y = unsafe { *st };
    let mo = unsafe { *st.add(1) };
    let d = unsafe { *st.add(3) };
    let f = if fmt.is_null() { String::new() } else { unsafe { cstr(fmt as *const u8) } };
    let s = if f == "yyyy-MM-dd" { format!("{:04}-{:02}-{:02}", y, mo, d) }
            else if f == "MM/dd/yyyy" { format!("{:02}/{:02}/{:04}", mo, d, y) }
            else { format!("{:04}-{:02}-{:02}", y, mo, d) };
    let b = s.as_bytes();
    let n = b.len().min(cch as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    (n + 1) as i32
}
extern "win64" fn k32_get_file_attributes_ex_w2(_name: LPCWSTR, _flags: u32, _data: *mut c_void) -> BOOL { FALSE }
extern "win64" fn k32_char_upper_a(s: LPSTR) -> LPSTR {
    if s.is_null() { return s; }
    unsafe {
        let mut p = s;
        let mut first = true;
        while *p != 0 {
            // MSDN: if the high-order word is 0 the pointer itself is a single char.
            if first { first = false; }
            *p = (*p).to_ascii_uppercase();
            p = p.add(1);
        }
    }
    s
}
extern "win64" fn k32_lstrcmpi_a(a: LPCSTR, b: LPCSTR) -> i32 {
    let sa = unsafe { cstr(a) };
    let sb = unsafe { cstr(b) };
    match sa.to_ascii_lowercase().cmp(&sb.to_ascii_lowercase()) {
        core::cmp::Ordering::Less => -1, core::cmp::Ordering::Equal => 0, core::cmp::Ordering::Greater => 1,
    }
}
extern "win64" fn k32_get_system_default_lcid() -> u32 { 0x0409 }
extern "win64" fn k32_get_user_default_lcid() -> u32 { 0x0409 }
extern "win64" fn k32_get_user_default_locale_name(buf: *mut u16, cch: i32) -> i32 {
    let w: Vec<u16> = "en-US\0".encode_utf16().collect();
    if !buf.is_null() && cch > 0 { let n = w.len().min(cch as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); } }
    w.len() as i32
}
extern "win64" fn k32_get_string_type_ex_w(_locale: u32, info_type: u32, src: LPCWSTR, cch: i32, out: *mut u16) -> BOOL {
    get_string_type_impl(info_type, src, cch, out)
}
// ---- CPU topology (single processor group, real host CPU count) ----------
pub fn host_cpu_count() -> u32 {
    // Keep the CPU set consistent with the host process affinity / cpu
    // quota: Windows reports the processor group that the process can use.
    // A guest thread can see sched_getcpu() values across the online set, so
    // clamp to the online count (capped at 64 = one Win32 processor group).
    
    let n = unsafe { sysconf(84 /* _SC_NPROCESSORS_ONLN */) };
    if n < 1 { 1 } else if n > 64 { 64 } else { n as u32 }
}
pub(crate) fn host_cpu_mask() -> u64 {
    let n = host_cpu_count();
    if n >= 64 { !0u64 } else { (1u64 << n) - 1 }
}
pub(crate) fn host_current_cpu() -> u8 {
    
    let c = unsafe { sched_getcpu() };
    if c < 0 { 0 } else { (c as u32 % host_cpu_count().max(1)) as u8 }
}
// SYSTEM_LOGICAL_PROCESSOR_INFORMATION (x64: 32 bytes) for RelationProcessorCore.
extern "win64" fn k32_get_logical_processor_information(buf: *mut u8, len: *mut u32) -> BOOL {
    if len.is_null() { return FALSE; }
    let n = host_cpu_count();
    let need = n * 32;
    let cap = unsafe { *len };
    unsafe { *len = need; }
    if buf.is_null() || cap < need { crate::set_last_error_win(122); return FALSE; }
    unsafe {
        core::ptr::write_bytes(buf, 0, need as usize);
        for i in 0..n {
            let e = buf.add(i as usize * 32);
            *(e as *mut u64) = 1u64 << i;
            *(e.add(8) as *mut u32) = 0; // RelationProcessorCore
            *(e.add(12) as *mut u8) = 1; // Flags: ProcessorCore
        }
    }
    TRUE
}
// x64 record sizes: RelationProcessorCore 48 (8 hdr + 24 PROCESSOR_RELATIONSHIP
// fixed + 16 GROUP_AFFINITY), RelationNumaNode 48, RelationGroup 80
// (8 hdr + 24 GROUP_RELATIONSHIP fixed + 48 PROCESSOR_GROUP_INFO).
extern "win64" fn k32_get_logical_processor_information_ex(rel: u32, buf: *mut u8, len: *mut u32) -> BOOL {
    if len.is_null() { return FALSE; }
    let n = host_cpu_count();
    let mask = host_cpu_mask();
    let cap = unsafe { *len };
    // Compute total size for the requested relationship.
    let total: u32 = match rel {
        0 /* RelationProcessorCore */ => n * 48,
        1 /* RelationNumaNode */ => 48,
        2 /* RelationCache */ => 72,
        3 /* RelationProcessorPackage */ => n * 48,
        4 /* RelationGroup */ => 80,
        _ /* RelationAll or unknown */ => n * 48 + 48 + 80,
    };
    unsafe { *len = total; }
    if buf.is_null() || cap < total { crate::set_last_error_win(122); return FALSE; }
    unsafe {
        core::ptr::write_bytes(buf, 0, total as usize);
        let mut off = 0usize;
        let mut write_core = |off: &mut usize, cpu: u64| {
            let e = buf.add(*off);
            *(e as *mut u32) = 0;               // RelationshipProcessorCore
            *(e.add(4) as *mut u32) = 48;       // Size
            *(e.add(8) as *mut u8) = 1;         // Flags = LTP_PC_SMT? 1 = ProcessorCore flag in PROCESSOR_RELATIONSHIP? (EfficiencyClass at +9)
            *(e.add(8 + 22) as *mut u16) = 1;   // GroupCount
            *(e.add(8 + 24) as *mut u64) = 1u64 << cpu; // GroupMask[0].Mask
            *(e.add(8 + 32) as *mut u16) = 0;   // Group
            *off += 48;
        };
        let write_group = |off: &mut usize| {
            let e = buf.add(*off);
            *(e as *mut u32) = 4;               // RelationGroup
            *(e.add(4) as *mut u32) = 80;       // Size
            *(e.add(8) as *mut u16) = 1;        // MaximumGroupCount
            *(e.add(10) as *mut u16) = 1;       // ActiveGroupCount
            // PROCESSOR_GROUP_INFO: +24
            *(e.add(8 + 24) as *mut u8) = n as u8;      // MaximumProcessorCount
            *(e.add(8 + 25) as *mut u8) = n as u8;      // ActiveProcessorCount
            *(e.add(8 + 24 + 40) as *mut u64) = mask;   // ActiveProcessorMask
            *off += 80;
        };
        match rel {
            0 | 3 => {
                for i in 0..n as u64 { write_core(&mut off, i); }
            }
            1 => {
                let e = buf.add(off);
                *(e as *mut u32) = 1; // RelationNumaNode
                *(e.add(4) as *mut u32) = 48; // Size
                *(e.add(8) as *mut u32) = 0; // NodeNumber
                *(e.add(8 + 26) as *mut u16) = 1; // GroupCount
                *(e.add(8 + 28) as *mut u64) = mask; // GroupMask.Mask
                *(e.add(8 + 36) as *mut u16) = 0; // Group
                off += 48;
            }
            2 => {
                let e = buf.add(off);
                *(e as *mut u32) = 2; // RelationCache
                *(e.add(4) as *mut u32) = 72; // Size
                *(e.add(8) as *mut u8) = 3; // Level L3
                *(e.add(8 + 1) as *mut u8) = 16; // Associativity
                *(e.add(8 + 2) as *mut u16) = 64; // LineSize
                *(e.add(8 + 4) as *mut u32) = 8 * 1024 * 1024; // CacheSize
                *(e.add(8 + 8) as *mut u32) = 0; // CacheUnified
                *(e.add(8 + 30) as *mut u16) = 1; // GroupCount
                *(e.add(8 + 32) as *mut u64) = mask; // GroupMask.Mask
                *(e.add(8 + 40) as *mut u16) = 0; // Group
                off += 72;
            }
            4 => { write_group(&mut off); }
            _ => {
                for i in 0..n as u64 { write_core(&mut off, i); }
                let e = buf.add(off);
                *(e as *mut u32) = 1; *(e.add(4) as *mut u32) = 48;
                *(e.add(8) as *mut u32) = 0;
                *(e.add(8 + 26) as *mut u16) = 1;
                *(e.add(8 + 28) as *mut u64) = mask;
                off += 48;
                write_group(&mut off);
            }
        }
    }
    TRUE
}
extern "win64" fn k32_get_active_processor_group_count() -> u16 { 1 }
extern "win64" fn k32_get_active_processor_count(group: u16) -> DWORD {
    // ALL_PROCESSOR_GROUPS (0xffff) asks for the total across groups.
    if group == 0 || group == 0xffff { host_cpu_count() } else { 0 }
}
extern "win64" fn k32_get_current_processor_number() -> DWORD { host_current_cpu() as DWORD }
extern "win64" fn k32_get_current_processor_number_ex(out: *mut u8) -> () {
    if !out.is_null() {
        unsafe {
            *(out as *mut u16) = 0; // Group
            *(out.add(2)) = host_current_cpu(); // Number
            *(out.add(3)) = 0; // Reserved
        }
    }
}
extern "win64" fn k32_get_numa_highest_node_number(out: *mut u32) -> BOOL { if !out.is_null() { unsafe { *out = 0; } } TRUE }
extern "win64" fn k32_get_numa_processor_node_ex(p: *const c_void, out: *mut u8) -> BOOL {
    if out.is_null() { return FALSE; }
    let cpu = if p.is_null() { 0u32 } else { unsafe { *(p as *const u16) as u32 } };
    unsafe {
        *(out as *mut u16) = 0;                 // NodeNumber
        *(out.add(2) as *mut u8) = (cpu % host_cpu_count()) as u8; // ProcessorIndex
        *(out.add(3)) = 0;                      // Reserved
    }
    TRUE
}
extern "win64" fn k32_get_process_group_affinity(p: HANDLE, count: *mut u16, groups: *mut u16) -> BOOL {
    let _ = p;
    if count.is_null() { crate::set_last_error_win(87); return FALSE; }
    let need = 1u16;
    let cap = unsafe { *count };
    if groups.is_null() || cap < need {
        unsafe { *count = need; }
        crate::set_last_error_win(122);
        return FALSE;
    }
    unsafe { *count = 1; *groups = 0; }
    TRUE
}
extern "win64" fn k32_get_thread_group_affinity(_h: HANDLE, out: *mut u8) -> BOOL {
    if !out.is_null() {
        unsafe {
            core::ptr::write_bytes(out, 0, 16);
            *(out as *mut u64) = host_cpu_mask(); // Mask
            *(out.add(8) as *mut u16) = 0;        // Group
        }
    }
    TRUE
}
extern "win64" fn k32_set_thread_group_affinity(_h: HANDLE, g: *const u8, prev: *mut u8) -> BOOL {
    if g.is_null() { return FALSE; }
    if !prev.is_null() {
        unsafe {
            core::ptr::write_bytes(prev, 0, 16);
            *(prev as *mut u64) = host_cpu_mask();
            *(prev.add(8) as *mut u16) = 0;
        }
    }
    TRUE
}
extern "win64" fn k32_get_thread_ideal_processor_ex(_h: HANDLE, out: *mut u8) -> BOOL {
    if out.is_null() { return FALSE; }
    unsafe {
        *(out as *mut u16) = 0;
        *(out.add(2)) = host_current_cpu();
        *(out.add(3)) = 0;
    }
    TRUE
}
extern "win64" fn k32_set_thread_ideal_processor_ex(_h: HANDLE, inp: *mut u8, prev: *mut u8) -> DWORD {
    if inp.is_null() { return 0xffff_ffff; }
    if !prev.is_null() {
        unsafe {
            *(prev as *mut u16) = 0;
            *(prev.add(2)) = host_current_cpu();
            *(prev.add(3)) = 0;
        }
    }
    0 // previous ideal processor number
}
extern "win64" fn k32_get_enabled_xstate_features() -> u64 {
    // Real Windows returns the XSTATE feature mask enabled for the process
    // (XSTATE_MASK_LEGACY = 0x1 always; AVX bit 2 when the CPU/OS supports it).
    // Query the host CPUID leaf 1 (OSXSAVE bit 27) + XGETBV(0) so CRT
    // __isa_available / XState-based code sees the same features as native.
    let (_, _, c, _): (u32, u32, u32, u32);
    unsafe {
        core::arch::asm!("mov {0:e}, eax", "mov {1:e}, ebx", "mov {2:e}, ecx", "mov {3:e}, edx",
            out(reg) _, out(reg) _, out(reg) c, out(reg) _,
            inlateout("eax") 1u32 => _, inlateout("ecx") 0u32 => _, options(nostack));
    }
    let osxsave = (c >> 27) & 1 != 0;
    let mut mask: u64 = 0x1; // legacy x87/SSE state
    if osxsave {
        let (eax, _edx): (u32, u32);
        unsafe { core::arch::asm!("xgetbv", in("ecx") 0u32, out("eax") eax, out("edx") _edx, options(nostack, nomem)); }
        // bits 0-1 legacy, bit 2 AVX (YMM_Hi128), bits 5-7 opmask/ZMM_Hi256/Hi16_ZMM
        if eax & 0x6 == 0x6 { mask |= 0x4; }
        if eax & 0xE6 == 0xE6 { mask |= 0xE0; }
    }
    mask
}
extern "win64" fn k32_locate_xstate_feature(_mask: u64, _feature: u32, _off: *mut u32) -> *mut c_void {
    // With no XSTATE features enabled (GetEnabledXStateFeatures => 0) there is
    // no per-feature area in the CONTEXT; callers must handle NULL.
    let _ = _off;
    core::ptr::null_mut()
}
/// Size of the Win64 CONTEXT (0x4d0 = 1232).  InitializeContext writes the
/// context into a caller buffer aligned to 16 bytes; the buffer is at least
/// this large.  When the buffer is NULL or too small it fails with
/// ERROR_INSUFFICIENT_BUFFER and reports the required size, which CoreCLR
/// relies on to `_alloca` a correctly-sized context (and in GC threads to
/// allocate its OS context).
const CONTEXT64_SIZE: u32 = 0x4d0;
fn init_context_buffer(buf: *mut c_void, flags: u32, out_ctx: *mut *mut c_void, out_len: *mut u32) -> BOOL {
    unsafe {
        if out_len.is_null() { set_last_error_win(87); return FALSE; }
        let need = CONTEXT64_SIZE;
        if buf.is_null() || *out_len < need {
            *out_len = need;
            set_last_error_win(122);
            return FALSE;
        }
        core::ptr::write_bytes(buf as *mut u8, 0, need as usize);
        // CONTEXT: ContextFlags at +0x30, MxCsr at +0x34, FXSAVE at +0x100.
        *(buf as *mut u8).add(0x30).cast::<u32>() = flags;
        *(buf as *mut u8).add(0x34).cast::<u32>() = 0x1f80;
        *(buf as *mut u8).add(0x100).cast::<u16>() = 0x037f;
        *(buf as *mut u8).add(0x100 + 24).cast::<u32>() = 0x1f80;
        if !out_ctx.is_null() { *out_ctx = buf; }
        *out_len = need;
        TRUE
    }
}
extern "win64" fn k32_initialize_context(ctx: *mut c_void, flags: u32, out_ctx: *mut *mut c_void, out_len: *mut u32) -> BOOL {
    init_context_buffer(ctx, flags, out_ctx, out_len)
}
extern "win64" fn k32_copy_context(dst: *mut c_void, mask: u64, src: *const c_void) -> BOOL {
    if dst.is_null() || src.is_null() { crate::set_last_error_win(87); return FALSE; }
    unsafe {
        let d = dst as *mut u8;
        let s = src as *const u8;
        const CONTEXT_AMD64: u64 = 0x0010_0000;
        if mask & CONTEXT_AMD64 == 0 { return FALSE; }
        let copy = |d: *mut u8, s: *const u8, off: usize, len: usize| {
            core::ptr::copy_nonoverlapping(s.add(off), d.add(off), len);
        };
        if mask & 0x1 != 0 { // CONTEXT_CONTROL
            copy(d, s, 0x44, 4);          // EFlags
            copy(d, s, 0x98, 8);          // Rsp
            copy(d, s, 0xf8, 8);          // Rip
        }
        if mask & 0x4 != 0 { // CONTEXT_SEGMENTS
            copy(d, s, 0x38, 12);         // Cs/Ds/Es/Fs/Gs/Ss
        }
        if mask & 0x2 != 0 { // CONTEXT_INTEGER
            copy(d, s, 0x78, 0x88);       // Rax..R15
        }
        if mask & 0x8 != 0 { // CONTEXT_FLOATING_POINT
            copy(d, s, 0x34, 4);          // MxCsr
            copy(d, s, 0x100, 512);       // FLOATING_SAVE_AREA / XMM
        }
        if mask & 0x10 != 0 { // CONTEXT_DEBUG_REGISTERS
            copy(d, s, 0x48, 48);         // Dr0..Dr3, Dr6, Dr7
        }
        // Record the copied flags.
        *(d.add(0x30) as *mut u32) = mask as u32;
    }
    TRUE
}
extern "win64" fn k32_set_xstate_features_mask(_ctx: *mut c_void, _mask: u64) -> BOOL { TRUE }
extern "win64" fn k32_queue_user_apc(_t: HANDLE, _f: usize, _p: *mut c_void) -> BOOL { TRUE }
extern "win64" fn k32_ro_initialize(t: u32) -> i32 { winrt_modern::ro_initialize(t) }
// ---- WinRT minimal (combase): HSTRING helpers + activation failure --------
#[repr(C)]
pub struct HString { len: u32, buf: *mut u16 }
extern "win64" fn combase_windows_create_string(src: *const u16, len: u32, out: *mut *mut HString) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let n = if len == u32::MAX { 0 } else { len as usize };
    let mut v: Vec<u16> = if src.is_null() { Vec::new() } else { unsafe { core::slice::from_raw_parts(src, n) }.to_vec() };
    v.push(0);
    let p = v.as_ptr();
    core::mem::forget(v);
    let h = Box::into_raw(Box::new(HString { len: n as u32, buf: p as *mut u16 }));
    unsafe { *out = h; }
    0
}
extern "win64" fn combase_windows_create_string_reference(src: *const u16, len: u32, out: *mut *mut HString, _hdr: *mut c_void) -> i32 {
    // Reference HSTRING: a header pointing at the caller's buffer (must not be deleted).
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let n = if len == u32::MAX { 0 } else { len as usize };
    let h = Box::into_raw(Box::new(HString { len: n as u32, buf: src as *mut u16 }));
    unsafe { *out = h; }
    0
}
extern "win64" fn combase_windows_delete_string(h: *mut HString) -> i32 {
    if !h.is_null() { unsafe { drop(Box::from_raw(h)); } }
    0
}
extern "win64" fn combase_windows_get_string_raw_buffer(h: *mut HString, _len: *mut u32) -> *const u16 {
    if h.is_null() { return core::ptr::null(); }
    unsafe { (*h).buf as *const u16 }
}
extern "win64" fn combase_windows_get_string_length(h: *mut HString) -> u32 {
    if h.is_null() { return 0; }
    unsafe { (*h).len }
}
extern "win64" fn combase_windows_duplicate_string(h: *mut HString, out: *mut *mut HString) -> i32 {
    if h.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let (len, buf) = unsafe { ((*h).len, (*h).buf) };
    let mut v = unsafe { core::slice::from_raw_parts(buf, len as usize) }.to_vec();
    v.push(0);
    let p = v.as_ptr(); core::mem::forget(v);
    unsafe { *out = Box::into_raw(Box::new(HString { len, buf: p as *mut u16 })); }
    0
}
extern "win64" fn combase_windows_compare_string(_a: *mut HString, _b: *mut HString, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }
extern "win64" fn combase_ro_get_activation_factory(class: *mut HString, iid: *const u8, out: *mut *mut c_void) -> i32 {
    winrt_modern::ro_get_activation_factory(class as *mut c_void, iid, out)
}
extern "win64" fn combase_ro_activate_instance(class: *mut HString, out: *mut *mut c_void) -> i32 {
    winrt_modern::ro_activate_instance(class as *mut c_void, out)
}
extern "win64" fn combase_ro_register_activatable_class(_clsid: *const u8, _factory: *mut c_void, _flags: u32, _a: u32) -> i32 { 0x8000_4001u32 as i32 }
extern "win64" fn k32_ro_uninitialize() { winrt_modern::ro_uninitialize() }
extern "win64" fn k32_set_thread_error_mode(_mode: u32, old: *mut u32) -> BOOL { if !old.is_null() { unsafe { *old = 0; } } TRUE }
// P4.5: MSIX / package identity (implemented in winrt_modern).
extern "win64" fn k32_get_current_package_id(len: *mut u32, buf: *mut u8) -> i32 { winrt_modern::k32_get_current_package_id(len, buf) }
extern "win64" fn k32_get_current_package_full_name(len: *mut u32, buf: *mut u16) -> i32 { winrt_modern::k32_get_current_package_full_name(len, buf) }
extern "win64" fn k32_get_package_family_name(proc: HANDLE, len: *mut u32, buf: *mut u16) -> i32 { winrt_modern::k32_get_package_family_name(proc, len, buf) }
extern "win64" fn k32_get_current_app_user_model_id(len: *mut u32, buf: *mut u16) -> i32 { winrt_modern::k32_get_current_app_user_model_id(len, buf) }
extern "win64" fn k32_get_package_full_name(proc: HANDLE, len: *mut u32, buf: *mut u16) -> i32 { winrt_modern::k32_get_package_full_name(proc, len, buf) }
extern "win64" fn k32_get_package_path_by_full_name(full: *const u16, len: *mut u32, buf: *mut u16) -> i32 { winrt_modern::k32_get_package_path_by_full_name(full, len, buf) }
extern "win64" fn k32_app_policy_get_windowing_model(tok: *mut c_void, out: *mut u32) -> i32 { winrt_modern::k32_app_policy_get_windowing_model(tok, out) }
extern "win64" fn k32_app_policy_get_lifecycle(tok: *mut c_void, out: *mut u32) -> i32 { winrt_modern::k32_app_policy_get_lifecycle(tok, out) }
extern "win64" fn k32_get_current_package_family_name(len: *mut u32, buf: *mut u16) -> i32 { winrt_modern::k32_get_current_package_family_name(len, buf) }
/// IsWow64Process2: a native x64 process on x64 (ProcessMachine=0, NativeMachine=AMD64=0x8664).
extern "win64" fn k32_is_wow64_process2(_proc: HANDLE, p: *mut u16, n: *mut u16) -> BOOL {
    if !p.is_null() { unsafe { *p = 0; } }
    if !n.is_null() { unsafe { *n = 0x8664; } }
    TRUE
}
/// WinVerifyTrust: no catalog/signature infrastructure -> TRUST_E_NOSIGNATURE (0x800B0100)
/// for unsigned files (a signed file would also fail since Authenticode is not modelled).
/// Rust wrapper around the kernel32 C bridge for ntdll's NtQueryDirectoryFile.
pub(crate) unsafe fn handle_path_bridge(h: *mut c_void, buf: *mut u8, cap: u32) -> i32 {
    __windulator_handle_path(h, buf, cap)
}
extern "win64" fn k32_win_verify_trust(_hwnd: *mut c_void, _action: *const u8, data: *mut u8) -> i32 {
    if data.is_null() { return 0x8009_2001u32 as i32; }
    let state = unsafe { *(data.add(48) as *const u32) };
    if state == 2 /* WTD_STATEACTION_CLOSE */ { return 0; }
    let pfile = unsafe { *(data.add(40) as *const *const u8) };
    if pfile.is_null() { return 0x8009_2001u32 as i32; }
    let pathp = unsafe { *(pfile.add(8) as *const *const u16) };
    if pathp.is_null() { return 0x8007_0057u32 as i32; }
    let path = unsafe { wstr(pathp) };
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    let host = windulator_desktop::host_path(&path);
    let bytes = match windulator_sys::fs::read(&host) { Ok(b) => b, Err(_) => match windulator_sys::fs::read(&path) { Ok(b) => b, Err(_) => return 0x8007_0002u32 as i32 } };
    if bytes.len() < 2 || &bytes[0..2] != b"MZ" { return 0x800B_0003u32 as i32; }
    let is_pe = if bytes.len() >= 0x40 { let off = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize; off + 4 <= bytes.len() && &bytes[off..off+4] == b"PE\0\0" } else { false };
    if !is_pe { return 0x800B_0003u32 as i32; }
    if lower.starts_with("c:\\windows\\system32\\") || lower.starts_with("c:\\windows\\syswow64\\") { return 0; }
    0x800B_0100u32 as i32
}
#[no_mangle]
pub extern "win64" fn k32_dump_missing_imports() {}
extern "win64" fn k32_get_system_time_precise_as_file_time(lp: *mut u64) {
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let ft = (d.as_secs() + 11644473600) * 10_000_000 + (d.subsec_nanos() as u64 / 100);
    if !lp.is_null() { unsafe { *lp = ft; } }
}
/// GetTempPath2W(nBufferLength, lpBuffer): like GetTempPathW, uses the host
/// temp directory (mapped through the runtime) so std::filesystem works.
extern "win64" fn k32_get_temp_path2_w(size: u32, buf: *mut u16) -> u32 {
    let p = std::env::temp_dir().to_string_lossy().into_owned() + "/";
    let s: Vec<u16> = p.encode_utf16().collect();
    if buf.is_null() || size == 0 { return s.len() as u32 + 1; }
    let n = s.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}
extern "win64" fn k32_initialize_context2(ctx: *mut c_void, flags: u32, out_ctx: *mut *mut c_void, out_len: *mut u32, _mask: u64) -> BOOL {
    init_context_buffer(ctx, flags, out_ctx, out_len)
}
extern "win64" fn k32_rtl_dll_shutdown_in_progress() -> u8 { 0 }
extern "win64" fn k32_queue_user_apc2(_t: HANDLE, _f: usize, _p: *mut c_void, _flags: u32) -> BOOL {
    // CoreCLR probes QueueUserAPC2 at startup (with SpecialUserModeApcWithContextFlags)
    // to decide whether to inject activated APCs for GC suspension.  We don't implement
    // special user-mode APC delivery, so report unsupported; CoreCLR then uses
    // context-based redirection via SuspendThread/GetThreadContext/SetThreadContext,
    // which the host implements with signal-based thread suspension.
    FALSE
}
extern "win64" fn k32_set_thread_description(t: HANDLE, d: *const u16) -> i32 {
    if !d.is_null() {
        let s = unsafe { wstr(d) };
        let tid = if t.is_null() || t as u64 == 0xffff_ffff_ffff_fffe { windulator_sys::thread_id() } else { (t as u64) as u32 };
        thread_descriptions().lock().unwrap().insert(tid, s);
    }
    0
}
fn thread_descriptions() -> &'static std::sync::Mutex<std::collections::HashMap<u32, String>> {
    static TD: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u32, String>>> = std::sync::OnceLock::new();
    TD.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}
/// GetThreadDescription(hThread, ppszThreadDescription): returns a LocalAlloc
/// buffer with the description set by SetThreadDescription (empty string if
/// none).  Callers (Chromium's thread-name reader) require a non-NULL out
/// pointer on S_OK.
extern "win64" fn k32_get_thread_description(t: HANDLE, out: *mut *mut u16) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let tid = if t.is_null() || t as u64 == 0xffff_ffff_ffff_fffe { windulator_sys::thread_id() } else { (t as u64) as u32 };
    let s = thread_descriptions().lock().unwrap().get(&tid).cloned().unwrap_or_default();
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    // LocalAlloc (caller frees with LocalFree).
    let p = unsafe { crate::local_alloc_bridge(w.len() * 2) } as *mut u16;
    if p.is_null() { return 0x8007_0008u32 as i32; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); *out = p; }
    0
}
extern "win64" fn k32_event_set_information(_reg: *mut c_void, _cls: i32, _info: *mut c_void, _len: u32) -> u32 { 0 }
extern "win64" fn k32_get_user_preferred_ui_languages(_flags: u32, num: *mut u32, buf: *mut u16, size: *mut u32) -> BOOL {
    // BOOL GetUserPreferredUILanguages(DWORD flags, PULONG num, PWSTR buffer, PULONG size)
    let lang: Vec<u16> = "en-US\0en\0".encode_utf16().collect();
    if !num.is_null() { unsafe { *num = 2; } }
    if buf.is_null() || size.is_null() {
        if !size.is_null() { unsafe { *size = lang.len() as u32; } }
        return TRUE;
    }
    let cap = unsafe { *size } as usize;
    if cap < lang.len() { unsafe { *size = lang.len() as u32; } return FALSE; }
    unsafe { core::ptr::copy_nonoverlapping(lang.as_ptr(), buf, lang.len()); *size = lang.len() as u32; }
    TRUE
}
extern "win64" fn k32_virtual_alloc_ex_numa(_p: HANDLE, addr: *mut c_void, size: usize, t: u32, pr: u32, _node: u32) -> *mut c_void {
    match crate::ntdll::nt_allocate(addr as usize, size, t, pr) {
        Ok((b, _)) => b as *mut c_void,
        Err(_) => core::ptr::null_mut(),
    }
}
extern "win64" fn k32_virtual_unlock(_addr: *mut c_void, _size: usize) -> BOOL { TRUE }
extern "win64" fn k32_create_semaphore_ex_w(sa: *mut c_void, init: i32, max: i32, name: LPCWSTR, _flags: u32, _access: u32) -> HANDLE {
    extern "C" { fn __windulator_create_semaphore(init: i32, max: i32, name: *const u16, inherit: i32) -> *mut c_void; }
    // SECURITY_ATTRIBUTES x64: bInheritHandle at +16.
    let inh = if !sa.is_null() && unsafe { *(sa.add(16) as *const i32) } != 0 { 1 } else { 0 };
    unsafe { __windulator_create_semaphore(init, max, name, inh) }
}
extern "win64" fn k32_create_memory_resource_notification(_kind: u32) -> HANDLE {
    extern "C" { fn __windulator_new_sync(kind: u32) -> *mut c_void; }
    unsafe { __windulator_new_sync(5) }
}
extern "win64" fn k32_create_threadpool_timer(cb: usize, ctx: *mut c_void, _env: *mut c_void) -> *mut c_void {
    extern "C" { fn __windulator_new_sync(kind: u32) -> *mut c_void; }
    let _ = (cb, ctx);
    unsafe { __windulator_new_sync(5) }
}
extern "win64" fn k32_set_threadpool_timer(_t: *mut c_void, _due: *const c_void, _period: u32, _ms: u32) {}
extern "win64" fn k32_close_threadpool_timer(_t: *mut c_void) {}
extern "win64" fn k32_connect_named_pipe(_h: HANDLE, _ov: *mut c_void) -> BOOL { TRUE }
extern "win64" fn k32_disconnect_named_pipe(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_k32_get_process_memory_info(_p: HANDLE, _c: *mut c_void, _cb: u32) -> BOOL {
    if !_c.is_null() { unsafe { core::ptr::write_bytes(_c as *mut u8, 0, 84); *(_c as *mut u32) = 84; } }
    TRUE
}
extern "win64" fn k32_raise_fail_fast_exception(_rec: *mut c_void, _ctx: *mut c_void, _flags: u32) -> ! {
    windulator_sys::process::abort()
}
/// RtlRestoreContext(ContextRecord, ExceptionRecord): restore the full Win64
/// CONTEXT and continue at Context.Rip.  CoreCLR's redirected-GC-suspension
/// stub ends by calling this to resume the interrupted thread; restoring only
/// RIP/RSP would leave nonvolatile registers and SSE state clobbered by the
/// stub, which then corrupts the thread's subsequent stack walk.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "win64" fn k32_rtl_restore_context(ctx: *mut c_void, _rec: *mut c_void) -> ! {
    core::arch::naked_asm!(
        // rdx = CONTEXT* (rcx is itself restored from the context).
        "mov rdx, rcx",
        "test rdx, rdx",
        "jz 2f",
        // FP environment: MXCSR and FXSAVE area (CONTEXT+0x100).
        "ldmxcsr dword ptr [rdx + 0x34]",
        "fxrstor [rdx + 0x100]",
        // EFLAGS.
        "push qword ptr [rdx + 0x44]",
        "popfq",
        // Switch to the saved stack, push the resume RIP for the final ret.
        "mov rsp, [rdx + 0x98]",
        "push qword ptr [rdx + 0xf8]",
        // Integer registers (all except rdx, and rax last).
        "mov rcx, [rdx + 0x80]",
        "mov rbx, [rdx + 0x90]",
        "mov rbp, [rdx + 0xa0]",
        "mov rsi, [rdx + 0xa8]",
        "mov rdi, [rdx + 0xb0]",
        "mov r8,  [rdx + 0xb8]",
        "mov r9,  [rdx + 0xc0]",
        "mov r10, [rdx + 0xc8]",
        "mov r11, [rdx + 0xd0]",
        "mov r12, [rdx + 0xd8]",
        "mov r13, [rdx + 0xe0]",
        "mov r14, [rdx + 0xe8]",
        "mov r15, [rdx + 0xf0]",
        "mov rax, [rdx + 0x78]",
        "mov rdx, [rdx + 0x88]",
        "ret",
        "2:",
        "ud2",
    );
}
extern "win64" fn k32_rtl_unwind(_end_frame: *mut c_void, _target_ip: *mut c_void, _rec: *mut c_void, _retval: *mut c_void) -> () {
    // Legacy RtlUnwind: jump to target if provided, else return.
    if !_target_ip.is_null() { unsafe { let f: extern "win64" fn() = core::mem::transmute(_target_ip as usize); f(); } }
}
extern "win64" fn k32_rtl_install_function_table_callback(table_id: u64, base: u64, length: u32, cb: usize, _ctx: *mut c_void, _dll: *mut c_void) -> BOOL {
    // WINAPI RtlInstallFunctionTableCallback(TableIdentifier, BaseAddress,
    // Length, Callback, Context, OutOfProcessCallbackDll).  TableIdentifier is
    // BaseAddress | flags; Length is the byte length of the code range.
    let base = if base != 0 { base } else { table_id & !0x7 };
    if base > 0x10000 && length > 0 {
        seh::install_function_table_callback(base, base + length as u64, cb, _ctx as u64);
    }
    TRUE
}
extern "win64" fn k32_wer_register_runtime_exception_module(_a: usize, _b: *mut c_void) -> BOOL { TRUE }
extern "win64" fn k32_get_file_version_info_size_ex_w(_flags: u32, f: LPCWSTR, h: *mut u32) -> u32 {
    crate::shell::version_get_size_w(f, h)
}
extern "win64" fn k32_get_file_version_info_ex_w(_flags: u32, f: LPCWSTR, h: u32, len: u32, data: *mut u8) -> BOOL {
    if crate::shell::version_get_info_w(f, h, len, data as *mut c_void) != 0 { TRUE } else { FALSE }
}
/// CreateProcessAsUserW(token, app, cmd, pa, ta, inherit, flags, env, cwd,
/// si, pi): no user token switching; delegate to the normal CreateProcess path
/// (with the token handle in the first parameter slot).
extern "win64" fn adv_create_process_as_user_w(
    _token: HANDLE, app: *const u16, cmd: *mut u16, _pa: *mut c_void, _ta: *mut c_void,
    inherit: i32, flags: u32, env: *mut c_void, cwd: *const u16, si: *mut c_void, pi: *mut u8,
) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] CreateProcessAsUserW token={:#x} inherit={} flags={:#x}", _token as u64, inherit, flags);
    }
    let r = unsafe { __windulator_create_process_w(app, cmd, inherit, flags, env, cwd, si, pi) };
    if std::env::var_os("WINDULATOR_TRACE_SBOX").is_some() {
        eprintln!("[sbox] CreateProcessAsUserW -> {}", r);
    }
    r
}
/// CreateProcessWithTokenW(hToken, dwLogonFlags, app, cmd, dwCreationFlags,
/// env, cwd, si, pi): 9-argument variant (no inherit-handles flag).
extern "win64" fn adv_create_process_with_token_w(
    _token: HANDLE, _logon: u32, app: *const u16, cmd: *mut u16,
    flags: u32, env: *mut c_void, cwd: *const u16, si: *mut c_void, pi: *mut u8,
) -> i32 {
    unsafe { __windulator_create_process_w(app, cmd, 0, flags, env, cwd, si, pi) }
}
extern "win64" fn adv_event_register(_prov: *mut c_void, _cb: usize, _ctx: *mut c_void, _reg: *mut u64) -> i32 {
    if !_reg.is_null() { unsafe { *_reg = 1; } }
    0
}
extern "win64" fn adv_event_unregister(_reg: u64) -> i32 { 0 }
extern "win64" fn adv_event_write(_reg: u64, _event: *mut c_void, _count: u32, _data: *mut c_void) -> i32 { 0 }
extern "win64" fn adv_event_write_transfer(_reg: u64, _event: *mut c_void, _activity: *const c_void, _count: u32, _data: *mut c_void, _related: *const c_void) -> i32 { 0 }
extern "win64" fn adv_get_sid_sub_authority(sid: *mut u8, n: u32) -> *mut u32 {
    if sid.is_null() { core::ptr::null_mut() } else { unsafe { sid.add(8 + 4 * n as usize) as *mut u32 } }
}
extern "win64" fn adv_get_sid_sub_authority_count(sid: *mut u8) -> *mut u8 {
    if sid.is_null() { core::ptr::null_mut() } else { unsafe { sid.add(1) } }
}
extern "win64" fn adv_open_thread_token(_t: HANDLE, _acc: u32, _imp: BOOL, out: *mut HANDLE) -> BOOL {
    if !out.is_null() { unsafe { *out = 0xE002 as HANDLE; } }
    TRUE
}
extern "win64" fn adv_set_thread_token(_t: HANDLE, _tok: HANDLE) -> BOOL { TRUE }
extern "win64" fn adv_revert_to_self() -> BOOL { TRUE }
extern "win64" fn adv_set_kernel_object_security(_h: HANDLE, _si: u32, _sd: *const u8) -> BOOL { TRUE }
extern "win64" fn com_clsid_from_progid(progid: LPCWSTR, out: *mut c_void) -> i32 {
    let name = if progid.is_null() { String::new() } else { unsafe { wstr(progid) } };
    if name.is_empty() || out.is_null() { return -2147221005; /* CO_E_CLASSSTRING 0x800401f3 */ }
    let Some(pg) = storage::clsid_from_progid(&name) else {
        // Registry lookup: HKCR\<ProgID>\CLSID (default value) and variants.
        let mut reg = reg_query_string("HKCR", &format!("{name}\\CLSID"), "");
        if reg.is_empty() { reg = reg_query_string("HKCR", &format!("CLSID\\{name}"), ""); }
        if reg.is_empty() { reg = reg_query_string("HKCU", &format!("Software\\Classes\\{name}\\CLSID"), ""); }
        if reg.is_empty() { reg = reg_query_string("HKLM", &format!("Software\\Classes\\{name}\\CLSID"), ""); }
        if let Some(g) = com::Guid::parse(&reg) { unsafe { core::ptr::copy_nonoverlapping(g.to_bytes().as_ptr(), out as *mut u8, 16); return 0; } }
        return -2147221005; /* CO_E_CLASSSTRING 0x800401f3 */
    };
    let g = com::Guid { d1: pg.d1, d2: pg.d2, d3: pg.d3, d4: pg.d4 };
    unsafe { core::ptr::copy_nonoverlapping(g.to_bytes().as_ptr(), out as *mut u8, 16); }
    0
}
/// Query a registry string value from the in-memory/persisted registry.
fn reg_query_string(root: &str, key: &str, val: &str) -> String {
    reg_load();
    let full = if key.is_empty() { root.to_string() } else { format!("{root}\\{key}") };
    let g = reg_keys().lock().unwrap();
    for k in g.values() {
        if k.path.eq_ignore_ascii_case(&full) {
            if let Some((t, bytes)) = k.values.get(val) {
                if *t == 1 {
                    let v: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    let s = String::from_utf16_lossy(&v);
                    return s.trim_end_matches('\0').to_string();
                }
                if *t == 2 { return String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string(); }
            }
        }
    }
    String::new()
}
/// Read a REG_DWORD value (None if missing).
#[allow(dead_code)]
fn reg_query_dword(root: &str, key: &str, val: &str) -> Option<u32> {
    reg_load();
    let full = if key.is_empty() { root.to_string() } else { format!("{root}\\{key}") };
    let g = reg_keys().lock().unwrap();
    for k in g.values() {
        if k.path.eq_ignore_ascii_case(&full) {
            if let Some((t, bytes)) = k.values.get(val) {
                if *t == 4 && bytes.len() >= 4 { return Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])); }
            }
        }
    }
    None
}
extern "win64" fn com_progid_from_clsid(clsid: *const c_void, out: *mut u16) -> i32 {
    if clsid.is_null() || out.is_null() { return -2147221164; }
    let g = unsafe { *(clsid as *const com::Guid) };
    if let Some(p) = storage::progid_from_clsid(&g) {
        let w: Vec<u16> = p.encode_utf16().chain(Some(0)).collect();
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len()); }
        return 0;
    }
    // Registry: HKCR\CLSID\{guid}\ProgID (default value).
    let s = format!("{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.d1, g.d2, g.d3, g.d4[0], g.d4[1], g.d4[2], g.d4[3], g.d4[4], g.d4[5], g.d4[6], g.d4[7]);
    let mut pid = reg_query_string("HKCR", &format!("CLSID\\{s}\\ProgID"), "");
    if pid.is_empty() { pid = reg_query_string("HKCR", &format!("CLSID\\{s}"), "ProgID"); }
    // Real Windows: a CLSID without a ProgID mapping yields S_OK + empty string.
    let w: Vec<u16> = pid.encode_utf16().chain(Some(0)).collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len()); }
    0
}
// ---- P5.4b COM LocalServer32 out-of-proc activation --------------------------------
/// Proxy object returned for a LocalServer32 class: GetValue() returns the
/// value the out-of-proc server reported for CreateInstance.
#[repr(C)]
struct LsProxy { vtbl: *const usize, refs: u32, value: i32 }
static LS_PROXY_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
extern "win64" fn ls_qi(this: *mut LsProxy, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { (*this).refs += 1; *out = this as *mut c_void; }
    let _ = riid;
    0
}
extern "win64" fn ls_addref(this: *mut LsProxy) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs += 1; (*this).refs } } }
extern "win64" fn ls_release(this: *mut LsProxy) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs -= 1; if (*this).refs == 0 { drop(Box::from_raw(this)); } (*this).refs } } }
extern "win64" fn ls_get_value(this: *mut LsProxy) -> i32 { if this.is_null() { -1 } else { unsafe { (*this).value } } }
extern "win64" fn ls_qi_stub(this: *mut LsProxy, _r: *const u8, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = this as *mut c_void; } } 0 }
fn ls_proxy_vt() -> *const usize {
    *LS_PROXY_VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            ls_qi_stub as usize, ls_addref as usize, ls_release as usize,
            ls_get_value as usize, ls_get_value as usize, ls_get_value as usize, ls_get_value as usize,
            ls_get_value as usize, ls_get_value as usize, ls_get_value as usize, ls_get_value as usize,
            ls_get_value as usize, ls_get_value as usize, ls_get_value as usize, ls_get_value as usize,
            ls_get_value as usize, ls_get_value as usize, ls_get_value as usize, ls_get_value as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
fn local_server_activate(gs: &str, cmd: &str, _outer: *mut c_void, _riid: *const com::Guid, ppv: *mut *mut c_void) -> Option<i32> {
    if ppv.is_null() { return Some(0x8007_0057u32 as i32); }
    let pipe = format!("comls_{}", gs.trim_matches(|c| c == '{' || c == '}').replace('-', ""));
    // The server may already be running; try to connect first.
    let mut fd = windulator_sys::unix_connect(&win32k::pipe_socket_path(&pipe));
    if fd.is_none() {
        // Launch: "windulator-rt <exe> [args]" — the server registers the same
        // pipe name.  Strip quotes from the command line.
        let exe = cmd.trim().trim_matches('"').split_whitespace().next().unwrap_or("").trim_matches('"').to_string();
        if exe.is_empty() { return None; }
        let rt = std::env::current_exe().ok()?;
        let child = windulator_sys::process::Command::new(rt)
            .arg(&exe).stdin(windulator_sys::process::Stdio::null()).stdout(windulator_sys::process::Stdio::null()).stderr(windulator_sys::process::Stdio::null()).spawn().ok()?;
        // Wait for the server to bind its pipe (up to ~2s).
        for _ in 0..400 {
            if let Some(f) = windulator_sys::unix_connect(&win32k::pipe_socket_path(&pipe)) { fd = Some(f); break; }
            windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(5));
        }
        // Keep the child alive (it exits after one request); leak the handle.
        std::mem::forget(child);
    }
    let fd = fd?;
    let req = b"CI";
    let wr = unsafe { windulator_sys::libc::write(fd, req.as_ptr(), req.len()) };
    if wr != req.len() as isize { windulator_sys::unix_close(fd); return None; }
    let mut val = [0u8; 4];
    let mut got = 0usize;
    while got < 4 { let r = unsafe { windulator_sys::libc::read(fd, val.as_mut_ptr().add(got), 4 - got) }; if r <= 0 { break; } got += r as usize; }
    windulator_sys::unix_close(fd);
    if got < 4 { return None; }
    let v = i32::from_le_bytes(val);
    let proxy = Box::into_raw(Box::new(LsProxy { vtbl: ls_proxy_vt(), refs: 1, value: v }));
    unsafe { *ppv = proxy as *mut c_void; }
    Some(0)
}
/// P5.3: parse the package's AppxManifest.xml for an <InProcessServer> whose
/// <ActivatableClass ActivatableClassId="{guid}"> matches `clsid`; returns the
/// DLL path (relative to the package root) and the class name.
fn appx_activatable_class(clsid: &str) -> Option<(String, String)> {
    let pkg = std::env::var("WINDULATOR_PACKAGE_PATH").ok()?;
    let root = windulator_desktop::host_path(&pkg);
    let manifest = format!("{root}/AppxManifest.xml");
    let xml = windulator_sys::fs::read_to_string(&manifest).ok()?;
    let want = clsid.to_ascii_lowercase();
    // Line-based scan: within an <...InProcessServer ...> element, read the
    // Path attribute, then scan following lines until the closing tag for an
    // ActivatableClass whose ActivatableClassId matches.  Namespace prefixes
    // (com:) are tolerated.
    let mut in_server = false;
    let mut server_path = String::new();
    for raw in xml.lines() {
        let line = raw.trim();
        let l = line.to_ascii_lowercase();
        if !in_server && l.contains("inprocessserver") && !l.contains("</") {
            in_server = true;
            server_path.clear();
            if let Some(p) = l.find("path=") {
                let rest = &line[p + 5..];
                let q = rest.chars().next().unwrap_or('"');
                let rest = rest.trim_start_matches(q);
                if let Some(e) = rest.find(q) { server_path = rest[..e].to_string(); }
            }
            continue;
        }
        if in_server {
            if l.contains("</") && l.contains("inprocessserver") { in_server = false; server_path.clear(); continue; }
            if l.contains("activatableclass") && l.contains("activatableclassid=") && l.contains(&want) {
                return Some((server_path.clone(), String::new()));
            }
        }
    }
    None
}
/// P4.3: registry-driven COM in-proc activation.  Returns Some(hr) when the
/// CLSID is registered with an InprocServer32 DLL and the DLL was loaded;
/// None when no registration exists (caller falls back to built-in CLSIDs).
pub(crate) fn com_registry_activate(g: &com::Guid, outer: *mut c_void, riid: *const com::Guid, ppv: *mut *mut c_void) -> Option<i32> {
    let gs = format!("{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.d1, g.d2, g.d3, g.d4[0], g.d4[1], g.d4[2], g.d4[3], g.d4[4], g.d4[5], g.d4[6], g.d4[7]);
    let mut dll = reg_query_string("HKCR", &format!("CLSID\\{gs}\\InprocServer32"), "");
    if dll.is_empty() { dll = reg_query_string("HKCU", &format!("Software\\Classes\\CLSID\\{gs}\\InprocServer32"), ""); }
    if dll.is_empty() { dll = reg_query_string("HKLM", &format!("Software\\Classes\\CLSID\\{gs}\\InprocServer32"), ""); }
    if dll.is_empty() {
        // P5.4b COM LocalServer32: an out-of-proc server is launched from the
        // LocalServer32 command line and reached over the named pipe
        // \\.\pipe\comls_<clsid>.  The server accepts one CreateInstance
        // request and replies with a 4-byte value (the object's GetValue).
        let mut cmd = reg_query_string("HKCR", &format!("CLSID\\{gs}\\LocalServer32"), "");
        if cmd.is_empty() { cmd = reg_query_string("HKCU", &format!("Software\\Classes\\CLSID\\{gs}\\LocalServer32"), ""); }
        if cmd.is_empty() { cmd = reg_query_string("HKLM", &format!("Software\\Classes\\CLSID\\{gs}\\LocalServer32"), ""); }
        if !cmd.is_empty() {
            if let Some(hr) = local_server_activate(&gs, &cmd, outer, riid, ppv) { return Some(hr); }
            return None;
        }
        // P5.3 MSIX DLL activation: an appx package manifest may register the
        // CLSID as an in-proc ActivatableClass pointing at a DLL inside the
        // package.  Look for <ActivatableClass> in $WINDULATOR_PACKAGE_PATH/AppxManifest.xml
        // (or the package path's AppxManifest.xml in the host tree) and read the
        // `Path` attribute of the matching <InProcessServer>.
        if let Some((dll_path, _)) = appx_activatable_class(&gs) {
            // Relative DLL paths resolve against the package root.
            let pkg = std::env::var("WINDULATOR_PACKAGE_PATH").unwrap_or_default();
            let full = if dll_path.contains(':') || dll_path.starts_with('\\') || dll_path.starts_with('/') { dll_path.clone() }
                       else if pkg.is_empty() { dll_path.clone() } else { format!("{pkg}\\{dll_path}") };
            let host = windulator_desktop::host_path(&full);
            let module = dllmgr::load_library(if std::path::Path::new(&host).is_file() { &host } else { &full })?;
            let gco = dllmgr::export_of(module.base, Some("DllGetClassObject"), 0)?;
            let mut factory: *mut c_void = core::ptr::null_mut();
            let f: extern "win64" fn(*const com::Guid, *const com::Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(gco) };
            let icf: com::Guid = com::Guid { d1: 1, d2: 0, d3: 0, d4: [0xc0,0,0,0,0,0,0,0x46] };
            let hr = f(g as *const com::Guid, &icf as *const com::Guid, &mut factory);
            if hr < 0 || factory.is_null() { return Some(if hr < 0 { hr } else { 0x8000_4015u32 as i32 }); }
            let vt = unsafe { *(factory as *const *const usize) };
            if vt.is_null() { return Some(0x8000_4005u32 as i32); }
            let ci: extern "win64" fn(*mut c_void, *mut c_void, *const com::Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*(vt.add(3))) };
            let hr2 = ci(factory, outer, riid, ppv);
            let rel: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*(vt.add(2))) };
            rel(factory);
            return Some(hr2);
        }
        return None;
    }
    let host = windulator_desktop::host_path(&dll);
    let module = dllmgr::load_library(if std::path::Path::new(&host).is_file() { &host } else { &dll })?;
    let gco = dllmgr::export_of(module.base, Some("DllGetClassObject"), 0)?;
    let mut factory: *mut c_void = core::ptr::null_mut();
    let f: extern "win64" fn(*const com::Guid, *const com::Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(gco) };
    // DllGetClassObject takes the class ID and the *factory* interface id
    // (IID_IClassFactory), not the caller's riid.
    let icf: com::Guid = com::Guid { d1: 0x0000_0001, d2: 0, d3: 0, d4: [0xc0,0,0,0,0,0,0,0x46] };
    let hr = f(g as *const com::Guid, &icf as *const com::Guid, &mut factory);
    if hr < 0 || factory.is_null() { return Some(if hr < 0 { hr } else { 0x8000_4015u32 as i32 }); }
    let vt = unsafe { *(factory as *const *const usize) };
    if vt.is_null() { return Some(0x8000_4005u32 as i32); }
    let ci: extern "win64" fn(*mut c_void, *mut c_void, *const com::Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*(vt.add(3))) };
    let hr2 = ci(factory, outer, riid, ppv);
    let rel: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*(vt.add(2))) };
    rel(factory);
    Some(hr2)
}
/// Register an accepted named-pipe fd under handle `h` (kernel32 bridge).
pub(crate) fn kernel_register_file(h: u64, fd: i32) {
    unsafe { __windulator_register_file(h, fd); }
}

extern "win64" fn com_noop1(_a: usize) -> i32 { 0 }
extern "win64" fn com_noop2(_a: usize, _b: usize) -> i32 { 0 }
extern "win64" fn com_noop3(_a: usize, _b: usize, _c: usize) -> i32 { 0 }
extern "win64" fn com_noop6(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize) -> i32 { 0 }
extern "win64" fn com_create_stream_on_hglobal(mem: *mut c_void, flags: u32, out: *mut *mut c_void) -> i32 {
    storage::create_stream_on_hglobal(mem, flags as i32, out)
}
/// P3: CoreCLR's CoWaitForMultipleHandles wrapper (coreclr.dll 0x2445a8) calls
/// this, then returns the out `index` value as the wait result.  It pre-fills
/// `index` with 0x80 (WAIT_ABANDONED) as a sentinel: if the out parameter is
/// not written, CoreCLR reports WAIT_ABANDONED and WaitHandle.WaitOne throws
/// AbandonedMutexException (seen in WinForms SystemEvents.EnsureSystemEvents).
extern "win64" fn com_co_wait_for_multiple_handles(flags: u32, _reserved: u32, count: u32, handles: *const HANDLE, index: *mut u32) -> i32 {
    // CoWaitForMultipleHandles(dwFlags, dwReserved, cHandles, pHandles, lpdwIndex):
    // index is the 5th argument.  COWAIT_WAITALL = 1, otherwise wait for any.
    let wait_all: i32 = if flags & 1 != 0 { 1 } else { 0 };
    let r = crate::win32k::WAIT_FN.get()
        .and_then(|m| *m.lock().unwrap())
        .map(|f| f(count, handles as *const crate::win32k::HWND, wait_all, 0xffff_ffff))
        .unwrap_or(0x102);
    if r < count {
        if !index.is_null() { unsafe { *index = r; } }
        return 0; // S_OK
    }
    if r == 0x102 {
        // RPC_S_CALLPENDING: CoreCLR maps this to WAIT_TIMEOUT (0x102).
        return 0x8001_0115u32 as i32;
    }
    if !index.is_null() { unsafe { *index = r; } }
    0
}

// ---- M14: modern app breadth (ripgrep / Rust MSVC runtime) ----------------
extern "win64" fn k32_is_debugger_present() -> BOOL { FALSE }
extern "win64" fn k32_encode_pointer(p: *const c_void) -> *mut c_void { p as *mut c_void }
extern "win64" fn k32_decode_pointer(p: *const c_void) -> *mut c_void { p as *mut c_void }
extern "win64" fn k32_initialize_slist_head(h: *mut c_void) {
    if !h.is_null() {
        unsafe {
            // SLIST_HEADER on x64 is 16 bytes: zero the whole header (Next,
            // Depth, Sequence, padding) so concurrent Interlocked*SList
            // operations see a consistent initial state.
            core::ptr::write_bytes(h as *mut u8, 0, 16);
        }
    }
}
extern "win64" fn k32_rtl_pc_to_file_header(pc: u64, base: *mut u64) -> u64 {
    // Returns the base address of the image containing Pc (and writes it to
    // BaseOfImage); 0 when no loaded module covers the address.
    if let Some(m) = crate::dllmgr::find_module_by_addr(pc) {
        if !base.is_null() { unsafe { *base = m.base; } }
        return m.base;
    }
    0
}
extern "win64" fn k32_switch_to_thread() -> BOOL { windulator_sys::thread::yield_now(); TRUE }
extern "win64" fn k32_set_thread_stack_guarantee(size: *mut u32) -> BOOL {
    if size.is_null() { crate::set_last_error_win(87); return FALSE; }
    unsafe { *size = 1024 * 1024; }
    TRUE
}
/// P6.1: Windows environment variables that tools (.NET Environment.GetFolderPath
/// fallbacks, NuGet restore) expect to exist.  Host env lacks them, so synthesize
/// defaults unless the caller already set them.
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
/// All synthesized defaults, for GetEnvironmentStringsW/A enumeration.
pub(crate) fn win_env_defaults() -> Vec<(&'static str, String)> {
    ["PROGRAMFILES(X86)", "PROGRAMFILES", "PROGRAMW6432", "COMMONPROGRAMFILES",
     "COMMONPROGRAMFILES(X86)", "PROGRAMDATA", "ALLUSERSPROFILE", "APPDATA", "LOCALAPPDATA",
     "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "USERNAME", "SYSTEMROOT", "WINDIR",
     "SYSTEMDRIVE", "PUBLIC", "TEMP", "TMP", "COMSPEC"]
        .iter().map(|n| (*n, win_env_default(n).unwrap())).collect()
}
extern "win64" fn k32_get_environment_strings_w() -> *mut u16 {
    // Build a double-NUL-terminated UTF-16 environment block and leak it.
    let mut w: Vec<u16> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (k, v) in std::env::vars() {
        let s = format!("{k}={v}");
        seen.push(k.to_ascii_uppercase());
        w.extend(s.encode_utf16());
        w.push(0);
    }
    // P6.1: synthesize Windows environment defaults (PROGRAMFILES(X86), APPDATA,
    // LOCALAPPDATA, PROGRAMDATA, USERPROFILE, ...) that the host env lacks.
    for (k, v) in win_env_defaults() {
        if !seen.contains(&k.to_ascii_uppercase()) {
            w.extend(format!("{k}={v}").encode_utf16());
            w.push(0);
        }
    }
    w.push(0);
    let p = w.as_ptr() as *mut u16;
    core::mem::forget(w);
    p
}
extern "win64" fn k32_free_environment_strings_w(_p: *mut u16) -> BOOL { TRUE }
extern "win64" fn k32_free_environment_strings_a(_p: *mut u8) -> BOOL { TRUE }
extern "win64" fn k32_get_environment_strings_a() -> *mut u8 {
    let mut b: Vec<u8> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (k, v) in std::env::vars() {
        seen.push(k.to_ascii_uppercase());
        b.extend(format!("{k}={v}").into_bytes());
        b.push(0);
    }
    for (k, v) in win_env_defaults() {
        if !seen.contains(&k.to_ascii_uppercase()) {
            b.extend(format!("{k}={v}").into_bytes());
            b.push(0);
        }
    }
    b.push(0);
    let p = b.as_ptr() as *mut u8;
    core::mem::forget(b);
    p
}
fn compare_string_impl(flags: u32, a: *const u16, alen: i32, b: *const u16, blen: i32) -> i32 {
    if a.is_null() || b.is_null() { crate::set_last_error_win(87); return 0; }
    let sa = if alen < 0 { unsafe { wstr(a) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(a, alen as usize) }) };
    let sb = if blen < 0 { unsafe { wstr(b) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(b, blen as usize) }) };
    let (x, y) = if flags & 1 != 0 /* NORM_IGNORECASE */ { (sa.to_lowercase(), sb.to_lowercase()) } else { (sa, sb) };
    // Win32 CompareString*/CompareStringOrdinal returns CSTR_LESS_THAN=1,
    // CSTR_EQUAL=2, CSTR_GREATER_THAN=3 (0 on failure).
    match x.cmp(&y) { std::cmp::Ordering::Less => 1, std::cmp::Ordering::Equal => 2, std::cmp::Ordering::Greater => 3 }
}
// CompareStringW(Locale, dwCmpFlags, lpString1, cchCount1, lpString2, cchCount2)
extern "win64" fn k32_compare_string_w(_locale: u32, flags: u32, a: *const u16, alen: i32, b: *const u16, blen: i32) -> i32 {
    compare_string_impl(flags, a, alen, b, blen)
}
// CompareStringEx(lpLocaleName, dwCmpFlags, lpString1, cchCount1, lpString2,
// cchCount2, lpVersionInformation, lpReserved, lParam) - 9 args.
extern "win64" fn k32_compare_string_ex(_locale: LPCWSTR, flags: u32, a: *const u16, alen: i32, b: *const u16, blen: i32, _ver: *mut c_void, _res: LPCWSTR, _lparam: isize) -> i32 {
    compare_string_impl(flags, a, alen, b, blen)
}
extern "win64" fn k32_compare_string_ordinal(a: *const u16, alen: i32, b: *const u16, blen: i32, ignore_case: BOOL) -> i32 {
    let sa = if alen < 0 { unsafe { wstr(a) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(a, alen as usize) }) };
    let sb = if blen < 0 { unsafe { wstr(b) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(b, blen as usize) }) };
    let (x, y) = if ignore_case != 0 { (sa.to_lowercase(), sb.to_lowercase()) } else { (sa, sb) };
    match x.cmp(&y) { std::cmp::Ordering::Less => 1, std::cmp::Ordering::Equal => 2, std::cmp::Ordering::Greater => 3 }
}
fn lcmap_string_impl(flags: u32, src: *const u16, srclen: i32, dst: *mut u16, dstlen: i32) -> i32 {
    if src.is_null() { crate::set_last_error_win(87); return 0; }
    let implicit_nul = srclen < 0;
    let s = if implicit_nul { unsafe { wstr(src) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(src, srclen as usize) }) };
    // Windows semantics: with an explicit cchSrc (>= 0) the return value is the
    // number of characters mapped (no NUL); with cchSrc = -1 the source is
    // NUL-terminated and the return includes the terminating NUL.  c1.dll
    // lowercases file names with LCMapStringW(LOCALE_INVARIANT, LCMAP_LOWERCASE,
    // name, -1, buf, 0x104) and hashes the buffer, so the NUL must be written.
    let out: String = match flags & 0xffff {
        0x100 => s.to_lowercase(), // LCMAP_LOWERCASE
        _ => s.to_uppercase(),     // LCMAP_UPPERCASE
    };
    let mapped = out.encode_utf16().count();
    let mut w: Vec<u16> = out.encode_utf16().collect();
    if implicit_nul { w.push(0); }
    if dst.is_null() || dstlen == 0 { return w.len() as i32; }
    let n = w.len().min(dstlen as usize);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, n); }
    if implicit_nul && n > 0 { unsafe { *dst.add(n - 1) = 0; } }
    if implicit_nul { n as i32 } else { mapped as i32 }
}
// LCMapStringW(Locale, dwMapFlags, lpSrcStr, cchSrc, lpDestStr, cchDest)
extern "win64" fn k32_lcmap_string_w(_locale: u32, flags: u32, src: *const u16, srclen: i32, dst: *mut u16, dstlen: i32) -> i32 {
    lcmap_string_impl(flags, src, srclen, dst, dstlen)
}
// LCMapStringEx(lpLocaleName, dwMapFlags, lpSrcStr, cchSrc, lpDestStr,
// cchDest, lpVersionInformation, lpReserved, sortHandle) - 9 args.
extern "win64" fn k32_lcmap_string_ex(_locale: LPCWSTR, flags: u32, src: *const u16, srclen: i32, dst: *mut u16, dstlen: i32, _ver: *mut c_void, _res: LPCWSTR, _sort: isize) -> i32 {
    lcmap_string_impl(flags, src, srclen, dst, dstlen)
}
fn get_string_type_impl(info_type: u32, src: *const u16, cch: i32, out: *mut u16) -> BOOL {
    if src.is_null() || out.is_null() { crate::set_last_error_win(87); return FALSE; }
    let s = if cch < 0 { unsafe { wstr(src) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(src, cch as usize) }) };
    let n = s.encode_utf16().count();
    let _ = info_type;
    for i in 0..n {
        let ch = s.encode_utf16().nth(i).unwrap_or(0);
        let c = char::from_u32(ch as u32).unwrap_or('\0');
        let mut t = 0u16;
        if c.is_uppercase() { t |= 1; }
        if c.is_lowercase() { t |= 2; }
        if c.is_ascii_digit() { t |= 4; }
        if c.is_whitespace() { t |= 8; }
        if c.is_ascii_punctuation() { t |= 0x10; }
        if c.is_ascii_hexdigit() { t |= 0x80; }
        unsafe { *out.add(i) = t; }
    }
    TRUE
}
// GetStringTypeW(InfoType, lpSrcStr, cchSrc, lpCharType) - 4 args.
extern "win64" fn k32_get_string_type_w(info_type: u32, src: *const u16, cch: i32, out: *mut u16) -> BOOL {
    get_string_type_impl(info_type, src, cch, out)
}
extern "win64" fn k32_get_oem_cp() -> UINT { 437 }
extern "win64" fn k32_get_computer_name_ex_w(_fmt: i32, buf: LPWSTR, size: *mut u32) -> BOOL {
    let n = "windulator";
    let w: Vec<u16> = n.encode_utf16().collect();
    if size.is_null() { return FALSE; }
    let cap = unsafe { *size } as usize;
    unsafe { *size = (w.len() + 1) as u32; }
    if buf.is_null() || cap < w.len() + 1 { return FALSE; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    TRUE
}
extern "win64" fn k32_get_computer_name_ex_a(_fmt: i32, buf: LPSTR, size: *mut u32) -> BOOL {
    let n = "windulator";
    if size.is_null() { return FALSE; }
    let cap = unsafe { *size } as usize;
    unsafe { *size = (n.len() + 1) as u32; }
    if buf.is_null() || cap < n.len() + 1 { return FALSE; }
    unsafe { core::ptr::copy_nonoverlapping(n.as_ptr(), buf, n.len()); *buf.add(n.len()) = 0; }
    TRUE
}
extern "win64" fn k32_find_first_file_ex_w(name: LPCWSTR, _info: i32, data: *mut u8, _search_op: i32, _filter: *mut c_void, _flags: u32) -> HANDLE {
    // FindFirstFileExW shares FindFirstFileW's failure contract: INVALID_HANDLE_VALUE.
    extern "C" { fn __windulator_find_first_file_w(name: *const u16, data: *mut u8) -> *mut c_void; }
    unsafe { __windulator_find_first_file_w(name, data) }
}
extern "win64" fn k32_find_first_file_ex_a(name: LPCSTR, info: i32, data: *mut u8, search_op: i32, filter: *mut c_void, flags: u32) -> HANDLE {
    let s = if name.is_null() { return (-1isize) as HANDLE; } else { unsafe { cstr(name) } };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    k32_find_first_file_ex_w(w.as_ptr(), info, data, search_op, filter, flags)
}
extern "win64" fn k32_get_module_handle_ex_w(flags: u32, name: LPCWSTR, out: *mut u64) -> BOOL {
    if out.is_null() { return FALSE; }
    if flags & 4 != 0 /* FROM_ADDRESS */ {
        if let Some(m) = crate::dllmgr::find_module_by_addr(name as u64) { unsafe { *out = m.base; } return TRUE; }
        unsafe { *out = 0; }
        return FALSE;
    }
    let n = if name.is_null() { String::new() } else { unsafe { wstr(name) } };
    let lower = n.to_ascii_lowercase();
    let base = if lower.is_empty() {
        crate::dllmgr::main_base()
    } else {
        // Match by exact module name, "<name>.dll", basename, or full path.
        let base_name = lower.rsplit(['\\', '/']).next().unwrap_or(&lower).to_string();
        let mut found = crate::dllmgr::find_module(&lower).map(|m| m.base)
            .or_else(|| crate::dllmgr::find_module(&format!("{lower}.dll")).map(|m| m.base))
            .or_else(|| crate::dllmgr::find_module(&base_name).map(|m| m.base))
            .or_else(|| crate::dllmgr::find_module(&format!("{base_name}.dll")).map(|m| m.base));
        if found.is_none() {
            // Try to load it (LoadLibraryExW then GetModuleHandleExW PIN is the
            // common CoreCLR pattern).
            let cand = n.replace('\\', "/");
            let host = if std::path::Path::new(&cand).is_file() { Some(cand.clone()) }
                else if std::path::Path::new(&format!("/{cand}")).is_file() { Some(format!("/{cand}")) }
                else { None };
            if let Some(hp) = host {
                if let Some(m) = crate::dllmgr::load_library(&hp) { found = Some(m.base); }
            }
        }
        found.unwrap_or(0)
    };
    unsafe { *out = base; }
    if base != 0 { TRUE } else { FALSE }
}
extern "win64" fn k32_get_final_path_name_by_handle_w(h: HANDLE, buf: LPWSTR, size: DWORD, _flags: DWORD) -> DWORD {
    if buf.is_null() || size == 0 { crate::set_last_error_win(87); return 0; }
    extern "C" { fn __windulator_file_final_path_w(h: *mut c_void, buf: *mut u16, size: u32) -> u32; }
    let n = unsafe { __windulator_file_final_path_w(h, buf, size) };
    if n == 0 { crate::set_last_error_win(6); }
    n
}
extern "win64" fn k32_get_final_path_name_by_handle_a(h: HANDLE, buf: LPSTR, size: DWORD, flags: DWORD) -> DWORD {
    if buf.is_null() || size == 0 { crate::set_last_error_win(87); return 0; }
    let mut w = vec![0u16; (size as usize).min(32768)];
    let n = k32_get_final_path_name_by_handle_w(h, w.as_mut_ptr(), w.len() as DWORD, flags);
    if n == 0 { return 0; }
    let s: String = String::from_utf16_lossy(&w[..(n as usize).min(w.len())].iter().take_while(|&&c| c != 0).copied().collect::<Vec<u16>>());
    let b = s.as_bytes();
    let cp = (size as usize - 1).min(b.len());
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, cp); *(buf as *mut u8).add(cp) = 0; }
    cp as DWORD
}
extern "win64" fn k32_write_file_ex(h: HANDLE, buf: *const c_void, n: DWORD, _ov: *mut c_void, _cb: usize) -> BOOL {
    // Use WriteFile from kernel32 via the resolved export table (avoid crate cycle).
    extern "C" { fn __windulator_write_file(h: *mut c_void, buf: *const c_void, n: u32, w: *mut u32, ov: *mut c_void) -> i32; }
    let mut w = 0u32;
    unsafe { __windulator_write_file(h, buf, n, &mut w as *mut u32, core::ptr::null_mut()) }
}
extern "win64" fn k32_read_file_ex(h: HANDLE, buf: *mut c_void, n: DWORD, _ov: *mut c_void, _cb: usize) -> BOOL {
    extern "C" { fn __windulator_read_file(h: *mut c_void, buf: *mut c_void, n: u32, r: *mut u32, ov: *mut c_void) -> i32; }
    let mut r = 0u32;
    unsafe { __windulator_read_file(h, buf, n, &mut r as *mut u32, core::ptr::null_mut()) }
}
extern "win64" fn k32_set_file_information_by_handle(h: HANDLE, cls: i32, info: *mut c_void, len: DWORD) -> BOOL {
    if info.is_null() { set_last_error_win(87); return FALSE; }
    extern "win64" {
        fn __windulator_delete_on_close(h: *mut c_void) -> i32;
        fn __windulator_seek_file(h: *mut c_void, off: i64) -> i32;
        fn __windulator_truncate_file(h: *mut c_void, size: i64) -> i32;
    }
    match cls {
        4 => { // FileDispositionInfo: BOOLEAN DeleteFile
            let del = unsafe { *(info as *const u8) } != 0;
            if !del { return TRUE; }
            if unsafe { __windulator_delete_on_close(h as *mut c_void) } != 0 { return TRUE; }
            set_last_error_win(6); FALSE
        }
        14 => { // FilePositionInfo: LARGE_INTEGER CurrentByteOffset
            if len < 8 { set_last_error_win(87); return FALSE; }
            let off = unsafe { *(info as *const i64) };
            if unsafe { __windulator_seek_file(h as *mut c_void, off) } != 0 { TRUE } else { set_last_error_win(6); FALSE }
        }
        6 | 21 => { // FileEndOfFileInfo: LARGE_INTEGER EndOfFile
            if len < 8 { set_last_error_win(87); return FALSE; }
            let size = unsafe { *(info as *const i64) };
            if unsafe { __windulator_truncate_file(h as *mut c_void, size) } != 0 { TRUE } else { set_last_error_win(6); FALSE }
        }
        _ => TRUE,
    }
}
extern "win64" fn k32_create_named_pipe_w(_name: LPCWSTR, _open: DWORD, _pmode: DWORD, _max: DWORD, _out: DWORD, _in: DWORD, _timeout: DWORD, _sa: *mut c_void) -> HANDLE { 0x7000 as HANDLE }
extern "win64" fn k32_initialize_proc_thread_attribute_list(_list: *mut c_void, _count: u32, _flags: u32, size: *mut usize) -> BOOL {
    if !size.is_null() { unsafe { *size = 0x40 + 0x30 * _count as usize; } }
    TRUE
}
extern "win64" fn k32_update_proc_thread_attribute(_list: *mut c_void, _flags: u32, _attr: usize, _val: *mut c_void, _size: usize, _prev: *mut c_void, _retsize: *mut usize) -> BOOL { TRUE }
extern "win64" fn k32_delete_proc_thread_attribute_list(_list: *mut c_void) {}
// ---- WaitOnAddress / WakeByAddress* ----------------------------------------
// Global mutex + condvar keyed by (address,size); a generation counter per
// key closes the compare-vs-wake race (waker bumps gen under the lock; waiter
// compares under the same lock before sleeping).
type WaitAddrKey = (usize, usize);
static WAIT_ADDR: std::sync::OnceLock<(std::sync::Mutex<std::collections::HashMap<WaitAddrKey, u64>>, std::sync::Condvar)> = std::sync::OnceLock::new();
fn wait_addr_hub() -> &'static (std::sync::Mutex<std::collections::HashMap<WaitAddrKey, u64>>, std::sync::Condvar) {
    WAIT_ADDR.get_or_init(|| (std::sync::Mutex::new(std::collections::HashMap::new()), std::sync::Condvar::new()))
}
unsafe fn load_addr(addr: *const u8, size: usize) -> u64 {
    match size {
        1 => *(addr as *const u8) as u64,
        2 => *(addr as *const u16) as u64,
        4 => *(addr as *const u32) as u64,
        8 => *(addr as *const u64),
        _ => 0,
    }
}
extern "win64" fn k32_wait_on_address(addr: *mut c_void, val: *mut c_void, size: usize, timeout: u32) -> BOOL {
    if addr.is_null() || val.is_null() || !(size == 1 || size == 2 || size == 4 || size == 8) {
        crate::set_last_error_win(87);
        return FALSE;
    }
    let key: WaitAddrKey = (addr as usize, size);
    let hub = wait_addr_hub();
    let mut g = hub.0.lock().unwrap();
    let cur = unsafe { load_addr(addr as *const u8, size) };
    let cmp = unsafe { load_addr(val as *const u8, size) };
    if cur != cmp {
        // Value differs: Windows returns FALSE with ERROR_NOT_EQUAL? (actually
        // returns FALSE and GetLastError == ERROR_NOT_EQUAL? no: it returns
        // FALSE with ERROR_TIMEOUT? Windows docs: FALSE with ERROR_NOT_EQUAL).
        crate::set_last_error_win(87); // ERROR_INVALID_PARAMETER not right; use 0xA2 (ERROR_NOT_EQUAL? 0xAA)
        return FALSE;
    }
    if timeout == 0 {
        crate::set_last_error_win(1460); // WAIT_TIMEOUT
        return FALSE;
    }
    let gen0 = *g.get(&key).unwrap_or(&0);
    let deadline = if timeout == 0xffff_ffff { None } else { Some(windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(timeout as u64)) };
    loop {
        let cur_gen = *g.get(&key).unwrap_or(&0);
        if cur_gen != gen0 { return TRUE; }
        match deadline {
            None => { g = hub.1.wait(g).unwrap(); }
            Some(d) => {
                let now = windulator_sys::time::Instant::now();
                if now >= d { crate::set_last_error_win(1460); return FALSE; }
                let (ng, res) = hub.1.wait_timeout(g, d - now).unwrap();
                g = ng;
                if res.timed_out() && *g.get(&key).unwrap_or(&0) == gen0 {
                    crate::set_last_error_win(1460);
                    return FALSE;
                }
            }
        }
    }
}
fn wake_by_address(addr: *mut c_void, all: bool) {
    if addr.is_null() { return; }
    let hub = wait_addr_hub();
    let mut g = hub.0.lock().unwrap();
    // Bump the generation for every size recorded for this address so waiters
    // of any width observe the wake.
    let keys: Vec<WaitAddrKey> = g.keys().copied().filter(|(a, _)| *a == addr as usize).collect();
    if keys.is_empty() {
        for sz in [1usize, 2, 4, 8] { *g.entry((addr as usize, sz)).or_insert(0) += 1; }
    } else {
        for k in keys { *g.entry(k).or_insert(0) += 1; }
    }
    if all { hub.1.notify_all(); } else { hub.1.notify_one(); }
}
extern "win64" fn k32_wake_by_address_all(addr: *mut c_void) { wake_by_address(addr, true); }
extern "win64" fn k32_wake_by_address_single(addr: *mut c_void) { wake_by_address(addr, false); }
extern "win64" fn k32_process_prng(buf: *mut u8, len: usize) -> BOOL {
    if buf.is_null() { return FALSE; }
    if let Ok(mut f) = windulator_sys::HostFile::open("/dev/urandom") {
        use std::io::Read;
        if f.read_exact(unsafe { core::slice::from_raw_parts_mut(buf, len) }).is_ok() { return TRUE; }
    }
    for i in 0..len { unsafe { *buf.add(i) = (i as u8).wrapping_mul(37).wrapping_add(11); } }
    TRUE
}
extern "win64" fn k32_get_user_profile_directory_w(_tok: usize, buf: LPWSTR, size: *mut u32) -> BOOL {
    let n = "C:\\Users\\user";
    let w: Vec<u16> = n.encode_utf16().collect();
    if size.is_null() { return FALSE; }
    let cap = unsafe { *size } as usize;
    unsafe { *size = (w.len() + 1) as u32; }
    if buf.is_null() || cap < w.len() + 1 { return FALSE; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    TRUE
}

extern "win64" fn k32_get_windows_directory_w(buf: LPWSTR, size: UINT) -> UINT {
    let w: Vec<u16> = "C:\\Windows".encode_utf16().collect();
    if buf.is_null() || size as usize <= w.len() { return (w.len() + 1) as UINT; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    w.len() as UINT
}
extern "win64" fn k32_get_drive_type_w(_root: LPCWSTR) -> UINT { 3 /* DRIVE_FIXED */ }
extern "win64" fn k32_global_lock(h: u64) -> u64 { h }
extern "win64" fn k32_global_unlock(_h: u64) -> BOOL { TRUE }
extern "win64" fn k32_find_first_change_notification_w(_path: LPCWSTR, _watch: BOOL, _filter: DWORD) -> HANDLE { 0x9999 as HANDLE }
extern "win64" fn k32_find_close_change_notification(_h: HANDLE) -> BOOL { TRUE }
extern "win64" fn k32_unhandled_exception_filter(_ep: *mut c_void) -> i32 { 0 /* EXCEPTION_CONTINUE_SEARCH */ }
extern "win64" fn k32_add_vectored_continue_handler(_h: *mut c_void, _first: u32) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn k32_remove_vectored_continue_handler(_h: *mut c_void) -> u32 { 0 }

extern "win64" fn k32_lstrlen_w(s: LPCWSTR) -> i32 {
    if s.is_null() { return 0; }
    let mut n = 0i32;
    unsafe { while *s.add(n as usize) != 0 { n += 1; } }
    n
}
extern "win64" fn k32_global_size(h: u64) -> usize {
    // HGLOBAL memory is allocated with the same 16-byte header as HeapAlloc
    // (size stored just before the returned pointer).
    if h == 0 { return 0; }
    unsafe { core::ptr::read_unaligned((h as *const u8).sub(16) as *const usize) }
}
extern "win64" fn k32_get_user_default_lang_id() -> u16 { 0x0409 }
// ---- P7: product info / discard virtual memory (final subprocess stubs) -----
/// GetProductInfo(dwOSMajorVersion, dwOSMinorVersion, dwSpMajorVersion,
/// dwSpMinorVersion, pdwReturnedProductType): return the edition code the host
/// OS maps to (PRODUCT_PROFESSIONAL = 0x30, matching a Windows 11 desktop).
extern "win64" fn k32_get_product_info(_major: u32, _minor: u32, _sp_major: u32, _sp_minor: u32, out: *mut u32) -> BOOL {
    if out.is_null() { set_last_error_win(87); return FALSE; }
    unsafe { *out = 0x30; }
    TRUE
}
/// DiscardVirtualMemory(base, size): release the pages *but keep the address
/// range reserved* (Windows semantics: pages become demand-zero on next
/// touch).  We madvise(MADV_DONTNEED) and return ERROR_SUCCESS (0).
extern "win64" fn k32_discard_virtual_memory(addr: *mut u8, size: usize) -> u32 {
    if addr.is_null() || size == 0 { return 87; }
    // Query the mapping granularity: DiscardVirtualMemory requires a base that
    // is allocation-granularity aligned; silently round down to a page.
    let page = 0x1000usize;
    let start = (addr as usize) & !(page - 1);
    let end = ((addr as usize) + size + page - 1) & !(page - 1);
    // madvise(addr, len, MADV_DONTNEED=4) via the host libc exposed through
    // windulator_sys::libc.
    unsafe { madvise(start as *mut u8, end - start, 4); }
    0
}
// ---- P7: power / notification / geography / mitigation / misc APIs ----------
// Previously these were auto-stubs: they returned 0 (success) or FALSE without
// writing their output structures, so the Edge browser subprocess consumed
// uninitialized memory (observed right before the msedge.dll +0x7dd206 crash).

/// SYSTEM_POWER_STATUS (12 bytes): ACLineStatus, BatteryFlag, BatteryLifePercent,
/// SystemStatusFlag, BatteryLifeTime, BatteryFullLifeTime.
#[repr(C)]
struct SystemPowerStatus { ac_line: u8, battery_flag: u8, battery_life_percent: u8, system_status_flag: u8, battery_life_time: u32, battery_full_life_time: u32 }
extern "win64" fn k32_get_system_power_status(out: *mut SystemPowerStatus) -> BOOL {
    if out.is_null() { set_last_error_win(87); return FALSE; }
    // Always on AC, 100% battery (desktop semantics).
    unsafe { *out = SystemPowerStatus { ac_line: 1, battery_flag: 128 /* BATTERY_FLAG_NO_BATTERY */, battery_life_percent: 255 /* unknown */, system_status_flag: 0, battery_life_time: 0xffff_ffff, battery_full_life_time: 0xffff_ffff }; }
    TRUE
}
/// GetProcessMitigationPolicy(hProcess, MitigationPolicy, lpBuffer, dwLength):
/// fills the output with "off / not configured" defaults for the common
/// policies (ProcessDEP=0, ProcessASLR=1, ProcessControlFlowGuard=2,
/// ProcessSignature=6, ProcessExtensionPointDisable=7, ProcessFontDisable=8,
/// ProcessImageLoad=9, ProcessDynamicCode=4, ProcessStrictHandleCheck=3).
extern "win64" fn k32_get_process_mitigation_policy(_p: HANDLE, policy: u32, buf: *mut u8, len: u32) -> BOOL {
    if buf.is_null() { set_last_error_win(87); return FALSE; }
    unsafe {
        match policy {
            0 => { // PROCESS_MITIGATION_DEP_POLICY (8 bytes): flags (Enable) + Permanent
                if len < 8 { set_last_error_win(122); return FALSE; }
                core::ptr::write_bytes(buf, 0, 8);
                *(buf as *mut u32) = 1; // DEP enabled
            }
            1 => { // PROCESS_MITIGATION_ASLR_POLICY (4 bytes): flags (EnableBottomUpRandomization|EnableForceRelocateImages|EnableHighEntropy)
                if len < 4 { set_last_error_win(122); return FALSE; }
                core::ptr::write_bytes(buf, 0, 4);
                *(buf as *mut u32) = 0b111; // enabled
            }
            2 => { // PROCESS_MITIGATION_CONTROL_FLOW_GUARD_POLICY (4 bytes)
                if len < 4 { set_last_error_win(122); return FALSE; }
                core::ptr::write_bytes(buf, 0, 4);
            }
            4 => { // PROCESS_MITIGATION_DYNAMIC_CODE_POLICY (4 bytes)
                if len < 4 { set_last_error_win(122); return FALSE; }
                core::ptr::write_bytes(buf, 0, 4);
            }
            6 => { // PROCESS_MITIGATION_SIGNATURE_POLICY (4 bytes)
                if len < 4 { set_last_error_win(122); return FALSE; }
                core::ptr::write_bytes(buf, 0, 4);
            }
            8 => { // PROCESS_MITIGATION_FONT_DISABLE_POLICY (4 bytes)
                if len < 4 { set_last_error_win(122); return FALSE; }
                core::ptr::write_bytes(buf, 0, 4);
            }
            _ => { core::ptr::write_bytes(buf, 0, len as usize); }
        }
    }
    TRUE
}
extern "win64" fn k32_set_process_mitigation_policy(_policy: u32, _buf: *const u8, _len: u32) -> BOOL { TRUE }
/// RegisterPowerSettingNotification(hRecipient, PowerSettingGuid, Flags):
/// notifications are not delivered, but a valid pseudo-handle is returned.
pub(crate) extern "win64" fn k32_register_power_setting_notification(_h: HANDLE, _guid: *const u8, _flags: u32) -> HANDLE {
    let id = NOTIFY_HANDLE_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    id as HANDLE
}
static NOTIFY_HANDLE_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7000_4100);
pub(crate) extern "win64" fn k32_register_suspend_resume_notification(_h: HANDLE, _flags: u32) -> HANDLE {
    let id = NOTIFY_HANDLE_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    id as HANDLE
}
pub(crate) extern "win64" fn k32_unregister_power_setting_notification(_h: HANDLE) -> BOOL { TRUE }
pub(crate) extern "win64" fn k32_unregister_suspend_resume_notification(_h: HANDLE) -> BOOL { TRUE }
/// advapi32!RegisterTraceGuidsW(requestAddress, requestContext, controlGuid,
/// guidCount, traceGuidReg, mofImagePath, mofResourceName, registrationHandle):
/// no ETW provider; write a pseudo-registration handle and return success.
extern "win64" fn adv_unregister_trace_guids(_handle: usize) {}
extern "win64" fn adv_register_trace_guids_w(_req: usize, _ctx: *mut c_void, _ctrl: *const u8, _count: u32, _regs: *mut c_void, _mof: LPCWSTR, _res: LPCWSTR, handle: *mut usize) -> u32 {
    if !handle.is_null() { unsafe { *handle = NOTIFY_HANDLE_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst); } }
    // ERROR_SUCCESS (0) means the provider was registered.
    0
}
/// userenv!RegisterGPNotification(hEvent, bMachine)
extern "win64" fn userenv_register_gp_notification(_ev: HANDLE, _machine: BOOL) -> BOOL { TRUE }
extern "win64" fn userenv_unregister_gp_notification(_ev: HANDLE) -> BOOL { TRUE }
/// kernel32!GetUserGeoID(GeoClass): return a fixed country/region (US = 244).
extern "win64" fn k32_get_user_geo_id(_geo_class: i32) -> i32 { 244 }
/// kernel32!GetGeoInfoW(GeoID, Type, GeoData, cchData, LangId): write the
/// requested geo string (US) into the caller buffer.
extern "win64" fn k32_get_geo_info_w(_geo_id: i32, typ: i32, data: *mut u16, cch: i32, _lang: u16) -> i32 {
    if data.is_null() || cch <= 0 { set_last_error_win(87); return 0; }
    // GEO_ISO2=4 -> "US", GEO_NAME=2 -> "United States", others -> "US".
    let s: &str = match typ { 4 => "US", 2 => "United States", 6 => "USA", _ => "US" };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let n = w.len().min(cch as usize);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), data, n); }
    if w.len() > cch as usize { set_last_error_win(122); }
    w.len() as i32
}
extern "win64" fn k32_prefetch_virtual_memory(_p: HANDLE, _addr: *mut c_void, _ranges: *mut c_void, _cnt: usize) -> BOOL { TRUE }
extern "win64" fn k32_heap_set_information(_heap: HANDLE, _cls: i32, _info: *mut c_void, _len: usize) -> BOOL { TRUE }
extern "win64" fn k32_set_thread_information(_t: HANDLE, _cls: i32, _info: *mut c_void, _len: u32) -> BOOL { TRUE }
extern "win64" fn k32_set_process_shutdown_parameters(_prio: u32, _flags: u32) -> BOOL { TRUE }
extern "win64" fn k32_wer_register_custom_metadata(_key: LPCWSTR, _val: LPCWSTR) -> i32 { 0 /* S_OK */ }
extern "win64" fn k32_createdump_placeholder() {}
/// user32!FindWindowExW(hwndParent, hwndChildAfter, lpszClass, lpszWindow):
/// no such window.
pub(crate) extern "win64" fn u32_find_window_ex_w(_parent: HANDLE, _after: HANDLE, _cls: LPCWSTR, _win: LPCWSTR) -> HANDLE { core::ptr::null_mut() }
extern "win64" fn k32_get_system_default_lang_id() -> u16 { 0x0409 }
extern "win64" fn k32_set_priority_class(_proc: HANDLE, _class: u32) -> BOOL { TRUE }
extern "win64" fn k32_get_priority_class(_proc: HANDLE) -> u32 { 0x20 /* NORMAL_PRIORITY_CLASS */ }
extern "win64" fn k32_copy_file_ex_w(src: LPCWSTR, dst: LPCWSTR, _p: *mut c_void, _cancel: *mut c_void, _cb: *mut c_void, _flags: u32) -> BOOL {
    let s = unsafe { wstr(src) }; let d = unsafe { wstr(dst) };
    let hs = windulator_desktop::host_path(&s); let hd = windulator_desktop::host_path(&d);
    let (hs, hd) = if std::path::Path::new(&hs).exists() { (hs, hd) } else { (s.replace('\\', "/"), d.replace('\\', "/")) };
    match windulator_sys::fs::copy(&hs, &hd) { Ok(_) => TRUE, Err(_) => FALSE }
}
extern "win64" fn k32_expand_environment_strings_w(src: LPCWSTR, dst: LPWSTR, size: DWORD) -> DWORD {
    let s = unsafe { wstr(src) };
    // Expand %VAR% references from the host environment.
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(j) = after.find('%') {
            let name = &after[..j];
            if let Ok(v) = std::env::var(name) { out.push_str(&v); } else { out.push('%'); out.push_str(name); out.push('%'); }
            rest = &after[j + 1..];
        } else { out.push('%'); rest = after; }
    }
    out.push_str(rest);
    let w: Vec<u16> = out.encode_utf16().collect();
    if dst.is_null() || size == 0 { return (w.len() + 1) as DWORD; }
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, n); *dst.add(n) = 0; }
    (n + 1) as DWORD
}
extern "win64" fn k32_find_next_change_notification(_h: HANDLE) -> BOOL { FALSE }
extern "win64" fn k32_get_compressed_file_size_w(path: LPCWSTR, hi: *mut DWORD) -> DWORD {
    let s = unsafe { wstr(path) };
    let hs = windulator_desktop::host_path(&s);
    let hs = if std::path::Path::new(&hs).exists() { hs } else { s.replace('\\', "/") };
    match windulator_sys::fs::metadata(&hs) {
        Ok(m) => { let sz = m.len(); if !hi.is_null() { unsafe { *hi = (sz >> 32) as DWORD; } } (sz & 0xffff_ffff) as DWORD }
        Err(_) => 0xffff_ffff,
    }
}

extern "win64" fn k32_peek_console_input_a(_h: HANDLE, _rec: *mut u8, _len: DWORD, read: *mut DWORD) -> BOOL {
    if !read.is_null() { unsafe { *read = 0; } }
    TRUE
}
extern "win64" fn k32_get_volume_path_names_for_volume_name_w(_name: LPCWSTR, path: LPWSTR, len: DWORD, used: *mut DWORD) -> BOOL {
    if path.is_null() || len < 4 { return FALSE; }
    let b: [u16; 4] = [b'C' as u16, b':' as u16, b'\\' as u16, 0];
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), path, 4); }
    if !used.is_null() { unsafe { *used = 4; } }
    TRUE
}

extern "win64" fn k32_remove_directory_w(path: LPCWSTR) -> BOOL {
    if path.is_null() { crate::set_last_error_win(87); return FALSE; }
    let p = win_to_host_path(&unsafe { wstr(path) });
    match windulator_sys::fs::remove_dir(&p) {
        Ok(_) => TRUE,
        Err(e) => {
            // Windows RemoveDirectoryW on a file fails with ERROR_DIRECTORY (267).
            let code = if windulator_sys::fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false) { 267 }
                else if e.kind() == std::io::ErrorKind::NotFound { 2 }
                else if e.kind() == std::io::ErrorKind::DirectoryNotEmpty { 145 }
                else { 3 };
            crate::set_last_error_win(code);
            FALSE
        }
    }
}
extern "win64" fn k32_open_file_mapping_w(_access: u32, _inh: BOOL, _name: LPCWSTR) -> HANDLE { core::ptr::null_mut() }
extern "win64" fn k32_open_event_w(_access: u32, _inh: BOOL, name: LPCWSTR) -> HANDLE {
    extern "C" { fn __windulator_open_event_w(name: *const u16) -> *mut c_void; }
    unsafe { __windulator_open_event_w(name) }
}
extern "win64" fn k32_move_file_with_progress_w(a: LPCWSTR, b: LPCWSTR, _pr: *mut c_void, _p1: *mut c_void, _flags: u32) -> BOOL {
    let sa = unsafe { wstr(a) }; let sb = unsafe { wstr(b) };
    if windulator_sys::fs::rename(sa, sb).is_ok() { TRUE } else { FALSE }
}
extern "win64" fn k32_global_memory_status_ex(m: *mut u8) -> BOOL {
    // MEMORYSTATUSEX: dwLength, dwMemoryLoad, ullTotalPhys, ullAvailPhys,
    // ullTotalPageFile, ullAvailPageFile, ullTotalVirtual, ullAvailVirtual,
    // ullAvailExtendedVirtual.
    if !m.is_null() {
        unsafe {
            for i in 0..64 { *m.add(i) = 0; }
            *(m as *mut u32) = 64;
            *(m.add(4) as *mut u32) = 25;
            *(m.add(8) as *mut u64) = 8u64 << 30;
            *(m.add(16) as *mut u64) = 6u64 << 30;
            *(m.add(24) as *mut u64) = 16u64 << 30;
            *(m.add(32) as *mut u64) = 12u64 << 30;
            *(m.add(40) as *mut u64) = 0x7fff_0000_0000;
            *(m.add(48) as *mut u64) = 0x7000_0000_0000;
        }
    }
    TRUE
}
fn now_filetime() -> u64 {
    let d = windulator_sys::time::SystemTime::now().duration_since(windulator_sys::time::UNIX_EPOCH).unwrap_or_default();
    ((d.as_secs() + 11644473600) * 10_000_000).wrapping_add(d.subsec_nanos() as u64 / 100)
}
extern "win64" fn k32_get_process_times(_p: HANDLE, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> BOOL {
    let ft = now_filetime();
    if !c.is_null() { unsafe { *c = ft; } }
    if !e.is_null() { unsafe { *e = ft; } }
    if !k.is_null() { unsafe { *k = 0; } }
    if !u.is_null() { unsafe { *u = 0; } }
    TRUE
}
extern "win64" fn k32_get_thread_times(_h: HANDLE, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> BOOL {
    let ft = now_filetime();
    if !c.is_null() { unsafe { *c = ft; } }
    if !e.is_null() { unsafe { *e = ft; } }
    if !k.is_null() { unsafe { *k = 0; } }
    if !u.is_null() { unsafe { *u = 0; } }
    TRUE
}
extern "win64" fn k32_get_large_page_minimum() -> usize { 0 }
extern "win64" fn k32_get_file_information_by_handle(h: HANDLE, info: *mut u8) -> BOOL {
    if info.is_null() { return FALSE; }
    // BY_HANDLE_FILE_INFORMATION (52 bytes): dwFileAttributes@0, ftCreationTime@4,
    // ftLastAccessTime@12, ftLastWriteTime@20, dwVolumeSerialNumber@28,
    // nFileSizeHigh@32, nFileSizeLow@36, nNumberOfLinks@40, nFileIndexHigh@44,
    // nFileIndexLow@48.
    extern "C" { fn __windulator_handle_fstat(h: *mut c_void, attrs: *mut u32, size: *mut u64, ino: *mut u64, dev: *mut u64, atime: *mut i64, mtime: *mut i64, ctime: *mut i64) -> i32; }
    let (mut attrs, mut size, mut ino, mut dev, mut at, mut mt, mut ct) = (0x80u32, 0u64, 0u64, 0u64, 0i64, 0i64, 0i64);
    if unsafe { __windulator_handle_fstat(h, &mut attrs, &mut size, &mut ino, &mut dev, &mut at, &mut mt, &mut ct) } != 0 {
        return FALSE;
    }
    unsafe {
        for i in 0..52 { *info.add(i) = 0; }
        *(info as *mut u32) = attrs;
        let ft = |secs: i64| ((secs + 11644473600) as u64).wrapping_mul(10_000_000);
        *(info.add(4) as *mut u64) = ft(ct);
        *(info.add(12) as *mut u64) = ft(at);
        *(info.add(20) as *mut u64) = ft(mt);
        *(info.add(28) as *mut u32) = (dev as u32) ^ 0x5749_4e44;
        *(info.add(32) as *mut u32) = (size >> 32) as u32;
        *(info.add(36) as *mut u32) = size as u32;
        *(info.add(40) as *mut u32) = 1;
        *(info.add(44) as *mut u32) = (ino >> 32) as u32;
        *(info.add(48) as *mut u32) = ino as u32;
    }
    TRUE
}
extern "win64" fn k32_get_disk_free_space_w(_root: LPCWSTR, spc: *mut u32, bps: *mut u32, free: *mut u32, total: *mut u32) -> BOOL {
    for p in [spc, bps, free, total] { if !p.is_null() { unsafe { *p = 1000; } } }
    TRUE
}


// ---- oleaut32 (phase 4): BSTR/VARIANT basics --------------------------------
fn bstr_alloc_from_wide(p: *const u16, len: usize) -> *mut u8 {
    let bytes = len * 2;
    unsafe {
        let base = crate::seh_bridge::crt_malloc(bytes + 8) as *mut u8;
        if base.is_null() { return core::ptr::null_mut(); }
        core::ptr::write_bytes(base, 0, bytes + 8);
        *(base as *mut u32) = bytes as u32;
        if !p.is_null() {
            for i in 0..len {
                let c = *p.add(i);
                core::ptr::copy_nonoverlapping(c.to_le_bytes().as_ptr(), base.add(4 + i * 2), 2);
            }
        }
        base.add(4)
    }
}
extern "win64" fn ole_sys_alloc_string(psz: *const u16) -> *mut u8 {
    let mut n = 0usize; if !psz.is_null() { unsafe { while *psz.add(n) != 0 { n += 1; } } }
    bstr_alloc_from_wide(psz, n)
}
extern "win64" fn ole_sys_alloc_string_len(psz: *const u16, len: u32) -> *mut u8 {
    // SysAllocStringLen(NULL, len) allocates an uninitialised (zeroed here)
    // BSTR of `len` wide chars + terminating NUL.
    bstr_alloc_from_wide(psz, len as usize)
}
extern "win64" fn ole_sys_free_string(bstr: *mut u8) {
    if bstr.is_null() { return; }
    unsafe { crate::seh_bridge::crt_free(bstr.sub(4)); }
}
extern "win64" fn ole_sys_string_len(bstr: *const u8) -> u32 {
    if bstr.is_null() { return 0; }
    unsafe { let base = bstr.sub(4); u32::from_le_bytes([*base, *base.add(1), *base.add(2), *base.add(3)]) / 2 }
}
extern "win64" fn ole_sys_alloc_string_byte_len(psz: *const u8, len: u32) -> *mut u8 {
    let bytes = len as usize;
    unsafe {
        let base = crate::seh_bridge::crt_malloc(bytes + 8) as *mut u8;
        if base.is_null() { return core::ptr::null_mut(); }
        core::ptr::write_bytes(base, 0, bytes + 8);
        *(base as *mut u32) = bytes as u32;
        if !psz.is_null() && bytes > 0 {
            core::ptr::copy_nonoverlapping(psz, base.add(4), bytes);
        }
        base.add(4)
    }
}
extern "win64" fn ole_sys_string_byte_len(bstr: *const u8) -> u32 {
    if bstr.is_null() { return 0; }
    unsafe { let base = bstr.sub(4); u32::from_le_bytes([*base, *base.add(1), *base.add(2), *base.add(3)]) }
}
extern "win64" fn ole_variant_init(pv: *mut u8) { if !pv.is_null() { unsafe { core::ptr::write_bytes(pv, 0, 24); } } }
extern "win64" fn ole_variant_clear(pv: *mut u8) -> i32 { ole_variant_init(pv); 0 }
extern "win64" fn ole_variant_copy(dst: *mut u8, src: *const u8) -> i32 {
    if dst.is_null() || src.is_null() { return -2147024809; }
    unsafe { core::ptr::copy_nonoverlapping(src, dst, 24); }
    0
}
extern "win64" fn ole_get_active_object(_riid: *const u8, _reserved: *mut c_void, out: *mut *mut c_void) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    0x8004_01e3u32 as i32 // MK_E_UNAVAILABLE
}
extern "win64" fn ole_set_error_info(_hr: i32, _pe: *mut c_void) -> i32 { 0 }
extern "win64" fn ole_get_error_info(_hr: i32, out: *mut *mut c_void) -> i32 {
    // No IErrorInfo is stored; Windows returns S_FALSE (1) and sets *out=NULL.
    // Returning S_OK with a NULL out pointer makes callers treat NULL as a
    // valid object and crash.
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    1 // S_FALSE
}
extern "win64" fn ole_sys_realloc_string(_pb: *mut *mut u8, _psz: *const u16) -> i32 { 0 }
extern "win64" fn ole_unimplemented(_a: u64, _b: u64, _c: u64, _d: u64, _e: u64, _f: u64) -> i32 { 0x8000_4005u32 as i32 }


// ---- MSVC CRT/C++ support exports & 7-Zip kernel32 breadth (phase 4/M4/M1) ----
extern "win64" fn k32_file_time_to_dos_date_time(ft: *const u64, date: *mut u16, time: *mut u16) -> BOOL {
    if ft.is_null() { return FALSE; }
    let f = unsafe { *ft };
    let secs = (f / 10_000_000) as i64 - 11644473600;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d, _) = { let z = days + 719468; let era = if z >= 0 { z } else { z - 146096 } / 146097; let doe = z - era * 146097; let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let y = yoe + era * 400; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153; let d = doy - (153 * mp + 2) / 5 + 1; let m = mp + if mp < 10 { 3 } else { -9 }; let year = y + if m <= 2 { 1 } else { 0 }; (year, m, d, (days + 4).rem_euclid(7)) };
    let ddate = (((y - 1980).max(0) as u16) << 9) | ((m as u16) << 5) | (d as u16);
    let dtime = (((rem / 3600) as u16) << 11) | ((((rem % 3600) / 60) as u16) << 5) | ((rem % 60) / 2) as u16;
    if !date.is_null() { unsafe { *date = ddate; } }
    if !time.is_null() { unsafe { *time = dtime; } }
    TRUE
}
/// DosDateTimeToFileTime(date, time, *FILETIME): inverse of
/// FileTimeToDosDateTime; writes 100ns ticks since 1601-01-01 UTC.
extern "win64" fn k32_dos_date_time_to_file_time(date: u16, time: u16, out: *mut u64) -> BOOL {
    if out.is_null() { return FALSE; }
    let (y, m, d) = (1980 + ((date >> 9) & 0x7f) as i64, ((date >> 5) & 0xf) as i64, (date & 0x1f) as i64);
    let (hh, mm, ss) = (((time >> 11) & 0x1f) as i64, ((time >> 5) & 0x3f) as i64, ((time & 0x1f) as i64) * 2);
    // days from civil (Howard Hinnant algorithm)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let secs = days * 86400 + hh * 3600 + mm * 60 + ss;
    let ft = (secs + 11644473600i64) * 10_000_000;
    unsafe { *out = ft as u64; }
    TRUE
}
/// LocalFileTimeToFileTime(local, *utc): our time zone is UTC, so the local
/// FILETIME is already UTC (identity conversion, like Wine with TZ=UTC).
extern "win64" fn k32_local_file_time_to_file_time(ft: *const u64, out: *mut u64) -> BOOL {
    if ft.is_null() || out.is_null() { return FALSE; }
    unsafe { *out = *ft; }
    TRUE
}
extern "win64" fn k32_file_time_to_local_file_time(ft: *const u64, out: *mut u64) -> BOOL {
    if ft.is_null() || out.is_null() { return FALSE; }
    unsafe { *out = *ft; } TRUE
}
extern "win64" fn k32_format_message_w(_flags: u32, _src: u64, _id: u32, _lang: u32, buf: *mut u16, size: u32, _args: *mut c_void) -> u32 {
    if buf.is_null() || size == 0 { return 0; }
    let s: Vec<u16> = "error".encode_utf16().collect();
    let n = s.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}
extern "win64" fn k32_create_hard_link_w(newp: LPCWSTR, oldp: LPCWSTR, _sa: *mut c_void) -> BOOL {
    if newp.is_null() || oldp.is_null() { crate::set_last_error_win(87); return FALSE; }
    let n = win_to_host_path(&unsafe { wstr(newp) });
    let o = win_to_host_path(&unsafe { wstr(oldp) });
    match windulator_sys::fs::hard_link(&o, &n) {
        Ok(_) => TRUE,
        Err(_) => { crate::set_last_error_win(1); FALSE }
    }
}
extern "C" { #[link_name = "k32_find_next_file_w_impl"] fn k32_find_next_file_w_impl(h: HANDLE, data: *mut u8) -> BOOL; }
extern "win64" fn k32_find_next_file_w(h: HANDLE, data: *mut u8) -> BOOL { unsafe { k32_find_next_file_w_impl(h, data) } }
extern "win64" fn k32_find_first_stream_w(_path: LPCWSTR, _cls: u32, data: *mut u8, _size: u32) -> HANDLE {
    if !data.is_null() { unsafe { for i in 0..32 { *data.add(i) = 0; } *(data as *mut u64) = 0; } }
    0xffffffffffffffffu64 as HANDLE
}
extern "win64" fn k32_find_next_stream_w(_h: HANDLE, _data: *mut u8) -> BOOL { FALSE }
extern "win64" fn k32_get_logical_drive_strings_w(buf: LPWSTR, len: u32) -> u32 {
    let s: Vec<u16> = "C:\\\0".encode_utf16().collect();
    if buf.is_null() || len == 0 { return s.len() as u32; }
    let n = s.len().min(len as usize);
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, n); }
    n as u32
}
extern "win64" fn adv_get_file_security_w(_f: LPCWSTR, _si: u32, _sd: *mut u8, _len: u32, _need: *mut u32) -> BOOL { FALSE }
extern "win64" fn adv_set_file_security_w(_f: LPCWSTR, _si: u32, _sd: *const u8) -> BOOL { TRUE }
extern "win64" fn adv_adjust_token_privileges(_t: usize, _d: BOOL, _new: *mut c_void, _len: u32, _prev: *mut c_void, _ret: *mut u32) -> BOOL { TRUE }
#[no_mangle]
#[export_name = "crt_xcpt_filter_impl"]
extern "win64" fn crt_xcpt_filter(_code: u32, _ep: *mut c_void) -> i32 { 1 }
#[no_mangle]
#[export_name = "crt_terminate_impl"]
extern "win64" fn crt_terminate() -> ! { eprintln!("terminate called"); windulator_sys::process::abort(); }
extern "win64" fn crt_type_info_dtor(_this: *mut c_void) {}
fn table(entries: Vec<(&'static str, usize)>) -> HashMap<String, u64> {
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}

static DPI_AWARE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);
extern "win64" fn shell_set_app_user_model_id_ok(_id: *const u16) -> i32 { 0 }
extern "win64" fn shcore_set_process_dpi_awareness(v: i32) -> i32 {
    let _ = v;
    DPI_AWARE.store(v, std::sync::atomic::Ordering::Relaxed);
    0 // S_OK
}
extern "win64" fn shcore_get_process_dpi_awareness(_h: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() { return 0x80070057u32 as i32; }
    unsafe { *out = DPI_AWARE.load(std::sync::atomic::Ordering::Relaxed); }
    0
}
extern "win64" fn shcore_get_scale_factor_for_monitor(_h: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() { return 0x80070057u32 as i32; }
    unsafe { *out = 100; } // 100%
    0 // S_OK
}
extern "win64" fn shcore_get_dpi_for_monitor(_h: *mut c_void, dpi_type: i32, dpi_x: *mut u32, dpi_y: *mut u32) -> i32 {
    let _ = dpi_type;
    if dpi_x.is_null() || dpi_y.is_null() { return 0x80070057u32 as i32; }
    unsafe { *dpi_x = 96; *dpi_y = 96; }
    0
}

/// P6.1: build the full DLL export table map ONCE.  GetProcAddress and the
/// import resolver used to rebuild every table on every call (thousands of
/// HashMap inserts + large allocations, which on Windows paths raced with the
/// loader and corrupted the heap — CLR 0x80131506 in MSBuild).  Build in a
/// single-threaded OnceLock and hand out references.
pub fn symbol_tables() -> &'static HashMap<String, HashMap<String, u64>> {
    static TABLES: std::sync::OnceLock<HashMap<String, HashMap<String, u64>>> = std::sync::OnceLock::new();
    TABLES.get_or_init(build_symbol_tables)
}

fn build_symbol_tables() -> HashMap<String, HashMap<String, u64>> {
    let mut dlls = HashMap::new();
    dlls.insert("ws2_32.dll".into(), table(vec![
        ("WSAStartup", wsa_startup as usize), ("WSACleanup", wsa_cleanup as usize),
        ("WSAGetLastError", wsa_get_last_error as usize), ("WSASetLastError", wsa_set_last_error as usize),
        ("WSACreateEvent", wsa_create_event as usize), ("WSACloseEvent", wsa_close_event as usize),
        ("WSAResetEvent", wsa_reset_event as usize), ("WSASetEvent", wsa_set_event as usize),
        ("WSAGetEvent", wsa_get_event as usize), ("WSAEventSelect", wsa_event_select as usize),
        ("WSAEnumNetworkEvents", wsa_enum_network_events as usize),
        ("WSAWaitForMultipleEvents", wsa_wait_for_multiple_events as usize),
        ("WSAWaitForSingleEvent", wsa_wait_for_single_event as usize),
        ("__WSAFDIsSet", wsa_fd_is_set as usize), ("WSAIoctl", wsa_ioctl as usize),
        ("socket", wsa_socket as usize), ("closesocket", wsa_closesocket as usize),
        ("connect", wsa_connect as usize), ("bind", wsa_bind as usize), ("listen", wsa_listen as usize),
        ("accept", wsa_accept as usize), ("send", wsa_send as usize), ("recv", wsa_recv as usize),
        ("sendto", wsa_sendto as usize), ("recvfrom", wsa_recvfrom as usize),
        ("select", wsa_select as usize), ("shutdown", wsa_shutdown as usize),
        ("ioctlsocket", wsa_ioctlsocket as usize),
        ("getsockopt", wsa_getsockopt as usize), ("setsockopt", wsa_setsockopt as usize),
        ("getsockname", wsa_getsockname as usize), ("getpeername", wsa_getpeername as usize),
        ("gethostname", wsa_gethostname as usize), ("getaddrinfo", wsa_getaddrinfo as usize),
        ("freeaddrinfo", wsa_freeaddrinfo as usize), ("htonl", wsa_htonl as usize),
        ("htons", wsa_htons as usize), ("ntohl", wsa_ntohl as usize), ("ntohs", wsa_ntohs as usize),
        ("inet_pton", wsa_inet_pton as usize),
        ("inet_addr", wsa_inet_addr as usize),
        ("inet_ntoa", wsa_inet_ntoa as usize),
        ("WSASocketA", wsa_wsasocket_a as usize),
        ("WSAAddressToStringA", wsa_address_to_string_a as usize),
        ("getnameinfo", wsa_getnameinfo as usize),
        ("gethostbyaddr", wsa_gethostbyaddr as usize),
    ]));
    dlls.insert("combase.dll".into(), table(vec![
        ("RoInitialize", k32_ro_initialize as usize),
        ("RoUninitialize", k32_ro_uninitialize as usize),
        ("WindowsCreateString", combase_windows_create_string as usize),
        ("WindowsCreateStringReference", combase_windows_create_string_reference as usize),
        ("WindowsDeleteString", combase_windows_delete_string as usize),
        ("WindowsGetStringRawBuffer", combase_windows_get_string_raw_buffer as usize),
        ("WindowsGetStringLength", combase_windows_get_string_length as usize),
        ("WindowsDuplicateString", combase_windows_duplicate_string as usize),
        ("WindowsCompareStringOrdinal", combase_windows_compare_string as usize),
        ("RoGetActivationFactory", combase_ro_get_activation_factory as usize),
        ("RoActivateInstance", combase_ro_activate_instance as usize),
        ("RoRegisterActivationFactories", combase_ro_register_activatable_class as usize),
    ]));
    dlls.insert("bcryptprimitives.dll".into(), table(vec![("ProcessPrng", k32_process_prng as usize)]));
    dlls.insert("userenv.dll".into(), table(vec![("GetUserProfileDirectoryW", k32_get_user_profile_directory_w as usize), ("RegisterGPNotification", userenv_register_gp_notification as usize), ("UnregisterGPNotification", userenv_unregister_gp_notification as usize)]));
    dlls.insert("bcrypt.dll".into(), table(vec![
        ("BCryptGenRandom", bcrypt_gen_random as usize),
        ("BCryptOpenAlgorithmProvider", bcrypt_open_algorithm_provider as usize),
        ("BCryptCloseAlgorithmProvider", bcrypt_close_algorithm_provider as usize),
        ("BCryptGetProperty", bcrypt_get_property as usize),
        ("BCryptCreateHash", bcrypt_create_hash as usize),
        ("BCryptHashData", bcrypt_hash_data as usize),
        ("BCryptFinishHash", bcrypt_finish_hash as usize),
        ("BCryptDestroyHash", bcrypt_destroy_hash as usize),
        ("BCryptHash", bcrypt_hash as usize),
        ("BCryptSetProperty", bcrypt_set_property as usize),
        ("BCryptGenerateSymmetricKey", bcrypt_generate_symmetric_key as usize),
        ("BCryptDestroyKey", bcrypt_destroy_key2 as usize),
        ("BCryptGenerateKeyPair", bcrypt_generate_key_pair as usize),
        ("BCryptFinalizeKeyPair", bcrypt_finalize_key_pair as usize),
        ("BCryptImportKeyPair", bcrypt_import_key_pair as usize),
        ("BCryptExportKey", bcrypt_export_key as usize),
        ("BCryptSignHash", bcrypt_sign_hash as usize),
        ("BCryptVerifySignature", bcrypt_verify_signature as usize),
        ("BCryptDeriveKeyPBKDF2", bcrypt_derive_key_pbkdf2 as usize),
        ("BCryptSecretAgreement", bcrypt_secret_agreement as usize),
        ("BCryptDeriveKey", bcrypt_derive_key_ecdh as usize),
        ("BCryptDestroySecret", bcrypt_destroy_secret as usize),
        ("BCryptEncrypt", bcrypt_encrypt as usize),
        ("BCryptDecrypt", bcrypt_decrypt as usize),
    ]));
    let mut crypt32 = table(vec![
        ("CertOpenStore", crypt_open_store as usize), ("CertCloseStore", crypt_close_store as usize),
        ("CertEnumCertificatesInStore", crypt_enum_certs as usize), ("CertFreeCertificateContext", crypt_free_cert as usize),
        ("CertGetEnhancedKeyUsage", crypt_get_eku as usize), ("CertGetIntendedKeyUsage", crypt_get_intended_key_usage as usize),
        ("CertGetNameStringA", crypt_get_name_string_a as usize),
        ("CryptBinaryToStringA", crypt_binary_to_string_a as usize),
        ("CryptBinaryToStringW", crypt_binary_to_string_a as usize),
        ("CryptStringToBinaryA", crypt_string_to_binary_a as usize),
        ("CryptStringToBinaryW", crypt_string_to_binary_a as usize),
    ]);
    for (k, v) in crypt32_modern::table() { crypt32.insert(k, v as u64); }
    for (k, v) in crypt32_modern::table2() { crypt32.insert(k, v as u64); }
    dlls.insert("crypt32.dll".into(), crypt32);
    dlls.insert("wintrust.dll".into(), table(vec![
        ("WinVerifyTrust", k32_win_verify_trust as usize),
        ("WinVerifyTrustEx", k32_win_verify_trust as usize),
    ]));
    dlls.insert("normaliz.dll".into(), table(vec![
        ("IdnToAscii", normaliz_idn_to_ascii as usize), ("IdnToUnicode", normaliz_idn_to_unicode as usize),
    ]));
    dlls.insert("iphlpapi.dll".into(), table(vec![("if_nametoindex", iphlp_if_nametoindex as usize)]));
    dlls.insert("secur32.dll".into(), table(vec![
        ("InitSecurityInterfaceA", secur_init_security_interface_a as usize),
        ("GetUserNameExA", secur_get_user_name_ex_a as usize),
        ("GetUserNameExW", secur_get_user_name_ex_w as usize),
    ]));
    let mut u32t = win32k::user32_table();
    let _ = &mut u32t;
    if !u32t.contains_key("CharUpperA") { u32t.insert("CharUpperA".into(), k32_char_upper_a as usize as u64); }
    let mut u32t = u32t;
    for (n, f) in win32k::dpi_exports() { u32t.insert(n.to_string(), f as u64); }
    for (n, f) in win32k::input_exports() { u32t.insert(n.to_string(), f as u64); }
    dlls.insert("user32.dll".into(), u32t);
    dlls.insert("gdi32.dll".into(), win32k::gdi32_table());
    dlls.insert("winhttp.dll".into(), winhttp::table());
    { let mut wi = winhttp::inet_table(); for (k, v) in winhttp::inet_table2() { wi.insert(k, v); } dlls.insert("wininet.dll".into(), wi); }
    { let mut w = dlls.get("ws2_32.dll").cloned().unwrap_or_default(); for (k, v) in winhttp::ws_ext_table() { w.insert(k, v); } dlls.insert("ws2_32.dll".into(), w); }
    { let mut d = dlls.get("dnsapi.dll").cloned().unwrap_or_default(); for (k, v) in winhttp::ws_ext_table() { if k.starts_with("Dns") { d.insert(k, v); } } dlls.insert("dnsapi.dll".into(), d); }
    dlls.insert("gdiplus.dll".into(), win32k::gdiplus_table());
    dlls.insert("dwmapi.dll".into(), win32k::dwm_table());
    dlls.insert("uxtheme.dll".into(), win32k::uxtheme_table());
    dlls.insert("comctl32.dll".into(), win32k::comctl32_table());
    dlls.insert("comdlg32.dll".into(), win32k::comdlg32_table());
    dlls.insert("msvcp140.dll".into(), msvcp::msvcp140_table());
    // P6.2: real Vulkan (vulkan-1.dll) backed by the host libvulkan.so.1.
    dlls.insert("vulkan-1.dll".into(), table(vulkan::table()));
    dlls.insert("concrt140.dll".into(), msvcp::concrt140_table());
    let mut adv = table(vec![
        ("AllocateLocallyUniqueId", adv_allocate_locally_unique_id as usize),
        ("RegOpenKeyExW", adv_reg_open_key_ex_w as usize), ("RegOpenKeyExA", adv_reg_open_key_ex_a as usize),
        ("RegCreateKeyExA", adv_reg_create_key_ex_a as usize),
        ("RegDeleteKeyA", adv_reg_delete_key_a2 as usize),
        ("RegCreateKeyExW", adv_reg_create_key_ex_w as usize),
        ("RegQueryValueExW", adv_reg_query_value_w as usize), ("RegQueryValueExA", adv_reg_query_value_ex_a as usize),
        ("RegSetValueExW", adv_reg_set_value_ex_w as usize), ("RegSetValueExA", adv_reg_set_value_ex_a as usize),
        ("RegCloseKey", adv_reg_close_key as usize),
        ("OpenProcessToken", adv_open_process_token as usize),
        ("GetTokenInformation", adv_get_token_information as usize),
        ("CreateRestrictedToken", adv_create_restricted_token as usize),
        ("CreateAppContainerProfile", adv_create_appcontainer_profile as usize),
        ("DeleteAppContainerProfile", adv_delete_appcontainer_profile as usize),
        ("DeriveAppContainerSidFromAppContainerSid", adv_derive_appcontainer_sid as usize),
        ("DeriveRestrictedAppContainerSid", adv_derive_appcontainer_sid as usize),
        ("GetAppContainerNamedObjectPath", adv_get_appcontainer_named_object_path as usize),
        ("GetAppContainerNamedObjectPathEx", adv_get_appcontainer_named_object_path as usize),
        ("GetAppContainerToken", adv_get_appcontainer_token as usize),
        ("SetTokenInformation", adv_set_token_information as usize),
        ("GetUserNameA", adv_get_user_name_a as usize),
        ("CheckTokenMembership", adv_check_token_membership as usize),
        ("ConvertStringSecurityDescriptorToSecurityDescriptorW", adv_convert_string_security_descriptor_w as usize),
        ("ConvertStringSecurityDescriptorToSecurityDescriptorA", adv_convert_string_security_descriptor_w as usize),
        ("InitializeAcl", adv_initialize_acl as usize),
        ("CreateProcessAsUserW", adv_create_process_as_user_w as usize),
        ("CreateProcessWithTokenW", adv_create_process_with_token_w as usize),
        ("BuildExplicitAccessWithNameW", adv_build_explicit_access_with_name_w as usize),
        ("BuildExplicitAccessWithNameA", adv_build_explicit_access_with_name_w as usize),
        ("BuildSecurityDescriptorW", adv_build_security_descriptor_w as usize),
        ("BuildSecurityDescriptorA", adv_build_security_descriptor_w as usize),
        ("AddAccessAllowedAce", adv_add_access_allowed_ace as usize),
        ("AddAccessAllowedAceEx", adv_add_access_allowed_ace_ex as usize),
        ("AddAccessDeniedAce", adv_add_access_denied_ace as usize),
        ("AddAce", adv_add_ace as usize),
        ("IsValidAcl", adv_is_valid_acl as usize),
        ("BuildTrusteeWithSidW", adv_build_trustee_with_sid as usize),
        ("BuildTrusteeWithSidA", adv_build_trustee_with_sid as usize),
        ("SetEntriesInAclW", adv_set_entries_in_acl_w as usize),
        ("SetEntriesInAclA", adv_set_entries_in_acl_a as usize),
        ("AddMandatoryAce", adv_add_mandatory_ace as usize),
        ("AddConditionalAce", adv_add_conditional_ace as usize),
        ("InitializeSecurityDescriptor", adv_initialize_security_descriptor as usize),
        ("SetSecurityDescriptorDacl", adv_set_security_descriptor_dacl as usize),
        ("SetSecurityDescriptorOwner", adv_set_security_descriptor_owner as usize),
        ("SetSecurityDescriptorGroup", adv_set_security_descriptor_group as usize),
        ("GetSecurityDescriptorLength", adv_get_security_descriptor_length as usize),
        ("InitializeSid", adv_initialize_sid as usize),
        ("GetAclInformation", adv_get_acl_information as usize),
        ("CreateWellKnownSid", adv_create_well_known_sid as usize),
        ("GetSidLengthRequired", adv_cr_sid_len as usize),
        ("IsValidSid", adv_is_valid_sid as usize),
        ("SidToStringSidW", adv_convert_sid_to_string_sid as usize),
        ("ConvertSidToStringSidW", adv_convert_sid_to_string_sid as usize),
        ("FreeSid", adv_free_sid as usize),
        ("AllocateAndInitializeSid", adv_allocate_and_initialize_sid as usize),
        ("EqualSid", adv_equal_sid as usize),
        ("GetLengthSid", adv_get_length_sid as usize),
        ("CopySid", adv_copy_sid as usize),
        ("IsValidSid", adv_is_valid_sid as usize),
        ("GetSidIdentifierAuthority", adv_get_sid_identifier_authority as usize),
        ("ConvertStringSidToSidW", adv_convert_string_sid_to_sid as usize),
        ("ConvertSidToStringSidA", adv_convert_sid_to_string_sid_a as usize),
        ("LookupAccountSidA", adv_lookup_account_sid_a as usize),
        ("LookupAccountNameA", adv_lookup_account_name_a as usize),
        ("DuplicateToken", adv_duplicate_token as usize),
        ("DuplicateTokenEx", adv_duplicate_token_ex as usize),
        ("AccessCheck", adv_access_check as usize),
        ("GetSecurityInfo", adv_get_security_info as usize),
        ("SystemFunction036", adv_system_function_036 as usize),
        ("CryptAcquireContextA", adv_crypt_acquire_context_a as usize),
        ("CryptAcquireContextW", adv_crypt_acquire_context_w as usize),
        ("CryptCreateHash", adv_crypt_create_hash as usize),
        ("CryptHashData", adv_crypt_hash_data as usize),
        ("CryptGetHashParam", adv_crypt_get_hash_param as usize),
        ("CryptDestroyHash", adv_crypt_destroy_hash as usize),
        ("CryptGenRandom", adv_crypt_gen_random as usize),
        ("CryptReleaseContext", adv_crypt_release_context as usize),
        ("SaferCreateLevel", adv_safer_create_level as usize),
        ("SaferComputeTokenFromLevel", adv_safer_compute_token_from_level as usize),
        ("LookupPrivilegeValueW", adv_lookup_privilege_value_w as usize),
        ("GetFileSecurityW", adv_get_file_security_w as usize),
        ("SetFileSecurityW", adv_set_file_security_w as usize),
        ("AdjustTokenPrivileges", adv_adjust_token_privileges as usize),
        ("GetUserNameW", adv_get_user_name_w as usize),
        ("RegDeleteValueW", adv_reg_delete_value_w as usize),
        ("RegDeleteValueA", adv_reg_delete_value_a as usize),
        ("RegDeleteKeyW", adv_reg_delete_key_w as usize),
        ("RegDeleteKeyA", adv_reg_delete_key_a as usize),
        ("RegDeleteKeyExW", adv_reg_delete_key_ex_w as usize),
        ("RegEnumKeyExW", adv_reg_enum_key_ex_w as usize),
        ("LookupAccountNameW", adv_lookup_account_name_w as usize),
        ("LsaOpenPolicy", adv_lsa_open_policy as usize),
        ("LsaClose", adv_lsa_close as usize),
        ("LsaAddAccountRights", adv_lsa_add_account_rights as usize),
        ("RegGetValueW", adv_reg_get_value_w as usize),
        ("RegGetValueA", adv_reg_get_value_w as usize),
        ("RegisterEventSourceW", adv_register_event_source_w as usize),
        ("RegisterEventSourceA", adv_register_event_source_w as usize),
        ("DeregisterEventSource", adv_deregister_event_source as usize),
        ("ReportEventW", adv_report_event_w as usize),
        ("ReportEventA", adv_report_event_w as usize),
        ("EventRegister", adv_event_register as usize),
        ("EventUnregister", adv_event_unregister as usize),
        ("EventWrite", adv_event_write as usize),
        ("EventWriteTransfer", adv_event_write_transfer as usize),
        ("GetSidSubAuthority", adv_get_sid_sub_authority as usize),
        ("GetSidSubAuthorityCount", adv_get_sid_sub_authority_count as usize),
        ("OpenThreadToken", adv_open_thread_token as usize),
        ("SetThreadToken", adv_set_thread_token as usize),
        ("RevertToSelf", adv_revert_to_self as usize),
        ("SetKernelObjectSecurity", adv_set_kernel_object_security as usize),
        ("EventSetInformation", k32_event_set_information as usize),
        ("RegisterTraceGuidsW", adv_register_trace_guids_w as usize),
        ("UnregisterTraceGuids", adv_unregister_trace_guids as usize),
    ]);
    for (k, v) in scm::table() { adv.insert(k, v); }
    dlls.insert("advapi32.dll".into(), adv);
    dlls.insert("shell32.dll".into(), shell::shell32_table());
    let _ = 0;
    dlls.insert("shlwapi.dll".into(), shell::shlwapi_table());
    // P7: real helpers that modern GUI apps (Notepad4, ...) import at startup.
    {
        let mut ole = dlls.get("ole32.dll").cloned().unwrap_or_default();
        for (n, a) in [("CoInitializeEx", com::co_initialize_ex as usize), ("CoInitialize", com::co_initialize as usize), ("CoUninitialize", com::co_uninitialize as usize), ("CoRegisterClassObject", com::co_register_class_object as usize), ("CoRevokeClassObject", com::co_revoke_class_object as usize), ("CoGetClassObject", com::co_get_class_object as usize), ("CreateStreamOnHGlobal", storage::create_stream_on_hglobal as usize), ("GetHGlobalFromStream", storage::get_hglobal_from_stream as usize), ("ProgIDFromCLSID", com_progid_from_clsid as usize), ("StgCreateDocfile", storage::stg_create_docfile as usize), ("StgOpenStorage", storage::stg_open_storage as usize), ("OleSetClipboard", storage::ole_set_clipboard as usize), ("OleGetClipboard", storage::ole_get_clipboard as usize), ("OleFlushClipboard", storage::ole_flush_clipboard as usize)] {
            ole.insert(n.to_string(), a as u64);
        }
        dlls.insert("ole32.dll".into(), ole);
    }
    for (dll, name, addr) in win32k::compat_exports() {
        // user32_table already registers the real user32 implementations; the
        // compat_exports list is for DLLs not built from the win32k tables.
        if dll.eq_ignore_ascii_case("user32.dll") && dlls.get("user32.dll").map(|m| m.contains_key(name)).unwrap_or(false) { continue; }
        dlls.entry(dll.to_string()).or_insert_with(HashMap::new).insert(name.to_string(), addr as u64);
    }
    // P4.3: named pipes + rpcrt4 essentials.
    {
        let mut k = dlls.get("kernel32.dll").cloned().unwrap_or_default();
        for (n, a) in win32k::ipc_exports() { k.insert(n.to_string(), a as u64); }
        dlls.insert("kernel32.dll".into(), k.clone());
        let mut r = dlls.get("rpcrt4.dll").cloned().unwrap_or_default();
        for (n, a) in win32k::rpc_exports() { r.insert(n.to_string(), a as u64); }
        dlls.insert("rpcrt4.dll".into(), r);
    }
    // ntoskrnl.dll aliases for the ntdll kernel-export helpers some tools import.
    {
        let mut nt = dlls.get("ntdll.dll").cloned().unwrap_or_default();
        for (n, a) in crate::ntdll::symbol_table() { nt.entry(n).or_insert(a); }
        let mut ntk = dlls.get("ntoskrnl.dll").cloned().unwrap_or_default();
        // P6.1: copy the whole ntdll Nt*/Rtl*/Zw* surface (tools such as the
        // .NET host import NtQuerySystemInformation & co. from ntoskrnl.dll).
        for (n, a) in &nt {
            if n.starts_with("Nt") || n.starts_with("Rtl") || n.starts_with("Zw") || n.starts_with("Ldr") { ntk.insert(n.clone(), *a); }
        }
        dlls.insert("ntoskrnl.dll".into(), ntk);
    }
    // P4.1: real software D3D11/DXGI implementations take precedence over any
    // compat stub entries above.
    {
        let mut d3 = dlls.get("d3d11.dll").cloned().unwrap_or_default();
        for (n, a) in win32k::d3d11_exports() { d3.insert(n.to_string(), a as u64); }
        dlls.insert("d3d11.dll".into(), d3);
        let mut dx = dlls.get("dxgi.dll").cloned().unwrap_or_default();
        for (n, a) in win32k::dxgi_exports() { dx.insert(n.to_string(), a as u64); }
        dlls.insert("dxgi.dll".into(), dx);
        let mut dc = dlls.get("dcomp.dll").cloned().unwrap_or_default();
        for (n, a) in win32k::dcomp_exports() { dc.insert(n.to_string(), a as u64); }
        dlls.insert("dcomp.dll".into(), dc);
        let mut d9 = dlls.get("d3d9.dll").cloned().unwrap_or_default();
        for (n, a) in win32k::d3d9_exports() { d9.insert(n.to_string(), a as u64); }
        dlls.insert("d3d9.dll".into(), d9);
    }
    {
        let mut ole32 = com::table();
        for (n, a) in [
            ("CLSIDFromProgID", com_clsid_from_progid as usize),
            ("CoCreateFreeThreadedMarshaler", com_noop2 as usize),
            ("CoGetContextToken", com_noop1 as usize),
            ("CoGetMarshalSizeMax", com_noop6 as usize),
            ("CoGetObjectContext", com_noop2 as usize),
            ("CoMarshalInterface", com_noop6 as usize),
            ("CoRegisterInitializeSpy", com_noop2 as usize),
            ("CoReleaseMarshalData", com_noop1 as usize),
            ("CoRevokeInitializeSpy", com_noop1 as usize),
            ("CoUnmarshalInterface", com_noop3 as usize),
            ("CoWaitForMultipleHandles", com_co_wait_for_multiple_handles as usize),
            ("CreateStreamOnHGlobal", storage::create_stream_on_hglobal as usize),
            ("GetHGlobalFromStream", storage::get_hglobal_from_stream as usize),
            ("StgCreateDocfile", storage::stg_create_docfile as usize),
            ("StgOpenStorage", storage::stg_open_storage as usize),
            ("ProgIDFromCLSID", com_progid_from_clsid as usize),
            ("OleSetClipboard", storage::ole_set_clipboard as usize),
            ("OleGetClipboard", storage::ole_get_clipboard as usize),
            ("OleFlushClipboard", storage::ole_flush_clipboard as usize),
        ] { ole32.insert(n.to_string(), a as u64); }
        dlls.insert("ole32.dll".into(), ole32);
    }
    {
        let mut ver = shell::version_table();
        for (n, a) in [
            ("GetFileVersionInfoExW", k32_get_file_version_info_ex_w as usize),
            ("GetFileVersionInfoSizeExW", k32_get_file_version_info_size_ex_w as usize),
            ("GetFileVersionInfoExA", k32_get_file_version_info_ex_w as usize),
            ("GetFileVersionInfoSizeExA", k32_get_file_version_info_size_ex_w as usize),
            ("VerLanguageNameW", k32_ver_language_name_w as usize),
        ] { ver.insert(n.to_string(), a as u64); }
        dlls.insert("version.dll".into(), ver);
    }
        // shcore.dll: DPI / scale helpers (headless defaults: 96 DPI, scale 100%).
    let mut shcore = table(vec![
        ("SetProcessDpiAwareness", shcore_set_process_dpi_awareness as usize),
        ("GetProcessDpiAwareness", shcore_get_process_dpi_awareness as usize),
        ("GetScaleFactorForMonitor", shcore_get_scale_factor_for_monitor as usize),
        ("GetDpiForMonitor", shcore_get_dpi_for_monitor as usize),
        ("SetCurrentProcessExplicitAppUserModelID", shell_set_app_user_model_id_ok as usize),
        ("CommandLineToArgvW", crate::shell::shell_command_line_to_argv_w as usize),
    ]);
    for (n, f) in win32k::shcore_dpi_exports() { shcore.insert(n.to_string(), f as u64); }
    dlls.insert("shcore.dll".into(), shcore);
    let mut ole = table(vec![
        ("SysAllocString", ole_sys_alloc_string as usize),
        ("SysAllocStringLen", ole_sys_alloc_string_len as usize),
        ("SysFreeString", ole_sys_free_string as usize),
        ("SysStringLen", ole_sys_string_len as usize),
        ("SysStringByteLen", ole_sys_string_byte_len as usize),
        ("SysAllocStringByteLen", ole_sys_alloc_string_byte_len as usize),
        ("VariantInit", ole_variant_init as usize),
        ("VariantClear", ole_variant_clear as usize),
        ("VariantCopy", ole_variant_copy as usize),
        ("SetErrorInfo", ole_set_error_info as usize),
        ("GetErrorInfo", ole_get_error_info as usize),
        ("SysReAllocString", ole_sys_realloc_string as usize),
    ]);
    // Ordinals used by 7-Zip's OLEAUT32 imports (from oleaut32.spec):
    // Extra ordinals CoreCLR imports; unimplemented ones return S_OK / null.
    let mut ole_noop_ord: Vec<(&str, usize)> = vec![("VariantInit", ole_variant_init as usize)];
    let _ = &mut ole_noop_ord;
    for (ord, name) in [(2u16, "SysAllocString"), (4, "SysAllocStringLen"), (6, "SysFreeString"),
                        (7, "SysStringLen"), (8, "VariantInit"), (9, "VariantClear"), (10, "VariantCopy"),
                        (149, "SysStringByteLen"), (150, "SysAllocStringByteLen")] {
        if let Some(a) = ole.get(name).copied() { ole.insert(format!("#{ord}"), a); }
    }
    for ord in [12u16, 16, 17, 18, 19, 20, 23, 24, 25, 26, 35, 37, 41, 44, 77, 147, 162, 164, 183, 185, 200, 201, 202, 228, 314, 323, 411] {
        ole.entry(format!("#{ord}")).or_insert(ole_unimplemented as u64);
    }
    // #35 GetActiveObject(riid, reserved, ppunk): never E_NOTIMPL — Windows
    // returns MK_E_UNAVAILABLE (0x800401E3) when no object is registered.
    ole.insert("#35".into(), ole_get_active_object as u64);
    ole.entry("GetActiveObject".into()).or_insert(ole_get_active_object as u64);
    for ord in [200u16, 201] {
        if let Some(a) = ole.get(if ord == 200 { "GetErrorInfo" } else { "SetErrorInfo" }).copied() { ole.insert(format!("#{ord}"), a); }
    }
    dlls.insert("oleaut32.dll".into(), ole);
    // ntdll.dll (our windulator-ntdll surface): Rtl* + SEH/TLS.
    let mut nt = seh::symbol_table();
    for (k, v) in ntdll::symbol_table() { nt.entry(k).or_insert(v); }
    dlls.insert("ntdll.dll".into(), nt);
    dlls.insert("wldap32.dll".into(), table(vec![
        ("ber_free", wldap_noop2 as usize), ("ldap_bind_s", wldap_noop4 as usize),
        ("ldap_err2string", wldap_err2string as usize), ("ldap_first_attribute", wldap_noop3 as usize),
        ("ldap_first_entry", wldap_noop2 as usize), ("ldap_get_dn", wldap_noop2 as usize),
        ("ldap_get_values_len", wldap_noop3 as usize), ("ldap_init", wldap_init as usize),
        ("ldap_memfree", wldap_noop1 as usize), ("ldap_msgfree", wldap_noop1 as usize),
        ("ldap_next_attribute", wldap_noop3 as usize), ("ldap_next_entry", wldap_noop2 as usize),
        ("ldap_search_s", wldap_fail7 as usize), ("ldap_set_option", wldap_noop3 as usize),
        ("ldap_simple_bind_s", wldap_fail3 as usize), ("ldap_sslinit", wldap_sslinit as usize),
        ("ldap_unbind_s", wldap_noop1 as usize), ("ldap_value_free_len", wldap_noop1 as usize),
    ]));
    // P1: metadata-driven export surface.  Every export in the mingw-w64
    // import libraries for our served DLLs gets a unique observable stub when
    // no real implementation exists above (WINDULATOR_AUTOSTUB_STRICT=1 aborts
    // on first call, WINDULATOR_VERBOSE logs `AUTO-STUB dll!name`).
    for line in include_str!("../../../tools/abi/win32_surface.txt").lines() {
        let mut it = line.split_whitespace();
        let (dll, name) = match (it.next(), it.next()) {
            (Some(d), Some(n)) => (d.to_ascii_lowercase(), n),
            _ => continue,
        };
        let entry = dlls.entry(dll.clone()).or_insert_with(HashMap::new);
        if !entry.contains_key(name) {
            let addr = autostub::autostub_thunk(&dll, name);
            if addr != 0 { entry.insert(name.to_string(), addr); }
        }
    }
    dlls
}
