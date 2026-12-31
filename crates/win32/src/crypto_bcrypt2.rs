//! P3.9 depth: BCrypt algorithm breadth implemented on the host OpenSSL
//! libcrypto (dlopen through windulator-sys, same pattern as crypto_modern):
//! - hashes: SHA1, SHA256, SHA384, SHA512, MD5 and HMAC-SHA* (secret passed to
//!   BCryptCreateHash or BCRYPT_ALG_HANDLE_HMAC_FLAG) via HMAC_CTX
//! - BCryptHash one-shot
//! - symmetric AES-128/192/256 in CBC (PKCS#7 with BCRYPT_BLOCK_PADDING) and
//!   GCM (BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO: nonce/auth data/tag),
//!   ECB fallback
//! - RSA-PSS sign/verify (BCRYPT_PSS_PADDING_INFO) and RSA-OAEP encrypt/decrypt
//!   (BCRYPT_OAEP_PADDING_INFO) via EVP_PKEY_CTX
//! The legacy lib.rs implementations (SHA-256 only, AES-256-CBC only) remain
//! as fallbacks if libcrypto is unavailable.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) struct Lib {
    hmac_ctx_new: unsafe extern "C" fn() -> *mut c_void,
    hmac_ctx_free: unsafe extern "C" fn(*mut c_void),
    hmac_init_ex: unsafe extern "C" fn(*mut c_void, *const c_void, i32, *const c_void, *mut c_void) -> i32,
    hmac_update: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32,
    hmac_final: unsafe extern "C" fn(*mut c_void, *mut u8, *mut u32) -> i32,
    md_ctx_new: unsafe extern "C" fn() -> *mut c_void,
    md_ctx_free: unsafe extern "C" fn(*mut c_void),
    digest_init_ex: unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void) -> i32,
    digest_update: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> i32,
    digest_final_ex: unsafe extern "C" fn(*mut c_void, *mut u8, *mut u32) -> i32,
    sha1: unsafe extern "C" fn() -> *const c_void,
    sha256: unsafe extern "C" fn() -> *const c_void,
    sha384: unsafe extern "C" fn() -> *const c_void,
    sha512: unsafe extern "C" fn() -> *const c_void,
    md5: unsafe extern "C" fn() -> *const c_void,
    cipher_ctx_new: unsafe extern "C" fn() -> *mut c_void,
    cipher_ctx_free: unsafe extern "C" fn(*mut c_void),
    cipher_ctx_ctrl: unsafe extern "C" fn(*mut c_void, i32, i32, *mut c_void) -> i32,
    cipher_ctx_set_padding: unsafe extern "C" fn(*mut c_void, i32) -> i32,
    aes_128_cbc: unsafe extern "C" fn() -> *const c_void,
    aes_192_cbc: unsafe extern "C" fn() -> *const c_void,
    aes_256_cbc: unsafe extern "C" fn() -> *const c_void,
    aes_128_gcm: unsafe extern "C" fn() -> *const c_void,
    aes_192_gcm: unsafe extern "C" fn() -> *const c_void,
    aes_256_gcm: unsafe extern "C" fn() -> *const c_void,
    aes_128_ecb: unsafe extern "C" fn() -> *const c_void,
    aes_192_ecb: unsafe extern "C" fn() -> *const c_void,
    aes_256_ecb: unsafe extern "C" fn() -> *const c_void,
    encrypt_init_ex: unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void, *const u8, *const u8) -> i32,
    encrypt_update: unsafe extern "C" fn(*mut c_void, *mut u8, *mut i32, *const u8, i32) -> i32,
    encrypt_final_ex: unsafe extern "C" fn(*mut c_void, *mut u8, *mut i32) -> i32,
    decrypt_init_ex: unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void, *const u8, *const u8) -> i32,
    decrypt_update: unsafe extern "C" fn(*mut c_void, *mut u8, *mut i32, *const u8, i32) -> i32,
    decrypt_final_ex: unsafe extern "C" fn(*mut c_void, *mut u8, *mut i32) -> i32,
    // RSA PSS / OAEP through EVP_PKEY_CTX
    evp_pkey_new: unsafe extern "C" fn() -> *mut c_void,
    evp_pkey_free: unsafe extern "C" fn(*mut c_void),
    evp_pkey_set1_rsa: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    pkey_ctx_new: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    pkey_ctx_free: unsafe extern "C" fn(*mut c_void),
    pkey_ctx_set_rsa_padding: unsafe extern "C" fn(*mut c_void, i32) -> i32,
    pkey_ctx_set_signature_md: unsafe extern "C" fn(*mut c_void, *const c_void) -> i32,
    pkey_ctx_set_rsa_pss_saltlen: unsafe extern "C" fn(*mut c_void, i32) -> i32,
    pkey_ctx_set_rsa_oaep_md: unsafe extern "C" fn(*mut c_void, *const c_void) -> i32,
    pkey_ctx_set_rsa_mgf1_md: unsafe extern "C" fn(*mut c_void, *const c_void) -> i32,
    pkey_sign_init: unsafe extern "C" fn(*mut c_void) -> i32,
    pkey_sign: unsafe extern "C" fn(*mut c_void, *mut u8, *mut usize, *const u8, usize) -> i32,
    pkey_verify_init: unsafe extern "C" fn(*mut c_void) -> i32,
    pkey_verify: unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize) -> i32,
    pkey_encrypt_init: unsafe extern "C" fn(*mut c_void) -> i32,
    pkey_encrypt: unsafe extern "C" fn(*mut c_void, *mut u8, *mut usize, *const u8, usize) -> i32,
    pkey_decrypt_init: unsafe extern "C" fn(*mut c_void) -> i32,
    pkey_decrypt: unsafe extern "C" fn(*mut c_void, *mut u8, *mut usize, *const u8, usize) -> i32,
}
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

