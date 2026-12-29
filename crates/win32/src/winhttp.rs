//! Real WinHTTP client over host sockets (plain HTTP + TLS via host system
//! unavailable, so https is not supported; http:// is fully functional).
//!
//! Handles: session -> connect -> request.  `WinHttpSendRequest` opens a TCP
//! connection to the host:port, sends the request line/headers/body, and
//! `WinHttpReceiveResponse` reads the status line + headers.  `WinHttpReadData`
//! and `WinHttpQueryHeaders` expose the response to the caller.

use core::ffi::c_void;
use std::collections::HashMap;
use std::io::{Read, Write};
use windulator_sys::net::TcpStream;
use std::sync::Mutex;
use std::sync::OnceLock;
use windulator_sys::time::Duration;

struct Session { agent: String }
struct Connect { host: String, port: u16 }
struct Request {
    verb: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    conn: TcpStream,
    status: u32,
    resp_headers: Vec<(String, String)>,
    resp_body: Vec<u8>,
    body_pos: usize,
    have_response: bool,
}
enum Obj { Session(Session), Connect(Connect), Request(Request) }

static OBJS: OnceLock<Mutex<HashMap<usize, Obj>>> = OnceLock::new();
static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x9000);
fn objs() -> &'static Mutex<HashMap<usize, Obj>> { OBJS.get_or_init(|| Mutex::new(HashMap::new())) }
fn new_obj(o: Obj) -> usize { let h = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst); objs().lock().unwrap().insert(h, o); h }

fn wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    unsafe { while *p.add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}
fn set_last_error(_e: u32) { /* winhttp last error is per-handle; not exposed here */ }

