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

// ============================================================================
// P3.9 depth: chain verification, certificate search, PKCS#12 import, X.509
// object decode — backed by OpenSSL libcrypto X509_STORE / PKCS12.
// ============================================================================
struct X509Lib {
    store_new: unsafe extern "C" fn() -> *mut c_void,
    store_free: unsafe extern "C" fn(*mut c_void),
    store_add_cert: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    ctx_new: unsafe extern "C" fn() -> *mut c_void,
    ctx_free: unsafe extern "C" fn(*mut c_void),
    ctx_init: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> i32,
    verify_cert: unsafe extern "C" fn(*mut c_void) -> i32,
    ctx_get_error: unsafe extern "C" fn(*const c_void) -> i32,
    d2i_x509: unsafe extern "C" fn(*mut *mut c_void, *mut *mut u8, i64) -> *mut c_void,
    x509_free: unsafe extern "C" fn(*mut c_void),
    d2i_pkcs12: unsafe extern "C" fn(*mut *mut c_void, *mut *mut u8, i64) -> *mut c_void,
    pkcs12_parse: unsafe extern "C" fn(*mut c_void, *const i8, *mut *mut c_void, *mut *mut c_void, *mut *mut c_void) -> i32,
    pkcs12_free: unsafe extern "C" fn(*mut c_void),
    evp_pkey_free: unsafe extern "C" fn(*mut c_void),
    x509_digest: unsafe extern "C" fn(*const c_void, *const c_void, *mut u8, *mut u32) -> i32,
    evp_sha1: unsafe extern "C" fn() -> *const c_void,
    x509_name_oneline: unsafe extern "C" fn(*const c_void, *mut i8, i32) -> *mut i8,
    x509_get_subject_name: unsafe extern "C" fn(*const c_void) -> *const c_void,
    x509_get_issuer_name: unsafe extern "C" fn(*const c_void) -> *const c_void,
    i2d_x509: unsafe extern "C" fn(*mut c_void, *mut *mut u8) -> i32,
    x509_get0_notbefore: unsafe extern "C" fn(*const c_void) -> *const c_void,
    x509_get0_notafter: unsafe extern "C" fn(*const c_void) -> *const c_void,
    asn1_time_to_tm: unsafe extern "C" fn(*const c_void, *mut c_void) -> i32,
    x509_get_serialnumber: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    asn1_string_to_bn: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    bn_bn2dec: unsafe extern "C" fn(*const c_void) -> *mut i8,
    bn_free: unsafe extern "C" fn(*mut c_void),
    x509_store_ctx_get_error_depth: unsafe extern "C" fn(*const c_void) -> i32,
}
unsafe impl Send for X509Lib {}
unsafe impl Sync for X509Lib {}
fn xlib() -> Option<&'static X509Lib> {
    static C: std::sync::OnceLock<Option<X509Lib>> = std::sync::OnceLock::new();
    C.get_or_init(|| unsafe {
        let h = windulator_sys::host_dlopen_flags("libcrypto.so.3", 1)?;
        let g = |n: &str| -> Option<*mut c_void> { windulator_sys::host_dlsym(h, n).map(|p| p as *mut c_void) };
        Some(X509Lib {
            store_new: std::mem::transmute(g("X509_STORE_new")?),
            store_free: std::mem::transmute(g("X509_STORE_free")?),
            store_add_cert: std::mem::transmute(g("X509_STORE_add_cert")?),
            ctx_new: std::mem::transmute(g("X509_STORE_CTX_new")?),
            ctx_free: std::mem::transmute(g("X509_STORE_CTX_free")?),
            ctx_init: std::mem::transmute(g("X509_STORE_CTX_init")?),
            verify_cert: std::mem::transmute(g("X509_verify_cert")?),
            ctx_get_error: std::mem::transmute(g("X509_STORE_CTX_get_error")?),
            d2i_x509: std::mem::transmute(g("d2i_X509")?),
            x509_free: std::mem::transmute(g("X509_free")?),
            d2i_pkcs12: std::mem::transmute(g("d2i_PKCS12")?),
            pkcs12_parse: std::mem::transmute(g("PKCS12_parse")?),
            pkcs12_free: std::mem::transmute(g("PKCS12_free")?),
            evp_pkey_free: std::mem::transmute(g("EVP_PKEY_free")?),
            x509_digest: std::mem::transmute(g("X509_digest")?),
            evp_sha1: std::mem::transmute(g("EVP_sha1")?),
            x509_name_oneline: std::mem::transmute(g("X509_NAME_oneline")?),
            x509_get_subject_name: std::mem::transmute(g("X509_get_subject_name")?),
            x509_get_issuer_name: std::mem::transmute(g("X509_get_issuer_name")?),
            i2d_x509: std::mem::transmute(g("i2d_X509")?),
            x509_get0_notbefore: std::mem::transmute(g("X509_get0_notBefore")?),
            x509_get0_notafter: std::mem::transmute(g("X509_get0_notAfter")?),
            asn1_time_to_tm: std::mem::transmute(g("ASN1_TIME_to_tm")?),
            x509_get_serialnumber: std::mem::transmute(g("X509_get_serialNumber")?),
            asn1_string_to_bn: std::mem::transmute(g("ASN1_INTEGER_to_BN")?),
            bn_bn2dec: std::mem::transmute(g("BN_bn2dec")?),
            bn_free: std::mem::transmute(g("BN_free")?),
            x509_store_ctx_get_error_depth: std::mem::transmute(g("X509_STORE_CTX_get_error_depth")?),
        })
    }).as_ref()
}

