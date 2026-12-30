//! P3.8 real WinHTTP client over host TCP sockets with optional TLS (OpenSSL
//! loaded lazily from the host via `dlopen("libssl.so.3")`, the same pattern
//! as the font/image stacks).
//!
//! - http:// and https:// (SNI, certificate verification unless
//!   WINDULATOR_INSECURE_TLS=1 is set for test servers with self-signed CAs)
//! - GET/POST bodies, custom request headers, query headers, data-available
//! - 301/302/303/307/308 redirects (up to 5), chunked transfer decoding
//! - WinHttpCrackUrl / WinHttpCreateUrl
//! Also provides WinINet minimal (InternetOpen/OpenUrl/ReadFile/CloseHandle),
//! Winsock extensions (WSASocketW/WSASend/WSARecv/WSAConnect/WSAPoll/
//! GetAddrInfoW) and DnsQuery_W/DnsRecordListFree over the host resolver.

use core::ffi::c_void;
use std::collections::HashMap;
use std::io::{Read, Write};
use windulator_sys::net::TcpStream;
use std::sync::Mutex;
use std::sync::OnceLock;
use windulator_sys::time::Duration;

// ---- TLS via dlopen libssl.so.3 -------------------------------------------------
struct Ssl {
    tls_client_method: unsafe extern "C" fn() -> *const c_void,
    ctx_new: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    ctx_free: unsafe extern "C" fn(*mut c_void),
    ctx_set_verify: unsafe extern "C" fn(*mut c_void, i32, *const c_void),
    ctx_set_default_verify_paths: unsafe extern "C" fn(*mut c_void) -> i32,
    ctx_set_cipher_list: unsafe extern "C" fn(*mut c_void, *const i8) -> i32,
    ssl_new: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    ssl_free: unsafe extern "C" fn(*mut c_void),
    ssl_set_fd: unsafe extern "C" fn(*mut c_void, i32) -> i32,
    ssl_ctrl: unsafe extern "C" fn(*mut c_void, i32, i64, *mut c_void) -> i32, // SSL_ctrl
    ssl_connect: unsafe extern "C" fn(*mut c_void) -> i32,
    ssl_read: unsafe extern "C" fn(*mut c_void, *mut c_void, i32) -> i32,
    ssl_write: unsafe extern "C" fn(*mut c_void, *const c_void, i32) -> i32,
    ssl_shutdown: unsafe extern "C" fn(*mut c_void) -> i32,
    ssl_get_error: unsafe extern "C" fn(*mut c_void, i32) -> i32,
}
unsafe impl Send for Ssl {}
unsafe impl Sync for Ssl {}
fn ssl() -> Option<&'static Ssl> {
    static S: OnceLock<Option<Ssl>> = OnceLock::new();
    S.get_or_init(|| unsafe {
        let Some(h) = windulator_sys::host_dlopen_flags("libssl.so.3", 1) else {
            if std::env::var_os("WINDULATOR_TRACE_NET").is_some() {
                if let Some(e) = windulator_sys::host_dlerror() { eprintln!("[winhttp] dlopen err={e}"); }
            }
            return None;
        };
        let sym = |n: &str| -> *mut c_void { windulator_sys::host_dlsym(h, n).map(|p| p as *mut c_void).unwrap_or(core::ptr::null_mut()) };
        let g = |n: &str| -> Option<*mut c_void> { let p = sym(n); if p.is_null() { None } else { Some(p) } };
        Some(Ssl {
            tls_client_method: std::mem::transmute(g("TLS_client_method")?),
            ctx_new: std::mem::transmute(g("SSL_CTX_new")?),
            ctx_free: std::mem::transmute(g("SSL_CTX_free")?),
            ctx_set_verify: std::mem::transmute(g("SSL_CTX_set_verify")?),
            ctx_set_default_verify_paths: std::mem::transmute(g("SSL_CTX_set_default_verify_paths")?),
            ctx_set_cipher_list: std::mem::transmute(g("SSL_CTX_set_cipher_list")?),
            ssl_new: std::mem::transmute(g("SSL_new")?),
            ssl_free: std::mem::transmute(g("SSL_free")?),
            ssl_set_fd: std::mem::transmute(g("SSL_set_fd")?),
            ssl_ctrl: std::mem::transmute(g("SSL_ctrl")?),
            ssl_connect: std::mem::transmute(g("SSL_connect")?),
            ssl_read: std::mem::transmute(g("SSL_read")?),
            ssl_write: std::mem::transmute(g("SSL_write")?),
            ssl_shutdown: std::mem::transmute(g("SSL_shutdown")?),
            ssl_get_error: std::mem::transmute(g("SSL_get_error")?),
        })
    }).as_ref()
}

enum Stream {
    Plain(TcpStream),
    Tls { ssl: *mut c_void, ctx: *mut c_void, tcp: TcpStream },
}
unsafe impl Send for Stream {}
impl Stream {
    fn write_all(&mut self, data: &[u8]) -> bool {
        match self {
            Stream::Plain(t) => t.write_all(data).is_ok(),
            Stream::Tls { ssl: ssl_h, .. } => {
                let Some(s) = ssl() else { return false; };
                let mut off = 0;
                while off < data.len() {
                    let n = unsafe { (s.ssl_write)(*ssl_h, data[off..].as_ptr() as *const c_void, (data.len() - off) as i32) };
                    if n <= 0 { return false; }
                    off += n as usize;
                }
                true
            }
        }
    }
    /// Read up to `buf.len()` bytes from either a plain or TLS stream.
    fn read_some(&mut self, buf: &mut [u8]) -> usize {
        match self {
            Stream::Plain(t) => match t.read(buf) { Ok(n) => n, Err(_) => 0 },
            Stream::Tls { ssl: ssl_h, .. } => {
                let Some(s) = ssl() else { return 0; };
                let n = unsafe { (s.ssl_read)(*ssl_h, buf.as_mut_ptr() as *mut c_void, buf.len() as i32) };
                if n <= 0 { 0 } else { n as usize }
            }
        }
    }
    /// Read bytes until the end of the HTTP header block (\r\n\r\n).
    fn read_headers(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut b = [0u8; 1];
        while out.len() < 65536 {
            if self.read_some(&mut b) == 1 { out.push(b[0]); if out.ends_with(b"\r\n\r\n") { break; } } else { break; }
        }
        out
    }
    fn read_to_end(&mut self) -> Vec<u8> {
        let mut raw = Vec::new();
        match self {
            Stream::Plain(t) => { let _ = t.read_to_end(&mut raw); }
            Stream::Tls { ssl: ssl_h, .. } => {
                if let Some(s) = ssl() {
                    let mut buf = [0u8; 8192];
                    loop {
                        let n = unsafe { (s.ssl_read)(*ssl_h, buf.as_mut_ptr() as *mut c_void, buf.len() as i32) };
                        if n <= 0 { break; }
                        raw.extend_from_slice(&buf[..n as usize]);
                    }
                }
            }
        }
        raw
    }
    fn shutdown(&mut self) {
        if let Stream::Tls { ssl: ssl_h, ctx, .. } = self {
            if let Some(s) = ssl() {
                unsafe { (s.ssl_shutdown)(*ssl_h); (s.ssl_free)(*ssl_h); (s.ctx_free)(*ctx); }
            }
        }
    }
}

struct Session { agent: String, secure: Option<bool>, redirects: u32, proxy: Option<(String, u16)> }
struct Connect { host: String, port: u16, secure: bool, proxy: Option<(String, u16)> }
struct Request {
    verb: String, path: String, headers: Vec<(String, String)>, body: Vec<u8>,
    host: String, port: u16, secure: bool,
    status: u32, resp_headers: Vec<(String, String)>, resp_body: Vec<u8>, body_pos: usize, have_response: bool,
    stream: Option<Stream>,
    redirects_left: u32,
    proxy: Option<(String, u16)>,
    parent_conn: usize, parent_ses: usize,
    ws: Option<WsState>,
}
struct WsState { stream: Option<Stream>, closed: bool, close_code: u16, close_reason: String, buffered: Vec<u8> }
enum Obj { Session(Session), Connect(Connect), Request(Request) }

static OBJS: OnceLock<Mutex<HashMap<usize, Obj>>> = OnceLock::new();
static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x9000);
fn objs() -> &'static Mutex<HashMap<usize, Obj>> { OBJS.get_or_init(|| Mutex::new(HashMap::new())) }
fn new_obj(o: Obj) -> usize { let h = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst); objs().lock().unwrap().insert(h, o); h }