fn lib() -> Option<&'static Lib> {
    static C: std::sync::OnceLock<Option<Lib>> = std::sync::OnceLock::new();
    C.get_or_init(|| unsafe {
        let h = windulator_sys::host_dlopen_flags("libcrypto.so.3", 1)?;
        let g = |n: &str| -> Option<*mut c_void> { windulator_sys::host_dlsym(h, n).map(|p| p as *mut c_void) };
        Some(Lib {
            hmac_ctx_new: std::mem::transmute(g("HMAC_CTX_new")?),
            hmac_ctx_free: std::mem::transmute(g("HMAC_CTX_free")?),
            hmac_init_ex: std::mem::transmute(g("HMAC_Init_ex")?),
            hmac_update: std::mem::transmute(g("HMAC_Update")?),
            hmac_final: std::mem::transmute(g("HMAC_Final")?),
            md_ctx_new: std::mem::transmute(g("EVP_MD_CTX_new")?),
            md_ctx_free: std::mem::transmute(g("EVP_MD_CTX_free")?),
            digest_init_ex: std::mem::transmute(g("EVP_DigestInit_ex")?),
            digest_update: std::mem::transmute(g("EVP_DigestUpdate")?),
            digest_final_ex: std::mem::transmute(g("EVP_DigestFinal_ex")?),
            sha1: std::mem::transmute(g("EVP_sha1")?),
            sha256: std::mem::transmute(g("EVP_sha256")?),
            sha384: std::mem::transmute(g("EVP_sha384")?),
            sha512: std::mem::transmute(g("EVP_sha512")?),
            md5: std::mem::transmute(g("EVP_md5")?),
            cipher_ctx_new: std::mem::transmute(g("EVP_CIPHER_CTX_new")?),
            cipher_ctx_free: std::mem::transmute(g("EVP_CIPHER_CTX_free")?),
            cipher_ctx_ctrl: std::mem::transmute(g("EVP_CIPHER_CTX_ctrl")?),
            cipher_ctx_set_padding: std::mem::transmute(g("EVP_CIPHER_CTX_set_padding")?),
            aes_128_cbc: std::mem::transmute(g("EVP_aes_128_cbc")?),
            aes_192_cbc: std::mem::transmute(g("EVP_aes_192_cbc")?),
            aes_256_cbc: std::mem::transmute(g("EVP_aes_256_cbc")?),
            aes_128_gcm: std::mem::transmute(g("EVP_aes_128_gcm")?),
            aes_192_gcm: std::mem::transmute(g("EVP_aes_192_gcm")?),
            aes_256_gcm: std::mem::transmute(g("EVP_aes_256_gcm")?),
            aes_128_ecb: std::mem::transmute(g("EVP_aes_128_ecb")?),
            aes_192_ecb: std::mem::transmute(g("EVP_aes_192_ecb")?),
            aes_256_ecb: std::mem::transmute(g("EVP_aes_256_ecb")?),
            encrypt_init_ex: std::mem::transmute(g("EVP_EncryptInit_ex")?),
            encrypt_update: std::mem::transmute(g("EVP_EncryptUpdate")?),
            encrypt_final_ex: std::mem::transmute(g("EVP_EncryptFinal_ex")?),
            decrypt_init_ex: std::mem::transmute(g("EVP_DecryptInit_ex")?),
            decrypt_update: std::mem::transmute(g("EVP_DecryptUpdate")?),
            decrypt_final_ex: std::mem::transmute(g("EVP_DecryptFinal_ex")?),
            evp_pkey_new: std::mem::transmute(g("EVP_PKEY_new")?),
            evp_pkey_free: std::mem::transmute(g("EVP_PKEY_free")?),
            evp_pkey_set1_rsa: std::mem::transmute(g("EVP_PKEY_set1_RSA")?),
            pkey_ctx_new: std::mem::transmute(g("EVP_PKEY_CTX_new")?),
            pkey_ctx_free: std::mem::transmute(g("EVP_PKEY_CTX_free")?),
            pkey_ctx_set_rsa_padding: std::mem::transmute(g("EVP_PKEY_CTX_set_rsa_padding")?),
            pkey_ctx_set_signature_md: std::mem::transmute(g("EVP_PKEY_CTX_set_signature_md")?),
            pkey_ctx_set_rsa_pss_saltlen: std::mem::transmute(g("EVP_PKEY_CTX_set_rsa_pss_saltlen")?),
            pkey_ctx_set_rsa_oaep_md: std::mem::transmute(g("EVP_PKEY_CTX_set_rsa_oaep_md")?),
            pkey_ctx_set_rsa_mgf1_md: std::mem::transmute(g("EVP_PKEY_CTX_set_rsa_mgf1_md")?),
            pkey_sign_init: std::mem::transmute(g("EVP_PKEY_sign_init")?),
            pkey_sign: std::mem::transmute(g("EVP_PKEY_sign")?),
            pkey_verify_init: std::mem::transmute(g("EVP_PKEY_verify_init")?),
            pkey_verify: std::mem::transmute(g("EVP_PKEY_verify")?),
            pkey_encrypt_init: std::mem::transmute(g("EVP_PKEY_encrypt_init")?),
            pkey_encrypt: std::mem::transmute(g("EVP_PKEY_encrypt")?),
            pkey_decrypt_init: std::mem::transmute(g("EVP_PKEY_decrypt_init")?),
            pkey_decrypt: std::mem::transmute(g("EVP_PKEY_decrypt")?),
        })
    }).as_ref()
}

