//! P3.9 modern crypto: BCrypt RSA/ECDSA key generation, import/export,
//! sign/verify (RSA PKCS#1 v1.5 + ECDSA via EVP_PKEY), PBKDF2-HMAC-SHA256,
//! and Crypt32 X.509 parsing + system certificate store + PFX.
//!
//! All RSA/EC math delegates to the host OpenSSL libcrypto.so.3 (dlopen),
//! the same library TLS uses, so signatures interoperate with real OpenSSL
//! and Windows implementations.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;

struct Crypto {
    rsa_new: unsafe extern "C" fn() -> *mut c_void,
    rsa_free: unsafe extern "C" fn(*mut c_void),
    rsa_generate_key_ex: unsafe extern "C" fn(*mut c_void, i32, *mut c_void, *mut c_void) -> i32,
    bn_new: unsafe extern "C" fn() -> *mut c_void,
    bn_free: unsafe extern "C" fn(*mut c_void),
    bn_set_word: unsafe extern "C" fn(*mut c_void, u64) -> i32,
    bn_bin2bn: unsafe extern "C" fn(*const u8, i32, *mut c_void) -> *mut c_void,
    bn_bn2bin: unsafe extern "C" fn(*const c_void, *mut u8) -> i32,
    bn_num_bits: unsafe extern "C" fn(*const c_void) -> i32,
    bn_copy: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void,
    bn_sub_word: unsafe extern "C" fn(*mut c_void, u64) -> i32,
    bn_mul: unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void, *mut c_void) -> i32,
    bn_ctx_new: unsafe extern "C" fn() -> *mut c_void,
    bn_ctx_free: unsafe extern "C" fn(*mut c_void),
    rsa_get0_n: unsafe extern "C" fn(*const c_void) -> *const c_void,
    rsa_get0_e: unsafe extern "C" fn(*const c_void) -> *const c_void,
    rsa_get0_d: unsafe extern "C" fn(*const c_void) -> *const c_void,
    rsa_set0_key: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> i32,
    rsa_set0_factors: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
    rsa_set0_crt_params: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> i32,
    bn_mod_inverse: unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void, *mut c_void) -> *mut c_void,
    evp_pkey_new: unsafe extern "C" fn() -> *mut c_void,
    evp_pkey_free: unsafe extern "C" fn(*mut c_void),
    evp_pkey_set1_rsa: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    evp_md_ctx_new: unsafe extern "C" fn() -> *mut c_void,
    evp_pkey_ctx_new: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    evp_pkey_ctx_free: unsafe extern "C" fn(*mut c_void),
    evp_pkey_sign_init: unsafe extern "C" fn(*mut c_void) -> i32,
    evp_pkey_sign: unsafe extern "C" fn(*mut c_void, *mut u8, *mut usize, *const u8, usize) -> i32,
    evp_pkey_verify_init: unsafe extern "C" fn(*mut c_void) -> i32,
    evp_pkey_verify: unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize) -> i32,
    evp_pkey_get_ec: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    ecdsa_sig_new: unsafe extern "C" fn() -> *mut c_void,
    ecdsa_sig_free: unsafe extern "C" fn(*mut c_void),
    ecdsa_do_verify: unsafe extern "C" fn(*const u8, i32, *const c_void, *mut c_void) -> i32,
    pkey_ctx_set_rsa_padding: unsafe extern "C" fn(*mut c_void, i32) -> i32,
    pkey_ctx_set_signature_md: unsafe extern "C" fn(*mut c_void, *const c_void) -> i32,
    evp_md_ctx_free: unsafe extern "C" fn(*mut c_void),
    evp_sha256: unsafe extern "C" fn() -> *const c_void,
    evp_digest_sign_init: unsafe extern "C" fn(*mut c_void, *const i8, *mut c_void, *const c_void, *const c_void) -> i32,
    evp_digest_sign_update: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> i32,
    evp_digest_sign_final: unsafe extern "C" fn(*mut c_void, *mut u8, *mut usize, *mut c_void) -> i32,
    evp_digest_verify_init: unsafe extern "C" fn(*mut c_void, *const i8, *mut c_void, *const c_void, *const c_void) -> i32,
    evp_digest_verify_update: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> i32,
    evp_digest_verify_final: unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut c_void) -> i32,
    rsa_private_encrypt: unsafe extern "C" fn(i32, *const u8, *mut u8, *mut c_void, i32) -> i32,
    rsa_public_decrypt: unsafe extern "C" fn(i32, *const u8, *mut u8, *mut c_void, i32) -> i32,
    pkcs5_pbkdf2_hmac: unsafe extern "C" fn(*const u8, i32, *const u8, i32, i32, *const c_void, usize, *mut u8) -> i32,
    evp_pkey_q_keygen: Option<unsafe extern "C" fn(*mut c_void, *const i8, *const i8, ...) -> *mut c_void>,
    evp_pkey_get_bits: unsafe extern "C" fn(*mut c_void) -> i32,
    evp_pkey_derive_init: unsafe extern "C" fn(*mut c_void) -> i32,
    evp_pkey_derive_set_peer: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    evp_pkey_derive: unsafe extern "C" fn(*mut c_void, *mut u8, *mut usize) -> i32,
    pkey_get_rsa: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    rsa_get0_p: unsafe extern "C" fn(*const c_void) -> *const c_void,
    rsa_get0_q: unsafe extern "C" fn(*const c_void) -> *const c_void,
    rsa_get0_dmp1: unsafe extern "C" fn(*const c_void) -> *const c_void,
    rsa_get0_dmq1: unsafe extern "C" fn(*const c_void) -> *const c_void,
    rsa_get0_iqmp: unsafe extern "C" fn(*const c_void) -> *const c_void,
    i2d_pubkey: unsafe extern "C" fn(*const c_void, *mut *mut u8) -> i32,
    d2i_pubkey: unsafe extern "C" fn(*mut *mut c_void, *mut *mut u8, i64) -> *mut c_void,
    i2d_privkey: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i32,
    // X509 helpers: PEM->DER via BIO is complex; we use d2i_X509 / i2d_X509.
    x509_new: unsafe extern "C" fn() -> *mut c_void,
    x509_free: unsafe extern "C" fn(*mut c_void),
    d2i_x509: unsafe extern "C" fn(*mut *mut c_void, *mut *mut u8, i64) -> *mut c_void,
    x509_get_subject_name: unsafe extern "C" fn(*const c_void) -> *const c_void,
    x509_get_issuer_name: unsafe extern "C" fn(*const c_void) -> *const c_void,
    x509_get_serialnumber: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    x509_get0_pubkey: unsafe extern "C" fn(*const c_void) -> *const c_void,
    x509_verify: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    x509_get0_notbefore: unsafe extern "C" fn(*const c_void) -> *const c_void,
    x509_get0_notafter: unsafe extern "C" fn(*const c_void) -> *const c_void,
    asn1_string_to_bn: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    bn_bn2dec: unsafe extern "C" fn(*const c_void) -> *mut i8,
    x509_name_oneline: unsafe extern "C" fn(*const c_void, *mut i8, i32) -> *mut i8,
    bio_new: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    bio_s_mem: unsafe extern "C" fn() -> *const c_void,
    pem_read_bio_x509: unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *const c_void, *mut c_void) -> *mut c_void,
    pem_read_bio_x509_aux: unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *const c_void, *mut c_void) -> *mut c_void,
    pem_read_bio_privatekey: unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *const c_void, *mut c_void) -> *mut c_void,
    bio_free: unsafe extern "C" fn(*mut c_void),
    asn1_time_print: unsafe extern "C" fn(*mut c_void, *const c_void) -> i32,
}
unsafe impl Send for Crypto {}
unsafe impl Sync for Crypto {}

