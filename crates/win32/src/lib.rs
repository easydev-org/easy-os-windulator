//! windulator-win32 — minimal implementations of additional Win32 DLLs.
//!
//! Phase 1c: enough surface for real modern Win64 CLI programs linked against
//! mingw-w64/Windows SDK import libraries.  Each DLL has a symbol table keyed
//! by its file name; unimplemented imports are caught by the runner's
//! missing-import stubs so we can grow the surface incrementally.

#![allow(non_snake_case)]
#![allow(static_mut_refs)]

use std::collections::HashMap;
use core::ffi::c_void;

type HANDLE = *mut c_void;
type BOOL = i32;
type DWORD = u32;
type INT = i32;
type UINT = u32;
type LPCSTR = *const u8;
type LPSTR = *mut u8;
type LPCWSTR = *const u16;

unsafe fn cstr(p: *const u8) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    while *p.add(n) != 0 { n += 1; }
    String::from_utf8_lossy(core::slice::from_raw_parts(p, n)).into_owned()
}
unsafe fn wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    while *p.add(n) != 0 { n += 1; }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
}

// ---- ws2_32 -----------------------------------------------------------------

static mut WSA_LAST_ERROR: i32 = 0;
static mut WSA_STARTED: bool = false;

extern "win64" fn wsa_startup(ver: u16, data: *mut u16) -> i32 {
    let _ = ver;
    unsafe { WSA_STARTED = true; }
    if !data.is_null() {
        unsafe {
            // WSADATA (x64): 0 wVersion, 2 wHighVersion, 4 szDescription[257],
            // 261 szSystemStatus[129], 390 iMaxSockets, 392 iMaxUdpDg,
            // 400 lpVendorInfo (8 bytes).  Total 408 bytes.
            let p = data as *mut u8;
            for i in 0..408 { *p.add(i) = 0; }
            *(p as *mut u16) = 0x0202;
            *(p.add(2) as *mut u16) = 0x0202;
            let desc = b"windulator winsock";
            for (i, b) in desc.iter().enumerate() { *p.add(4 + i) = *b; }
            let stat = b"Running";
            for (i, b) in stat.iter().enumerate() { *p.add(261 + i) = *b; }
            *(p.add(390) as *mut u16) = 8;
            *(p.add(392) as *mut u16) = 1472;
            *(p.add(400) as *mut u64) = 0;
        }
    }
    0
}
extern "win64" fn wsa_cleanup() -> i32 { 0 }
extern "win64" fn wsa_get_last_error() -> i32 { unsafe { WSA_LAST_ERROR } }
extern "win64" fn wsa_set_last_error(e: i32) { unsafe { WSA_LAST_ERROR = e; } }
extern "win64" fn wsa_create_event() -> HANDLE { 0x5000 as HANDLE }
extern "win64" fn wsa_close_event(_h: HANDLE) -> BOOL { 1 }
extern "win64" fn wsa_reset_event(_h: HANDLE) -> BOOL { 1 }
extern "win64" fn wsa_event_select(_s: usize, _e: HANDLE, _mask: i32) -> i32 { 0 }
extern "win64" fn wsa_enum_network_events(_s: usize, _e: HANDLE, _n: *mut c_void) -> i32 { 0 }
extern "win64" fn wsa_wait_for_multiple_events(_n: u32, _e: *const HANDLE, _wait_all: BOOL, _ms: u32) -> u32 { 0 }
extern "win64" fn wsa_fd_is_set(_fd: usize, _set: *mut c_void) -> i32 { 0 }
extern "win64" fn wsa_ioctl(_s: usize, _code: u32, _in: *mut c_void, _inlen: u32, _out: *mut c_void, _outlen: u32, _ret: *mut u32, _ov: *mut c_void, _done: *mut c_void) -> i32 { unsafe { WSA_LAST_ERROR = 10045; } -1 }
extern "win64" fn wsa_socket(_af: i32, _type: i32, _proto: i32) -> usize { unsafe { WSA_LAST_ERROR = 10047; } usize::MAX }
extern "win64" fn wsa_closesocket(_s: usize) -> i32 { 0 }
extern "win64" fn wsa_connect(_s: usize, _a: *const u8, _l: i32) -> i32 { unsafe { WSA_LAST_ERROR = 10061; } -1 }
extern "win64" fn wsa_bind(_s: usize, _a: *const u8, _l: i32) -> i32 { -1 }
extern "win64" fn wsa_listen(_s: usize, _b: i32) -> i32 { -1 }
extern "win64" fn wsa_accept(_s: usize, _a: *mut u8, _l: *mut i32) -> usize { usize::MAX }
extern "win64" fn wsa_send(_s: usize, _b: *const u8, _l: i32, _f: i32) -> i32 { -1 }
extern "win64" fn wsa_recv(_s: usize, _b: *mut u8, _l: i32, _f: i32) -> i32 { -1 }
extern "win64" fn wsa_sendto(_s: usize, _b: *const u8, _l: i32, _f: i32, _a: *const u8, _al: i32) -> i32 { -1 }
extern "win64" fn wsa_recvfrom(_s: usize, _b: *mut u8, _l: i32, _f: i32, _a: *mut u8, _al: *mut i32) -> i32 { -1 }
extern "win64" fn wsa_select(_n: i32, _r: *mut c_void, _w: *mut c_void, _e: *mut c_void, _t: *const i64) -> i32 { 0 }
extern "win64" fn wsa_shutdown(_s: usize, _how: i32) -> i32 { -1 }
extern "win64" fn wsa_ioctlsocket(_s: usize, _cmd: i32, _argp: *mut u32) -> i32 { 0 }
extern "win64" fn wsa_getsockopt(_s: usize, _lvl: i32, _opt: i32, _val: *mut c_void, _len: *mut i32) -> i32 { -1 }
extern "win64" fn wsa_setsockopt(_s: usize, _lvl: i32, _opt: i32, _val: *const c_void, _len: i32) -> i32 { -1 }
extern "win64" fn wsa_getsockname(_s: usize, _a: *mut u8, _l: *mut i32) -> i32 { -1 }
extern "win64" fn wsa_getpeername(_s: usize, _a: *mut u8, _l: *mut i32) -> i32 { -1 }
extern "win64" fn wsa_gethostname(buf: *mut u8, len: i32) -> i32 {
    let h = std::fs::read_to_string("/etc/hostname").unwrap_or_else(|_| "winds".into());
    let h = h.trim();
    let b = h.as_bytes();
    let n = b.len().min(len as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    0
}
#[repr(C)]
pub struct AddrInfo {
    pub ai_flags: i32, pub ai_family: i32, pub ai_socktype: i32, pub ai_protocol: i32,
    pub ai_addrlen: usize, pub ai_canonname: *mut u8, pub ai_addr: *mut u8, pub ai_next: *mut AddrInfo,
}
extern "win64" fn wsa_getaddrinfo(node: LPCSTR, service: LPCSTR, _hints: *const AddrInfo, res: *mut *mut AddrInfo) -> i32 {
    let n = unsafe { cstr(node) };
    let _ = service;
    let a = Box::new(AddrInfo { ai_flags: 0, ai_family: 2, ai_socktype: 1, ai_protocol: 6, ai_addrlen: 16, ai_canonname: core::ptr::null_mut(), ai_addr: core::ptr::null_mut(), ai_next: core::ptr::null_mut() });
    let _ = n;
    unsafe { *res = Box::into_raw(a); }
    0
}
extern "win64" fn wsa_freeaddrinfo(_p: *mut AddrInfo) {}
extern "win64" fn wsa_htonl(v: u32) -> u32 { v.to_be() }
extern "win64" fn wsa_htons(v: u16) -> u16 { v.to_be() }
extern "win64" fn wsa_ntohl(v: u32) -> u32 { u32::from_be(v) }
extern "win64" fn wsa_ntohs(v: u16) -> u16 { u16::from_be(v) }
extern "win64" fn wsa_inet_pton(_af: i32, src: *const u8, dst: *mut c_void) -> i32 {
    let s = unsafe { cstr(src) };
    if let Ok(ip) = s.parse::<std::net::Ipv4Addr>() {
        unsafe { core::ptr::copy_nonoverlapping(ip.octets().as_ptr(), dst as *mut u8, 4); }
        1
    } else { 0 }
}

// ---- bcrypt -----------------------------------------------------------------

extern "win64" fn bcrypt_gen_random(_alg: *mut c_void, buf: *mut u8, len: u32, flags: u32) -> i32 {
    let _ = flags;
    if buf.is_null() { return -1; }
    // xorshift fallback if /dev/urandom is unavailable
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        if f.read_exact(unsafe { core::slice::from_raw_parts_mut(buf, len as usize) }).is_ok() { return 0; }
    }
    let mut s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x12345678) | 1;
    for i in 0..len as usize { s ^= s << 13; s ^= s >> 7; s ^= s << 17; unsafe { *buf.add(i) = s as u8; } }
    0
}