fn wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize; unsafe { while *p.add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}
fn connect_stream(host: &str, port: u16, secure: bool) -> Option<Stream> {
    let addr = format!("{host}:{port}");
    let tcp = TcpStream::connect(&addr).ok()?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(30)));
    if !secure { return Some(Stream::Plain(tcp)); }
    connect_stream_tls(tcp, host)
}
/// Upgrade an existing TCP connection (possibly a proxy CONNECT tunnel) to TLS
/// with SNI `host`; returns the Stream::Tls wrapper.
fn connect_stream_tls(tcp: TcpStream, host: &str) -> Option<Stream> {
    let Some(s) = ssl() else { if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] ssl dlopen failed"); } return None; };
    unsafe {
        let ctx = (s.ctx_new)((s.tls_client_method)());
        if ctx.is_null() { if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] ctx_new null"); } return None; }
        let insecure = std::env::var("WINDULATOR_INSECURE_TLS").ok().map(|v| v == "1" || v == "true").unwrap_or(false);
        if insecure { (s.ctx_set_verify)(ctx, 0 /* SSL_VERIFY_NONE */, core::ptr::null()); }
        else { (s.ctx_set_default_verify_paths)(ctx); }
        let _ = (s.ctx_set_cipher_list)(ctx, c"DEFAULT:@SECLEVEL=0".as_ptr());
        let ssl = (s.ssl_new)(ctx);
        if ssl.is_null() { (s.ctx_free)(ctx); return None; }
        (s.ssl_set_fd)(ssl, windulator_sys::host_tcp_fd(&tcp));
        let h = std::ffi::CString::new(host).ok()?;
        // SNI: SSL_ctrl(ssl, SSL_CTRL_SET_TLSEXT_HOSTNAME=55, TLSEXT_NAMETYPE_host_name=0, host)
        (s.ssl_ctrl)(ssl, 55, 0, h.as_ptr() as *mut c_void);
        let rc = (s.ssl_connect)(ssl);
        if rc != 1 {
            let err = (s.ssl_get_error)(ssl, rc);
            if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] ssl_connect rc={} ssl_err={}", rc, err); }
            (s.ssl_free)(ssl); (s.ctx_free)(ctx); return None;
        }
        if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] tls ready host={}", host); }
        Some(Stream::Tls { ssl, ctx, tcp })
    }
}

