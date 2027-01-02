//! P4.3 IPC: Named Pipes server/client + RPC runtime (rpcrt4) essentials.
//!
//! Named pipes are implemented as a directory of sockets in the host temp dir
//! (WINDULATOR_ROOT-independent), so CreateNamedPipeW + ConnectNamedPipe +
//! WaitNamedPipeW + CreateFileW("\\\\.\\pipe\\name") + ReadFile/WriteFile +
//! TransactNamedPipe + DisconnectNamedPipe all work in-process and across
//! processes.  The server handle's I/O uses the kernel32 file machinery: a
//! pipe handle is registered in the kernel32 handle table with a host fd.
//!
//! RPC (rpcrt4.dll): UuidCreate (random v4 GUID), UuidToStringW/A,
//! UuidFromStringW/A, UuidCompare/UuidEqual/UuidIsNil, RpcStringFreeW/A,
//! UuidCreateSequential, RpcBinding* stubs, RpcServerRegisterIf* stubs and
//! NdrClientCall2/NdrClientCall3 returning RPC_S_NOT_SUPPORTED cleanly (so
//! apps that probe RPC fall back instead of crashing).

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

fn pipe_dir() -> String {
    let base = std::env::var("WINDULATOR_PIPE_DIR").unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned());
    let d = format!("{}/.windulator_pipes", base.trim_end_matches('/'));
    let _ = windulator_sys::fs::create_dir_all(&d);
    d
}
fn pipe_path(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' }).collect();
    format!("{}/{}.sock", pipe_dir(), n.to_ascii_lowercase())
}
/// Normalize `\\.\pipe\name` (any case) to the bare pipe name; None if not a pipe path.
pub(crate) fn pipe_name_of(p: &str) -> Option<String> {
    let low = p.to_ascii_lowercase();
    let rest = if let Some(r) = low.strip_prefix("\\\\.\\pipe\\") { r } else if let Some(r) = low.strip_prefix("//./pipe/") { r } else { return None; };
    Some(rest.to_string())
}

// ---- server side ------------------------------------------------------------------
static PIPE_CONNS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, i32>>> = std::sync::OnceLock::new();
fn pipe_conns() -> &'static std::sync::Mutex<std::collections::HashMap<u64, i32>> { PIPE_CONNS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())) }
static PIPE_NEXT: AtomicU64 = AtomicU64::new(0x90000);
/// P7: (server_pid, client_pid) for named-pipe handles, used by
/// GetNamedPipeServerProcessId / GetNamedPipeClientProcessId (Chromium's
/// embedded-browser connection verifies the pipe server process).
static PIPE_PIDS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, (u32, u32)>>> = std::sync::OnceLock::new();
fn pipe_pids() -> &'static std::sync::Mutex<std::collections::HashMap<u64, (u32, u32)>> {
    PIPE_PIDS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}
pub(crate) fn pipe_server_pid(h: u64) -> Option<u32> { pipe_pids().lock().ok()?.get(&h).map(|p| p.0) }
pub(crate) fn pipe_client_pid(h: u64) -> Option<u32> { pipe_pids().lock().ok()?.get(&h).map(|p| p.1) }
fn pid_file(path: &str) -> String { format!("{}.pid", path) }