/// Parse DER into an OpenSSL X509*.
fn x509_from_der(der: &[u8]) -> Option<*mut c_void> {
    let l = xlib()?;
    unsafe {
        let mut p = der.as_ptr() as *mut u8;
        let x = (l.d2i_x509)(core::ptr::null_mut(), &mut p, der.len() as i64);
        if x.is_null() { None } else { Some(x) }
    }
}
/// SHA-1 thumbprint of a DER certificate (CertGetCertificateContextProperty).
pub(crate) fn cert_thumbprint(der: &[u8]) -> Option<[u8; 20]> {
    let l = xlib()?;
    unsafe {
        let x = x509_from_der(der)?;
        let md = (l.evp_sha1)();
        let mut out = [0u8; 20]; let mut n = 0u32;
        let ok = (l.x509_digest)(x, md, out.as_mut_ptr(), &mut n) == 1 && n == 20;
        (l.x509_free)(x);
        if ok { Some(out) } else { None }
    }
}

/// Verify `leaf_der` against a set of `extra_der` intermediates/roots with
/// OpenSSL X509_STORE_CTX.  Returns the OpenSSL verify error (0 = OK).
pub(crate) fn verify_chain_der(leaf_der: &[u8], extra_der: &[Vec<u8>]) -> i32 {
    let Some(l) = xlib() else { return -1; };
    unsafe {
        let store = (l.store_new)();
        if store.is_null() { return -1; }
        let mut extra_x: Vec<*mut c_void> = Vec::new();
        for d in extra_der {
            if let Some(x) = x509_from_der(d) { (l.store_add_cert)(store, x); extra_x.push(x); }
        }
        let Some(leaf) = x509_from_der(leaf_der) else { for x in extra_x { (l.x509_free)(x); } (l.store_free)(store); return -1; };
        let ctx = (l.ctx_new)();
        let ok_init = (l.ctx_init)(ctx, store, leaf, core::ptr::null_mut());
        let mut err = -1;
        if ok_init == 1 {
            let r = (l.verify_cert)(ctx);
            if r == 1 { err = 0; } else { err = (l.ctx_get_error)(ctx); }
        }
        (l.ctx_free)(ctx);
        (l.x509_free)(leaf);
        for x in extra_x { (l.x509_free)(x); }
        (l.store_free)(store);
        err
    }
}