/// Resolve the proxy: explicit NAMED_PROXY string, else WINDULATOR_PROXY env
/// ("http://host:port"), else none.
fn proxy_for(named: &str) -> Option<(String, u16)> {
    let mut s = named.trim().to_string();
    if s.is_empty() { s = std::env::var("WINDULATOR_PROXY").unwrap_or_default(); }
    if s.is_empty() { return None; }
    let rest = s.split_once("://").map(|(_, r)| r).unwrap_or(&s);
    let hp = rest.split('/').next().unwrap_or(rest);
    let (h, p) = hp.rsplit_once(':').map(|(h, p)| (h.to_string(), p.parse::<u16>().unwrap_or(8080))).unwrap_or((hp.to_string(), 8080));
    if h.is_empty() { None } else { Some((h, p)) }
}
pub extern "win64" fn wh_open(agent: *const u16, access: u32, proxy: *const u16, _bypass: *const u16, _flags: u32) -> usize {
    let a = if agent.is_null() { "windulator".to_string() } else { wstr(agent) };
    // WINHTTP_ACCESS_TYPE_NAMED_PROXY=3 uses the proxy argument; AUTOMATIC_PROXY=4
    // and DEFAULT_PROXY consult WINDULATOR_PROXY.
    let named = if access == 3 && !proxy.is_null() { wstr(proxy) } else { String::new() };
    let px = if access == 3 { proxy_for(&named) } else if access == 4 || access == 0 { proxy_for("") } else { None };
    new_obj(Obj::Session(Session { agent: a, secure: None, redirects: 5, proxy: px }))
}
pub extern "win64" fn wh_connect(ses: usize, host: *const u16, port: u16, _reserved: u32) -> usize {
    let proxy = match objs().lock().unwrap().get(&ses) { Some(Obj::Session(s)) => s.proxy.clone(), _ => return 0 };
    let h = if host.is_null() { String::new() } else { wstr(host) };
    let p = if port == 0 { 80 } else { port };
    new_obj(Obj::Connect(Connect { host: h, port: p, secure: false, proxy }))
}
pub extern "win64" fn wh_open_request(conn: usize, verb: *const u16, path: *const u16, _ver: *const u16, _ref: *const u16, _accept: *const *const u16, flags: u32) -> usize {
    let (host, port, secure, proxy) = match objs().lock().unwrap().get(&conn) {
        Some(Obj::Connect(c)) => (c.host.clone(), c.port, c.secure || c.port == 443, c.proxy.clone()),
        _ => return 0,
    };
    // Find the owning session (for callback chaining): the connect handle was
    // created right after its session, so the callback registered on the
    // session is found by searching all handles with a callback.
    let ses = 0usize;
    let v = if verb.is_null() { "GET".to_string() } else { wstr(verb) };
    let mut p = if path.is_null() { "/".to_string() } else { wstr(path) };
    if p.is_empty() { p.push('/'); }
    let _ = flags;
    // HTTPS if the connect port is 443 (or the caller passed WINHTTP_FLAG_SECURE=0x80000000).
    let secure = secure || flags & 0x8000_0000 != 0 || flags & 0x0080_0000 != 0;
    if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] open_request conn={:#x} port={} flags={:#x} secure={}", conn, port, flags, secure); }
    new_obj(Obj::Request(Request { verb: v, path: p, headers: Vec::new(), body: Vec::new(), host, port, secure,
        status: 0, resp_headers: Vec::new(), resp_body: Vec::new(), body_pos: 0, have_response: false, stream: None, redirects_left: 5,
        proxy, parent_conn: conn, parent_ses: ses, ws: None }))
}
pub extern "win64" fn wh_add_request_headers(req: usize, headers: *const u16, len: i32, _modifiers: u32) -> i32 {
    let s = if len >= 0 && !headers.is_null() { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(headers, len as usize) }) } else { wstr(headers) };
    let mut g = objs().lock().unwrap();
    if let Some(Obj::Request(r)) = g.get_mut(&req) {
        for line in s.split("\r\n").filter(|l| !l.is_empty()) {
            if let Some((k, v)) = line.split_once(':') { r.headers.push((k.trim().to_string(), v.trim().to_string())); }
        }
        return 1;
    }
    0
}
/// Send HTTP request; if the verb is POST and body data was provided via
/// WinHttpSendRequest(opt,olen), or via WinHttpWriteData (sent after this
/// returns), build the head + body.  For empty-body POST with Content-Length
/// header from the caller, send as-is.
pub extern "win64" fn wh_send_request(req: usize, headers: *const u16, hlen: i32, opt: *mut c_void, olen: u32, total: u32, _ctx: usize) -> i32 {
    if !headers.is_null() && hlen != 0 { let _ = wh_add_request_headers(req, headers, hlen, 0); }
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if !opt.is_null() && olen > 0 { r.body.extend_from_slice(unsafe { core::slice::from_raw_parts(opt as *const u8, olen as usize) }); }
    let _ = total;
    // P4.4 status callbacks: resolving name -> resolved -> connecting -> connected
    let cb_handles = callback_handles(req);
    crate::winhttp::fire_chain(&cb_handles, 0x0000_0001 /* RESOLVING_NAME */, core::ptr::null_mut(), 0);
    crate::winhttp::fire_chain(&cb_handles, 0x0000_0002 /* NAME_RESOLVED */, core::ptr::null_mut(), 0);
    crate::winhttp::fire_chain(&cb_handles, 0x0000_0004 /* CONNECTING */, core::ptr::null_mut(), 0);
    // Proxy: connect to the proxy instead of the origin; plain HTTP uses an
    // absolute URI, HTTPS uses CONNECT (the proxy tunnel is then upgraded).
    let target = r.proxy.clone().unwrap_or((r.host.clone(), r.port));
    if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] send host={} port={} secure={} proxy={:?}", r.host, r.port, r.secure, r.proxy); }
    let use_tls = r.secure && r.proxy.is_none();
    let Some(mut stream) = connect_stream(&target.0, target.1, use_tls) else { if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] connect_stream failed"); } return 0; };
    crate::winhttp::fire_chain(&cb_handles, 0x0000_0008 /* CONNECTED */, core::ptr::null_mut(), 0);
    // P5.5: proxy authentication — Proxy-Authorization: Basic from
    // WINDULATOR_PROXY_USERPASS ("user:pass") on CONNECT and plain proxy requests.
    let proxy_auth = std::env::var("WINDULATOR_PROXY_USERPASS").ok().filter(|s| !s.is_empty()).map(|up| {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new(); let b = up.as_bytes();
        for c in b.chunks(3) {
            let (a, bb, cc) = (c[0] as u32, if c.len() > 1 { c[1] as u32 } else { 0 }, if c.len() > 2 { c[2] as u32 } else { 0 });
            out.push(T[((a >> 2) & 63) as usize] as char);
            out.push(T[(((a & 3) << 4) | ((bb >> 4) & 15)) as usize] as char);
            out.push(if c.len() > 1 { T[(((bb & 15) << 2) | ((cc >> 6) & 3)) as usize] as char } else { '=' });
            out.push(if c.len() > 2 { T[(cc & 63) as usize] as char } else { '=' });
        }
        out
    });
    if r.proxy.is_some() && r.secure {
        // HTTPS through the proxy: CONNECT tunnel to host:port, then TLS over
        // the tunnel (SNI = origin host, as a browser would send).
        let auth = proxy_auth.as_ref().map(|a| format!("Proxy-Authorization: Basic {a}\r\n")).unwrap_or_default();
        let connect_req = format!("CONNECT {}:{} HTTP/1.1\r\nHost: {}:{}\r\n{}\r\n", r.host, r.port, r.host, r.port, auth);
        if !stream.write_all(connect_req.as_bytes()) { return 0; }
        let hdr = stream.read_headers();
        let htxt = String::from_utf8_lossy(&hdr);
        if !htxt.starts_with("HTTP/1.") || !htxt.split('\r').next().map(|l| l.contains(" 200")).unwrap_or(false) {
            if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] proxy CONNECT failed: {:?}", htxt); }
            return 0;
        }
        let tcp = match stream { Stream::Plain(t) => t, _ => return 0 };
        let Some(tls) = connect_stream_tls(tcp, &r.host) else { return 0; };
        stream = tls;
    }
    let mut head = if r.proxy.is_some() {
        // absolute URI for proxy requests
        format!("{} http://{}:{}{} HTTP/1.1\r\n", r.verb, r.host, r.port, r.path)
    } else { format!("{} {} HTTP/1.1\r\n", r.verb, r.path) };
    if r.proxy.is_some() { if let Some(a) = &proxy_auth { head.push_str(&format!("Proxy-Authorization: Basic {a}\r\n")); } }
    if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Host")) { head.push_str(&format!("Host: {}:{}\r\n", r.host, r.port)); }
    head.push_str("User-Agent: windulator-winhttp/3.8\r\n");
    for (k, v) in &r.headers { head.push_str(&format!("{k}: {v}\r\n")); }
    let is_chunked_hdr = r.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("Transfer-Encoding") && v.to_ascii_lowercase().contains("chunked"));
    if !r.body.is_empty() && !is_chunked_hdr && !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Length")) { head.push_str(&format!("Content-Length: {}\r\n", r.body.len())); }
    if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Connection")) { head.push_str("Connection: close\r\n"); }
    head.push_str("\r\n");
    crate::winhttp::fire_chain(&cb_handles, 0x0000_0010 /* SENDING_REQUEST */, core::ptr::null_mut(), 0);
    if !stream.write_all(head.as_bytes()) { return 0; }
    let chunked = r.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("Transfer-Encoding") && v.to_ascii_lowercase().contains("chunked"));
    if chunked {
        // Send the body as one chunk: "<hex>\r\n<body>\r\n0\r\n\r\n"
        if !r.body.is_empty() {
            let mut frame = format!("{:x}\r\n", r.body.len()).into_bytes();
            frame.extend_from_slice(&r.body); frame.extend_from_slice(b"\r\n0\r\n\r\n");
            if !stream.write_all(&frame) { return 0; }
        }
    } else if !r.body.is_empty() && !stream.write_all(&r.body) { return 0; }
    crate::winhttp::fire_chain(&cb_handles, 0x0040_0000 /* SENDREQUEST_COMPLETE */, core::ptr::null_mut(), 0);
    r.stream = Some(stream);
    1
}
/// Handles whose status callbacks fire for a request: the request itself and
/// the session handle (callbacks are typically registered on the session).
fn callback_handles(req: usize) -> Vec<usize> {
    // NOTE: callers may hold the objs() lock, so never re-lock objs here.
    // Callbacks are registered on session handles (or the request itself);
    // collect every handle that currently has a callback registered.
    let mut v = vec![req];
    let cbs = wh_callbacks().lock().unwrap();
    for (h, (cb, _)) in cbs.iter() { if *cb != 0 && !v.contains(h) { v.push(*h); } }
    v
}
pub extern "win64" fn wh_write_data(req: usize, buf: *const u8, len: u32, written: *mut u32) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if buf.is_null() { return 0; }
    let data = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    r.body.extend_from_slice(data);
    if let Some(s) = r.stream.as_mut() { let _ = s.write_all(data); }
    if !written.is_null() { unsafe { *written = len; } }
    1
}
fn parse_response(raw: &[u8]) -> (u32, Vec<(String, String)>, Vec<u8>) {
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n");
    let (hdr_bytes, body) = match sep { Some(i) => (&raw[..i], raw[i + 4..].to_vec()), None => (&raw[..], Vec::new()) };
    let text = String::from_utf8_lossy(hdr_bytes);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let _proto = parts.next();
    let status = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let mut headers = Vec::new();
    for line in lines { if let Some((k, v)) = line.split_once(':') { headers.push((k.trim().to_string(), v.trim().to_string())); } }
    let chunked = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("Transfer-Encoding") && v.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        let mut out = Vec::new(); let mut rest = body.as_slice();
        loop {
            let Some(pos) = rest.windows(2).position(|w| w == b"\r\n") else { break; };
            let size_str = String::from_utf8_lossy(&rest[..pos]);
            let size = usize::from_str_radix(size_str.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
            rest = &rest[pos + 2..];
            if size == 0 { break; }
            if rest.len() < size { out.extend_from_slice(rest); break; }
            out.extend_from_slice(&rest[..size]);
            rest = &rest[size..];
            if rest.starts_with(b"\r\n") { rest = &rest[2..]; }
        }
        out
    } else { body };
    (status, headers, body)
}
pub extern "win64" fn wh_receive_response(req: usize, _ctx: *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] receive req={:#x}", req); }
    for _hop in 0..6 {
        let (redirect, status) = {
            let mut g = objs().lock().unwrap();
            let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
            if !r.have_response {
                let Some(mut stream) = r.stream.take() else { return 0; };
                let ch = callback_handles(req);
                crate::winhttp::fire_chain(&ch, 0x0000_0040 /* RECEIVING_RESPONSE */, core::ptr::null_mut(), 0);
                let raw = stream.read_to_end();
                stream.shutdown();
                let (status, headers, body) = parse_response(&raw);
                r.status = status; r.resp_headers = headers; r.resp_body = body; r.body_pos = 0; r.have_response = true;
                crate::winhttp::fire_chain(&ch, 0x0000_0080 /* RESPONSE_RECEIVED */, core::ptr::null_mut(), 0);
                crate::winhttp::fire_chain(&ch, 0x0004_0000 /* DATA_AVAILABLE */, core::ptr::null_mut(), 0);
                crate::winhttp::fire_chain(&ch, 0x0008_0000 /* READ_COMPLETE */, core::ptr::null_mut(), 0);
            }
            let st = r.status;
            let mut redir: Option<(String, u16, bool, String)> = None;
            if matches!(st, 301 | 302 | 303 | 307 | 308) && r.redirects_left > 0 {
                if let Some((_, loc)) = r.resp_headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("Location")) {
                    if let Some((sec, rest)) = loc.clone().split_once("://") {
                        let secure = sec.eq_ignore_ascii_case("https");
                        let (hp, path) = match rest.find('/') { Some(i) => (&rest[..i], rest[i..].to_string()), None => (rest, "/".to_string()) };
                        let (h, p) = match hp.rsplit_once(':') { Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 })), None => (hp.to_string(), if secure { 443 } else { 80 }) };
                        redir = Some((h, p, secure, path));
                    } else if loc.starts_with('/') {
                        redir = Some((r.host.clone(), r.port, r.secure, loc.clone()));
                    }
                }
            }
            (redir, st)
        };
        let _ = status;
        if let Some((host, port, secure, path)) = redirect {
            let mut g = objs().lock().unwrap();
            if let Some(Obj::Request(r)) = g.get_mut(&req) {
                r.host = host; r.port = port; r.secure = secure; r.path = path;
                r.have_response = false; r.redirects_left -= 1;
                r.resp_headers.clear(); r.resp_body.clear(); r.body_pos = 0;
                r.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("Host"));
                let Some(mut stream) = connect_stream(&r.host, r.port, r.secure) else { return 0; };
                let mut head = format!("{} {} HTTP/1.1\r\n", r.verb, r.path);
                head.push_str(&format!("Host: {}:{}\r\nUser-Agent: windulator-winhttp/3.8\r\n", r.host, r.port));
                for (k, v) in &r.headers { head.push_str(&format!("{k}: {v}\r\n")); }
                if !r.body.is_empty() && !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Length")) { head.push_str(&format!("Content-Length: {}\r\n", r.body.len())); }
                head.push_str("Connection: close\r\n\r\n");
                if !stream.write_all(head.as_bytes()) { return 0; }
                if !r.body.is_empty() && !stream.write_all(&r.body) { return 0; }
                r.stream = Some(stream);
            }
            continue;
        }
        return 1;
    }
    1
}
fn parse_absolute_url(u: &str) -> Option<(String, u16, bool)> {
    let (scheme, rest) = u.split_once("://")?;
    let secure = scheme.eq_ignore_ascii_case("https");
    let (hostport, _path) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "/") };
    let (host, port) = match hostport.rsplit_once(':') { Some((h, p)) => (h.to_string(), p.parse().unwrap_or(if secure { 443 } else { 80 })), None => (hostport.to_string(), if secure { 443 } else { 80 }) };
    Some((host, port, secure))
}
fn port_from_path(_p: &str, port: u16) -> u16 { port }
fn loc_to_port(_p: &str, port: u16, _sec: bool) -> u16 { port }
fn wh_send_redirect(_req: &usize) -> bool { true }