/// CreateNamedPipeW(name, openMode, pipeMode, maxInstances, outBuf, inBuf,
/// defaultTimeout, sa) -> HANDLE (a listening socket bound to the pipe path).
extern "win64" fn ipc_create_named_pipe_w(name: *const u16, _open_mode: u32, _pipe_mode: u32, _max: u32, _out: u32, _in: u32, _timeout: u32, _sa: *mut c_void) -> u64 {
    let s = win64_wstr(name);
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        eprintln!("[pipe] CreateNamedPipeW pid={} name={:?} openmode={:#x} pipemode={:#x} max={} out={} in={}", windulator_sys::process::id(), s, _open_mode, _pipe_mode, _max, _out, _in);
    }
    let Some(bare) = pipe_name_of(&s) else {
        if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() { eprintln!("[pipe] pid={} CreateNamedPipeW BAD NAME {:?} -> 87", windulator_sys::process::id(), s); }
        crate::set_last_error_win(87); return u64::MAX;
    };
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() { eprintln!("[pipe] pid={} CNPW bare={:?} mode={:x} pipe={:x} max={}", windulator_sys::process::id(), bare, _open_mode, _pipe_mode, _max); }
    let path = pipe_path(&bare);
    // Unix domain listener via std::os::unix::net (host sockets, allowed in sys only).
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() { eprintln!("[pipe] pid={} CreateNamedPipeW({}) -> {}", windulator_sys::process::id(), s, path); }
    let listener = match windulator_sys::unix_listen(&path) { Some(l) => l, None => { crate::set_last_error_win(231 /* ERROR_PIPE_BUSY */); return u64::MAX; } };
    let h = PIPE_NEXT.fetch_add(1, Ordering::SeqCst);
    let mypid = windulator_sys::process::id();
    let _ = windulator_sys::fs::write(pid_file(&path), format!("{}", mypid));
    pipe_pids().lock().unwrap().insert(h, (mypid, 0));
    // Inheritable listener handle is passed to the crashpad handler child,
    // which calls GetFileInformationByHandleEx(FileNameInfo) on it.
    let inherit = if _sa.is_null() { false } else { unsafe { *(_sa as *const u8).add(16) != 0 } };
    PIPE_LISTENERS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())).lock().unwrap().insert(h, (listener, path.clone()));
    crate::kernel_register_pipe(h, listener, inherit, &bare);
    h
}
/// Bare pipe name for a live listener handle (used for FILE_NAME_INFO).
pub(crate) fn pipe_listener_name(h: u64) -> Option<String> {
    pipe_listeners().lock().ok()?.get(&h).map(|(_, p)| p.clone())
}
pub(crate) fn pipe_is_listener(h: u64) -> bool {
    let r = pipe_listeners().lock().ok();
    let ok = r.as_ref().map(|g| g.contains_key(&h)).unwrap_or(false);
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        eprintln!("[pipe] is_listener({:#x})={} keys={:?}", h, ok, r.map(|g| g.keys().copied().collect::<Vec<_>>()));
    }
    ok
}
static PIPE_LISTENERS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, (i32, String)>>> = std::sync::OnceLock::new();
fn pipe_listeners() -> &'static std::sync::Mutex<std::collections::HashMap<u64, (i32, String)>> { PIPE_LISTENERS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())) }
/// ConnectNamedPipe(h, ov): accept one client (blocking; sets last error
/// ERROR_PIPE_CONNECTED if a client is already connected).  On success the
/// listener fd is replaced by the accepted connection fd, so ReadFile/
/// WriteFile on the same HANDLE talk to the client.
extern "win64" fn ipc_connect_named_pipe(h: u64, _ov: *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[trace] ConnectNamedPipe h={:#x} ov={:#x} pid={} tid={}\n", h, _ov as u64, windulator_sys::process::id(), windulator_sys::thread_id());
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    let entry = pipe_listeners().lock().unwrap().remove(&h);
    let Some((lfd, path)) = entry else { crate::set_last_error_win(6); return 0; };
    // Windows semantics: if a client has ALREADY connected before this call,
    // ConnectNamedPipe fails with ERROR_PIPE_CONNECTED (535) and the pipe is
    // connected.  Chromium's PlatformChannel::CreateChannel relies on this:
    //   CHECK(!ConnectNamedPipe(local, nullptr)); PCHECK(GetLastError() == ERROR_PIPE_CONNECTED);
    // A zero-timeout poll on the listening socket tells us whether a pending
    // connection exists right now.
    // struct pollfd { int fd; short events; short revents; } -> 8 bytes.
    #[repr(C)]
    struct PollFd { fd: i32, events: i16, revents: i16 }
    let mut pfd = PollFd { fd: lfd, events: 1 /* POLLIN */, revents: 0 };
    let already = unsafe { windulator_sys::libc::poll(&mut pfd as *mut PollFd as *mut core::ffi::c_void, 1, 0) > 0 && (pfd.revents & 1) != 0 };
    // P7: Windows ConnectNamedPipe blocks until a client connects; the
    // listening socket accept is blocking, so just accept.
    let cfd = windulator_sys::unix_accept(lfd);
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        eprintln!("[pipe] accept lfd={} -> cfd={:?} (then close lfd) pid={}", lfd, cfd, windulator_sys::process::id());
    }
    let _ = windulator_sys::unix_close(lfd);
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() {
        let line = format!("[trace] ConnectNamedPipe accept h={:#x} cfd={:?} already={} tid={} pid={}\n", h, cfd, already, windulator_sys::thread_id(), windulator_sys::process::id());
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    match cfd {
        Some(cfd) => {
            // Register the accepted fd in the kernel32 file table so ReadFile/
            // WriteFile/CloseHandle work on the server handle.
            crate::kernel_register_file(h, cfd);
            pipe_conns().lock().unwrap().insert(h, cfd);
            let mypid = windulator_sys::process::id();
            // P7: record the actual CLIENT pid from SO_PEERCRED.  Chromium's
            // EmbeddedBrowserWebView verifies GetNamedPipeClientProcessId
            // after ConnectNamedPipe completes (it must equal the browser
            // process that connected to our pipe).
            let client_pid = windulator_sys::unix_peer_pid(cfd).unwrap_or(0);
            pipe_pids().lock().unwrap().insert(h, (mypid, client_pid));
            // P7: remember the pipe name for the accepted server handle too,
            // so ReadFile/WriteFile trace and FileNameInfo work on it.
            let bare_name = path.rsplit('/').next().unwrap_or("").trim_end_matches(".sock").to_string();
            if !bare_name.is_empty() { crate::kernel_set_pipe_name(h, &bare_name); }
            // P7: an OVERLAPPED ConnectNamedPipe whose client connected
            // before/during the call completes SYNCHRONOUSLY: Windows returns
            // FALSE with ERROR_PIPE_CONNECTED (535).  Chromium's overlapped
            // pipe listener (EmbeddedBrowserWebView 0x488a08) takes the
            // ERROR_PIPE_CONNECTED branch to post its read/accept task via
            // 0x1925a0; ERROR_IO_PENDING skips that task.  So complete the
            // OVERLAPPED (event + IOCP packet) and report ERROR_PIPE_CONNECTED.
            if !_ov.is_null() {
                crate::kernel_pipe_connected(h, _ov, true);
                crate::set_last_error_win(535 /* ERROR_PIPE_CONNECTED */);
                return 0;
            }
            let _ = path;
            if already {
                crate::set_last_error_win(535); // ERROR_PIPE_CONNECTED
                0
            } else {
                1
            }
        }
        None => { crate::set_last_error_win(6); 0 }
    }
}
extern "win64" fn ipc_disconnect_named_pipe(h: u64) -> i32 {
    if let Some(fd) = pipe_conns().lock().unwrap().remove(&h) { windulator_sys::unix_close(fd); }
    1
}
/// WaitNamedPipeW(name, timeoutMs): succeeds when a listener for the pipe exists.
extern "win64" fn ipc_wait_named_pipe_w(name: *const u16, timeout: u32) -> i32 {
    let s = win64_wstr(name);
    let trace = std::env::var_os("WINDULATOR_TRACE_PIPE").is_some();
    if trace { eprintln!("[pipe] pid={} WaitNamedPipeW({:?})", windulator_sys::process::id(), s); }
    let Some(bare) = pipe_name_of(&s) else { if trace { eprintln!("[pipe] WaitNamedPipeW bad name"); } return 0; };
    let path = pipe_path(&bare);
    // NMPWAIT_USE_DEFAULT_WAIT (0) means the default server timeout; for us
    // that is "wait a reasonable moment for the socket file to appear".
    let wait_ms = if timeout == 0 || timeout == 0xffff_ffff { 5000 } else { timeout as u64 };
    let deadline = windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(wait_ms);
    loop {
        // A pipe exists if ANY process has a live listener: the socket file
        // is created by CreateNamedPipeW in the server process (possibly a
        // different process, e.g. the browser connecting to the host's mojo
        // channel).  Do NOT consult this process's listener table only.
        let listening = windulator_sys::fs::metadata(&path).is_ok()
            || pipe_listeners().lock().unwrap().values().any(|(_, p)| *p == path);
        if listening { return 1; }
        if windulator_sys::time::Instant::now() >= deadline { crate::set_last_error_win(121 /* ERROR_SEM_TIMEOUT */); return 0; }
        windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(5));
    }
}