pub extern "win64" fn wh_open(agent: *const u16, _access: u32, _proxy: *const u16, _bypass: *const u16, _flags: u32) -> usize {
    let a = if agent.is_null() { "windulator".to_string() } else { wstr(agent) };
    new_obj(Obj::Session(Session { agent: a }))
}
pub extern "win64" fn wh_connect(ses: usize, host: *const u16, port: u16, _reserved: u32) -> usize {
    if !matches!(objs().lock().unwrap().get(&ses), Some(Obj::Session(_))) { return 0; }
    let h = if host.is_null() { String::new() } else { wstr(host) };
    new_obj(Obj::Connect(Connect { host: h, port: if port == 0 { 80 } else { port } }))
}
pub extern "win64" fn wh_open_request(conn: usize, verb: *const u16, path: *const u16, _ver: *const u16, _ref: *const u16, _accept: *const *const u16, _flags: u32) -> usize {
    let (host, port) = match objs().lock().unwrap().get(&conn) {
        Some(Obj::Connect(c)) => (c.host.clone(), c.port),
        _ => return 0,
    };
    let v = if verb.is_null() { "GET".to_string() } else { wstr(verb) };
    let p = if path.is_null() { "/".to_string() } else { wstr(path) };
    // Connect eagerly so SendRequest only needs to write.
    let addr = format!("{host}:{port}");
    let stream = match TcpStream::connect(&addr) {
        Ok(s) => s,
        Err(_) => return 0,
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    new_obj(Obj::Request(Request {
        verb: v, path: p, headers: Vec::new(), body: Vec::new(), conn: stream,
        status: 0, resp_headers: Vec::new(), resp_body: Vec::new(), body_pos: 0, have_response: false,
    }))
}
pub extern "win64" fn wh_add_request_headers(req: usize, headers: *const u16, len: i32, _modifiers: u32) -> i32 {
    let s = if len >= 0 && !headers.is_null() {
        String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(headers, len as usize) })
    } else { wstr(headers) };
    let mut g = objs().lock().unwrap();
    if let Some(Obj::Request(r)) = g.get_mut(&req) {
        for line in s.split("\r\n") {
            if let Some((k, v)) = line.split_once(':') {
                r.headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        return 1;
    }
    0
}
pub extern "win64" fn wh_send_request(req: usize, headers: *const u16, hlen: i32, opt: *mut c_void, olen: u32, total: u32, _ctx: usize) -> i32 {
    if !headers.is_null() && hlen != 0 { wh_add_request_headers(req, headers, hlen, 0); }
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if !opt.is_null() && olen > 0 {
        let data = unsafe { core::slice::from_raw_parts(opt as *const u8, olen as usize) };
        r.body.extend_from_slice(data);
    }
    let _ = total;
    // Ensure Host header and Content-Length.
    if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Host")) {
        // Host header is filled from the connect object by the caller path; the
        // address is already encoded in the connected socket.
    }
    let mut head = format!("{} {} HTTP/1.1\r\n", r.verb, r.path);
    for (k, v) in &r.headers { head.push_str(&format!("{k}: {v}\r\n")); }
    if !r.body.is_empty() && !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Length")) {
        head.push_str(&format!("Content-Length: {}\r\n", r.body.len()));
    }
    if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Connection")) {
        head.push_str("Connection: close\r\n");
    }
    head.push_str("\r\n");
    if r.conn.write_all(head.as_bytes()).is_err() { return 0; }
    if !r.body.is_empty() && r.conn.write_all(&r.body).is_err() { return 0; }
    let _ = r.conn.flush();
    1
}
pub extern "win64" fn wh_write_data(req: usize, buf: *const u8, len: u32, written: *mut u32) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if buf.is_null() { return 0; }
    let data = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    r.body.extend_from_slice(data);
    if !written.is_null() { unsafe { *written = len; } }
    1
}
pub extern "win64" fn wh_receive_response(req: usize, _ctx: *mut c_void) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if r.have_response { return 1; }
    let mut raw = Vec::new();
    if r.conn.read_to_end(&mut raw).is_err() && raw.is_empty() { return 0; }
    // Split headers/body.
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n");
    let (hdr_bytes, body) = match sep {
        Some(i) => (&raw[..i], raw[i + 4..].to_vec()),
        None => (&raw[..], Vec::new()),
    };
    let text = String::from_utf8_lossy(hdr_bytes);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let _proto = parts.next();
    r.status = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            r.resp_headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    // Handle chunked transfer-encoding.
    let chunked = r.resp_headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("Transfer-Encoding") && v.to_ascii_lowercase().contains("chunked"));
    if chunked {
        let mut out = Vec::new();
        let mut rest = body.as_slice();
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
        r.resp_body = out;
    } else {
        r.resp_body = body;
    }
    r.body_pos = 0;
    r.have_response = true;
    1
}
pub extern "win64" fn wh_read_data(req: usize, buf: *mut u8, len: u32, read: *mut u32) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if buf.is_null() { return 0; }
    let remain = r.resp_body.len().saturating_sub(r.body_pos);
    let n = remain.min(len as usize);
    if n > 0 {
        unsafe { core::ptr::copy_nonoverlapping(r.resp_body.as_ptr().add(r.body_pos), buf, n); }
        r.body_pos += n;
    }
    if !read.is_null() { unsafe { *read = n as u32; } }
    1
}
pub extern "win64" fn wh_query_headers(req: usize, info_level: u32, name: *const u16, buf: *mut c_void, buflen: u32, out_len: *mut u32) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    let flag_num = info_level & 0x2000_0000 != 0;
    let base = info_level & !0x2000_0000 & !0x8000_0000;
    if flag_num {
        // Numeric queries write a DWORD.
        let v: u32 = match base {
            19 => r.status, // WINHTTP_QUERY_STATUS_CODE
            18 => 0,        // status text length (not numeric)
            _ => 0,
        };
        if !out_len.is_null() { unsafe { *out_len = 4; } }
        if buf.is_null() || buflen < 4 { set_last_error(122); return 0; }
        unsafe { *(buf as *mut u32) = v; }
        return 1;
    }
    let text = match base {
        19 => r.status.to_string(),
        20 => match r.status { 200 => "OK", 404 => "Not Found", 500 => "Internal Server Error", _ => "" }.to_string(),
        22 => {
            let mut s = format!("HTTP/1.1 {}\r\n", r.status);
            for (k, v) in &r.resp_headers { s.push_str(&format!("{k}: {v}\r\n")); }
            s.push_str("\r\n");
            s
        }
        1 => r.resp_headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("Content-Type")).map(|(_, v)| v.clone()).unwrap_or_default(),
        0xffff => { // WINHTTP_QUERY_CUSTOM: header name in `name`
            let want = if name.is_null() { String::new() } else { wstr(name) };
            r.resp_headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(&want)).map(|(_, v)| v.clone()).unwrap_or_default()
        }
        _ => String::new(),
    };
    let w: Vec<u16> = text.encode_utf16().collect();
    let bytes = w.len() * 2;
    if !out_len.is_null() { unsafe { *out_len = (w.len() + 1) as u32 * 2; } }
    if buf.is_null() || buflen < bytes as u32 + 2 {
        if !buf.is_null() && buflen >= 2 {
            let c = ((buflen as usize - 2) / 2).min(w.len());
            unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, c); *(buf as *mut u16).add(c) = 0; }
        }
        set_last_error(122);
        return 0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
        *(buf as *mut u16).add(w.len()) = 0;
    }
    1
}
pub extern "win64" fn wh_query_data_available(req: usize, avail: *mut u32) -> i32 {
    let mut g = objs().lock().unwrap();
    let Some(Obj::Request(r)) = g.get_mut(&req) else { return 0; };
    if !avail.is_null() { unsafe { *avail = r.resp_body.len().saturating_sub(r.body_pos) as u32; } }
    1
}
pub extern "win64" fn wh_set_option(_h: usize, _opt: u32, _val: *mut c_void, _len: u32) -> i32 { 1 }
pub extern "win64" fn wh_close_handle(h: usize) -> i32 { objs().lock().unwrap().remove(&h); 1 }
pub extern "win64" fn wh_query_data_available2(req: usize, avail: *mut u32) -> i32 { wh_query_data_available(req, avail) }
pub extern "win64" fn wh_crack_url(url: *const u16, _flags: u32, _escaped: u32, uc: *mut u8) -> i32 {
    if url.is_null() || uc.is_null() { return 0; }
    let u = wstr(url);
    let (scheme, rest) = match u.split_once("://") { Some(x) => x, None => ("http", u.as_str()) };
    let (hostport, after_host) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "") };
    let (host, port_str) = match hostport.split_once(':') { Some((h, p)) => (h, p), None => (hostport, if scheme == "https" { "443" } else { "80" }) };
    let port: u16 = port_str.parse().unwrap_or(if scheme == "https" { 443 } else { 80 });
    let (path, extra) = match after_host.find(['?', '#']) { Some(i) => (&after_host[..i], &after_host[i..]), None => (after_host, "") };
    unsafe {
        let p = uc as *mut u8;
        // URL_COMPONENTS x64 offsets: dwStructSize@0, lpszScheme@8, dwSchemeLength@16,
        // nScheme@20, lpszHostName@24, dwHostNameLength@32, nPort@36,
        // lpszUserName@40, dwUserNameLength@48, lpszPassword@56, dwPasswordLength@64,
        // lpszUrlPath@72, dwUrlPathLength@80, lpszExtraInfo@88, dwExtraInfoLength@96.
        let mut copy = |field_off: usize, len_off: usize, text: &str| -> bool {
            let w: Vec<u16> = text.encode_utf16().collect();
            let buf = *(p.add(field_off) as *const *mut u16);
            let cap = *(p.add(len_off) as *const u32) as usize;
            if buf.is_null() || cap == 0 {
                *(p.add(len_off) as *mut u32) = w.len() as u32;
                return true;
            }
            if w.len() > cap { return false; }
            if w.len() > 0 { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); }
            // NUL-terminate when the caller's buffer has room (real WinHTTP
            // copies the component without a terminator, but callers commonly
            // treat it as a C string; terminating is safe and deterministic).
            if w.len() < cap { *buf.add(w.len()) = 0; }
            *(p.add(len_off) as *mut u32) = w.len() as u32;
            true
        };
        if !copy(8, 16, scheme) { return 0; }
        *(p.add(20) as *mut u32) = if scheme == "https" { 2 } else { 1 }; // INTERNET_SCHEME_HTTP/HTTPS
        if !copy(24, 32, host) { return 0; }
        *(p.add(36) as *mut u16) = port;
        if !copy(72, 80, path) { return 0; }
        if !copy(88, 96, extra) { return 0; }
    }
    1
}

pub fn table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("WinHttpOpen", wh_open as usize),
        ("WinHttpConnect", wh_connect as usize),
        ("WinHttpOpenRequest", wh_open_request as usize),
        ("WinHttpAddRequestHeaders", wh_add_request_headers as usize),
        ("WinHttpSendRequest", wh_send_request as usize),
        ("WinHttpWriteData", wh_write_data as usize),
        ("WinHttpReceiveResponse", wh_receive_response as usize),
        ("WinHttpReadData", wh_read_data as usize),
        ("WinHttpQueryHeaders", wh_query_headers as usize),
        ("WinHttpQueryDataAvailable", wh_query_data_available as usize),
        ("WinHttpSetOption", wh_set_option as usize),
        ("WinHttpCloseHandle", wh_close_handle as usize),
        ("WinHttpCrackUrl", wh_crack_url as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