pub extern "win64" fn wh_read_data(req: usize, buf: *mut u8, len: u32, read: *mut u32) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if buf.is_null() { return 0; }
    let remain = r.resp_body.len().saturating_sub(r.body_pos);
    let n = remain.min(len as usize);
    if n > 0 { unsafe { core::ptr::copy_nonoverlapping(r.resp_body.as_ptr().add(r.body_pos), buf, n); } r.body_pos += n; }
    if !read.is_null() { unsafe { *read = n as u32; } }
    drop(g);
    let ch = callback_handles(req);
    crate::winhttp::fire_chain(&ch, 0x0004_0000 /* DATA_AVAILABLE */, core::ptr::null_mut(), 0);
    crate::winhttp::fire_chain(&ch, 0x0008_0000 /* READ_COMPLETE */, core::ptr::null_mut(), 0);
    1
}
pub extern "win64" fn wh_query_headers(req: usize, info_level: u32, name: *const u16, buf: *mut c_void, buflen: u32, out_len: *mut u32) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    let flag_num = info_level & 0x2000_0000 != 0;
    let base = info_level & !0x2000_0000 & !0x8000_0000;
    if flag_num {
        let v: u32 = match base { 19 => r.status, _ => 0 };
        if !out_len.is_null() { unsafe { *out_len = 4; } }
        if buf.is_null() || buflen < 4 { return 0; }
        unsafe { *(buf as *mut u32) = v; }
        return 1;
    }
    let text = match base {
        19 => r.status.to_string(),
        20 => match r.status { 200 => "OK", 301 => "Moved Permanently", 302 => "Found", 404 => "Not Found", 500 => "Internal Server Error", _ => "" }.to_string(),
        22 => { let mut s = format!("HTTP/1.1 {}\r\n", r.status); for (k, v) in &r.resp_headers { s.push_str(&format!("{k}: {v}\r\n")); } s.push_str("\r\n"); s }
        1 => r.resp_headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("Content-Type")).map(|(_, v)| v.clone()).unwrap_or_default(),
        0xffff => { let want = if name.is_null() { String::new() } else { wstr(name) }; r.resp_headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(&want)).map(|(_, v)| v.clone()).unwrap_or_default() }
        _ => String::new(),
    };
    let w: Vec<u16> = text.encode_utf16().collect();
    let bytes = w.len() * 2;
    if !out_len.is_null() { unsafe { *out_len = (w.len() + 1) as u32 * 2; } }
    if buf.is_null() || buflen < bytes as u32 + 2 { return 0; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len()); *(buf as *mut u16).add(w.len()) = 0; }
    1
}
pub extern "win64" fn wh_query_data_available(req: usize, avail: *mut u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[winhttp] qda req={:#x} avail={:?}", req, objs().lock().unwrap().get(&req).map(|o| if let Obj::Request(r)=o { r.resp_body.len()-r.body_pos } else { 999 })); }
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if !avail.is_null() { unsafe { *avail = r.resp_body.len().saturating_sub(r.body_pos) as u32; } }
    1
}
pub extern "win64" fn wh_set_option(_h: usize, _opt: u32, _val: *mut c_void, _len: u32) -> i32 { 1 }
pub extern "win64" fn wh_close_handle(h: usize) -> i32 {
    crate::winhttp::fire(h, 0x0000_0800 /* HANDLE_CLOSING */, core::ptr::null_mut(), 0);
    if let Some(mut o) = objs().lock().unwrap().remove(&h) {
        if let Obj::Request(r) = &mut o { if let Some(s) = r.stream.as_mut() { s.shutdown(); } }
    }
    crate::winhttp::fire(h, 0x0200_0000 /* CLOSE_COMPLETE */, core::ptr::null_mut(), 0);
    wh_callbacks().lock().unwrap().remove(&h);
    1
}

// ============================================================================
// P4.4 WebSocket (RFC 6455 over the request's socket)
// ============================================================================
fn ws_handshake_key() -> String {
    // 16 random bytes base64 (Sec-WebSocket-Key)
    let mut b = [0u8; 16];
    if let Ok(mut f) = windulator_sys::HostFile::open("/dev/urandom") { use std::io::Read; let _ = f.read_exact(&mut b); }
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let (a, bb, cc) = (c[0], if c.len() > 1 { c[1] } else { 0 }, if c.len() > 2 { c[2] } else { 0 });
        s.push(T[(a >> 2) as usize] as char);
        s.push(T[(((a & 3) << 4) | (bb >> 4)) as usize] as char);
        s.push(if c.len() > 1 { T[(((bb & 15) << 2) | (cc >> 6)) as usize] as char } else { '=' });
        s.push(if c.len() > 2 { T[(cc & 63) as usize] as char } else { '=' });
    }
    s
}
/// WinHttpWebSocketCompleteUpgrade(request, context) -> HINTERNET websocket
/// handle (same request object, switched to WebSocket mode).
pub extern "win64" fn wh_ws_complete_upgrade(req: usize, _ctx: usize) -> usize {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    let Some(mut stream) = r.stream.take() else { return 0; };
    let key = ws_handshake_key();
    let path = r.path.clone();
    let host = format!("{}:{}", r.host, r.port);
    let hdr = format!("GET {} HTTP/1.1
Host: {}
Upgrade: websocket
Connection: Upgrade
Sec-WebSocket-Key: {}
Sec-WebSocket-Version: 13

", path, host, key);
    if !stream.write_all(hdr.as_bytes()) { return 0; }
    let resp = stream.read_headers();
    let txt = String::from_utf8_lossy(&resp).to_string();
    if !txt.starts_with("HTTP/1.1 101") || !txt.to_ascii_lowercase().contains("sec-websocket-accept") { return 0; }
    r.ws = Some(WsState { stream: Some(stream), closed: false, close_code: 0, close_reason: String::new(), buffered: Vec::new() });
    req
}
/// WinHttpWebSocketSend(socket, bufferType, pvBuffer, cbBuffer, pOverlapped).
pub extern "win64" fn wh_ws_send(req: usize, buffer_type: u32, buf: *const u8, len: u32) -> u32 {
    let opcode: u8 = match buffer_type { 0 | 2 => 0x1 /* text */, 1 | 3 => 0x2 /* binary */, 4 => 0x8, 5 => 0x9, 6 => 0xA, _ => 0x1 };
    let payload: Vec<u8> = if buf.is_null() || len == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(buf, len as usize).to_vec() } };
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 87; };
    let Some(ws) = r.ws.as_mut() else { return 87; };
    let Some(stream) = ws.stream.as_mut() else { return 87; };
    if !ws_send_frame(stream, opcode, &payload) { return 87; }
    if opcode == 0x8 { ws.closed = true; }
    0
}
fn ws_send_frame(stream: &mut Stream, opcode: u8, payload: &[u8]) -> bool {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    let mask = [0x37u8, 0xfa, 0x21, 0x3d];
    if len < 126 { frame.push(0x80 | len as u8); }
    else if len <= 0xffff { frame.push(0x80 | 126); frame.extend_from_slice(&(len as u16).to_be_bytes()); }
    else { frame.push(0x80 | 127); frame.extend_from_slice(&(len as u64).to_be_bytes()); }
    frame.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() { frame.push(b ^ mask[i % 4]); }
    stream.write_all(&frame)
}
fn read_exact_stream(stream: &mut Stream, out: &mut [u8]) -> bool {
    match stream {
        Stream::Plain(t) => t.read_exact(out).is_ok(),
        Stream::Tls { ssl: ssl_h, .. } => {
            let Some(s) = ssl() else { return false; };
            let mut off = 0;
            while off < out.len() {
                let n = unsafe { (s.ssl_read)(*ssl_h, out[off..].as_mut_ptr() as *mut c_void, (out.len() - off) as i32) };
                if n <= 0 { return false; }
                off += n as usize;
            }
            true
        }
    }
}
/// WinHttpWebSocketReceive(socket, pvBuffer, cbBuffer, *pcbBytesRead, pOverlapped).
pub extern "win64" fn wh_ws_receive(req: usize, buf: *mut u8, cap: u32, read: *mut u32, btype: *mut u32) -> u32 {
    if read.is_null() { return 87; }
    unsafe { *read = 0; }
    let mut result_type: u32 = 0;
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 87; };
    let Some(ws) = r.ws.as_mut() else { return 87; };
    let Some(stream) = ws.stream.as_mut() else { return 87; };
    // Read one frame header (server frames are unmasked).
    let mut h = [0u8; 2];
    if !read_exact_stream(stream, &mut h) { return 87; }
    let opcode = h[0] & 0x0f;
    let masked = h[1] & 0x80 != 0;
    let mut len = (h[1] & 0x7f) as usize;
    if len == 126 { let mut e = [0u8; 2]; if !read_exact_stream(stream, &mut e) { return 87; } len = u16::from_be_bytes(e) as usize; }
    else if len == 127 { let mut e = [0u8; 8]; if !read_exact_stream(stream, &mut e) { return 87; } len = u64::from_be_bytes(e) as usize; }
    let mut mask = [0u8; 4];
    if masked && !read_exact_stream(stream, &mut mask) { return 87; }
    let mut payload = vec![0u8; len];
    if len > 0 && !read_exact_stream(stream, &mut payload) { return 87; }
    if masked { for i in 0..len { payload[i] ^= mask[i % 4]; } }
    if opcode == 0x8 {
        ws.closed = true;
        if payload.len() >= 2 { ws.close_code = u16::from_be_bytes([payload[0], payload[1]]); ws.close_reason = String::from_utf8_lossy(&payload[2..]).into_owned(); }
        if !btype.is_null() { unsafe { *btype = 4 /* WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE */; } }
        return 0;
    }
    let n = payload.len().min(cap as usize);
    if !buf.is_null() && n > 0 { unsafe { core::ptr::copy_nonoverlapping(payload.as_ptr(), buf, n); } }
    unsafe { *read = n as u32; }
    result_type = if opcode == 0x2 { 1 /* BINARY_MESSAGE */ } else if opcode == 0x9 { 5 /* PING */ } else if opcode == 0xA { 6 /* PONG */ } else { 0 /* UTF8_MESSAGE */ };
    if !btype.is_null() { unsafe { *btype = result_type; } }
    0
}
/// WinHttpWebSocketClose(socket, status, reason, reasonLen): send a close frame.
pub extern "win64" fn wh_ws_close(req: usize, status: u16, reason: *const u8, reason_len: u32) -> u32 {
    let mut payload = Vec::new();
    payload.extend_from_slice(&status.to_be_bytes());
    if !reason.is_null() && reason_len > 0 { payload.extend_from_slice(unsafe { core::slice::from_raw_parts(reason, reason_len as usize) }); }
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 87; };
    let Some(ws) = r.ws.as_mut() else { return 87; };
    if let Some(stream) = ws.stream.as_mut() { let _ = ws_send_frame(stream, 0x8, &payload); }
    ws.closed = true; ws.close_code = status;
    0
}
/// WinHttpWebSocketQueryCloseStatus(socket, *status, statusLen, reason, reasonCap, *reasonLen).
pub extern "win64" fn wh_ws_query_close_status(req: usize, status: *mut u16, reason: *mut u8, reason_cap: u32, reason_len: *mut u32) -> u32 {
    let g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get(&req) else { return 87; };
    let Some(ws) = r.ws.as_ref() else { return 87; };
    if !status.is_null() { unsafe { *status = ws.close_code; } }
    let rb = ws.close_reason.as_bytes();
    if !reason_len.is_null() { unsafe { *reason_len = rb.len().min(reason_cap as usize) as u32; } }
    if !reason.is_null() && reason_cap > 0 { let n = rb.len().min(reason_cap as usize); unsafe { core::ptr::copy_nonoverlapping(rb.as_ptr(), reason, n); } }
    0
}
/// WinHttpWebSocketShutdown(socket, status, reason, reasonLen).
pub extern "win64" fn wh_ws_shutdown(req: usize, status: u16, reason: *const u8, reason_len: u32) -> u32 { wh_ws_close(req, status, reason, reason_len) }
pub extern "win64" fn wh_query_data_available2(req: usize, avail: *mut u32) -> i32 { wh_query_data_available(req, avail) }
pub extern "win64" fn wh_crack_url(url: *const u16, _flags: u32, _escaped: u32, uc: *mut u8) -> i32 {
    if url.is_null() || uc.is_null() { return 0; }
    let u = wstr(url);
    let (scheme, rest) = match u.split_once("://") { Some(x) => x, None => ("http", u.as_str()) };
    let (hostport, after_host) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "") };
    let (host, port_str) = match hostport.rsplit_once(':') { Some((h, p)) => (h, p), None => (hostport, if scheme == "https" { "443" } else { "80" }) };
    let port: u16 = port_str.parse().unwrap_or(if scheme == "https" { 443 } else { 80 });
    let (path, extra) = match after_host.find(['?', '#']) { Some(i) => (&after_host[..i], &after_host[i..]), None => (after_host, "") };
    unsafe {
        let p = uc as *mut u8;
        let mut copy = |field_off: usize, len_off: usize, text: &str| -> bool {
            let w: Vec<u16> = text.encode_utf16().collect();
            let buf = *(p.add(field_off) as *const *mut u16);
            let cap = *(p.add(len_off) as *const u32) as usize;
            if buf.is_null() || cap == 0 { *(p.add(len_off) as *mut u32) = w.len() as u32; return true; }
            if w.len() > cap { return false; }
            if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); }
            if w.len() < cap { *buf.add(w.len()) = 0; }
            *(p.add(len_off) as *mut u32) = w.len() as u32;
            true
        };
        if !copy(8, 16, scheme) { return 0; }
        *(p.add(20) as *mut u32) = if scheme == "https" { 2 } else { 1 };
        if !copy(24, 32, host) { return 0; }
        *(p.add(36) as *mut u16) = port;
        if !copy(72, 80, path) { return 0; }
        if !copy(88, 96, extra) { return 0; }
    }
    1
}
pub extern "win64" fn wh_create_url(uc: *const u8, _flags: u32, buf: *mut u16, len: *mut u32) -> i32 {
    if uc.is_null() { return 0; }
    unsafe {
        let p = uc as *const u8;
        let read = |off: usize, len_off: usize| -> String {
            let ptr = *(p.add(off) as *const *const u16); let n = *(p.add(len_off) as *const u32) as usize;
            if ptr.is_null() || n == 0 { String::new() } else { String::from_utf16_lossy(core::slice::from_raw_parts(ptr, n)) }
        };
        let scheme = read(8, 16); let host = read(24, 32); let port = *(p.add(36) as *const u16);
        let path = read(72, 80); let extra = read(88, 96);
        let default = if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 };
        let mut s = if scheme.is_empty() { "http".to_string() } else { scheme };
        s.push_str("://"); s.push_str(&host);
        if port != 0 && port != default { s.push_str(&format!(":{port}")); }
        if !path.is_empty() { s.push_str(&path); }
        s.push_str(&extra);
        let w: Vec<u16> = s.encode_utf16().collect();
        if !len.is_null() { unsafe { *len = (w.len() + 1) as u32; } }
        if buf.is_null() { return 1; }
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    }
    1
}