/// Host socket path for a pipe name (used by the RPC server listeners too).
pub(crate) fn pipe_socket_path(bare: &str) -> String { pipe_path(bare) }
/// Server pid recorded by the listener for pipe `bare` (0 if unknown).
/// Record the server pid for a client handle (set at CreateFileW connect).
pub(crate) fn register_pipe_client(h: u64, bare: &str) {
    let server = pipe_server_pid_for_name(bare);
    let client = windulator_sys::process::id();
    pipe_pids().lock().unwrap().insert(h, (server, client));
}
pub(crate) fn pipe_server_pid_for_handle(h: u64) -> Option<u32> { pipe_server_pid(h) }
pub(crate) fn pipe_server_pid_for_name(bare: &str) -> u32 {
    let path = pipe_path(bare);
    windulator_sys::fs::read_to_string(pid_file(&path)).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0)
}
/// Client side: connect to the named pipe `bare` (after \\.\pipe\); returns fd.
pub(crate) fn pipe_connect(bare: &str) -> Option<i32> {
    // Retry briefly: the listener may be bound a moment after WaitNamedPipe.
    if std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() { eprintln!("[pipe] pipe_connect({}) -> {}", bare, pipe_path(bare)); }
    for _ in 0..200 {
        if let Some(fd) = windulator_sys::unix_connect(&pipe_path(bare)) { return Some(fd); }
        windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(2));
    }
    None
}