const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_NOT_SUPPORTED: i32 = 0xC000_00A2u32 as i32;
const STATUS_AUTH_TAG_MISMATCH: i32 = 0xC000_A002u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;

fn alg_name(alg: usize) -> String { crate::bcrypt_alg_name(alg).to_ascii_uppercase() }
fn md_for(l: &Lib, name: &str) -> Option<*const c_void> {
    unsafe {
        if name.contains("SHA1") { Some((l.sha1)()) }
        else if name.contains("SHA256") { Some((l.sha256)()) }
        else if name.contains("SHA384") { Some((l.sha384)()) }
        else if name.contains("SHA512") { Some((l.sha512)()) }
        else if name.contains("MD5") { Some((l.md5)()) }
        else { None }
    }
}
fn digest_len(name: &str) -> usize {
    if name.contains("SHA1") { 20 } else if name.contains("SHA256") { 32 } else if name.contains("SHA384") { 48 } else if name.contains("SHA512") { 64 } else if name.contains("MD5") { 16 } else { 32 }
}

// ---- hashes ---------------------------------------------------------------------------
pub(crate) struct H2 { pub alg: String, pub hmac: bool, pub key: Vec<u8>, pub data: Vec<u8>, pub alg_handle: usize, pub secret: Vec<u8> }
static HASHES2: std::sync::OnceLock<Mutex<HashMap<usize, H2>>> = std::sync::OnceLock::new();
fn h2() -> &'static Mutex<HashMap<usize, H2>> { HASHES2.get_or_init(|| Mutex::new(HashMap::new())) }
static H2_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7900);