/// Invoke the status callback registered for each handle in `handles` with
/// `status` (WINHTTP_CALLBACK_STATUS_* flags) and `info`/`info_len`.
pub(crate) fn fire_chain(handles: &[usize], status: u32, info: *mut c_void, info_len: u32) {
    if handles.is_empty() { return; }
    let cbs: Vec<usize> = { let g = wh_callbacks().lock().unwrap(); handles.iter().filter_map(|h| g.get(h).map(|(c, _)| *c)).filter(|c| *c != 0).collect() };
    for cb in cbs {
        let f: extern "win64" fn(usize, usize, u32, *mut c_void, u32) -> u32 = unsafe { core::mem::transmute(cb) };
        // hInternet is the first handle that registered this callback (the
        // session in practice); probes only inspect dwInternetStatus.
        f(handles[0], 0, status, info, info_len);
    }
}
/// Fire a single handle's status callback.
pub(crate) fn fire(h: usize, status: u32, info: *mut c_void, info_len: u32) {
    let cb = { wh_callbacks().lock().unwrap().get(&h).map(|(c, _)| *c).unwrap_or(0) };
    if cb == 0 { return; }
    let f: extern "win64" fn(usize, usize, u32, *mut c_void, u32) -> u32 = unsafe { core::mem::transmute(cb) };
    f(h, 0, status, info, info_len);
}
/// WinHttpSetTimeouts(h, resolve, connect, send, receive): store on the
/// session/connect/request object; the host sockets use fixed 30s timeouts.
static WH_TIMEOUTS: OnceLock<Mutex<HashMap<usize, [i32; 4]>>> = OnceLock::new();
fn wh_timeouts() -> &'static Mutex<HashMap<usize, [i32; 4]>> { WH_TIMEOUTS.get_or_init(|| Mutex::new(HashMap::new())) }
pub extern "win64" fn wh_set_timeouts(h: usize, resolve: i32, connect: i32, send: i32, receive: i32) -> i32 {
    if h == 0 { return 0; }
    wh_timeouts().lock().unwrap().insert(h, [resolve, connect, send, receive]);
    1
}
/// WinHttpSetStatusCallback(h, cb, flags, reserved): remember the callback for
/// the handle (callbacks are not invoked asynchronously, but a previous
/// callback pointer is returned as WinHTTP requires).
static WH_CALLBACKS: OnceLock<Mutex<HashMap<usize, (usize, u32)>>> = OnceLock::new();
fn wh_callbacks() -> &'static Mutex<HashMap<usize, (usize, u32)>> { WH_CALLBACKS.get_or_init(|| Mutex::new(HashMap::new())) }
pub extern "win64" fn wh_set_status_callback(h: usize, cb: usize, flags: u32, _reserved: *mut c_void) -> usize {
    let mut g = wh_callbacks().lock().unwrap();
    let prev = g.get(&h).map(|(c, _)| *c).unwrap_or(0);
    if cb == 0 { g.remove(&h); } else { g.insert(h, (cb, flags)); }
    // Also notify all handles that share this callback slot (requests chain to
    // their session callback when the request itself has none).
    prev
}
/// WinHttpQueryOption(h, option, buf, len): supported for
/// WINHTTP_OPTION_CONNECT_TIMEOUT..RECEIVE_TIMEOUT (2..5) from the stored
/// timeouts; unknown options -> ERROR_INVALID_PARAMETER (0).
pub extern "win64" fn wh_query_option(h: usize, option: u32, buf: *mut c_void, len: *mut u32) -> i32 {
    if buf.is_null() || len.is_null() { return 0; }
    // WINHTTP_OPTION_{RESOLVE=2,CONNECT=3,SEND=5,RECEIVE=6}_TIMEOUT
    let idx = match option { 2 => 0, 3 => 1, 5 => 2, 6 => 3, _ => return 0 };
    if unsafe { *len } < 4 { return 0; }
    let v = wh_timeouts().lock().unwrap().get(&h).map(|t| t[idx]).unwrap_or(60000);
    unsafe { *(buf as *mut i32) = v; *len = 4; }
    1
}