// ---- rpcrt4 -----------------------------------------------------------------------
extern "win64" fn rpc_uuid_create(out: *mut u8) -> i32 {
    if out.is_null() { return 87; }
    let mut b = [0u8; 16];
    let mut got = false;
    if let Ok(mut f) = windulator_sys::HostFile::open("/dev/urandom") {
        use std::io::Read;
        if f.read_exact(&mut b).is_ok() { got = true; }
    }
    if !got {
        let t = windulator_sys::time::SystemTime::now().duration_since(windulator_sys::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        let mut s = t ^ 0x9e37_79b9_7f4a_7c15;
        for x in b.iter_mut() { s ^= s << 13; s ^= s >> 7; s ^= s << 17; *x = s as u8; }
    }
    b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, 16); }
    0
}
fn guid_str(g: &[u8; 16], upper: bool, braces: bool) -> String {
    let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
    let d2 = u16::from_le_bytes([g[4], g[5]]);
    let d3 = u16::from_le_bytes([g[6], g[7]]);
    let s = format!("{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}", d1, d2, d3, g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]);
    let s = if upper { s.to_uppercase() } else { s };
    if braces { format!("{{{s}}}") } else { s }
}
fn parse_guid_str(s: &str) -> Option<[u8; 16]> {
    let t: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if t.len() != 32 { return None; }
    let b = |i: usize| -> u8 { u8::from_str_radix(&t[i..i+2], 16).ok().unwrap_or(0) };
    Some([b(6), b(4), b(2), b(0), b(10), b(8), b(14), b(12), b(16), b(18), b(20), b(22), b(24), b(26), b(28), b(30)])
}
static RPC_STRINGS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<usize, Vec<u8>>>> = std::sync::OnceLock::new();
fn rpc_strings() -> &'static std::sync::Mutex<std::collections::HashMap<usize, Vec<u8>>> { RPC_STRINGS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())) }
extern "win64" fn rpc_uuid_to_string_w(g: *const u8, out: *mut *mut u16) -> i32 {
    if g.is_null() || out.is_null() { return 87; }
    let b: [u8; 16] = unsafe { core::ptr::read(g as *const [u8; 16]) };
    let s = guid_str(&b, true, false);
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let bytes: Vec<u8> = w.iter().flat_map(|u| u.to_le_bytes()).collect();
    let p = bytes.as_ptr() as *mut u16;
    rpc_strings().lock().unwrap().insert(p as usize, bytes);
    unsafe { *out = p; }
    0
}
extern "win64" fn rpc_uuid_to_string_a(g: *const u8, out: *mut *mut u8) -> i32 {
    if g.is_null() || out.is_null() { return 87; }
    let b: [u8; 16] = unsafe { core::ptr::read(g as *const [u8; 16]) };
    let mut bytes = guid_str(&b, true, false).into_bytes(); bytes.push(0);
    let p = bytes.as_ptr() as *mut u8;
    rpc_strings().lock().unwrap().insert(p as usize, bytes);
    unsafe { *out = p; }
    0
}
extern "win64" fn rpc_uuid_from_string_w(s: *const u16, out: *mut u8) -> i32 {
    if s.is_null() || out.is_null() { return 87; }
    let st = win64_wstr(s);
    match parse_guid_str(&st) { Some(b) => { unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, 16); } 0 } None => 87 }
}
extern "win64" fn rpc_uuid_from_string_a(s: *const u8, out: *mut u8) -> i32 {
    if s.is_null() || out.is_null() { return 87; }
    let st = win64_cstr(s);
    match parse_guid_str(&st) { Some(b) => { unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, 16); } 0 } None => 87 }
}
extern "win64" fn rpc_string_free_w(s: *mut u16) -> i32 { rpc_strings().lock().unwrap().remove(&(s as usize)); 0 }
extern "win64" fn rpc_string_free_a(s: *mut u8) -> i32 { rpc_strings().lock().unwrap().remove(&(s as usize)); 0 }
extern "win64" fn rpc_uuid_equal(a: *const u8, b: *const u8, _status: *mut i32) -> i32 {
    if a.is_null() || b.is_null() { return 0; }
    (unsafe { core::slice::from_raw_parts(a, 16) == core::slice::from_raw_parts(b, 16) }) as i32
}
extern "win64" fn rpc_uuid_compare(a: *const u8, b: *const u8, _status: *mut i32) -> i32 {
    if a.is_null() || b.is_null() { return 0; }
    let (x, y) = (unsafe { core::slice::from_raw_parts(a, 16) }, unsafe { core::slice::from_raw_parts(b, 16) });
    for i in 0..16 { if x[i] != y[i] { return if x[i] < y[i] { -1 } else { 1 }; } }
    0
}
extern "win64" fn rpc_uuid_is_nil(g: *const u8, _status: *mut i32) -> i32 {
    if g.is_null() { return 1; }
    unsafe { core::slice::from_raw_parts(g, 16).iter().all(|&b| b == 0) as i32 }
}
extern "win64" fn rpc_uuid_create_sequential(out: *mut u8) -> i32 { rpc_uuid_create(out) }
extern "win64" fn rpc_uuid_hash(g: *const u8, _status: *mut i32) -> u16 {
    if g.is_null() { return 0; }
    let b = unsafe { core::slice::from_raw_parts(g, 16) };
    let mut h: u16 = 0; for &x in b { h = h.wrapping_mul(31).wrapping_add(x as u16); } h
}
extern "win64" fn rpc_not_supported() -> i32 { 0x16c9a0d6u32 as i32 /* RPC_S_NOT_SUPPORTED */ }
extern "win64" fn rpc_ok1(_a: usize) -> i32 { 0 }
extern "win64" fn rpc_ok2(_a: usize, _b: usize) -> i32 { 0 }
extern "win64" fn rpc_ok3(_a: usize, _b: usize, _c: usize) -> i32 { 0 }
extern "win64" fn rpc_ok4(_a: usize, _b: usize, _c: usize, _d: usize) -> i32 { 0 }
extern "win64" fn rpc_ok7(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize) -> i32 { 0 }
extern "win64" fn rpc_ok8(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize) -> i32 { 0 }
/// RpcBindingFromStringBindingW(string, RPC_BINDING_HANDLE*): null binding, S_OK.
/// RpcBindingFromStringBindingW(string, RPC_BINDING_HANDLE*): create a real
/// binding from "ncalrpc:[endpoint]" / "ncacn_np:[\\pipe\\x]" (P4.3b).
extern "win64" fn rpc_binding_from_string(s: *const u16, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 87; }
    let txt = if s.is_null() { String::new() } else { super::win64_wstr(s) };
    let Some(b) = super::ndr::parse_string_binding(&txt) else { unsafe { *out = core::ptr::null_mut(); } return 87; };
    let h = super::ndr::binding_new(b);
    unsafe { *out = h as *mut c_void; }
    0
}
extern "win64" fn rpc_binding_from_string_a(s: *const u8, out: *mut *mut c_void) -> i32 {
    let w: Vec<u16> = if s.is_null() { Vec::new() } else { win64_cstr(s).encode_utf16().chain(Some(0)).collect() };
    rpc_binding_from_string(if s.is_null() { core::ptr::null() } else { w.as_ptr() }, out)
}
extern "win64" fn rpc_binding_free(p: *mut *mut c_void) -> i32 { if !p.is_null() { unsafe { *p = core::ptr::null_mut(); } } 0 }
/// RpcStringBindingComposeW(obj_uuid, protseq, network_addr, endpoint, options, *out)
/// builds "protseq:[endpoint]" (ncalrpc:[x] etc.) in an allocated string.
extern "win64" fn rpc_string_binding_compose_w(_obj: *const u16, protseq: *const u16, _net: *const u16, endpoint: *const u16, _opts: *const u16, out: *mut *mut u16) -> i32 {
    if out.is_null() { return 87; }
    let ps = if protseq.is_null() { "ncalrpc".to_string() } else { super::win64_wstr(protseq) };
    let ep = if endpoint.is_null() { String::new() } else { super::win64_wstr(endpoint) };
    let s = if ep.is_empty() { format!("{ps}:") } else { format!("{ps}:[{ep}]") };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let p = unsafe { windulator_sys::libc::malloc(w.len() * 2) } as *mut u16;
    if p.is_null() { return 14; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); *out = p; }
    0
}
extern "win64" fn rpc_string_binding_compose_a(obj: *const u8, protseq: *const u8, net: *const u8, endpoint: *const u8, opts: *const u8, out: *mut *mut u8) -> i32 {
    let conv = |p: *const u8| -> Vec<u16> { if p.is_null() { Vec::new() } else { win64_cstr(p).encode_utf16().chain(Some(0)).collect() } };
    let (po, pp, pn, pe, px) = (conv(obj), conv(protseq), conv(net), conv(endpoint), conv(opts));
    let mut wo: *mut u16 = core::ptr::null_mut();
    let r = rpc_string_binding_compose_w(if obj.is_null() { core::ptr::null() } else { po.as_ptr() }, if protseq.is_null() { core::ptr::null() } else { pp.as_ptr() }, if net.is_null() { core::ptr::null() } else { pn.as_ptr() }, if endpoint.is_null() { core::ptr::null() } else { pe.as_ptr() }, if opts.is_null() { core::ptr::null() } else { px.as_ptr() }, &mut wo);
    if r == 0 && !wo.is_null() && !out.is_null() {
        let ws = win64_wstr(wo);
        let b = ws.into_bytes(); let mut v = b; v.push(0);
        let p = unsafe { windulator_sys::libc::malloc(v.len()) };
        unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len()); *out = p; windulator_sys::libc::free(wo as *mut u8); }
    }
    r
}