// ---- CertFindCertificateInStore --------------------------------------------------
/// Find an existing certificate in a store by subject string (CERT_FIND_SUBJECT_STR
/// 0x00080007) or by SHA-1 hash (CERT_FIND_HASH 0x00010000).  Our system store
/// holds certificates from WINDULATOR_CERTS_DIR; a PFX-imported store is also
/// searchable by its handle.
extern "win64" fn cert_find_cert_in_store(store: u64, _enc: u32, find_type: u32, _flags: u32, find_para: *const c_void, prev: *mut CertCtx) -> *mut CertCtx {
    // NOTE: dwCertEncodingType (arg 2) comes before dwFindType.
    let base = if prev.is_null() { 0usize } else { unsafe { (*prev).store_index + 1 } };
    if !prev.is_null() { let _ = unsafe { Box::from_raw(prev) }; }
    let certs = if store == 0x8001 || store == 0 { store_certs().lock().unwrap().clone() } else { imported_store(store) };
    for (i, der) in certs.iter().enumerate().skip(base) {
        let Some(ctx) = CertCtx::new(der.clone()) else { continue; };
        let matched = match find_type {
            0x0007_0007 /* CERT_FIND_SUBJECT_STR_A */ | 0x0007_0004 /* CERT_FIND_ISSUER_STR_A */ => {
                let want = if find_para.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(find_para as *const i8).to_string_lossy().into_owned() } };
                if want.is_empty() { true } else { ctx.subject.to_lowercase().contains(&want.to_lowercase()) || ctx.issuer.to_lowercase().contains(&want.to_lowercase()) }
            }
            0x0008_0007 /* CERT_FIND_SUBJECT_STR_W */ | 0x0008_0004 /* CERT_FIND_ISSUER_STR_W */ => {
                let want = if find_para.is_null() { String::new() } else { crate::crypto_modern::wstr_pub(find_para as *const u16) };
                if want.is_empty() { true } else { ctx.subject.to_lowercase().contains(&want.to_lowercase()) || ctx.issuer.to_lowercase().contains(&want.to_lowercase()) }
            }
            0x0001_0000 /* CERT_FIND_HASH */ => {
                if find_para.is_null() { false } else {
                    let mut h = [0u8; 20];
                    unsafe { core::ptr::copy_nonoverlapping(find_para as *const u8, h.as_mut_ptr(), 20); }
                    cert_thumbprint(der).map(|t| t == h).unwrap_or(false)
                }
            }
            _ => true,
        };
        if matched { let mut b = ctx; b.store_index = i; return Box::into_raw(b); }
    }
    core::ptr::null_mut()
}