pub(crate) fn create_hash(alg: usize, out: *mut usize, secret: *mut u8, secretlen: u32, flags: u32) -> Option<i32> {
    let name = alg_name(alg);
    let is_hash = name.contains("SHA") || name.contains("MD5");
    if !is_hash { return None; }
    if out.is_null() { return Some(STATUS_INVALID_PARAMETER); }
    let secret_v = if secret.is_null() || secretlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(secret, secretlen as usize).to_vec() } };
    let hmac = !secret_v.is_empty() || flags & 0x8 != 0 || crate::bcrypt_alg_is_hmac(alg);
    let id = H2_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    unsafe { *out = id; }
    h2().lock().unwrap().insert(id, H2 { alg: name, hmac, key: secret_v, data: Vec::new(), alg_handle: alg, secret: Vec::new() });
    Some(0)
}
pub(crate) fn hash_data(h: usize, data: *mut u8, len: u32) -> Option<i32> {
    let mut g = h2().lock().unwrap();
    let Some(e) = g.get_mut(&h) else { return None; };
    if !data.is_null() && len > 0 { e.data.extend_from_slice(unsafe { core::slice::from_raw_parts(data, len as usize) }); }
    Some(0)
}
pub(crate) fn finish_hash(h: usize, out: *mut u8, len: u32) -> Option<i32> {
    let Some(l) = lib() else { return None; };
    let mut g = h2().lock().unwrap();
    let Some(e) = g.get_mut(&h) else { return None; };
    if out.is_null() { return Some(STATUS_INVALID_PARAMETER); }
    let Some(md) = md_for(l, &e.alg) else { return Some(STATUS_NOT_SUPPORTED); };
    let need = digest_len(&e.alg);
    if (len as usize) < need { return Some(STATUS_BUFFER_TOO_SMALL); }
    let mut outv = vec![0u8; need];
    unsafe {
        if e.hmac {
            let ctx = (l.hmac_ctx_new)();
            if ctx.is_null() { return Some(STATUS_INVALID_PARAMETER); }
            let ok = (l.hmac_init_ex)(ctx, if e.key.is_empty() { core::ptr::null() } else { e.key.as_ptr() as *const c_void }, e.key.len() as i32, md, core::ptr::null_mut()) == 1
                && (e.data.is_empty() || (l.hmac_update)(ctx, e.data.as_ptr(), e.data.len()) == 1)
                && (l.hmac_final)(ctx, outv.as_mut_ptr(), core::ptr::null_mut()) == 1;
            (l.hmac_ctx_free)(ctx);
            if !ok { return Some(STATUS_INVALID_PARAMETER); }
        } else {
            let ctx = (l.md_ctx_new)();
            if ctx.is_null() { return Some(STATUS_INVALID_PARAMETER); }
            let ok = (l.digest_init_ex)(ctx, md, core::ptr::null()) == 1
                && (e.data.is_empty() || (l.digest_update)(ctx, e.data.as_ptr() as *const c_void, e.data.len()) == 1)
                && (l.digest_final_ex)(ctx, outv.as_mut_ptr(), core::ptr::null_mut()) == 1;
            (l.md_ctx_free)(ctx);
            if !ok { return Some(STATUS_INVALID_PARAMETER); }
        }
        core::ptr::copy_nonoverlapping(outv.as_ptr(), out, need);
    }
    e.data.clear();
    Some(0)
}
pub(crate) fn destroy_hash(h: usize) -> Option<i32> { h2().lock().unwrap().remove(&h); Some(0) }

/// BCryptHash(alg, secret, secretlen, input, inlen, output, outlen).
pub(crate) fn hash_once(alg: usize, secret: *mut u8, secretlen: u32, input: *mut u8, inlen: u32, out: *mut u8, outlen: u32) -> Option<i32> {
    let name = alg_name(alg);
    if !(name.contains("SHA") || name.contains("MD5")) { return None; }
    let Some(l) = lib() else { return None; };
    let Some(md) = md_for(l, &name) else { return Some(STATUS_NOT_SUPPORTED); };
    if out.is_null() || (outlen as usize) < digest_len(&name) { return Some(STATUS_BUFFER_TOO_SMALL); }
    let data = if input.is_null() || inlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(input, inlen as usize).to_vec() } };
    let key = if secret.is_null() || secretlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(secret, secretlen as usize).to_vec() } };
    let need = digest_len(&name);
    let mut outv = vec![0u8; need];
    unsafe {
        if key.is_empty() {
            let ctx = (l.md_ctx_new)();
            if ctx.is_null() { return Some(STATUS_INVALID_PARAMETER); }
            let ok = (l.digest_init_ex)(ctx, md, core::ptr::null()) == 1 && (data.is_empty() || (l.digest_update)(ctx, data.as_ptr() as *const c_void, data.len()) == 1) && (l.digest_final_ex)(ctx, outv.as_mut_ptr(), core::ptr::null_mut()) == 1;
            (l.md_ctx_free)(ctx);
            if !ok { return Some(STATUS_INVALID_PARAMETER); }
        } else {
            let ctx = (l.hmac_ctx_new)();
            if ctx.is_null() { return Some(STATUS_INVALID_PARAMETER); }
            let ok = (l.hmac_init_ex)(ctx, key.as_ptr() as *const c_void, key.len() as i32, md, core::ptr::null_mut()) == 1 && (data.is_empty() || (l.hmac_update)(ctx, data.as_ptr(), data.len()) == 1) && (l.hmac_final)(ctx, outv.as_mut_ptr(), core::ptr::null_mut()) == 1;
            (l.hmac_ctx_free)(ctx);
            if !ok { return Some(STATUS_INVALID_PARAMETER); }
        }
        core::ptr::copy_nonoverlapping(outv.as_ptr(), out, need);
    }
    Some(0)
}

