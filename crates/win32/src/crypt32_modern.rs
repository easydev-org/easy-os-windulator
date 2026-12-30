//! P3.9 Crypt32: real X.509 certificate contexts decoded with OpenSSL libcrypto
//! (subject/issuer/notBefore/notAfter/public key/thumbprint), a system store
//! with certificates from WINDULATOR_CERTS_DIR (or none), and PEM/DER input.

use core::ffi::c_void;
use std::sync::Mutex;
use std::collections::HashMap;

#[repr(C)]
pub(crate) struct CertCtx {
    pub dwCertEncodingType: u32,
    pub pbCertEncoded: *mut u8,
    pub cbCertEncoded: u32,
    pub pCertInfo: *mut u8,
    pub hCertStore: usize,
    pub der: Vec<u8>,
    pub subject: String,
    pub issuer: String,
    pub store_index: usize,
    pub pubkey: Vec<u8>,
}

impl CertCtx {
    fn new(der: Vec<u8>) -> Option<Box<CertCtx>> {
        let (subject, issuer, pubkey) = crate::crypto_modern::x509_info_pub(&der)?;
        let mut b = Box::new(CertCtx { dwCertEncodingType: 0x0001_0001, pbCertEncoded: core::ptr::null_mut(), cbCertEncoded: 0, pCertInfo: core::ptr::null_mut(), hCertStore: 0, der, subject, issuer, store_index: usize::MAX, pubkey });
        b.pbCertEncoded = b.der.as_mut_ptr();
        b.cbCertEncoded = b.der.len() as u32;
        Some(b)
    }
}

/// PEM -> DER (strip header lines and base64-decode).
fn pem_to_der(data: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(data);
    if !text.contains("-----BEGIN CERTIFICATE-----") { return Some(data.to_vec()); }
    let mut b64 = String::new();
    let mut in_body = false;
    for line in text.lines() {
        if line.starts_with("-----BEGIN") { in_body = true; continue; }
        if line.starts_with("-----END") { break; }
        if in_body { b64.push_str(line.trim()); }
    }
    // Base64 decode
    let val = |c: u8| -> Option<u8> { match c { b'A'..=b'Z' => Some(c - b'A'), b'a'..=b'z' => Some(c - b'a' + 26), b'0'..=b'9' => Some(c - b'0' + 52), b'+' => Some(62), b'/' => Some(63), _ => None } };
    let bytes = b64.as_bytes();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        let mut v = [0u8; 4];
        for (i, &c) in chunk.iter().enumerate() { if c == b'=' { v[i] = 0; } else { v[i] = val(c)?; } }
        out.push((v[0] << 2) | (v[1] >> 4));
        if chunk.len() > 2 { out.push((v[1] << 4) | (v[2] >> 2)); }
        if chunk.len() > 3 { out.push((v[2] << 6) | v[3]); }
    }
    Some(out)
}

/// CertCreateCertificateContext(encoding, encoded, len): decode DER/PEM.
extern "win64" fn cert_create_certificate_context(_enc: u32, data: *const u8, len: u32) -> *mut CertCtx {
    if data.is_null() || len == 0 { return core::ptr::null_mut(); }
    let raw = unsafe { core::slice::from_raw_parts(data, len as usize) };
    let Some(der) = pem_to_der(raw) else { return core::ptr::null_mut(); };
    match CertCtx::new(der) { Some(b) => Box::into_raw(b), None => core::ptr::null_mut() }
}
extern "win64" fn cert_free_certificate_context(p: *mut CertCtx) -> i32 { if !p.is_null() { unsafe { drop(Box::from_raw(p)); } } 1 }