fn crypto() -> Option<&'static Crypto> {
    static C: std::sync::OnceLock<Option<Crypto>> = std::sync::OnceLock::new();
    C.get_or_init(|| unsafe {
        let h = windulator_sys::host_dlopen_flags("libcrypto.so.3", 1)?;
        let sym = |n: &str| -> *mut c_void { windulator_sys::host_dlsym(h, n).map(|p| p as *mut c_void).unwrap_or(core::ptr::null_mut()) };
        let g = |n: &str| -> Option<*mut c_void> { let p = sym(n); if p.is_null() { None } else { Some(p) } };
        Some(Crypto {
            rsa_new: std::mem::transmute(g("RSA_new")?),
            rsa_free: std::mem::transmute(g("RSA_free")?),
            rsa_generate_key_ex: std::mem::transmute(g("RSA_generate_key_ex")?),
            bn_new: std::mem::transmute(g("BN_new")?),
            bn_free: std::mem::transmute(g("BN_free")?),
            bn_set_word: std::mem::transmute(g("BN_set_word")?),
            bn_bin2bn: std::mem::transmute(g("BN_bin2bn")?),
            bn_bn2bin: std::mem::transmute(g("BN_bn2bin")?),
            bn_num_bits: std::mem::transmute(g("BN_num_bits")?),
            bn_copy: std::mem::transmute(g("BN_copy")?),
            bn_sub_word: std::mem::transmute(g("BN_sub_word")?),
            bn_mul: std::mem::transmute(g("BN_mul")?),
            bn_ctx_new: std::mem::transmute(g("BN_CTX_new")?),
            bn_ctx_free: std::mem::transmute(g("BN_CTX_free")?),
            rsa_get0_n: std::mem::transmute(g("RSA_get0_n")?),
            rsa_get0_e: std::mem::transmute(g("RSA_get0_e")?),
            rsa_get0_d: std::mem::transmute(g("RSA_get0_d")?),
            rsa_set0_key: std::mem::transmute(g("RSA_set0_key")?),
            rsa_set0_factors: std::mem::transmute(g("RSA_set0_factors")?),
            rsa_set0_crt_params: std::mem::transmute(g("RSA_set0_crt_params")?),
            bn_mod_inverse: std::mem::transmute(g("BN_mod_inverse")?),
            evp_pkey_new: std::mem::transmute(g("EVP_PKEY_new")?),
            evp_pkey_free: std::mem::transmute(g("EVP_PKEY_free")?),
            evp_pkey_set1_rsa: std::mem::transmute(g("EVP_PKEY_set1_RSA")?),
            evp_md_ctx_new: std::mem::transmute(g("EVP_MD_CTX_new")?),
            evp_pkey_ctx_new: std::mem::transmute(g("EVP_PKEY_CTX_new")?),
            evp_pkey_ctx_free: std::mem::transmute(g("EVP_PKEY_CTX_free")?),
            evp_pkey_sign_init: std::mem::transmute(g("EVP_PKEY_sign_init")?),
            evp_pkey_sign: std::mem::transmute(g("EVP_PKEY_sign")?),
            evp_pkey_verify_init: std::mem::transmute(g("EVP_PKEY_verify_init")?),
            evp_pkey_verify: std::mem::transmute(g("EVP_PKEY_verify")?),
            evp_pkey_get_ec: std::mem::transmute(g("EVP_PKEY_get1_EC_KEY")?),
            ecdsa_sig_new: std::mem::transmute(g("ECDSA_SIG_new")?),
            ecdsa_sig_free: std::mem::transmute(g("ECDSA_SIG_free")?),
            ecdsa_do_verify: std::mem::transmute(g("ECDSA_do_verify")?),
            pkey_ctx_set_rsa_padding: std::mem::transmute(g("EVP_PKEY_CTX_set_rsa_padding")?),
            pkey_ctx_set_signature_md: std::mem::transmute(g("EVP_PKEY_CTX_set_signature_md")?),
            evp_md_ctx_free: std::mem::transmute(g("EVP_MD_CTX_free")?),
            evp_sha256: std::mem::transmute(g("EVP_sha256")?),
            evp_digest_sign_init: std::mem::transmute(g("EVP_DigestSignInit")?),
            evp_digest_sign_update: std::mem::transmute(g("EVP_DigestSignUpdate")?),
            evp_digest_sign_final: std::mem::transmute(g("EVP_DigestSignFinal")?),
            evp_digest_verify_init: std::mem::transmute(g("EVP_DigestVerifyInit")?),
            evp_digest_verify_update: std::mem::transmute(g("EVP_DigestVerifyUpdate")?),
            evp_digest_verify_final: std::mem::transmute(g("EVP_DigestVerifyFinal")?),
            rsa_private_encrypt: std::mem::transmute(g("RSA_private_encrypt")?),
            rsa_public_decrypt: std::mem::transmute(g("RSA_public_decrypt")?),
            pkcs5_pbkdf2_hmac: std::mem::transmute(g("PKCS5_PBKDF2_HMAC")?),
            evp_pkey_q_keygen: g("EVP_PKEY_Q_keygen").map(|p| std::mem::transmute(p)),
            evp_pkey_get_bits: std::mem::transmute(g("EVP_PKEY_get_bits")?),
            evp_pkey_derive_init: std::mem::transmute(g("EVP_PKEY_derive_init")?),
            evp_pkey_derive_set_peer: std::mem::transmute(g("EVP_PKEY_derive_set_peer")?),
            evp_pkey_derive: std::mem::transmute(g("EVP_PKEY_derive")?),
            pkey_get_rsa: std::mem::transmute(g("EVP_PKEY_get1_RSA")?),
            rsa_get0_p: std::mem::transmute(g("RSA_get0_p")?),
            rsa_get0_q: std::mem::transmute(g("RSA_get0_q")?),
            rsa_get0_dmp1: std::mem::transmute(g("RSA_get0_dmp1")?),
            rsa_get0_dmq1: std::mem::transmute(g("RSA_get0_dmq1")?),
            rsa_get0_iqmp: std::mem::transmute(g("RSA_get0_iqmp")?),
            i2d_pubkey: std::mem::transmute(g("i2d_PUBKEY")?),
            d2i_pubkey: std::mem::transmute(g("d2i_PUBKEY")?),
            i2d_privkey: std::mem::transmute(g("i2d_PrivateKey")?),
            x509_new: std::mem::transmute(g("X509_new")?),
            x509_free: std::mem::transmute(g("X509_free")?),
            d2i_x509: std::mem::transmute(g("d2i_X509")?),
            x509_get_subject_name: std::mem::transmute(g("X509_get_subject_name")?),
            x509_get_issuer_name: std::mem::transmute(g("X509_get_issuer_name")?),
            x509_get_serialnumber: std::mem::transmute(g("X509_get_serialNumber")?),
            x509_get0_pubkey: std::mem::transmute(g("X509_get0_pubkey")?),
            x509_verify: std::mem::transmute(g("X509_verify")?),
            x509_get0_notbefore: std::mem::transmute(g("X509_get0_notBefore")?),
            x509_get0_notafter: std::mem::transmute(g("X509_get0_notAfter")?),
            asn1_string_to_bn: std::mem::transmute(g("ASN1_INTEGER_to_BN")?),
            bn_bn2dec: std::mem::transmute(g("BN_bn2dec")?),
            x509_name_oneline: std::mem::transmute(g("X509_NAME_oneline")?),
            bio_new: std::mem::transmute(g("BIO_new")?),
            bio_s_mem: std::mem::transmute(g("BIO_s_mem")?),
            pem_read_bio_x509: std::mem::transmute(g("PEM_read_bio_X509")?),
            pem_read_bio_x509_aux: std::mem::transmute(g("PEM_read_bio_X509_AUX")?),
            pem_read_bio_privatekey: std::mem::transmute(g("PEM_read_bio_PrivateKey")?),
            bio_free: std::mem::transmute(g("BIO_free")?),
            asn1_time_print: std::mem::transmute(g("ASN1_TIME_print")?),
        })
    }).as_ref()
}