// ---- symmetric keys (AES-128/192/256 CBC/GCM/ECB) --------------------------------------
pub(crate) struct Sym2 { pub key: Vec<u8>, pub mode: String }
static KEYS2: std::sync::OnceLock<Mutex<HashMap<usize, Sym2>>> = std::sync::OnceLock::new();
fn keys2() -> &'static Mutex<HashMap<usize, Sym2>> { KEYS2.get_or_init(|| Mutex::new(HashMap::new())) }
static K2_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7a00);
pub(crate) fn generate_sym_key(alg: usize, out: *mut usize, secret: *mut u8, secretlen: u32) -> Option<i32> {
    let name = alg_name(alg);
    if !name.contains("AES") { return None; }
    if out.is_null() { return Some(STATUS_INVALID_PARAMETER); }
    let key = if secret.is_null() || secretlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(secret, secretlen as usize).to_vec() } };
    let mode = crate::bcrypt_alg_chaining(alg);
    let id = K2_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    keys2().lock().unwrap().insert(id, Sym2 { key, mode });
    unsafe { *out = id; }
    Some(0)
}
pub(crate) fn destroy_sym_key(h: usize) { keys2().lock().unwrap().remove(&h); }
pub(crate) fn set_chaining(key: usize, mode: &str) { if let Some(k) = keys2().lock().unwrap().get_mut(&key) { k.mode = mode.to_string(); } }
fn cipher_for(l: &Lib, bits: usize, mode: &str) -> Option<(*const c_void, bool)> {
    let m = mode.to_ascii_uppercase();
    unsafe {
        let gcm = m.contains("GCM");
        let ecb = m.contains("ECB");
        let c = match (bits, gcm, ecb) {
            (128, false, false) => (l.aes_128_cbc)(),
            (192, false, false) => (l.aes_192_cbc)(),
            (256, false, false) => (l.aes_256_cbc)(),
            (128, true, _) => (l.aes_128_gcm)(),
            (192, true, _) => (l.aes_192_gcm)(),
            (256, true, _) => (l.aes_256_gcm)(),
            (128, false, true) => (l.aes_128_ecb)(),
            (192, false, true) => (l.aes_192_ecb)(),
            (256, false, true) => (l.aes_256_ecb)(),
            _ => return None,
        };
        Some((c, gcm))
    }
}
fn key_bits(key: &[u8]) -> usize { if key.len() <= 16 { 128 } else if key.len() <= 24 { 192 } else { 256 } }
fn key_padded(key: &[u8]) -> Vec<u8> { let n = key_bits(key) / 8; let mut k = key.to_vec(); k.resize(n, 0); k }