// ---- crypt32 ----------------------------------------------------------------
extern "win64" fn crypt_open_store(_prov: *const u8, _flags: u32) -> HANDLE { core::ptr::null_mut() }
extern "win64" fn crypt_close_store(_h: HANDLE) -> BOOL { 1 }
extern "win64" fn crypt_enum_certs(_h: HANDLE, _prev: *const c_void) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn crypt_free_cert(_p: *const c_void) -> BOOL { 1 }
extern "win64" fn crypt_get_eku(_p: *const c_void, _flags: u32, _usage: *mut c_void) -> BOOL { 0 }
extern "win64" fn crypt_get_intended_key_usage(_p: *const c_void, _i: u32, _usage: *mut u32) -> BOOL { 0 }
extern "win64" fn crypt_get_name_string_a(_p: *const c_void, _type: u32, _flags: u32, _para: *mut c_void, buf: *mut u8, size: u32) -> u32 { if !buf.is_null() && size > 0 { unsafe { *buf = 0; } } 1 }

// ---- normaliz / iphlpapi / secur32 / user32 / wldap32 ------------------------
extern "win64" fn normaliz_idn_to_ascii(_ver: u32, _flags: u32, src: LPCWSTR, dst: LPSTR, len: *mut i32) -> BOOL { let _ = (src, dst, len); 0 }
extern "win64" fn normaliz_idn_to_unicode(_ver: u32, _flags: u32, src: LPCWSTR, dst: LPSTR, len: *mut i32) -> BOOL { let _ = (src, dst, len); 0 }
extern "win64" fn iphlp_if_nametoindex(_name: LPCSTR) -> u32 { 0 }
extern "win64" fn secur_init_security_interface_a() -> *mut c_void {
    // curl probes for the SSPI function table and treats NULL as "unavailable".
    // Return a non-null table whose function slots are all safe stubs.
    static mut TABLE: [usize; 32] = [0; 32];
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| unsafe {
        for i in 0..32 { TABLE[i] = secur_sspi_stub as usize; }
    });
    unsafe { TABLE.as_mut_ptr() as *mut c_void }
}
extern "win64" fn secur_sspi_stub() -> i32 { 0x80090302u32 as i32 /* SEC_E_UNSUPPORTED_FUNCTION */ }
extern "win64" fn user32_find_window_a(_cls: LPCSTR, _title: LPCSTR) -> HANDLE { core::ptr::null_mut() }
extern "win64" fn user32_send_message_a(_h: HANDLE, _msg: u32, _w: usize, _l: isize) -> isize { 0 }
extern "win64" fn user32_message_box_a(_h: HANDLE, text: LPCSTR, cap: LPCSTR, _t: u32) -> i32 {
    eprintln!("{}: {}", unsafe { cstr(cap) }, unsafe { cstr(text) });
    1
}