pub(crate) fn ipc_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("CreateNamedPipeW", ipc_create_named_pipe_w as usize),
        ("ConnectNamedPipe", ipc_connect_named_pipe as usize),
        ("DisconnectNamedPipe", ipc_disconnect_named_pipe as usize),
        ("WaitNamedPipeW", ipc_wait_named_pipe_w as usize),
    ]
}
pub(crate) fn rpc_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("UuidCreate", rpc_uuid_create as usize),
        ("UuidCreateSequential", rpc_uuid_create_sequential as usize),
        ("UuidToStringW", rpc_uuid_to_string_w as usize),
        ("UuidToStringA", rpc_uuid_to_string_a as usize),
        ("UuidFromStringW", rpc_uuid_from_string_w as usize),
        ("UuidFromStringA", rpc_uuid_from_string_a as usize),
        ("RpcStringFreeW", rpc_string_free_w as usize),
        ("RpcStringFreeA", rpc_string_free_a as usize),
        ("UuidEqual", rpc_uuid_equal as usize),
        ("UuidCompare", rpc_uuid_compare as usize),
        ("UuidIsNil", rpc_uuid_is_nil as usize),
        ("UuidHash", rpc_uuid_hash as usize),
        ("RpcBindingFromStringBindingW", rpc_binding_from_string as usize),
        ("RpcBindingFromStringBindingA", rpc_binding_from_string_a as usize),
        ("RpcStringBindingComposeW", rpc_string_binding_compose_w as usize),
        ("RpcStringBindingComposeA", rpc_string_binding_compose_a as usize),
        ("RpcBindingFree", rpc_binding_free as usize),
        ("RpcBindingSetAuthInfoExW", rpc_ok7 as usize),
        ("RpcServerRegisterIf", rpc_ok3 as usize),
        ("RpcServerRegisterIf2", rpc_ok7 as usize),
        ("RpcServerRegisterIf3", rpc_ok8 as usize),
        ("RpcServerUseProtseqEpW", rpc_ok4 as usize),
        ("RpcServerUseProtseqW", rpc_ok3 as usize),
        ("RpcServerListen", rpc_ok3 as usize),
        ("RpcMgmtStopServerListening", rpc_ok1 as usize),
        ("RpcServerUnregisterIf", rpc_ok3 as usize),
        ("NdrClientCall2", rpc_not_supported as usize),
        ("NdrClientCall3", rpc_not_supported as usize),
        ("I_RpcExceptionFilter", rpc_ok1 as usize),
    ]
}