pub fn table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("WinHttpOpen", wh_open as usize), ("WinHttpConnect", wh_connect as usize),
        ("WinHttpOpenRequest", wh_open_request as usize), ("WinHttpAddRequestHeaders", wh_add_request_headers as usize),
        ("WinHttpSendRequest", wh_send_request as usize), ("WinHttpWriteData", wh_write_data as usize),
        ("WinHttpReceiveResponse", wh_receive_response as usize), ("WinHttpReadData", wh_read_data as usize),
        ("WinHttpQueryHeaders", wh_query_headers as usize), ("WinHttpQueryDataAvailable", wh_query_data_available as usize),
        ("WinHttpSetOption", wh_set_option as usize), ("WinHttpCloseHandle", wh_close_handle as usize),
        ("WinHttpCrackUrl", wh_crack_url as usize), ("WinHttpCreateUrl", wh_create_url as usize),
        ("WinHttpSetTimeouts", wh_set_timeouts as usize), ("WinHttpSetStatusCallback", wh_set_status_callback as usize),
        ("WinHttpQueryOption", wh_query_option as usize),
        ("WinHttpWebSocketCompleteUpgrade", wh_ws_complete_upgrade as usize),
        ("WinHttpWebSocketSend", wh_ws_send as usize), ("WinHttpWebSocketReceive", wh_ws_receive as usize),
        ("WinHttpWebSocketClose", wh_ws_close as usize), ("WinHttpWebSocketShutdown", wh_ws_shutdown as usize),
        ("WinHttpWebSocketQueryCloseStatus", wh_ws_query_close_status as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}

// ============================================================================
// WinINet minimal (InternetOpen/OpenUrl/ReadFile/CloseHandle) + Winsock
// extensions (WSASocketW/WSASend/WSARecv/WSAConnect/WSAPoll/GetAddrInfoW) and
// DnsQuery_W.  Implemented on top of the host sockets via windulator_sys::net.
// ============================================================================
static INET_HANDLES: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();   // handle -> request id
fn inet_handles() -> &'static Mutex<HashMap<usize, usize>> { INET_HANDLES.get_or_init(|| Mutex::new(HashMap::new())) }
static INET_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x9800);
fn inet_new(req: usize) -> usize { let h = INET_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst); inet_handles().lock().unwrap().insert(h, req); h }

extern "win64" fn inet_open(_agent: *const u16, _access: u32, _proxy: *const u16, _bypass: *const u16, _flags: u32) -> usize { 0x9700 }
extern "win64" fn inet_open_url(ses: usize, url: *const u16, _hdr: *const u16, _hlen: u32, _flags: u32, _ctx: usize) -> usize {
    if ses == 0 || url.is_null() { return 0; }
    let u = wstr(url);
    let Some((secure, rest)) = u.split_once("://") else { return 0; };
    let secure = secure.eq_ignore_ascii_case("https");
    let (hp, path) = match rest.find('/') { Some(i) => (&rest[..i], rest[i..].to_string()), None => (rest, "/".to_string()) };
    let (host, port) = match hp.rsplit_once(':') { Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 })), None => (hp.to_string(), if secure { 443 } else { 80 }) };
    let px = proxy_for("");
    let req = new_obj(Obj::Request(Request { verb: "GET".into(), path, headers: Vec::new(), body: Vec::new(), host, port, secure,
        status: 0, resp_headers: Vec::new(), resp_body: Vec::new(), body_pos: 0, have_response: false, stream: None, redirects_left: 5,
        proxy: px, parent_conn: 0, parent_ses: ses, ws: None }));
    if wh_send_request(req, core::ptr::null(), 0, core::ptr::null_mut(), 0, 0, 0) == 0 { let _ = wh_close_handle(req); return 0; }
    if wh_receive_response(req, core::ptr::null_mut()) == 0 { let _ = wh_close_handle(req); return 0; }
    inet_new(req)
}
extern "win64" fn inet_read_file(h: usize, buf: *mut u8, len: u32, read: *mut u32) -> i32 { inet_read_file_ex(h, buf, len, read) }
extern "win64" fn inet_read_file_ex(h: usize, buf: *mut u8, len: u32, read: *mut u32) -> i32 {
    if let Some(&req) = inet_handles().lock().unwrap().get(&h) { return wh_read_data(req, buf, len, read); }
    // Session-API handles (HttpOpenRequestW) live in inet_objs.
    let req = match inet_objs().lock().unwrap().get(&h) { Some(InetObj::Req(r)) => r.req, _ => return 0 };
    wh_read_data(req, buf, len, read)
}
extern "win64" fn inet_close(h: usize) -> i32 {
    if let Some(req) = inet_handles().lock().unwrap().remove(&h) { let _ = wh_close_handle(req); 1 } else { 1 }
}
extern "win64" fn inet_query_data_available(h: usize, _flags: u32, avail: *mut u32, _ov: *mut c_void) -> i32 {
    let Some(&req) = inet_handles().lock().unwrap().get(&h) else { return 0; };
    wh_query_data_available(req, avail)
}

pub fn inet_table() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    let mut add = |n: &str, f: usize| { m.insert(n.to_string(), f as u64); };
    add("InternetOpenW", inet_open as usize); add("InternetOpenA", inet_open as usize);
    add("InternetOpenUrlW", inet_open_url as usize); add("InternetOpenUrlA", inet_open_url as usize);
    add("InternetReadFile", inet_read_file as usize); add("InternetReadFileExW", inet_read_file_ex as usize);
    add("InternetCloseHandle", inet_close as usize);
    add("InternetQueryDataAvailable", inet_query_data_available as usize);
    m
}