extern "win64" fn wldap_noop() -> i32 { 0 }
extern "win64" fn wldap_fail() -> i32 { 0x51 /* LDAP_SERVER_DOWN */ }
extern "win64" fn wldap_init(_host: LPCSTR, _port: u32) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn wldap_err2string(_err: i32) -> LPCSTR { b"windulator ldap stub\0".as_ptr() }

fn table(entries: Vec<(&'static str, usize)>) -> HashMap<String, u64> {
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}

pub fn symbol_tables() -> HashMap<String, HashMap<String, u64>> {
    let mut dlls = HashMap::new();
    dlls.insert("ws2_32.dll".into(), table(vec![
        ("WSAStartup", wsa_startup as usize), ("WSACleanup", wsa_cleanup as usize),
        ("WSAGetLastError", wsa_get_last_error as usize), ("WSASetLastError", wsa_set_last_error as usize),
        ("WSACreateEvent", wsa_create_event as usize), ("WSACloseEvent", wsa_close_event as usize),
        ("WSAResetEvent", wsa_reset_event as usize), ("WSAEventSelect", wsa_event_select as usize),
        ("WSAEnumNetworkEvents", wsa_enum_network_events as usize),
        ("WSAWaitForMultipleEvents", wsa_wait_for_multiple_events as usize),
        ("__WSAFDIsSet", wsa_fd_is_set as usize), ("WSAIoctl", wsa_ioctl as usize),
        ("socket", wsa_socket as usize), ("closesocket", wsa_closesocket as usize),
        ("connect", wsa_connect as usize), ("bind", wsa_bind as usize), ("listen", wsa_listen as usize),
        ("accept", wsa_accept as usize), ("send", wsa_send as usize), ("recv", wsa_recv as usize),
        ("sendto", wsa_sendto as usize), ("recvfrom", wsa_recvfrom as usize),
        ("select", wsa_select as usize), ("shutdown", wsa_shutdown as usize), ("ioctlsocket", wsa_ioctlsocket as usize),
        ("getsockopt", wsa_getsockopt as usize), ("setsockopt", wsa_setsockopt as usize),
        ("getsockname", wsa_getsockname as usize), ("getpeername", wsa_getpeername as usize),
        ("gethostname", wsa_gethostname as usize), ("getaddrinfo", wsa_getaddrinfo as usize),
        ("freeaddrinfo", wsa_freeaddrinfo as usize), ("htonl", wsa_htonl as usize),
        ("htons", wsa_htons as usize), ("ntohl", wsa_ntohl as usize), ("ntohs", wsa_ntohs as usize),
        ("inet_pton", wsa_inet_pton as usize),
    ]));
    dlls.insert("bcrypt.dll".into(), table(vec![("BCryptGenRandom", bcrypt_gen_random as usize)]));
    dlls.insert("wldap32.dll".into(), table(vec![
        ("ber_free", wldap_noop as usize), ("ldap_bind_s", wldap_noop as usize),
        ("ldap_err2string", wldap_err2string as usize), ("ldap_first_attribute", wldap_noop as usize),
        ("ldap_first_entry", wldap_noop as usize), ("ldap_get_dn", wldap_noop as usize),
        ("ldap_get_values_len", wldap_noop as usize), ("ldap_init", wldap_init as usize),
        ("ldap_memfree", wldap_noop as usize), ("ldap_msgfree", wldap_noop as usize),
        ("ldap_next_attribute", wldap_noop as usize), ("ldap_next_entry", wldap_noop as usize),
        ("ldap_search_s", wldap_fail as usize), ("ldap_set_option", wldap_noop as usize),
        ("ldap_simple_bind_s", wldap_fail as usize), ("ldap_sslinit", wldap_init as usize),
        ("ldap_unbind_s", wldap_noop as usize), ("ldap_value_free_len", wldap_noop as usize),
    ]));
    dlls.insert("crypt32.dll".into(), table(vec![
        ("CertOpenStore", crypt_open_store as usize), ("CertCloseStore", crypt_close_store as usize),
        ("CertEnumCertificatesInStore", crypt_enum_certs as usize), ("CertFreeCertificateContext", crypt_free_cert as usize),
        ("CertGetEnhancedKeyUsage", crypt_get_eku as usize), ("CertGetIntendedKeyUsage", crypt_get_intended_key_usage as usize),
        ("CertGetNameStringA", crypt_get_name_string_a as usize),
    ]));
    dlls.insert("normaliz.dll".into(), table(vec![
        ("IdnToAscii", normaliz_idn_to_ascii as usize), ("IdnToUnicode", normaliz_idn_to_unicode as usize),
    ]));
    dlls.insert("iphlpapi.dll".into(), table(vec![("if_nametoindex", iphlp_if_nametoindex as usize)]));
    dlls.insert("secur32.dll".into(), table(vec![("InitSecurityInterfaceA", secur_init_security_interface_a as usize)]));
    dlls.insert("user32.dll".into(), table(vec![
        ("FindWindowA", user32_find_window_a as usize), ("SendMessageA", user32_send_message_a as usize),
        ("MessageBoxA", user32_message_box_a as usize),
    ]));
    dlls
}