/// Shared implementation for BCryptEncrypt/BCryptDecrypt with GCM support.
/// `auth` points to BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO (88 bytes) or null.
/// Returns Some(()) when handled (including errors), None to fall back to the
/// legacy lib.rs AES-256-CBC path.
pub(crate) fn cipher_op(encrypt: bool, hkey: usize, input: *mut u8, inputlen: u32, iv: *mut u8, ivlen: u32, output: *mut u8, outputcap: u32, result: *mut u32, flags: u32, auth: *mut u8) -> Option<i32> {
    let (key, mode) = { let g = keys2().lock().unwrap(); g.get(&hkey).map(|k| (k.key.clone(), k.mode.clone()))? };
    let l = lib()?;
    let bits = key_bits(&key); let kp = key_padded(&key);
    let Some((cipher, gcm)) = cipher_for(l, bits, &mode) else { return Some(STATUS_NOT_SUPPORTED); };
    let inbuf: Vec<u8> = if input.is_null() || inputlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(input, inputlen as usize).to_vec() } };
    let ivv: Vec<u8> = if iv.is_null() || ivlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(iv, ivlen as usize).to_vec() } };
    let block_padding = flags & 1 != 0;
    unsafe {
        if gcm {
            if auth.is_null() { return Some(STATUS_INVALID_PARAMETER); }
            let a = auth;
            let nonce_p = *(a.add(8) as *const *const u8); let nonce_len = *(a.add(16) as *const u32) as usize;
            let aad_p = *(a.add(24) as *const *const u8); let aad_len = *(a.add(32) as *const u32) as usize;
            let tag_p = *(a.add(40) as *mut *mut u8); let tag_len = *(a.add(48) as *const u32) as usize;
            let nonce: Vec<u8> = if !nonce_p.is_null() && nonce_len > 0 { core::slice::from_raw_parts(nonce_p, nonce_len).to_vec() } else { ivv.clone() };
            let aad: Vec<u8> = if !aad_p.is_null() && aad_len > 0 { core::slice::from_raw_parts(aad_p, aad_len).to_vec() } else { Vec::new() };
            if nonce.is_empty() || tag_p.is_null() || tag_len == 0 { return Some(STATUS_INVALID_PARAMETER); }
            let ctx = (l.cipher_ctx_new)();
            if ctx.is_null() { return Some(STATUS_INVALID_PARAMETER); }
            // IVLEN must be set after the cipher is attached to the context
            // (first init call) and before the key/IV init call.
            let mut ok = if encrypt {
                (l.encrypt_init_ex)(ctx, cipher, core::ptr::null(), core::ptr::null(), core::ptr::null()) == 1
            } else {
                (l.decrypt_init_ex)(ctx, cipher, core::ptr::null(), core::ptr::null(), core::ptr::null()) == 1
            };
            ok = ok && (l.cipher_ctx_ctrl)(ctx, 0x9 /* EVP_CTRL_GCM_SET_IVLEN */, nonce.len() as i32, core::ptr::null_mut()) == 1;
            ok = ok && if encrypt {
                (l.encrypt_init_ex)(ctx, core::ptr::null(), core::ptr::null(), kp.as_ptr(), nonce.as_ptr()) == 1
            } else {
                (l.decrypt_init_ex)(ctx, core::ptr::null(), core::ptr::null(), kp.as_ptr(), nonce.as_ptr()) == 1
            };
            if ok && !aad.is_empty() {
                let mut olen = 0i32;
                ok = if encrypt { (l.encrypt_update)(ctx, core::ptr::null_mut(), &mut olen, aad.as_ptr(), aad.len() as i32) == 1 }
                     else { (l.decrypt_update)(ctx, core::ptr::null_mut(), &mut olen, aad.as_ptr(), aad.len() as i32) == 1 };
            }
            if ok && !encrypt {
                // set expected tag before final
                ok = (l.cipher_ctx_ctrl)(ctx, 0x11 /* EVP_CTRL_GCM_SET_TAG */, tag_len as i32, tag_p as *mut c_void) == 1;
            }
            let mut total = 0usize;
            if ok && !inbuf.is_empty() {
                if output.is_null() || (outputcap as usize) < inbuf.len() { (l.cipher_ctx_free)(ctx); return Some(STATUS_BUFFER_TOO_SMALL); }
                let mut olen = 0i32;
                let r = if encrypt { (l.encrypt_update)(ctx, output, &mut olen, inbuf.as_ptr(), inbuf.len() as i32) }
                        else { (l.decrypt_update)(ctx, output, &mut olen, inbuf.as_ptr(), inbuf.len() as i32) };
                ok = r == 1; total = olen.max(0) as usize;
            }
            let mut flen = 0i32;
            if ok {
                ok = if encrypt { (l.encrypt_final_ex)(ctx, output.add(total), &mut flen) == 1 }
                     else { (l.decrypt_final_ex)(ctx, output.add(total), &mut flen) == 1 };
                total += flen.max(0) as usize;
            }
            if ok && encrypt {
                ok = (l.cipher_ctx_ctrl)(ctx, 0x10 /* EVP_CTRL_GCM_GET_TAG */, tag_len as i32, tag_p as *mut c_void) == 1;
            }
            (l.cipher_ctx_free)(ctx);
            if !ok {
                return Some(if encrypt { STATUS_INVALID_PARAMETER } else { STATUS_AUTH_TAG_MISMATCH });
            }
            if !result.is_null() { *result = total as u32; }
            return Some(0);
        }
        // CBC / ECB
        let ctx = (l.cipher_ctx_new)();
        if ctx.is_null() { return Some(STATUS_INVALID_PARAMETER); }
        let pad = if block_padding { 1 } else { 0 };
        let ivp = if ivv.is_empty() { core::ptr::null() } else { ivv.as_ptr() };
        let init_ok = if encrypt {
            (l.encrypt_init_ex)(ctx, cipher, core::ptr::null(), kp.as_ptr(), ivp) == 1
        } else {
            (l.decrypt_init_ex)(ctx, cipher, core::ptr::null(), kp.as_ptr(), ivp) == 1
        };
        if !init_ok { (l.cipher_ctx_free)(ctx); return Some(STATUS_INVALID_PARAMETER); }
        (l.cipher_ctx_set_padding)(ctx, pad);
        let mut total = 0usize;
        if !inbuf.is_empty() {
            // P6.1: the output buffer only needs room for the extra padding
            // block when BCRYPT_BLOCK_PADDING is requested; without padding
            // the ciphertext length equals the plaintext length (the probe
            // passes outputcap == inputlen with flags=0).
            let extra = if block_padding { 16 } else { 0 };
            if output.is_null() || (outputcap as usize) < inbuf.len() + extra { (l.cipher_ctx_free)(ctx); return Some(STATUS_BUFFER_TOO_SMALL); }
            let mut olen = 0i32;
            let r = if encrypt { (l.encrypt_update)(ctx, output, &mut olen, inbuf.as_ptr(), inbuf.len() as i32) }
                    else { (l.decrypt_update)(ctx, output, &mut olen, inbuf.as_ptr(), inbuf.len() as i32) };
            if r != 1 { (l.cipher_ctx_free)(ctx); return Some(STATUS_INVALID_PARAMETER); }
            total = olen.max(0) as usize;
        }
        let mut flen = 0i32;
        let r = if encrypt { (l.encrypt_final_ex)(ctx, output.add(total), &mut flen) }
                else { (l.decrypt_final_ex)(ctx, output.add(total), &mut flen) };
        (l.cipher_ctx_free)(ctx);
        if r != 1 { return Some(STATUS_INVALID_PARAMETER); }
        total += flen.max(0) as usize;
        if !result.is_null() { *result = total as u32; }
        Some(0)
    }
}