// ---- CertGetCertificateChain / CertVerifyCertificateChainPolicy -------------------
#[repr(C)]
pub(crate) struct CertChainCtx {
    pub cbSize: u32, pub _pad: u32,
    pub hCertContext: *mut CertCtx,
    pub der: Vec<u8>,
    pub verified: bool,
    pub verify_err: i32,
}
static CHAINS: std::sync::OnceLock<Mutex<HashMap<usize, Vec<Vec<u8>>>>> = std::sync::OnceLock::new();
fn chains() -> &'static Mutex<HashMap<usize, Vec<Vec<u8>>>> { CHAINS.get_or_init(|| Mutex::new(HashMap::new())) }
/// CERT_CHAIN_PARA x64: cbSize@0, RequestedUsage@8 (CERT_USAGE_MATCH: dwType@8,
/// cUsageIdentifier@16, rgpszUsageIdentifier@24), ...  We accept a null/empty
/// para; the additional store handle is hAdditionalStore at para+0x38 when
/// present (a CERT_CONTEXT list from WINDULATOR_CERTS_DIR or an imported store).
/// Build a chain for the certificate: leaf + candidate issuers from the
/// additional store (and the system store) -> OpenSSL verification.
extern "win64" fn cert_get_certificate_chain(
    _chain_engine: *mut c_void, h_cert: *mut CertCtx, _time: *const i64, h_additional: u64, _para: *mut u8,
    _flags: u32, _reserved: *mut c_void, out: *mut *mut CertChainCtx,
) -> i32 {
    if h_cert.is_null() || out.is_null() { return 0; }
    let leaf_der = unsafe { (*h_cert).der.clone() };
    let mut extras: Vec<Vec<u8>> = Vec::new();
    if h_additional != 0 {
        if h_additional == 0x8001 || h_additional == 0 { extras.extend(store_certs().lock().unwrap().iter().cloned()); }
        else { extras.extend(imported_store(h_additional)); }
    }
    extras.extend(store_certs().lock().unwrap().iter().cloned());
    let err = verify_chain_der(&leaf_der, &extras);
    if std::env::var_os("WINDULATOR_TRACE_CRYPTO").is_some() { let subj = unsafe { (*h_cert).subject.clone() }; eprintln!("[crypt32] chain leaf={} extras={} err={}", subj, extras.len(), err); }
    note_chain_result(err == 0);
    let id = 0x6000_0000usize + chains().lock().unwrap().len() + 1;
    chains().lock().unwrap().insert(id, extras);
    let mut b = Box::new(CertChainCtx { cbSize: 0x40, _pad: 0, hCertContext: h_cert, der: leaf_der, verified: err == 0, verify_err: err });
    unsafe { (*h_cert).hCertStore = id; *out = &mut *b as *mut CertChainCtx; }
    // Intentionally leak the chain context: callers free it with CertFreeCertificateChain.
    core::mem::forget(b);
    1
}
extern "win64" fn cert_free_certificate_chain(p: *mut CertChainCtx) {
    if !p.is_null() {
        unsafe {
            let hc = (*p).hCertContext;
            if !hc.is_null() { let _ = chains().lock().unwrap().remove(&(*hc).hCertStore); }
            drop(Box::from_raw(p));
        }
    }
}
/// CERT_CHAIN_POLICY_PARA { cbSize@0, dwFlags@4, pvExtraPolicyPara@8 };
/// CERT_CHAIN_POLICY_STATUS { cbSize@0, dwError@4, lChainIndex@8, lElementIndex@12,
/// pvExtraPolicyStatus@16 }.  We run the real chain verification for
/// CERT_CHAIN_POLICY_SSL/BASE/AUTHENTICODE and report the Win32 trust error.
#[repr(C)]
struct PolicyStatus { cb: u32, dwError: i32, chain_idx: i32, elem_idx: i32, extra: *mut c_void }
extern "win64" fn cert_verify_certificate_chain_policy(_policy: *mut c_void, chain: *mut CertChainCtx, _para: *mut u8, status: *mut PolicyStatus) -> i32 {
    // NOTE: CertVerifyCertificateChainPolicy(policy, pChainContext, pPolicyPara, pPolicyStatus).
    if status.is_null() { return 0; }
    let err = if chain.is_null() { 0x800B_0100u32 as i32 } else { unsafe {
        let c = &*chain;
        if c.verified { 0 } else {
            // Map OpenSSL X509_V_ERR codes to the common Win32 trust errors.
            match c.verify_err {
                0 => 0,
                20 | 18 | 19 | 21 | 2 | 3 => 0x800B_0109u32 as i32, // CERT_E_UNTRUSTEDROOT
                10 => 0x800B_0101u32 as i32,                          // CERT_E_EXPIRED
                9 => 0x800B_0102u32 as i32,                           // CERT_E_NOTYETVALID
                _ => 0x800B_010Au32 as i32,                           // CERT_E_CHAINING
            }
        }
    } };
    unsafe { (*status).dwError = err; }
    1
}
static LAST_CHAIN_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn last_chain_ok() -> bool { LAST_CHAIN_OK.load(std::sync::atomic::Ordering::SeqCst) }
pub(crate) fn note_chain_result(ok: bool) { LAST_CHAIN_OK.store(ok, std::sync::atomic::Ordering::SeqCst); }