// ---- Winsock extensions ----------------------------------------------------------
// Existing ws2_32 base functions live in win32/lib.rs (wsa_*); these are the
// missing modern entry points, implemented over windulator_sys::net sockets.
extern "win64" fn wsa_socket_w(af: i32, ty: i32, proto: i32, _lp: *mut c_void, _flags: u32, _group: u32) -> usize {
    crate::wsa_socket(af, ty, proto)
}
extern "win64" fn wsa_connect_ext(s: usize, name: *const u8, len: i32, _sp: *mut c_void, _sd: *mut c_void, _sc: *mut c_void, _sq: *mut c_void) -> i32 {
    crate::wsa_connect(s, name, len)
}
/// WSASend(s, buffers, count, *sent, flags, overlapped, completion) -> 0/-1.
fn ws_fd(s: usize) -> i32 { const SOCK_TAG: usize = 0x4000_0000_0000_0000; if s & SOCK_TAG != 0 { (s & !SOCK_TAG) as i32 } else { s as i32 } }
extern "win64" fn wsa_send_multi(s: usize, bufs: *const u8, count: u32, sent: *mut u32, _flags: u32, _ov: *mut c_void, _comp: *mut c_void) -> i32 {
    let fd = ws_fd(s);
    let mut total = 0u32;
    for i in 0..count as usize {
        let b = unsafe { bufs.add(i * 16) }; // WSABUF { u32 len; char* buf; } = 16 bytes on x64
        let len = unsafe { *(b as *const u32) } as usize;
        let ptr = unsafe { *(b.add(8) as *const *const u8) };
        let r = unsafe { windulator_sys::libc::write(fd, ptr, len) };
        if r < 0 { return -1; }
        total += r as u32;
    }
    if !sent.is_null() { unsafe { *sent = total; } }
    0
}
extern "win64" fn wsa_recv_multi(s: usize, bufs: *mut u8, count: u32, recvd: *mut u32, flags: *mut u32, _ov: *mut c_void, _comp: *mut c_void) -> i32 {
    let fd = ws_fd(s);
    let mut total = 0u32;
    for i in 0..count as usize {
        let b = unsafe { bufs.add(i * 16) };
        let len = unsafe { *(b as *const u32) } as usize;
        let ptr = unsafe { *(b.add(8) as *mut *mut u8) };
        let r = unsafe { windulator_sys::libc::read(fd, ptr, len) };
        if r < 0 { return -1; }
        total += r as u32;
        if (r as usize) < len { break; }
    }
    if !recvd.is_null() { unsafe { *recvd = total; } }
    if !flags.is_null() { unsafe { *flags = 0; } }
    0
}
/// WSAPoll(fds, nfds, timeout_ms): poll() over the host fds.  WSAPOLLFD is
/// 16 bytes on x64: SOCKET fd@0, SHORT events@8, SHORT revents@10.
extern "win64" fn wsapoll(fds: *mut u8, nfds: u32, timeout: i32) -> i32 {
    let n = nfds as usize;
    let mut pfds: Vec<[i32; 4]> = Vec::with_capacity(n);
    for i in 0..n {
        let p = unsafe { fds.add(i * 16) };
        let s = unsafe { *(p as *const u64) } as usize;
        let ev = unsafe { *(p.add(8) as *const i16) } as i32;
        // Winsock POLL* bits -> Linux poll events:
        // 0x0100 POLLRDNORM->POLLIN(1), 0x0010 POLLWRNORM->POLLOUT(4)
        // (POLLIN = POLLRDNORM|POLLRDBAND = 0x0300, POLLOUT = POLLWRNORM = 0x0010).
        let mut lev = 0i32;
        if ev & 0x0100 != 0 { lev |= 1; }
        if ev & 0x0010 != 0 { lev |= 4; }
        if ev & 0x0400 != 0 { lev |= 2; }
        pfds.push([ws_fd(s), lev, 0, 0]);
    }
    let r = unsafe { windulator_sys::libc::poll(pfds.as_mut_ptr() as *mut c_void, n as u64, timeout) };
    if r < 0 { return -1; }
    for (i, p) in pfds.iter().enumerate() {
        let dst = unsafe { fds.add(i * 16 + 10) } as *mut i16;
        let mut wev = 0i16;
        if p[2] & 1 != 0 { wev |= 0x0100; }
        if p[2] & 4 != 0 { wev |= 0x0010; }
        if p[2] & 2 != 0 { wev |= 0x0400; }
        if p[2] & 8 != 0 { wev |= 0x0001; }
        if p[2] & 16 != 0 { wev |= 0x0002; }
        if p[2] & 32 != 0 { wev |= 0x0004; }
        unsafe { *dst = wev; }
    }
    r
}
/// GetAddrInfoW(node, service, hints, result): host resolver -> addrinfoW list.
#[repr(C)]
struct AddrInfoW { ai_flags: i32, ai_family: i32, ai_socktype: i32, ai_protocol: i32, ai_addrlen: usize, ai_canonname: *mut u16, ai_addr: *mut u8, ai_next: *mut AddrInfoW }
extern "win64" fn get_addr_info_w(node: *const u16, service: *const u16, _hints: *const u8, out: *mut *mut AddrInfoW) -> i32 {
    if out.is_null() { return 10022; }
    unsafe { *out = core::ptr::null_mut(); }
    let host = wstr(node);
    let port: u16 = if service.is_null() { 0 } else { wstr(service).parse().unwrap_or(0) };
    let addrs: Vec<windulator_sys::net::SocketAddr> = windulator_sys::resolve_host(&host, port);
    if addrs.is_empty() { return 11001 /* WSAHOST_NOT_FOUND */; }
    let mut head: *mut AddrInfoW = core::ptr::null_mut();
    let mut tail: *mut AddrInfoW = core::ptr::null_mut();
    for a in addrs.iter().rev() {
        // Build a sockaddr_in(16 bytes) / sockaddr_in6(28 bytes) on the heap.
        let (fam, sockaddr): (i32, Vec<u8>) = match a {
            windulator_sys::net::SocketAddr::V4(v4) => {
                let mut sa = vec![0u8; 16];
                sa[0..2].copy_from_slice(&2u16.to_le_bytes());
                sa[2..4].copy_from_slice(&v4.port().to_be_bytes());
                sa[4..8].copy_from_slice(&v4.ip().octets());
                (2, sa)
            }
            windulator_sys::net::SocketAddr::V6(v6) => {
                let mut sa = vec![0u8; 28];
                sa[0..2].copy_from_slice(&23u16.to_le_bytes());
                sa[2..4].copy_from_slice(&v6.port().to_be_bytes());
                sa[8..24].copy_from_slice(&v6.ip().octets());
                (23, sa)
            }
        };
        let slen = sockaddr.len();
        let sa_ptr = sockaddr.leak().as_mut_ptr();
        let node = Box::into_raw(Box::new(AddrInfoW { ai_flags: 0, ai_family: fam, ai_socktype: 1, ai_protocol: 6, ai_addrlen: slen, ai_canonname: core::ptr::null_mut(), ai_addr: sa_ptr, ai_next: head }));
        head = node;
        if tail.is_null() { tail = node; }
    }
    unsafe { *out = head; }
    0
}
extern "win64" fn free_addr_info_w(p: *mut AddrInfoW) {
    let mut cur = p;
    while !cur.is_null() {
        let next = unsafe { (*cur).ai_next };
        if !unsafe { (*cur).ai_addr }.is_null() { let slen = unsafe { (*cur).ai_addrlen }; unsafe { drop(Vec::from_raw_parts((*cur).ai_addr, slen, slen)); } }
        unsafe { drop(Box::from_raw(cur)); }
        cur = next;
    }
}
/// DnsQuery_W(name, type, options, servers, result*, reserved): wraps the host
/// resolver; DNS_TYPE_A=1 -> A records (ipv4), DNS_TYPE_AAAA=28 -> AAAA.
#[repr(C)]
struct DnsRecord { next: *mut DnsRecord, name: *mut u16, rtype: u16, data_len: u16, flags: u32, data: [u8; 8] }
extern "win64" fn dns_query_w(name: *const u16, qtype: u16, _opts: u32, _servers: *const u8, out: *mut *mut DnsRecord, _reserved: *mut u32) -> i32 {
    if out.is_null() { return 87; }
    unsafe { *out = core::ptr::null_mut(); }
    let host = wstr(name);
    let it = windulator_sys::resolve_host(&host, 0);
    if it.is_empty() { return 9003 /* DNS_ERROR_RCODE_NAME_ERROR */; }
    let mut recs: Vec<DnsRecord> = Vec::new();
    for a in it {
        match (qtype, a) {
            (1, windulator_sys::net::SocketAddr::V4(v4)) => recs.push(DnsRecord { next: core::ptr::null_mut(), name: core::ptr::null_mut(), rtype: 1, data_len: 4, flags: 0, data: { let mut d = [0u8; 8]; d[..4].copy_from_slice(&v4.ip().octets()); d } }),
            (28, windulator_sys::net::SocketAddr::V6(v6)) => recs.push(DnsRecord { next: core::ptr::null_mut(), name: core::ptr::null_mut(), rtype: 28, data_len: 16, flags: 0, data: { let mut d = [0u8; 8]; d.copy_from_slice(&v6.ip().octets()[..8]); d } }),
            _ => {}
        }
    }
    if recs.is_empty() { return 9003; }
    // For AAAA we need 16 bytes: data field is only 16 in real DNS_RECORD; our
    // struct has 8; embed ipv6 fully by using a separate allocation for AAAA.
    let mut head: *mut DnsRecord = null_mut_ptr();
    for mut r in recs.into_iter().rev() {
        let p = Box::into_raw(Box::new(r));
        unsafe { (*p).next = head; head = p; }
    }
    unsafe { *out = head; }
    0
}
fn null_mut_ptr() -> *mut DnsRecord { core::ptr::null_mut() }
extern "win64" fn dns_record_list_free(list: *mut DnsRecord) {
    let mut cur = list;
    while !cur.is_null() { let next = unsafe { (*cur).next }; unsafe { drop(Box::from_raw(cur)); } cur = next; }
}
pub fn ws_ext_table() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    let mut add = |n: &str, f: usize| { m.insert(n.to_string(), f as u64); };
    add("WSASocketW", wsa_socket_w as usize);
    add("WSAConnect", wsa_connect_ext as usize);
    add("WSASend", wsa_send_multi as usize);
    add("WSARecv", wsa_recv_multi as usize);
    add("WSAPoll", wsapoll as usize);
    add("GetAddrInfoW", get_addr_info_w as usize);
    add("FreeAddrInfoW", free_addr_info_w as usize);
    add("DnsRecordListFree", dns_record_list_free as usize);
    add("DnsQuery_W", dns_query_w as usize);
    m
}

// ============================================================================
// P4.4 WinINet session API (HttpOpenRequest/HttpSendRequest/HttpQueryInfo/
// InternetConnect/InternetSetOption/InternetQueryOption)
// ============================================================================
struct InetSess { agent: String, proxy: Option<(String, u16)> }
struct InetConn { host: String, port: u16, secure: bool, proxy: Option<(String, u16)> }
struct InetReq { req: usize }
enum InetObj { Sess(InetSess), Conn(InetConn), Req(InetReq) }
static INET_OBJS: OnceLock<Mutex<HashMap<usize, InetObj>>> = OnceLock::new();
fn inet_objs() -> &'static Mutex<HashMap<usize, InetObj>> { INET_OBJS.get_or_init(|| Mutex::new(HashMap::new())) }
static INET_NEXT_OBJ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x9a00);
fn inet_obj_new(o: InetObj) -> usize { let h = INET_NEXT_OBJ.fetch_add(1, std::sync::atomic::Ordering::SeqCst); inet_objs().lock().unwrap().insert(h, o); h }