// ---- RSA PSS / OAEP ----------------------------------------------------------------------
pub(crate) fn rsa_pss_sign_verify(sign: bool, key: usize, padinfo: *mut u8, hash: *const u8, hashlen: u32, sig: *mut u8, siglen: u32, result: *mut u32) -> Option<i32> {
    let Some(l) = lib() else { return None };
    let rsa = crate::crypto_modern::rsa_of(key)?;
    let bits = crate::crypto_modern::bits_of(key).unwrap_or(2048);
    let k = (bits / 8) as usize;
    let hv: Vec<u8> = if hash.is_null() || hashlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(hash, hashlen as usize).to_vec() } };
    let (alg, salt) = if padinfo.is_null() { ("SHA256".to_string(), 32i32) } else { unsafe {
        let a = *(padinfo as *const *const u16); let s = *(padinfo.add(8) as *const u32) as i32;
        (crate::crypto_modern::wstr_pub(a).to_ascii_uppercase(), s)
    } };
    let md = crate::crypto_modern::md_by_name(alg.as_str())?;
    unsafe {
        let pkey = (l.evp_pkey_new)();
        (l.evp_pkey_set1_rsa)(pkey, rsa);
        let ctx = (l.pkey_ctx_new)(pkey, core::ptr::null_mut());
        if ctx.is_null() { (l.evp_pkey_free)(pkey); return Some(STATUS_INVALID_PARAMETER); }
        let mut ok = 0;
        if sign {
            if (l.pkey_sign_init)(ctx) == 1 {
                (l.pkey_ctx_set_rsa_padding)(ctx, 6 /* RSA_PKCS1_PSS_PADDING */);
                (l.pkey_ctx_set_signature_md)(ctx, md);
                (l.pkey_ctx_set_rsa_pss_saltlen)(ctx, salt);
                let mut slen = k;
                if sig.is_null() || (siglen as usize) < k { if !result.is_null() { *result = k as u32; } (l.pkey_ctx_free)(ctx); (l.evp_pkey_free)(pkey); return Some(STATUS_BUFFER_TOO_SMALL); }
                if (l.pkey_sign)(ctx, sig, &mut slen, hv.as_ptr(), hv.len()) == 1 { ok = 1; if !result.is_null() { *result = slen as u32; } }
            }
        } else if (l.pkey_verify_init)(ctx) == 1 {
            (l.pkey_ctx_set_rsa_padding)(ctx, 6);
            (l.pkey_ctx_set_signature_md)(ctx, md);
            (l.pkey_ctx_set_rsa_pss_saltlen)(ctx, salt);
            if (l.pkey_verify)(ctx, sig, siglen as usize, hv.as_ptr(), hv.len()) == 1 { ok = 1; }
        }
        (l.pkey_ctx_free)(ctx);
        (l.evp_pkey_free)(pkey);
        Some(if ok == 1 { 0 } else if sign { STATUS_INVALID_PARAMETER } else { STATUS_INVALID_PARAMETER })
    }
}
pub(crate) fn rsa_oaep_op(encrypt: bool, key: usize, padinfo: *mut u8, input: *const u8, inlen: u32, output: *mut u8, outcap: u32, result: *mut u32) -> Option<i32> {
    let l = lib()?;
    let rsa = crate::crypto_modern::rsa_of(key)?;
    let bits = crate::crypto_modern::bits_of(key).unwrap_or(2048);
    let k = (bits / 8) as usize;
    let inp: Vec<u8> = if input.is_null() || inlen == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(input, inlen as usize).to_vec() } };
    let alg = if padinfo.is_null() { "SHA256".to_string() } else { unsafe {
        let a = *(padinfo as *const *const u16);
        crate::crypto_modern::wstr_pub(a).to_ascii_uppercase()
    } };
    let md = crate::crypto_modern::md_by_name(alg.as_str())?;
    unsafe {
        let pkey = (l.evp_pkey_new)();
        (l.evp_pkey_set1_rsa)(pkey, rsa);
        let ctx = (l.pkey_ctx_new)(pkey, core::ptr::null_mut());
        if ctx.is_null() { (l.evp_pkey_free)(pkey); return Some(STATUS_INVALID_PARAMETER); }
        let mut slen = if encrypt { k } else { outcap as usize };
        let mut ok = 0;
        if encrypt {
            if (l.pkey_encrypt_init)(ctx) == 1 {
                (l.pkey_ctx_set_rsa_padding)(ctx, 4 /* RSA_PKCS1_OAEP_PADDING */);
                (l.pkey_ctx_set_rsa_oaep_md)(ctx, md);
                (l.pkey_ctx_set_rsa_mgf1_md)(ctx, md);
                if output.is_null() || (outcap as usize) < k { if !result.is_null() { *result = k as u32; } (l.pkey_ctx_free)(ctx); (l.evp_pkey_free)(pkey); return Some(STATUS_BUFFER_TOO_SMALL); }
                if (l.pkey_encrypt)(ctx, output, &mut slen, inp.as_ptr(), inp.len()) == 1 { ok = 1; }
            }
        } else if (l.pkey_decrypt_init)(ctx) == 1 {
            (l.pkey_ctx_set_rsa_padding)(ctx, 4);
            (l.pkey_ctx_set_rsa_oaep_md)(ctx, md);
            (l.pkey_ctx_set_rsa_mgf1_md)(ctx, md);
            if output.is_null() { if !result.is_null() { *result = k as u32; } (l.pkey_ctx_free)(ctx); (l.evp_pkey_free)(pkey); return Some(0); }
            if (l.pkey_decrypt)(ctx, output, &mut slen, inp.as_ptr(), inp.len()) == 1 { ok = 1; }
        }
        (l.pkey_ctx_free)(ctx);
        (l.evp_pkey_free)(pkey);
        if ok == 1 { if !result.is_null() { *result = slen as u32; } Some(0) } else { Some(STATUS_INVALID_PARAMETER) }
    }
}