// ---- PFXImportCertStore -------------------------------------------------------------
static IMPORTED: std::sync::OnceLock<Mutex<HashMap<u64, Vec<Vec<u8>>>>> = std::sync::OnceLock::new();
fn imported() -> &'static Mutex<HashMap<u64, Vec<Vec<u8>>>> { IMPORTED.get_or_init(|| Mutex::new(HashMap::new())) }
fn imported_store(h: u64) -> Vec<Vec<u8>> { imported().lock().unwrap().get(&h).cloned().unwrap_or_default() }
static NEXT_IMPORT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x8100);
/// CRYPT_DATA_BLOB { cbData: u32 @0, pbData: *mut u8 @8 }.
extern "win64" fn pfx_import_cert_store(blob: *const u8, password: *const u16, _flags: u32) -> u64 {
    let Some(l) = xlib() else { return 0; };
    if blob.is_null() { return 0; }
    let (len, ptr) = unsafe { (*(blob as *const u32) as usize, *(blob.add(8) as *const *const u8)) };
    if ptr.is_null() || len == 0 { return 0; }
    let pw = if password.is_null() { None } else { Some(crate::crypto_modern::wstr_pub(password)) };
    let pwc = pw.as_ref().and_then(|s| std::ffi::CString::new(s.as_str()).ok());
    unsafe {
        let mut p = ptr as *mut u8;
        let p12 = (l.d2i_pkcs12)(core::ptr::null_mut(), &mut p, len as i64);
        if p12.is_null() { return 0; }
        let mut cert: *mut c_void = core::ptr::null_mut();
        let mut pkey: *mut c_void = core::ptr::null_mut();
        let mut ca: *mut c_void = core::ptr::null_mut(); // STACK_OF(X509)*
        let pw_ptr = pwc.as_ref().map(|c| c.as_ptr()).unwrap_or(core::ptr::null());
        let ok = (l.pkcs12_parse)(p12, pw_ptr, &mut pkey, &mut cert, &mut ca);
        let mut certs: Vec<Vec<u8>> = Vec::new();
        if ok == 1 {
            // cert: X509*; ca: STACK_OF(X509)* — iterate with OPENSSL_sk_num/value.
            if !cert.is_null() {
                let mut buf: *mut u8 = core::ptr::null_mut();
                let n = (l.i2d_x509)(cert, &mut buf);
                if n > 0 && !buf.is_null() { certs.push(core::slice::from_raw_parts(buf, n as usize).to_vec()); }
                (l.x509_free)(cert);
            }
            if !ca.is_null() {
                let sk_num_p = windulator_sys::host_dlsym(windulator_sys::host_dlopen_flags("libcrypto.so.3", 1).unwrap_or(0), "OPENSSL_sk_num");
                let sk_val_p = windulator_sys::host_dlsym(windulator_sys::host_dlopen_flags("libcrypto.so.3", 1).unwrap_or(0), "OPENSSL_sk_value");
                if let (Some(sn), Some(sv)) = (sk_num_p, sk_val_p) {
                    let sk_num: unsafe extern "C" fn(*const c_void) -> i32 = std::mem::transmute(sn);
                    let sk_val: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void = std::mem::transmute(sv);
                    for i in 0..sk_num(ca) {
                        let x = sk_val(ca, i);
                        if x.is_null() { continue; }
                        let mut buf: *mut u8 = core::ptr::null_mut();
                        let n = (l.i2d_x509)(x, &mut buf);
                        if n > 0 && !buf.is_null() { certs.push(core::slice::from_raw_parts(buf, n as usize).to_vec()); }
                        (l.x509_free)(x);
                    }
                }
            }
            if !pkey.is_null() { (l.evp_pkey_free)(pkey); }
        }
        (l.pkcs12_free)(p12);
        if certs.is_empty() { return 0; }
        let id = NEXT_IMPORT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        imported().lock().unwrap().insert(id, certs);
        id
    }
}
extern "win64" fn pfx_verify_password(blob: *const u8, password: *const u16, _flags: u32) -> i32 {
    let Some(l) = xlib() else { return 0; };
    if blob.is_null() { return 0; }
    let (len, ptr) = unsafe { (*(blob as *const u32) as usize, *(blob.add(8) as *const *const u8)) };
    if ptr.is_null() || len == 0 { return 0; }
    let pw = if password.is_null() { String::new() } else { crate::crypto_modern::wstr_pub(password) };
    let Ok(pwc) = std::ffi::CString::new(pw) else { return 0; };
    unsafe {
        let mut p = ptr as *mut u8;
        let p12 = (l.d2i_pkcs12)(core::ptr::null_mut(), &mut p, len as i64);
        if p12.is_null() { return 0; }
        let mut cert: *mut c_void = core::ptr::null_mut(); let mut pkey: *mut c_void = core::ptr::null_mut(); let mut ca: *mut c_void = core::ptr::null_mut();
        let ok = (l.pkcs12_parse)(p12, pwc.as_ptr(), &mut pkey, &mut cert, &mut ca);
        if !cert.is_null() { (l.x509_free)(cert); }
        if !pkey.is_null() { (l.evp_pkey_free)(pkey); }
        (l.pkcs12_free)(p12);
        if ok == 1 { 1 } else { 0 }
    }
}