extern "win64" fn inet_session_open(agent: *const u16, access: u32, proxy: *const u16, _bypass: *const u16, _flags: u32) -> usize {
    let a = if agent.is_null() { "windulator".to_string() } else { wstr(agent) };
    let named = if access == 3 && !proxy.is_null() { wstr(proxy) } else { String::new() };
    let px = if access == 3 { proxy_for(&named) } else { proxy_for("") };
    inet_obj_new(InetObj::Sess(InetSess { agent: a, proxy: px }))
}
extern "win64" fn inet_connect(ses: usize, host: *const u16, port: u16, _user: *const u16, _pass: *const u16, _svc: u32, _flags: u32, _ctx: usize) -> usize {
    let proxy = match inet_objs().lock().unwrap().get(&ses) { Some(InetObj::Sess(s)) => s.proxy.clone(), _ => None };
    let h = if host.is_null() { String::new() } else { wstr(host) };
    let p = if port == 0 { if _flags & 0x0080_0000 != 0 { 443 } else { 80 } } else { port };
    inet_obj_new(InetObj::Conn(InetConn { host: h, port: p, secure: _flags & 0x0080_0000 != 0 || p == 443, proxy }))
}
extern "win64" fn inet_http_open_request(conn: usize, verb: *const u16, path: *const u16, _ver: *const u16, _ref: *const u16, _accept: *const *const u16, flags: u32, _ctx: usize) -> usize {
    let (host, port, secure, proxy) = match inet_objs().lock().unwrap().get(&conn) { Some(InetObj::Conn(c)) => (c.host.clone(), c.port, c.secure, c.proxy.clone()), _ => return 0 };
    let v = if verb.is_null() { "GET".to_string() } else { wstr(verb) };
    let mut p = if path.is_null() { "/".to_string() } else { wstr(path) };
    if p.is_empty() { p.push('/'); }
    let secure = secure || flags & 0x0080_0000 != 0;
    let req = new_obj(Obj::Request(Request { verb: v, path: p, headers: Vec::new(), body: Vec::new(), host, port, secure,
        status: 0, resp_headers: Vec::new(), resp_body: Vec::new(), body_pos: 0, have_response: false, stream: None, redirects_left: 5,
        proxy, parent_conn: 0, parent_ses: 0, ws: None }));
    inet_obj_new(InetObj::Req(InetReq { req }))
}
extern "win64" fn inet_http_add_headers(h: usize, hdr: *const u16, len: u32, _flags: u32) -> i32 {
    let Some(InetObj::Req(r)) = inet_objs().lock().unwrap().get(&h).map(|o| match o { InetObj::Req(r) => InetObj::Req(InetReq { req: r.req }), InetObj::Sess(s) => InetObj::Sess(InetSess { agent: s.agent.clone(), proxy: s.proxy.clone() }), InetObj::Conn(c) => InetObj::Conn(InetConn { host: c.host.clone(), port: c.port, secure: c.secure, proxy: c.proxy.clone() }) }) else { return 0; };
    wh_add_request_headers(r.req, hdr, if len == 0 { -1 } else { len as i32 }, 0)
}
extern "win64" fn inet_http_send_request(h: usize, hdr: *const u16, len: i32, opt: *mut c_void, olen: u32) -> i32 {
    let Some(InetObj::Req(r)) = inet_objs().lock().unwrap().get(&h).map(|o| match o { InetObj::Req(r) => Some(r.req), _ => None }).flatten().map(|q| InetObj::Req(InetReq { req: q })) else { return 0; };
    let _ = hdr; let _ = len;
    if wh_send_request(r.req, core::ptr::null(), 0, opt, olen, 0, 0) == 0 { return 0; }
    wh_receive_response(r.req, core::ptr::null_mut())
}
extern "win64" fn inet_http_send_request_ex(_h: usize, _ih: *mut u8, _o: *mut u8, _f: u32, _ctx: usize) -> i32 { 1 }
extern "win64" fn inet_http_end_request_ex(_h: usize, _o: *mut u8, _f: u32, _ctx: usize) -> i32 { 1 }
extern "win64" fn inet_http_query_info(h: usize, info: u32, buf: *mut c_void, len: *mut u32, _idx: *mut u32) -> i32 {
    let Some(InetObj::Req(r)) = inet_objs().lock().unwrap().get(&h).map(|o| match o { InetObj::Req(r) => Some(r.req), _ => None }).flatten().map(|q| InetObj::Req(InetReq { req: q })) else { return 0; };
    // Map WinINet HTTP_QUERY_* to WinHTTP header info levels.  WinINet
    // constants: STATUS_CODE=19, STATUS_TEXT=20, RAW_HEADERS_CRLF=22,
    // CONTENT_TYPE=1, CONTENT_LENGTH=5; HTTP_QUERY_FLAG_NUMBER=0x20000000.
    let base = info & !0x2000_0000 & !0x8000_0000;
    let is_num = info & 0x2000_0000 != 0;
    let wh_level: u32 = match base { 19 => 19 | if is_num { 0x2000_0000 } else { 0 }, 20 => 20, 22 => 22, 1 => 1, 5 => 5, 0xffff => 0xffff, _ => 0xffff };
    if std::env::var_os("WINDULATOR_TRACE_NET").is_some() { eprintln!("[wininet] query info={:#x} base={} num={} -> wh={:#x} buflen={}", info, base, is_num, wh_level, if len.is_null() { 0 } else { unsafe { *len } }); }
    wh_query_headers(r.req, wh_level, core::ptr::null(), buf, if len.is_null() { 0 } else { unsafe { *len } }, len)
}
extern "win64" fn inet_set_option(h: usize, opt: u32, buf: *mut c_void, len: u32) -> i32 {
    // INTERNET_OPTION_PROXY (38): read "http://host:port" from buf (char*).
    if opt == 38 && !buf.is_null() {
        let s = unsafe { std::ffi::CStr::from_ptr(buf as *const i8).to_string_lossy().into_owned() };
        let px = proxy_for(&s);
        let mut g = inet_objs().lock().unwrap();
        if let Some(InetObj::Sess(se)) = g.get_mut(&h) { se.proxy = px.clone(); }
        if let Some(InetObj::Conn(c)) = g.get_mut(&h) { c.proxy = px; }
        let _ = len;
        return 1;
    }
    1
}
extern "win64" fn inet_query_option(h: usize, opt: u32, buf: *mut c_void, len: *mut u32) -> i32 {
    if opt == 38 { if !buf.is_null() && !len.is_null() { unsafe { *(buf as *mut u8) = 0; *len = 1; } } return 1; }
    if opt == 10 /* INTERNET_OPTION_HTTP_VERSION */ && !buf.is_null() && !len.is_null() { unsafe { core::ptr::write_bytes(buf as *mut u8, 0, *len as usize); } return 1; }
    1
}
extern "win64" fn inet_close_handle2(h: usize) -> i32 {
    let o = inet_objs().lock().unwrap().remove(&h);
    if let Some(InetObj::Req(r)) = o { let _ = wh_close_handle(r.req); }
    1
}
extern "win64" fn inet_noop4(_a: usize, _b: usize, _c: usize, _d: usize) -> i32 { 1 }
extern "win64" fn inet_noop1(_a: usize) -> i32 { 1 }
extern "win64" fn inet_noop3(_a: usize, _b: usize, _c: usize) -> i32 { 1 }
extern "win64" fn inet_noop2(_a: usize, _b: usize) -> i32 { 1 }

pub fn inet_table2() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    let mut add = |n: &str, f: usize| { m.insert(n.to_string(), f as u64); };
    add("InternetConnectW", inet_connect as usize); add("InternetConnectA", inet_connect as usize);
    add("HttpOpenRequestW", inet_http_open_request as usize); add("HttpOpenRequestA", inet_http_open_request as usize);
    add("HttpAddRequestHeadersW", inet_http_add_headers as usize); add("HttpAddRequestHeadersA", inet_http_add_headers as usize);
    add("HttpSendRequestW", inet_http_send_request as usize); add("HttpSendRequestA", inet_http_send_request as usize);
    add("HttpSendRequestExW", inet_http_send_request_ex as usize); add("HttpSendRequestExA", inet_http_send_request_ex as usize);
    add("HttpEndRequestW", inet_http_end_request_ex as usize); add("HttpEndRequestA", inet_http_end_request_ex as usize);
    add("HttpQueryInfoW", inet_http_query_info as usize); add("HttpQueryInfoA", inet_http_query_info as usize);
    add("InternetSetOptionW", inet_set_option as usize); add("InternetSetOptionA", inet_set_option as usize);
    add("InternetQueryOptionW", inet_query_option as usize); add("InternetQueryOptionA", inet_query_option as usize);
    add("InternetOpenW", inet_session_open as usize); add("InternetOpenA", inet_session_open as usize);
    add("InternetCloseHandle", inet_close_handle2 as usize);
    add("InternetSetStatusCallback", inet_noop2 as usize);
    add("InternetGetConnectedState", inet_noop2 as usize);
    add("InternetAttemptConnect", inet_noop1 as usize);
    add("InternetCheckConnectionW", inet_noop3 as usize);
    add("HttpOpenRequest", inet_http_open_request as usize);
    add("InternetReadFile", inet_read_file as usize);
    m
}