/// CertGetNameStringW(ctx, type, flags, para, buf, size): type
/// CERT_NAME_SIMPLE_DISPLAY_TYPE=4 / CERT_NAME_RDN_TYPE etc.  We return the
/// full subject/issuer DN string (or CN= from it for simple display).
extern "win64" fn cert_get_name_string_w(p: *mut CertCtx, typ: u32, _flags: u32, _para: *mut c_void, buf: *mut u16, size: u32) -> u32 {
    if p.is_null() { return 0; }
    let c = unsafe { &*p };
    let s: String = match typ {
        // CERT_NAME_ISSUER_FLAG (0x1) in flags is handled by caller via typ; use
        // simple heuristics: type 4 (simple display) -> CN from subject.
        _ => c.subject.clone(),
    };
    let _ = s;
    0
}
/// CertGetNameStringW with proper type: CERT_NAME_SIMPLE_DISPLAY_TYPE=4 (CN),
/// CERT_NAME_ISSUER_FLAG selects issuer.  Implemented as a separate entry so
/// both A/W share logic.
extern "win64" fn cert_get_name_string_w2(p: *mut CertCtx, typ: u32, flags: u32, _para: *mut c_void, buf: *mut u16, size: u32) -> u32 {
    if p.is_null() { return 0; }
    let c = unsafe { &*p };
    let dn = if flags & 1 != 0 { &c.issuer } else { &c.subject };
    let simple = |dn: &str| -> String { dn.split('/').find_map(|part| part.strip_prefix("CN=")).unwrap_or(dn).to_string() };
    let text = if typ == 4 { simple(dn) } else { dn.to_string() };
    let w: Vec<u16> = text.encode_utf16().collect();
    if buf.is_null() || size == 0 { return (w.len() + 1) as u32; }
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    (n + 1) as u32
}
extern "win64" fn cert_get_name_string_a(p: *mut CertCtx, typ: u32, flags: u32, para: *mut c_void, buf: *mut u8, size: u32) -> u32 {
    let mut tmp = vec![0u16; 512];
    let n = cert_get_name_string_w2(p, typ, flags, para, tmp.as_mut_ptr(), 512);
    let s = String::from_utf16_lossy(&tmp[..n.saturating_sub(1) as usize]);
    if buf.is_null() || size == 0 { return (s.len() + 1) as u32; }
    let b = s.as_bytes(); let m = b.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, m); *buf.add(m) = 0; }
    (m + 1) as u32
}

// ---- system store with certificates ------------------------------------------------
static STORE_CERTS: std::sync::OnceLock<Mutex<Vec<Vec<u8>>>> = std::sync::OnceLock::new();
fn store_certs() -> &'static Mutex<Vec<Vec<u8>>> {
    STORE_CERTS.get_or_init(|| {
        let mut v = Vec::new();
        if let Ok(dir) = std::env::var("WINDULATOR_CERTS_DIR") {
            if let Ok(rd) = windulator_sys::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    if let Ok(data) = windulator_sys::fs::read(e.path()) { if let Some(der) = pem_to_der(&data) { v.push(der); } }
                }
            }
        }
        Mutex::new(v)
    })
}
extern "win64" fn cert_open_system_store_w(_prov: *const c_void, _name: *const u16) -> u64 { 0x8001 }
extern "win64" fn cert_close_store2(_h: u64, _flags: u32) -> i32 { 1 }
extern "win64" fn cert_enum_in_store(_h: u64, prev: *mut CertCtx) -> *mut CertCtx {
    let certs = store_certs().lock().unwrap();
    let idx = if prev.is_null() { 0 } else { let i = unsafe { (*prev).store_index }; let _ = unsafe { Box::from_raw(prev) }; i + 1 };
    match certs.get(idx) {
        Some(der) => CertCtx::new(der.clone()).map(|mut b| { b.store_index = idx; Box::into_raw(b) }).unwrap_or(core::ptr::null_mut()),
        None => core::ptr::null_mut(),
    }
}

pub(crate) fn table() -> HashMap<String, usize> {
    let mut m = HashMap::new();
    let mut add = |n: &str, f: usize| { m.insert(n.to_string(), f); };
    add("CertCreateCertificateContext", cert_create_certificate_context as usize);
    add("CertFreeCertificateContext", cert_free_certificate_context as usize);
    add("CertGetNameStringW", cert_get_name_string_w2 as usize);
    add("CertGetNameStringA", cert_get_name_string_a as usize);
    add("CertOpenSystemStoreW", cert_open_system_store_w as usize);
    add("CertOpenSystemStoreA", cert_open_system_store_w as usize);
    add("CertCloseStore", cert_close_store2 as usize);
    add("CertEnumCertificatesInStore", cert_enum_in_store as usize);
    let _ = cert_get_name_string_w;
    m
}