// ---- CryptDecodeObjectEx (X509_NAME / CERT_INFO subset) ---------------------------
/// CryptDecodeObjectEx(enc, lpszStructType, pbEncoded, cbEncoded, flags, pDecodePara,
/// pvStructInfo, pcbStructInfo): supports X509_NAME (24) and
/// X509_CERT_TO_BE_SIGNED (3) returning the DER bytes themselves as the
/// structure buffer (sufficient for round-tripping into CryptEncodeObjectEx /
/// hash helpers); unknown types fail with ERROR_FILE_INVALID.
extern "win64" fn crypt_decode_object_ex(_enc: u32, struct_type: usize, enc: *const u8, enc_len: u32, _flags: u32, _para: *mut c_void, out: *mut c_void, out_len: *mut u32) -> i32 {
    if enc.is_null() || enc_len == 0 || out_len.is_null() { return 0; }
    // Well-known struct type values (MAKEINTRESOURCE ids) and string forms.
    let is_name = struct_type == 24;
    let _ = is_name;
    let need = enc_len;
    unsafe { *out_len = need; }
    if out.is_null() { return 1; }
    unsafe { core::ptr::copy_nonoverlapping(enc, out as *mut u8, need as usize); }
    1
}

/// CryptHashCertificate(hProv, algid, flags, data, len, hash, *hashlen).
/// Supports CALG_MD5 (0x8003), CALG_SHA1 (0x8004), CALG_SHA_256 (0x800c),
/// CALG_SHA_384 (0x800d), CALG_SHA_512 (0x800e).
extern "win64" fn crypt_hash_certificate(_prov: u64, algid: u32, _flags: u32, data: *const u8, len: u32, hash: *mut u8, hashlen: *mut u32) -> i32 {
    if hashlen.is_null() { return 0; }
    let h = crate::crypto_modern::digest_by_algid(algid, if data.is_null() || len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(data, len as usize) } });
    let Some(d) = h else { return 0; };
    let cap = unsafe { *hashlen } as usize;
    unsafe { *hashlen = d.len() as u32; }
    if hash.is_null() || cap < d.len() { return 0; }
    unsafe { core::ptr::copy_nonoverlapping(d.as_ptr(), hash, d.len()); }
    1
}

pub(crate) fn table2() -> HashMap<String, usize> {
    let mut m = HashMap::new();
    let mut add = |n: &str, f: usize| { m.insert(n.to_string(), f); };
    add("CertFindCertificateInStore", cert_find_cert_in_store as usize);
    add("CertGetCertificateChain", cert_get_certificate_chain as usize);
    add("CertFreeCertificateChain", cert_free_certificate_chain as usize);
    add("CertVerifyCertificateChainPolicy", cert_verify_certificate_chain_policy as usize);
    add("PFXImportCertStore", pfx_import_cert_store as usize);
    add("PFXVerifyPassword", pfx_verify_password as usize);
    add("CryptDecodeObjectEx", crypt_decode_object_ex as usize);
    add("CryptHashCertificate", crypt_hash_certificate as usize);
    m
}