// ---- public helpers for crypt32 (digest by ALG_ID) ----------------------------------
pub(crate) fn lib_pub() -> Option<&'static Lib> { lib() }
pub(crate) fn md5_md(l: &Lib) -> *const c_void { unsafe { (l.md5)() } }
pub(crate) fn sha1_md(l: &Lib) -> *const c_void { unsafe { (l.sha1)() } }
pub(crate) fn sha256_md(l: &Lib) -> *const c_void { unsafe { (l.sha256)() } }
pub(crate) fn sha384_md(l: &Lib) -> *const c_void { unsafe { (l.sha384)() } }
pub(crate) fn sha512_md(l: &Lib) -> *const c_void { unsafe { (l.sha512)() } }
pub(crate) fn digest_once(l: &Lib, md: *const c_void, data: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0u8; 64];
    unsafe {
        let ctx = (l.md_ctx_new)();
        if ctx.is_null() { return None; }
        let ok = (l.digest_init_ex)(ctx, md, core::ptr::null()) == 1
            && (data.is_empty() || (l.digest_update)(ctx, data.as_ptr() as *const c_void, data.len()) == 1);
        let mut n: u32 = 0;
        let fin = ok && (l.digest_final_ex)(ctx, out.as_mut_ptr(), &mut n) == 1;
        (l.md_ctx_free)(ctx);
        if !fin { return None; }
        out.truncate(n as usize);
        Some(out)
    }
}

/// P5.5 helper: SHA-256 of a byte slice using the loaded libcrypto.
pub(crate) fn sha256_bytes(data: &[u8]) -> Option<Vec<u8>> {
    let l = lib()?;
    unsafe {
        let ctx = (l.md_ctx_new)();
        if ctx.is_null() { return None; }
        let mut out = vec![0u8; 32];
        let mut n: u32 = 0;
        let ok = (l.digest_init_ex)(ctx, sha256_md(l), core::ptr::null_mut()) == 1
            && (l.digest_update)(ctx, data.as_ptr() as *const c_void, data.len()) == 1
            && (l.digest_final_ex)(ctx, out.as_mut_ptr(), &mut n) == 1;
        (l.md_ctx_free)(ctx);
        if ok { out.truncate(n as usize); Some(out) } else { None }
    }
}