// ---- key objects ------------------------------------------------------------------
pub(crate) enum KeyMat { Rsa { rsa: *mut c_void, bits: u32 }, Ec { pkey: *mut c_void, bits: u32 }, PendingRsa { bits: u32 }, PendingEc { curve: &'static str, bits: u32 } }
pub(crate) struct BcKey { pub alg: String, pub mat: KeyMat, pub blob: Vec<u8> }
unsafe impl Send for BcKey {}
static KEYS: std::sync::OnceLock<Mutex<HashMap<usize, BcKey>>> = std::sync::OnceLock::new();
pub(crate) fn keys() -> &'static Mutex<HashMap<usize, BcKey>> { KEYS.get_or_init(|| Mutex::new(HashMap::new())) }
static NEXT_KEY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x5100_0000);
pub(crate) fn next_key_id() -> usize { NEXT_KEY.fetch_add(1, std::sync::atomic::Ordering::SeqCst) }
const KSHANDLE_TAG: usize = 0x6000_0000; // secret agreement handles; unrelated

/// Public helpers for crypto_bcrypt2.rs (RSA-PSS/OAEP and multi-hash).
pub(crate) fn wstr_pub(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize; unsafe { while *p.add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}
pub(crate) fn rsa_of(key: usize) -> Option<*mut c_void> {
    let g = keys().lock().unwrap();
    match &g.get(&key)?.mat { KeyMat::Rsa { rsa, .. } => Some(*rsa), _ => None }
}
pub(crate) fn bits_of(key: usize) -> Option<u32> {
    let g = keys().lock().unwrap();
    match &g.get(&key)?.mat { KeyMat::Rsa { bits, .. } => Some(*bits), KeyMat::Ec { bits, .. } => Some(*bits), _ => None }
}
/// OpenSSL EVP_MD* for a BCrypt algorithm name ("SHA256", "SHA1", "SHA384",
/// "SHA512", "MD5").
pub(crate) fn md_by_name(name: &str) -> Option<*const c_void> {
    let c = crypto()?;
    let up = name.to_ascii_uppercase();
    let sym = if up.contains("SHA1") { "EVP_sha1" } else if up.contains("SHA256") { "EVP_sha256" } else if up.contains("SHA384") { "EVP_sha384" } else if up.contains("SHA512") { "EVP_sha512" } else if up.contains("MD5") { "EVP_md5" } else { return None };
    let h = windulator_sys::host_dlopen_flags("libcrypto.so.3", 1)?;
    let p = windulator_sys::host_dlsym(h, sym)?;
    let _ = c;
    // `sym` is a function returning const EVP_MD*; call it to get the MD object.
    let f: unsafe extern "C" fn() -> *const c_void = unsafe { std::mem::transmute(p) };
    let md = unsafe { f() };
    if md.is_null() { None } else { Some(md) }
}
/// One-shot digest by Win32 ALG_ID (CALG_MD5=0x8003, CALG_SHA1=0x8004,
/// CALG_SHA_256=0x800c, CALG_SHA_384=0x800d, CALG_SHA_512=0x800e).
pub(crate) fn digest_by_algid(algid: u32, data: &[u8]) -> Option<Vec<u8>> {
    let l = crate::crypto_bcrypt2::lib_pub()?;
    let md = match algid { 0x8003 => crate::crypto_bcrypt2::md5_md(l), 0x8004 => crate::crypto_bcrypt2::sha1_md(l), 0x800c => crate::crypto_bcrypt2::sha256_md(l), 0x800d => crate::crypto_bcrypt2::sha384_md(l), 0x800e => crate::crypto_bcrypt2::sha512_md(l), _ => return None };
    crate::crypto_bcrypt2::digest_once(l, md, data)
}
fn bn_bytes(c: &Crypto, bn: *const c_void) -> Vec<u8> {
    if bn.is_null() { return Vec::new(); }
    unsafe { let n = (c.bn_num_bits)(bn) as usize; let len = (n + 7) / 8; let mut v = vec![0u8; len]; (c.bn_bn2bin)(bn, v.as_mut_ptr()); v }
}
fn be_u32(v: &[u8]) -> u32 { let mut a = [0u8; 4]; let n = v.len().min(4); a[4 - n..].copy_from_slice(&v[v.len() - n..]); u32::from_be_bytes(a) }

/// Build a BCRYPT_RSAPUBLIC_BLOB / BCRYPT_RSAPRIVATE_BLOB from an RSA key.
fn export_rsa_blob(c: &Crypto, rsa: *mut c_void, with_private: bool) -> Vec<u8> {
    unsafe {
        let n = bn_bytes(c, (c.rsa_get0_n)(rsa)); let e = bn_bytes(c, (c.rsa_get0_e)(rsa));
        let bits = (n.len() * 8) as u32;
        let magic: u32 = if with_private { 0x32415352 } else { 0x31415352 };
        // Real Windows BCRYPT_RSAKEY_BLOB layout (x64):
        //   Magic@0, BitLength@4, cbPublicExp@8, cbModulus@12, cbPrime1@16,
        //   cbPrime2@20, then PublicExponent (cbPublicExp bytes),
        //   Modulus (cbModulus), for private: Prime1, Prime2, Exponent1,
        //   Exponent2, Coefficient (each cbPrime1 / cbPrime2 bytes).
        let m = n.len();
        let cb_prime = m / 2; // prime p/q are half the modulus size
        let mut out = Vec::new();
        out.extend_from_slice(&magic.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(&(e.len() as u32).to_le_bytes());
        out.extend_from_slice(&(n.len() as u32).to_le_bytes());
        out.extend_from_slice(&(if with_private { cb_prime as u32 } else { 0 }).to_le_bytes());
        out.extend_from_slice(&(if with_private { cb_prime as u32 } else { 0 }).to_le_bytes());
        out.extend_from_slice(&e); out.extend_from_slice(&n);
        if with_private {
            // Real Windows BCRYPT_RSAPRIVATE_BLOB stores only P and Q after the
            // modulus (2048-bit key: 24 + 3 + 256 + 128 + 128 = 539 bytes);
            // DP/DQ/InverseQ are recomputed on import.
            for (bn, sz) in [((c.rsa_get0_p)(rsa), cb_prime), ((c.rsa_get0_q)(rsa), cb_prime)] {
                let b = bn_bytes(c, bn); let mut padded = vec![0u8; sz.saturating_sub(b.len())]; padded.extend_from_slice(&b); out.extend_from_slice(&padded);
            }
            let _ = ((c.rsa_get0_d)(rsa), (c.rsa_get0_dmp1)(rsa), (c.rsa_get0_dmq1)(rsa), (c.rsa_get0_iqmp)(rsa));
        }
        out
    }
}

fn evp_from_rsa_blob(c: &Crypto, blob: &[u8]) -> Option<*mut c_void> {
    // BCRYPT_RSAKEY_BLOB: Magic@0, BitLength@4, cbPublicExp@8, cbModulus@12,
    // cbPrime1@16, cbPrime2@20, then e, n, and for private keys p, q, dp, dq, iq.
    if blob.len() < 24 { return None; }
    let magic = u32::from_le_bytes(blob[0..4].try_into().ok()?);
    let cb_exp = u32::from_le_bytes(blob[8..12].try_into().ok()?) as usize;
    let cb_mod = u32::from_le_bytes(blob[12..16].try_into().ok()?) as usize;
    let cb_p = u32::from_le_bytes(blob[16..20].try_into().ok()?) as usize;
    let cb_q = u32::from_le_bytes(blob[20..24].try_into().ok()?) as usize;
    let mut off = 24usize;
    if blob.len() < off + cb_exp + cb_mod { return None; }
    let e = &blob[off..off + cb_exp]; off += cb_exp;
    let n = &blob[off..off + cb_mod]; off += cb_mod;
    let priv_blob = magic == 0x32415352 && cb_p > 0 && cb_q > 0 && blob.len() >= off + cb_p + cb_q + 3 * cb_q;
    unsafe {
        let rsa = (c.rsa_new)();
        if rsa.is_null() { return None; }
        let bn = |v: &[u8]| -> *mut c_void { (c.bn_bin2bn)(v.as_ptr(), v.len() as i32, core::ptr::null_mut()) };
        let bn_e = bn(e); let bn_n = bn(n);
        let bn_d: *mut c_void;
        if priv_blob {
            let p = &blob[off..off + cb_p]; off += cb_p;
            let q = &blob[off..off + cb_q]; off += cb_q;
            let has_crt = blob.len() >= off + 3 * cb_q;
            let bn_p = bn(p); let bn_q = bn(q);
            let (bn_dp, bn_dq, bn_iq) = if has_crt {
                let dp = &blob[off..off + cb_p]; off += cb_p;
                let dq = &blob[off..off + cb_q]; off += cb_q;
                let iq = &blob[off..off + cb_q];
                (bn(dp), bn(dq), bn(iq))
            } else { (core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()) };
            // d = e^-1 mod phi where phi = (p-1)(q-1).
            let bn_phi = (c.bn_new)();
            let p1 = (c.bn_new)(); let q1 = (c.bn_new)();
            (c.bn_copy)(p1, bn_p); (c.bn_copy)(q1, bn_q);
            (c.bn_sub_word)(p1, 1); (c.bn_sub_word)(q1, 1);
            (c.bn_mul)(bn_phi, p1, q1, core::ptr::null_mut());
            let ctx = (c.bn_ctx_new)();
            bn_d = (c.bn_mod_inverse)(core::ptr::null_mut(), bn_e, bn_phi, ctx);
            (c.bn_ctx_free)(ctx);
            (c.bn_free)(bn_phi); (c.bn_free)(p1); (c.bn_free)(q1);
            if bn_d.is_null() { return None; }
            (c.rsa_set0_key)(rsa, bn_n, bn_e, bn_d);
            (c.rsa_set0_factors)(rsa, bn_p, bn_q);
            if has_crt { (c.rsa_set0_crt_params)(rsa, bn_dp, bn_dq, bn_iq); }
        } else {
            bn_d = core::ptr::null_mut();
            (c.rsa_set0_key)(rsa, bn_n, bn_e, bn_d);
        }
        let pkey = (c.evp_pkey_new)();
        (c.evp_pkey_set1_rsa)(pkey, rsa);
        (c.rsa_free)(rsa);
        Some(pkey)
    }
}

/// BCryptGenerateKeyPair(alg, *key, length_bits, flags).
pub(crate) fn generate_key_pair(alg: usize, out: *mut usize, bits: u32, _flags: u32) -> i32 {
    if out.is_null() { return 0xC000_000Du32 as i32; }
    let name = crate::bcrypt_alg_name(alg);
    let id = next_key_id();
    if name.to_ascii_uppercase().starts_with("RSA") {
        keys().lock().unwrap().insert(id, BcKey { alg: name, mat: KeyMat::PendingRsa { bits: if bits == 0 { 2048 } else { bits } }, blob: Vec::new() });
    } else if name.to_ascii_uppercase().starts_with("ECDSA") || name.to_ascii_uppercase().starts_with("ECDH") {
        let curve = if name.to_ascii_uppercase().contains("P384") { "P-384" } else if name.to_ascii_uppercase().contains("P521") { "P-521" } else if name.to_ascii_uppercase().contains("ECDH") { "P-256" } else { "P-256" };
        keys().lock().unwrap().insert(id, BcKey { alg: name, mat: KeyMat::PendingEc { curve, bits: if curve == "P-384" { 384 } else if curve == "P-521" { 521 } else { 256 } }, blob: Vec::new() });
    } else { return 0xC000_00A2u32 as i32 /* STATUS_NOT_SUPPORTED */; }
    unsafe { *out = id; }
    0
}
/// BCryptFinalizeKeyPair(key, flags): performs the actual key generation.
pub(crate) fn finalize_key_pair(key: usize, _flags: u32) -> i32 {
    let Some(c) = crypto() else { return 0xC000_0001u32 as i32; };
    let pending = { let g = keys().lock().unwrap(); g.get(&key).map(|k| match &k.mat { KeyMat::PendingRsa { bits } => (0, *bits, ""), KeyMat::PendingEc { curve, bits } => (1, *bits, *curve), _ => (255, 0, "") }) };
    let Some((kind, bits, curve)) = pending else { return 0xC000_000Du32 as i32; };
    match kind {
        0 => unsafe {
            let rsa = (c.rsa_new)();
            let e = (c.bn_new)(); (c.bn_set_word)(e, 65537);
            let ok = (c.rsa_generate_key_ex)(rsa, bits as i32, e, core::ptr::null_mut());
            (c.bn_free)(e);
            if ok != 1 { (c.rsa_free)(rsa); return 0xC000_0001u32 as i32; }
            let blob = export_rsa_blob(c, rsa, true);
            if let Some(k) = keys().lock().unwrap().get_mut(&key) { k.blob = blob; k.mat = KeyMat::Rsa { rsa, bits }; }
            0
        },
        1 => unsafe {
            let Some(qk) = c.evp_pkey_q_keygen else { return 0xC000_0001u32 as i32; };
            // EVP_PKEY_Q_keygen(NULL, NULL, "EC", "P-256") — varargs: two const char*.
            let curve_c = std::ffi::CString::new(curve).unwrap_or_else(|_| std::ffi::CString::new("P-256").unwrap());
            let pkey = qk(core::ptr::null_mut(), core::ptr::null(), c"EC".as_ptr(), curve_c.as_ptr());
            if pkey.is_null() { return 0xC000_0001u32 as i32; }
            // Export an OpenSSL DER public key as the "blob" (round-trips via import).
            let mut buf: *mut u8 = core::ptr::null_mut();
            let len = (c.i2d_pubkey)(pkey, &mut buf);
            let blob = if len > 0 && !buf.is_null() { core::slice::from_raw_parts(buf, len as usize).to_vec() } else { Vec::new() };
            let _ = curve;
            if let Some(k) = keys().lock().unwrap().get_mut(&key) { k.blob = blob; k.mat = KeyMat::Ec { pkey, bits }; }
            0
        },
        _ => 0xC000_000Du32 as i32,
    }
}
/// Convert a DER SubjectPublicKeyInfo EC key to the Windows BCRYPT_ECCPUBLIC_BLOB
/// ("ECCP" magic, cbKey, X||Y).  The DER BIT STRING holds 0x04||X||Y.
fn ecc_public_from_der(der: &[u8]) -> Option<Vec<u8>> {
    if der.len() < 8 { return None; }
    // Find the last BIT STRING (0x03) in the SPKI: its payload starts with 0x00 unused bits then 0x04 X Y.
    let mut i = der.len();
    while i > 2 {
        i -= 1;
        if der[i] == 0x03 {
            let len = der[i + 1] as usize;
            if i + 2 + len <= der.len() && len >= 2 && der[i + 2] == 0x00 && der[i + 3] == 0x04 && (len - 2) % 2 == 0 {
                let cb = (len - 2) / 2;
                if cb == 32 || cb == 48 || cb == 66 {
                    let mut out = Vec::with_capacity(8 + cb * 2);
                    // Real Windows 11 exports "ECC1" (0x31534345) for ECCPUBLICBLOB.
                    out.extend_from_slice(&0x3153_4345u32.to_le_bytes());
                    out.extend_from_slice(&(cb as u32).to_le_bytes());
                    out.extend_from_slice(&der[i + 4..i + 4 + cb * 2]);
                    return Some(out);
                }
            }
        }
    }
    None
}
/// BCryptImportKeyPair(alg, keyobj, blobtype, *key, input, len, flags):
/// RSA uses BCRYPT_RSAPUBLIC_BLOB/PRIVATEBLOB; EC accepts DER SubjectPublicKeyInfo.
pub(crate) fn import_key_pair(alg: usize, _keyobj: *mut c_void, blobtype: *const u16, out: *mut usize, input: *const u8, len: u32, _flags: u32) -> i32 {
    if out.is_null() || input.is_null() || len < 8 { return 0xC000_000Du32 as i32; }
    let Some(c) = crypto() else { return 0xC000_0001u32 as i32; };
    let blob = unsafe { core::slice::from_raw_parts(input, len as usize) };
    let name = crate::bcrypt_alg_name(alg);
    let magic = u32::from_le_bytes(blob[0..4].try_into().unwrap_or([0; 4]));
    let bt = if blobtype.is_null() { String::new() } else { let mut i = 0; let mut v = String::new(); unsafe { while *blobtype.add(i) != 0 { v.push(char::from_u32(*blobtype.add(i) as u32).unwrap_or('?')); i += 1; } } v.to_ascii_uppercase() };
    // P5.8: real Windows validates the blob type against the blob magic:
    // a private blob (RSA2) imported as RSAPUBLICBLOB fails with NTE_BAD_DATA.
    if bt.contains("RSAPUBLICBLOB") && magic == 0x32415352 { return 0x8009_0005u32 as i32; }
    if bt.contains("RSAPRIVATEBLOB") && magic == 0x31415352 { return 0x8009_0005u32 as i32; }
    let id = next_key_id();
    if magic == 0x31415352 || magic == 0x32415352 {
        let Some(pkey) = evp_from_rsa_blob(c, blob) else { return 0xC000_000Du32 as i32; };
        let bits = u32::from_le_bytes(blob[4..8].try_into().unwrap_or([0; 4]));
        unsafe { let rsa = (c.pkey_get_rsa)(pkey); }
        let mat = KeyMat::Rsa { rsa: unsafe { (c.pkey_get_rsa)(pkey) }, bits };
        keys().lock().unwrap().insert(id, BcKey { alg: name, mat, blob: blob.to_vec() });
        unsafe { *out = id; }
        return 0;
    }
    // Try EC DER public key, or a BCRYPT_ECCPUBLIC_BLOB (magic "ECCP" = 0x50434345:
    // X@8, Y@8+cbKey, cbKey u32 at offset 4; raw X||Y converted to a DER SPKI).
    let mut pkey = core::ptr::null_mut();
    let mut der_buf: Vec<u8> = Vec::new();
    let mut in_ptr = input as *mut u8;
    unsafe {
        let d = (c.d2i_pubkey)(core::ptr::null_mut(), &mut in_ptr, blob.len() as i64);
        if !d.is_null() { pkey = d; }
    }
    if pkey.is_null() {
        let magic2 = u32::from_le_bytes(blob[0..4].try_into().unwrap_or([0; 4]));
        if (magic2 == 0x5043_4345 || magic2 == 0x3153_4345) && blob.len() >= 8 + 8 {
            let cb = u32::from_le_bytes(blob[4..8].try_into().unwrap()) as usize;
            if blob.len() >= 8 + cb * 2 {
                let curve = if cb == 48 { "P-384" } else if cb == 32 { "P-256" } else if cb == 66 { "P-521" } else { "P-256" };
                // DER SubjectPublicKeyInfo: SEQUENCE { SEQUENCE { OID id-ecPublicKey, OID curve }, BIT STRING 04||X||Y }
                let oid_ec = [0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
                let oid_curve: &[u8] = match curve { "P-384" => &[0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22], "P-521" => &[0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x23], _ => &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07] };
                let mut alg = Vec::new(); alg.extend_from_slice(&oid_ec); alg.extend_from_slice(oid_curve);
                let mut alg_seq = vec![0x30, alg.len() as u8]; alg_seq.extend_from_slice(&alg);
                let mut bit = Vec::new(); bit.push(0x03); bit.push((cb * 2 + 2) as u8); bit.push(0x00); bit.push(0x04); bit.extend_from_slice(&blob[8..8 + cb * 2]);
                let mut seq = Vec::new(); seq.extend_from_slice(&alg_seq); seq.extend_from_slice(&bit);
                der_buf.push(0x30); der_buf.push(seq.len() as u8); der_buf.extend_from_slice(&seq);
                unsafe {
                    let mut pp = der_buf.as_ptr() as *mut u8;
                    let d = (c.d2i_pubkey)(core::ptr::null_mut(), &mut pp, der_buf.len() as i64);
                    if !d.is_null() { pkey = d; }
                }
            }
        }
    }
    if pkey.is_null() { return 0xC000_000Du32 as i32; }
    unsafe {
        // Determine the curve size from the EVP_PKEY (EVP_PKEY_get_bits).
        let bits = (c.evp_pkey_get_bits)(pkey) as u32;
        keys().lock().unwrap().insert(id, BcKey { alg: name, mat: KeyMat::Ec { pkey, bits: if bits == 0 { 256 } else { bits } }, blob: blob.to_vec() });
        *out = id;
    }
    0
}
/// BCryptExportKey(key, exportkey, blobtype, output, outlen, result, flags).
pub(crate) fn export_key(key: usize, _exportkey: *mut c_void, blobtype: *const u16, output: *mut u8, outlen: u32, result: *mut u32, flags: u32) -> i32 {
    let mut blob = { let g = keys().lock().unwrap(); match g.get(&key) { Some(k) => k.blob.clone(), None => return 0xC000_000Du32 as i32 } };
    // P5.8: BCRYPT_ECCPUBLIC_BLOB ("ECCPUBLICBLOB") is the Windows "ECCP"
    // layout: magic "ECCP" (0x50434345 LE) @0, cbKey u32 @4, X@8, Y@8+cbKey.
    // Internally EC keys are stored as DER SubjectPublicKeyInfo; convert.
    let bt = if blobtype.is_null() { String::new() } else { let mut i = 0; let mut v = String::new(); unsafe { while *blobtype.add(i) != 0 { v.push(char::from_u32(*blobtype.add(i) as u32).unwrap_or('?')); i += 1; } } v };
    if bt.to_ascii_uppercase().contains("ECCPUBLICBLOB") {
        let is_ec = { let g = keys().lock().unwrap(); matches!(g.get(&key).map(|k| &k.mat), Some(KeyMat::Ec { .. })) };
        if is_ec {
            if let Some(ec) = ecc_public_from_der(&blob) { blob = ec; }
        }
    }
    // P5.8: RSA public blob export: real Windows returns BCRYPT_RSAPUBLIC_BLOB
    // (magic RSA1, header 24 + e + n) for a key generated as private; the
    // internal blob is the private one (RSA2), so rebuild the public form.
    if bt.to_ascii_uppercase().contains("RSAPUBLICBLOB") && blob.len() >= 24 && u32::from_le_bytes(blob[0..4].try_into().unwrap()) == 0x32415352 {
        let cb_exp = u32::from_le_bytes(blob[8..12].try_into().unwrap()) as usize;
        let cb_mod = u32::from_le_bytes(blob[12..16].try_into().unwrap()) as usize;
        let mut pb = Vec::with_capacity(24 + cb_exp + cb_mod);
        pb.extend_from_slice(&0x31415352u32.to_le_bytes());
        pb.extend_from_slice(&blob[4..8]);
        pb.extend_from_slice(&(cb_exp as u32).to_le_bytes());
        pb.extend_from_slice(&(cb_mod as u32).to_le_bytes());
        pb.extend_from_slice(&0u32.to_le_bytes());
        pb.extend_from_slice(&0u32.to_le_bytes());
        pb.extend_from_slice(&blob[24..24 + cb_exp + cb_mod]);
        blob = pb;
    }
    if blob.is_empty() { return 0xC000_000Du32 as i32; }
    if !result.is_null() { unsafe { *result = blob.len() as u32; } }
    if output.is_null() { return 0; }
    if outlen < blob.len() as u32 { return 0xC000_0023u32 as i32 /* STATUS_BUFFER_TOO_SMALL */; }
    let _ = flags;
    unsafe { core::ptr::copy_nonoverlapping(blob.as_ptr(), output, blob.len()); }
    0
}
/// Parse a DER ECDSA-Sig-Value (SEQUENCE { INTEGER r, INTEGER s }).
fn parse_der_ecdsa_sig(der: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if der.len() < 8 || der[0] != 0x30 { return None; }
    let mut p = 2usize;
    if der[1] & 0x80 != 0 { p = 2 + (der[1] & 0x7f) as usize; }
    if p + 2 > der.len() || der[p] != 0x02 { return None; }
    let rl = der[p + 1] as usize; p += 2;
    if p + rl > der.len() { return None; }
    let mut r = der[p..p + rl].to_vec(); p += rl;
    if p + 2 > der.len() || der[p] != 0x02 { return None; }
    let sl = der[p + 1] as usize; p += 2;
    if p + sl > der.len() { return None; }
    let mut s = der[p..p + sl].to_vec();
    while r.len() > 1 && r[0] == 0 { r.remove(0); }
    while s.len() > 1 && s[0] == 0 { s.remove(0); }
    Some((r, s))
}
/// Build a DER ECDSA-Sig-Value from raw big-endian r/s.
fn make_der_ecdsa_sig(r: &[u8], s: &[u8]) -> Vec<u8> {
    let enc_int = |v: &[u8]| -> Vec<u8> {
        let mut b = v.to_vec();
        while b.len() > 1 && b[0] == 0 { b.remove(0); }
        if b[0] & 0x80 != 0 { b.insert(0, 0); }
        let mut o = vec![0x02, b.len() as u8]; o.extend_from_slice(&b); o
    };
    let ri = enc_int(r); let si = enc_int(s);
    let mut body = ri; body.extend_from_slice(&si);
    let mut out = vec![0x30];
    if body.len() < 128 { out.push(body.len() as u8); } else { out.push(0x81); out.push(body.len() as u8); }
    out.extend_from_slice(&body);
    out
}
/// BCryptSignHash(key, padinfo, hash, hashlen, sig, siglen, result, flags):
/// RSA PKCS#1 v1.5 over the pre-hashed digest; ECDSA signs the digest via EVP.
/// EVP_MD* from a BCRYPT_PKCS1_PADDING_INFO { pszAlgId } (default SHA256).
unsafe fn pad_md(c: &Crypto, pad: *mut c_void) -> *const c_void {
    if !pad.is_null() {
        let p = *(pad as *const *const u16);
        let name = wstr_pub(p);
        if !name.is_empty() { if let Some(m) = md_by_name(&name) { return m; } }
    }
    (c.evp_sha256)()
}
pub(crate) fn sign_hash(key: usize, pad: *mut c_void, hash: *const u8, hashlen: u32, sig: *mut u8, siglen: u32, result: *mut u32, flags: u32) -> i32 {
    // BCRYPT_PAD_PSS (8) -> RSA-PSS via crypto_bcrypt2; BCRYPT_PAD_OAEP handled in encrypt.
    if flags & 8 != 0 { if let Some(r) = crate::crypto_bcrypt2::rsa_pss_sign_verify(true, key, pad as *mut u8, hash, hashlen, sig, siglen, result) { return r; } }
    // P6.0 (real Windows): RSA PKCS#1 v1.5 signing REQUIRES BCRYPT_PAD_PKCS1
    // (flags & 2) with a BCRYPT_PKCS1_PADDING_INFO (pszAlgId); a NULL pad/flags
    // fails with STATUS_INVALID_PARAMETER (0xC000000D).  ECDSA ignores flags.
    let is_rsa = { let g = keys().lock().unwrap(); matches!(g.get(&key).map(|k| &k.mat), Some(KeyMat::Rsa { .. })) };
    if is_rsa && (flags & 2 == 0 || pad.is_null()) { return 0xC000_000Du32 as i32; }
    let Some(c) = crypto() else { return 0xC000_0001u32 as i32; };
    if hash.is_null() { return 0xC000_000Du32 as i32; }
    let hv = unsafe { core::slice::from_raw_parts(hash, hashlen as usize) };
    let mat = { let g = keys().lock().unwrap(); g.get(&key).map(|k| match &k.mat { KeyMat::Rsa { rsa, bits } => (0u8, *rsa as usize, *bits), KeyMat::Ec { pkey, bits } => (1u8, *pkey as usize, *bits), _ => (2u8, 0, 0) }) };
    let Some((kind, ptr, bits)) = mat else { return 0xC000_000Du32 as i32; };
    match kind {
        0 => { // RSA PKCS#1 v1.5: DigestInfo(SHA-256) + hash
            let rsa = ptr as *mut c_void;
            let mut di: Vec<u8> = vec![0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];
            di.extend_from_slice(hv);
            let k = (bits / 8) as usize;
            if k < di.len() + 11 { return 0xC000_000Du32 as i32; }
            let mut em = Vec::with_capacity(k);
            em.push(0x00); em.push(0x01);
            em.extend(std::iter::repeat(0xff).take(k - di.len() - 3));
            em.push(0x00); em.extend_from_slice(&di);
            if !result.is_null() { unsafe { *result = k as u32; } }
            if sig.is_null() || (siglen as usize) < k { return 0xC000_0023u32 as i32; }
            let _ = em;
            unsafe {
                let pkey = (c.evp_pkey_new)();
                (c.evp_pkey_set1_rsa)(pkey, rsa);
                let ctx = (c.evp_pkey_ctx_new)(pkey, core::ptr::null_mut());
                let mut ok = 0;
                if !ctx.is_null() {
                    let si = (c.evp_pkey_sign_init)(ctx);
                    let padd = (c.pkey_ctx_set_rsa_padding)(ctx, 1 /* RSA_PKCS1_PADDING */);
                    let md = pad_md(c, pad);
                    let sm = (c.pkey_ctx_set_signature_md)(ctx, md);
                    let mut slen: usize = k;
                    // With signature_md set, EVP_PKEY_sign expects the raw digest.
                    let r = (c.evp_pkey_sign)(ctx, sig, &mut slen, hv.as_ptr(), hv.len());
                    if std::env::var_os("WINDULATOR_TRACE_CRYPTO").is_some() { eprintln!("[crypto] sign init={} pad={} md={} r={} slen={}", si, padd, sm, r, slen); }
                    if r == 1 { ok = 1; if !result.is_null() { *result = slen as u32; } }
                }
                if !ctx.is_null() { (c.evp_pkey_ctx_free)(ctx); }
                (c.evp_pkey_free)(pkey);
                if ok == 0 {
                    if std::env::var_os("WINDULATOR_TRACE_CRYPTO").is_some() { eprintln!("[crypto] rsa EVP_PKEY_sign failed init/ctx"); }
                    return 0xC000_0001u32 as i32;
                }
            }
            0
        }
        1 => { // ECDSA over the pre-hashed digest; Windows returns raw r||s
            let pkey = ptr as *mut c_void;
            let bits = match keys().lock().unwrap().get(&key).map(|k| match &k.mat { KeyMat::Ec { bits, .. } => *bits, _ => 0 }) { Some(b) => b, None => 0 };
            let cb = (bits / 8) as usize;
            if cb == 0 || cb > 66 { return 0xC000_000Du32 as i32; }
            unsafe {
                let ctx = (c.evp_pkey_ctx_new)(pkey, core::ptr::null_mut());
                if ctx.is_null() { return 0xC000_0001u32 as i32; }
                if (c.evp_pkey_sign_init)(ctx) != 1 { (c.evp_pkey_ctx_free)(ctx); return 0xC000_0001u32 as i32; }
                let mut der = vec![0u8; 160];
                let mut dlen: usize = der.len();
                let r = (c.evp_pkey_sign)(ctx, der.as_mut_ptr(), &mut dlen, hv.as_ptr(), hv.len());
                (c.evp_pkey_ctx_free)(ctx);
                if r != 1 { return 0xC000_0001u32 as i32; }
                der.truncate(dlen);
                let Some((rr, ss)) = parse_der_ecdsa_sig(&der) else { return 0xC000_0001u32 as i32; };
                if !result.is_null() { *result = (cb * 2) as u32; }
                if sig.is_null() { return 0; }
                if (siglen as usize) < cb * 2 { return 0xC000_0023u32 as i32; }
                let pad = |v: &[u8]| -> Vec<u8> { let mut o = vec![0u8; cb]; if v.len() >= cb { o.copy_from_slice(&v[v.len() - cb..]); } else { o[cb - v.len()..].copy_from_slice(v); } o };
                let mut out = vec![0u8; cb * 2];
                out[..cb].copy_from_slice(&pad(&rr));
                out[cb..].copy_from_slice(&pad(&ss));
                core::ptr::copy_nonoverlapping(out.as_ptr(), sig, cb * 2);
            }
            0
        }
        _ => 0xC000_000Du32 as i32,
    }
}
/// BCryptVerifySignature(key, pad, hash, hashlen, sig, siglen, flags).
pub(crate) fn verify_signature(key: usize, pad: *mut c_void, hash: *const u8, hashlen: u32, sig: *const u8, siglen: u32, flags: u32) -> i32 {
    if flags & 8 != 0 { if let Some(r) = crate::crypto_bcrypt2::rsa_pss_sign_verify(false, key, pad as *mut u8, hash, hashlen, sig as *mut u8, siglen, core::ptr::null_mut()) { return r; } }
    let Some(c) = crypto() else { return 0xC000_0001u32 as i32; };
    if hash.is_null() || sig.is_null() { return 0xC000_000Du32 as i32; }
    let hv = unsafe { core::slice::from_raw_parts(hash, hashlen as usize) };
    let mat = { let g = keys().lock().unwrap(); g.get(&key).map(|k| match &k.mat { KeyMat::Rsa { rsa, bits } => (0u8, *rsa as usize, *bits), KeyMat::Ec { pkey, bits } => (1u8, *pkey as usize, *bits), _ => (2u8, 0, 0) }) };
    let Some((kind, ptr, bits)) = mat else { return 0xC000_000Du32 as i32; };
    match kind {
        0 => {
            let rsa = ptr as *mut c_void;
            let k = (bits / 8) as usize;
            // P6.0: RSA PKCS#1 v1.5 verification also needs BCRYPT_PAD_PKCS1 + pad info.
            if flags & 2 == 0 || pad.is_null() { return 0xC000_000Du32 as i32; }
            if siglen as usize != k { return 0xC000_000Du32 as i32; }
            let mut di: Vec<u8> = vec![0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];
            di.extend_from_slice(hv);
            unsafe {
                let pkey = (c.evp_pkey_new)();
                (c.evp_pkey_set1_rsa)(pkey, rsa);
                let ctx = (c.evp_pkey_ctx_new)(pkey, core::ptr::null_mut());
                let mut ok = 0;
                if !ctx.is_null() && (c.evp_pkey_verify_init)(ctx) == 1 {
                    (c.pkey_ctx_set_rsa_padding)(ctx, 1);
                    let md = pad_md(c, pad);
                    (c.pkey_ctx_set_signature_md)(ctx, md);
                    let r = (c.evp_pkey_verify)(ctx, sig, siglen as usize, hv.as_ptr(), hv.len());
                    if r == 1 { ok = 1; }
                }
                if !ctx.is_null() { (c.evp_pkey_ctx_free)(ctx); }
                (c.evp_pkey_free)(pkey);
                if ok == 1 { 0 } else { 0xC000_000Du32 as i32 }
            }
        }
        1 => {
            let pkey = ptr as *mut c_void;
            unsafe {
                let ctx = (c.evp_pkey_ctx_new)(pkey, core::ptr::null_mut());
                if ctx.is_null() { return 0xC000_000Du32 as i32; }
                if (c.evp_pkey_verify_init)(ctx) != 1 { (c.evp_pkey_ctx_free)(ctx); return 0xC000_000Du32 as i32; }
                // Windows ECDSA signatures are raw r||s (2*cbKey); OpenSSL
                // EVP_PKEY_verify expects DER.  Accept both.
                let mut der_sig: Vec<u8> = Vec::new();
                let sig_use: *const u8 = if siglen as usize == ((bits / 8) as usize) * 2 {
                    let cb = (bits / 8) as usize;
                    let sb = core::slice::from_raw_parts(sig, cb * 2);
                    der_sig = make_der_ecdsa_sig(&sb[..cb], &sb[cb..cb * 2]);
                    der_sig.as_ptr()
                } else { sig };
                let sig_use_len = if der_sig.is_empty() { siglen as usize } else { der_sig.len() };
                let r = (c.evp_pkey_verify)(ctx, sig_use, sig_use_len, hv.as_ptr(), hv.len());
                (c.evp_pkey_ctx_free)(ctx);
                if r == 1 { 0 } else { 0xC000_000Du32 as i32 }
            }
        }
        _ => 0xC000_000Du32 as i32,
    }
}
/// BCryptDestroyKey: also destroys asymmetric keys stored in the shared table.
pub(crate) fn destroy_key(h: usize) -> i32 {
    let removed = keys().lock().unwrap().remove(&h);
    if let Some(k) = removed {
        if let Some(c) = crypto() {
            unsafe { match k.mat { KeyMat::Rsa { rsa, .. } => (c.rsa_free)(rsa), KeyMat::Ec { pkey, .. } => (c.evp_pkey_free)(pkey), _ => {} } }
        }
    }
    0
}
/// BCryptDeriveKeyPBKDF2(hAlg, pw, pwlen, salt, saltlen, iterations, out, outlen, flags).
pub(crate) fn derive_key_pbkdf2(halg: usize, pw: *const u8, pwlen: u32, salt: *const u8, saltlen: u32, iters: u64, out: *mut u8, outlen: u32, _flags: u32) -> i32 {
    let Some(c) = crypto() else { return 0xC000_0001u32 as i32; };
    if out.is_null() { return 0xC000_000Du32 as i32; }
    // Real Windows BCryptDeriveKeyPBKDF2 requires a hash algorithm handle
    // opened with BCRYPT_ALG_HANDLE_HMAC_FLAG (e.g. BCRYPT_SHA256_ALGORITHM +
    // HMAC flag); a plain hash handle fails with STATUS_INVALID_HANDLE (0xC0000008).
    // The handle must also be open (we keep an open set in lib.rs).
    let ok_handle = crate::bcrypt_alg_is_hmac(halg);
    if !ok_handle { return 0xC000_0008u32 as i32; }
    unsafe { (c.evp_sha256)() };
    let md = unsafe { (c.evp_sha256)() };
    let r = unsafe {
        (c.pkcs5_pbkdf2_hmac)(
            if pw.is_null() { c"".as_ptr() as *const u8 } else { pw }, pwlen as i32,
            if salt.is_null() { c"".as_ptr() as *const u8 } else { salt }, saltlen as i32,
            iters.min(i32::MAX as u64) as i32, md, outlen as usize, out)
    };
    if r == 1 { 0 } else { 0xC000_0001u32 as i32 }
}

// ---- X.509 minimal helpers (for Crypt32 probes) ----------------------------------
pub(crate) fn x509_info_pub(der: &[u8]) -> Option<(String, String, Vec<u8>)> {
    let c = crypto()?;
    unsafe {
        let mut p = der.as_ptr() as *mut u8;
        let x = (c.d2i_x509)(core::ptr::null_mut(), &mut p, der.len() as i64);
        if x.is_null() { return None; }
        let mut sbuf = [0i8; 256]; let sp = (c.x509_name_oneline)((c.x509_get_subject_name)(x), sbuf.as_mut_ptr(), 256);
        let subject = if sp.is_null() { String::new() } else { std::ffi::CStr::from_ptr(sp).to_string_lossy().into_owned() };
        let mut ibuf = [0i8; 256]; let ip = (c.x509_name_oneline)((c.x509_get_issuer_name)(x), ibuf.as_mut_ptr(), 256);
        let issuer = if ip.is_null() { String::new() } else { std::ffi::CStr::from_ptr(ip).to_string_lossy().into_owned() };
        let mut buf: *mut u8 = core::ptr::null_mut();
        let len = (c.i2d_pubkey)((c.x509_get0_pubkey)(x) as *mut c_void, &mut buf);
        let pk = if len > 0 && !buf.is_null() { core::slice::from_raw_parts(buf, len as usize).to_vec() } else { Vec::new() };
        (c.x509_free)(x);
        Some((subject, issuer, pk))
    }
}

// ---- P5.5: ECDH shared secret (BCryptDeriveKey / BCryptSecretAgreement) ---------------
/// BCryptSecretAgreement(hPrivKey, hPubKey, *phSecret, flags): stores the pair
/// (priv, pub) as a small secret handle.
#[repr(C)]
pub(crate) struct EcdhSecret { priv_key: usize, pub_key: usize }
pub(crate) fn secret_agreement(priv_key: usize, pub_key: usize, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0xC000_000Du32 as i32; }
    let (Some(c), true, true) = (crypto(), { let g = keys().lock().unwrap(); matches!(g.get(&priv_key).map(|k| &k.mat), Some(KeyMat::Ec { .. })) }, { let g = keys().lock().unwrap(); matches!(g.get(&pub_key).map(|k| &k.mat), Some(KeyMat::Ec { .. })) }) else { return 0xC000_000Du32 as i32; };
    let _ = c;
    let sec = Box::into_raw(Box::new(EcdhSecret { priv_key, pub_key }));
    unsafe { *out = sec as *mut c_void; }
    0
}
pub(crate) fn destroy_secret(sec: *mut c_void) { if !sec.is_null() { unsafe { drop(Box::from_raw(sec as *mut EcdhSecret)); } } }
/// BCryptDeriveKey(hSecret, alg, params, out, outlen, result, flags): performs
/// ECDH with EVP_PKEY_derive and returns the raw shared secret (or hashes it
/// with SHA-256 when the algorithm name is BCRYPT_SHA256_ALGORITHM).
pub(crate) fn derive_key_ecdh(sec: *mut c_void, alg: *const u16, out: *mut u8, outlen: u32, result: *mut u32, _flags: u32) -> i32 {
    if sec.is_null() { return 0xC000_000Du32 as i32; }
    let Some(c) = crypto() else { return 0xC000_0001u32 as i32; };
    let (priv_key, pub_key) = { let s = unsafe { &*(sec as *const EcdhSecret) }; (s.priv_key, s.pub_key) };
    let (pk, qk) = { let g = keys().lock().unwrap(); (g.get(&priv_key).map(|k| match &k.mat { KeyMat::Ec { pkey, .. } => *pkey, _ => core::ptr::null_mut() }).unwrap_or(core::ptr::null_mut()),
                                                   g.get(&pub_key).map(|k| match &k.mat { KeyMat::Ec { pkey, .. } => *pkey, _ => core::ptr::null_mut() }).unwrap_or(core::ptr::null_mut())) };
    if pk.is_null() || qk.is_null() { return 0xC000_000Du32 as i32; }
    unsafe {
        // EVP_PKEY_derive_set_peer needs an EVP_PKEY_CTX created from the private key.
        let ctx = (c.evp_pkey_ctx_new)(pk, core::ptr::null_mut());
        if ctx.is_null() { return 0xC000_0001u32 as i32; }
        let mut ok = 0;
        if (c.evp_pkey_derive_init)(ctx) == 1 && (c.evp_pkey_derive_set_peer)(ctx, qk) == 1 {
            let mut slen: usize = 0;
            if (c.evp_pkey_derive)(ctx, core::ptr::null_mut(), &mut slen) == 1 && slen > 0 {
                let mut buf = vec![0u8; slen];
                if (c.evp_pkey_derive)(ctx, buf.as_mut_ptr(), &mut slen) == 1 {
                    // Optional SHA-256 of the shared secret when asked for a hash alg.
                    let mut alg_name = String::new();
                    if !alg.is_null() { let mut i = 0; while *alg.add(i) != 0 { alg_name.push(char::from_u32(*alg.add(i) as u32).unwrap_or('?')); i += 1; } }
                    let mut final_buf = buf[..slen].to_vec();
                    if alg_name.to_ascii_uppercase().contains("SHA256") {
                        if let Some(h) = crate::crypto_bcrypt2::sha256_bytes(&final_buf) { final_buf = h; }
                    }
                    if !result.is_null() { *result = final_buf.len() as u32; }
                    if out.is_null() { ok = 1; }
                    else if outlen >= final_buf.len() as u32 { core::ptr::copy_nonoverlapping(final_buf.as_ptr(), out, final_buf.len()); ok = 1; }
                    else { (c.evp_pkey_ctx_free)(ctx); return 0xC000_0023u32 as i32; }
                }
            }
        }
        (c.evp_pkey_ctx_free)(ctx);
        if ok == 1 { 0 } else { 0xC000_0001u32 as i32 }
    }
}
