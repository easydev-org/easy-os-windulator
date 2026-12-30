//! P4.5 minimal WinRT activation + MSIX / package identity.
//!
//! RoGetActivationFactory / RoActivateInstance support a built-in table of
//! runtime classes (real COM objects with the official IInspectable-based
//! vtable order from windows.foundation.h):
//!   Windows.Foundation.Uri            IUriRuntimeClassFactory::CreateUri /
//!                                     CreateWithRelativeUri -> IUriRuntimeClass
//!                                     (AbsoluteUri/SchemeName/Host/Port/Path/
//!                                     Query/Fragment/Domain/Extension/RawUri/
//!                                     Equals/CombineUri)
//!   Windows.Foundation.WwwFormUrlDecoder  IWwwFormUrlDecoderRuntimeClassFactory
//!   Windows.Foundation.PropertyValue  IPropertyValueStatics (CreateString/
//!                                     CreateUInt32/CreateInt32/CreateBoolean/
//!                                     CreateEmpty -> IPropertyValue)
//!   Windows.Foundation.Collections.ValueSet / PropertySet  (IPropertySet /
//!                                     IMap<HSTRING,IInspectable*> Lookup/Insert/
//!                                     Remove/Size)
//! Unknown classes return REGDB_E_CLASSNOTREG (0x80040154) so callers degrade
//! cleanly.
//!
//! MSIX / package identity: a process has a package identity when the runtime
//! environment provides WINDULATOR_PACKAGE_FAMILY (name_publisherId) and
//! WINDULATOR_PACKAGE_FULL_NAME (Name_Version_Arch_ResourceId_PublisherId).
//! GetCurrentPackageFullName / GetCurrentPackageFamilyName /
//! GetCurrentPackageId / GetCurrentApplicationUserModelId implement the
//! Windows length-negotiation contract (ERROR_INSUFFICIENT_BUFFER 122 with the
//! required buffer length in *len, ERROR_SUCCESS when it fits), and return
//! APPMODEL_ERROR_NO_PACKAGE (15700) when the process is unpackaged.

use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

// ---- IIDs ---------------------------------------------------------------------
// IInspectable {af86e2e0-b12d-4c6a-9c5a-d7aa65101e90}
const IID_IINSPECTABLE: [u8; 16] = [0xe0,0xe2,0x86,0xaf, 0x2d,0xb1, 0x6a,0x4c, 0x9c,0x5a,0xd7,0xaa,0x65,0x10,0x1e,0x90];
// IUnknown {00000000-0000-0000-c000-000000000046}
const IID_IUNKNOWN: [u8; 16] = [0,0,0,0, 0,0, 0,0, 0xc0,0,0,0,0,0,0,0x46];
// IUriRuntimeClass {9e365e57-48b2-4160-956f-c7385120bbfc}
const IID_IURI: [u8; 16] = [0x57,0x5e,0x36,0x9e, 0xb2,0x48, 0x60,0x41, 0x95,0x6f,0xc7,0x38,0x51,0x20,0xbb,0xfc];
// IUriRuntimeClassFactory {44a9796f-723e-4fdf-a218-033e75b0c084}
const IID_IURI_FACTORY: [u8; 16] = [0x6f,0x79,0xa9,0x44, 0x3e,0x72, 0xdf,0x4f, 0xa2,0x18,0x03,0x3e,0x75,0xb0,0xc0,0x84];
// IUriRuntimeClassWithAbsoluteCanonicalUri {758d9661-221c-480f-a339-50656673f46f}
const IID_IURI_CANONICAL: [u8; 16] = [0x61,0x96,0x8d,0x75, 0x1c,0x22, 0x0f,0x48, 0xa3,0x39,0x50,0x65,0x66,0x73,0xf4,0x6f];
// IPropertyValueStatics {629bdbc8-d932-4ff4-96b9-8d96c5c1e858}
const IID_IPROPERTY_VALUE_STATICS: [u8; 16] = [0xc8,0xdb,0x9b,0x62, 0x32,0xd9, 0xf4,0x4f, 0x96,0xb9,0x8d,0x96,0xc5,0xc1,0xe8,0x58];
// IPropertyValue {4bd682dd-7554-40e9-9a9b-82654edd8464}
const IID_IPROPERTY_VALUE: [u8; 16] = [0xdd,0x82,0xd6,0x4b, 0x54,0x75, 0xe9,0x40, 0x9a,0x9b,0x82,0x65,0x4e,0xdd,0x84,0x64];
// IPropertySet {8a43ed9f-f4e6-4421-acf9-1dab2986820c}
const IID_IPROPERTY_SET: [u8; 16] = [0x9f,0xed,0x43,0x8a, 0xe6,0xf4, 0x21,0x44, 0xac,0xf9,0x1d,0xab,0x29,0x86,0x82,0x0c];
// IValueSet {b0b56705-6e28-49be-8a4b-891f9d2dd8c6}
const IID_IVALUE_SET: [u8; 16] = [0x05,0x67,0xb5,0xb0, 0x28,0x6e, 0xbe,0x49, 0x8a,0x4b,0x89,0x1f,0x9d,0x2d,0xd8,0xc6];
// IMap<HSTRING,IInspectable*> {b6f87b76-b4d7-5c4a-9a0a-6b3d8b7f5c2e} (not a
// fixed ABI iid; we accept any IID for the collection interfaces).
// IStringable {96369f54-8eb6-48f0-abce-c1b211e627c3}
const IID_ISTRINGABLE: [u8; 16] = [0x54,0x9f,0x36,0x96, 0xb6,0x8e, 0xf0,0x48, 0xab,0xce,0xc1,0xb2,0x11,0xe6,0x27,0xc3];

fn guid_eq(a: *const u8, b: &[u8; 16]) -> bool { if a.is_null() { return false; } unsafe { core::slice::from_raw_parts(a, 16) == b } }

// ---- object model --------------------------------------------------------------
const K_URI_FACTORY: u32 = 1;
const K_URI: u32 = 2;
const K_PV_STATICS: u32 = 3;
const K_PV: u32 = 4;
const K_MAP: u32 = 5;
const K_DECODER_FACTORY: u32 = 6;
const K_DECODER: u32 = 7;
const K_ENTRY: u32 = 8;

#[repr(C)]
struct RtObj { vtbl: *const usize, refs: AtomicU32, kind: u32, ptr: *mut u8 }
unsafe impl Send for RtObj {}
unsafe impl Sync for RtObj {}

fn rt_new(vtbl: *const usize, kind: u32, payload: *mut u8) -> *mut RtObj {
    Box::into_raw(Box::new(RtObj { vtbl, refs: AtomicU32::new(1), kind, ptr: payload }))
}

struct UriData { raw: String }
struct PvData { vt: u32, u64v: u64, s: String }
struct MapData { entries: Vec<(String, u64)> } // value = IInspectable* (RtObj ptr)
struct DecoderData { pairs: Vec<(String, String)> }

// ---- HSTRING helpers (same layout as lib.rs HString) ----------------------------
#[repr(C)]
#[repr(C)]
struct Hs { len: u32, buf: *mut u16 }
fn hs_read(h: *mut Hs) -> String {
    if h.is_null() { return String::new(); }
    unsafe { let n = (*h).len as usize; if (*h).buf.is_null() || n == 0 { return String::new(); } String::from_utf16_lossy(core::slice::from_raw_parts((*h).buf, n)) }
}
fn hs_new(s: &str) -> *mut Hs {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    let p = v.as_ptr(); core::mem::forget(v);
    Box::into_raw(Box::new(Hs { len: s.encode_utf16().count() as u32, buf: p as *mut u16 }))
}
unsafe fn hs_out(out: *mut *mut Hs, s: &str) { if !out.is_null() { *out = hs_new(s); } }

// ---- IUnknown/IInspectable ------------------------------------------------------
extern "win64" fn rt_qi(this: *mut RtObj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let kind = unsafe { (*this).kind };
    let ok = guid_eq(riid, &IID_IUNKNOWN) || guid_eq(riid, &IID_IINSPECTABLE) || match kind {
        K_URI => guid_eq(riid, &IID_IURI) || guid_eq(riid, &IID_IURI_CANONICAL) || guid_eq(riid, &IID_ISTRINGABLE),
        K_URI_FACTORY => guid_eq(riid, &IID_IURI_FACTORY),
        K_PV_STATICS => guid_eq(riid, &IID_IPROPERTY_VALUE_STATICS),
        K_PV => guid_eq(riid, &IID_IPROPERTY_VALUE),
        K_MAP => guid_eq(riid, &IID_IPROPERTY_SET) || guid_eq(riid, &IID_IVALUE_SET),
        K_DECODER_FACTORY => true,
        K_DECODER => true,
        K_ENTRY => true,
        _ => false,
    };
    if ok { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
    else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 /* E_NOINTERFACE */ }
}
extern "win64" fn rt_addref(this: *mut RtObj) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } } }
extern "win64" fn rt_release(this: *mut RtObj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1 };
    if n == 0 {
        unsafe {
            let o = Box::from_raw(this);
            if !o.ptr.is_null() {
                match o.kind {
                    K_URI => drop(Box::from_raw(o.ptr as *mut UriData)),
                    K_PV => drop(Box::from_raw(o.ptr as *mut PvData)),
                    K_MAP => drop(Box::from_raw(o.ptr as *mut MapData)),
                    K_DECODER => drop(Box::from_raw(o.ptr as *mut DecoderData)),
                    K_ENTRY => drop(Box::from_raw(o.ptr as *mut (String, String))),
                    _ => {}
                }
            }
        }
    }
    n
}
// IInspectable slots 3 GetIids, 4 GetRuntimeClassName, 5 GetTrustLevel
extern "win64" fn rt_get_iids(this: *mut RtObj, count: *mut u32, iids: *mut *mut u8) -> i32 {
    let _ = this;
    if !count.is_null() { unsafe { *count = 0; } } if !iids.is_null() { unsafe { *iids = core::ptr::null_mut(); } } 0
}
extern "win64" fn rt_get_class_name(this: *mut RtObj, out: *mut *mut Hs) -> i32 {
    let name = match if this.is_null() { 0 } else { unsafe { (*this).kind } } {
        K_URI => "Windows.Foundation.Uri", K_URI_FACTORY => "Windows.Foundation.Uri",
        K_PV => "Windows.Foundation.PropertyValue", K_PV_STATICS => "Windows.Foundation.PropertyValue",
        K_MAP => "Windows.Foundation.Collections.ValueSet",
        K_DECODER => "Windows.Foundation.WwwFormUrlDecoder", K_DECODER_FACTORY => "Windows.Foundation.WwwFormUrlDecoder",
        K_ENTRY => "Windows.Foundation.WwwFormUrlDecoderEntry", _ => "",
    };
    unsafe { hs_out(out, name); } 0
}
extern "win64" fn rt_get_trust_level(_this: *mut RtObj, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }

// ---- Uri parsing -------------------------------------------------------------------
#[derive(Clone, Default)]
struct ParsedUri { scheme: String, user: String, pass: String, host: String, port: i32, path: String, query: String, fragment: String, raw: String }
fn parse_uri(s: &str) -> ParsedUri {
    let mut p = ParsedUri::default();
    p.raw = s.to_string();
    let mut rest = s;
    if let Some(i) = rest.find("://") {
        if rest[..i].chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            p.scheme = rest[..i].to_string(); rest = &rest[i + 3..];
        }
    } else if let Some(i) = rest.find(':') {
        if rest[..i].chars().all(|c| c.is_ascii_alphanumeric()) && rest.len() > i + 1 {
            p.scheme = rest[..i].to_string(); rest = &rest[i + 1..];
        }
    }
    if let Some(i) = rest.find('#') { p.fragment = rest[i + 1..].to_string(); rest = &rest[..i]; }
    if let Some(i) = rest.find('?') { p.query = rest[i + 1..].to_string(); rest = &rest[..i]; }
    let (auth, path) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "") };
    p.path = if path.is_empty() && !p.scheme.is_empty() && p.scheme != "file" { "/".to_string() } else { path.to_string() };
    let (auth, port) = match auth.rsplit_once(':') {
        Some((a, pt)) if !pt.is_empty() && pt.chars().all(|c| c.is_ascii_digit()) => (a, pt.parse::<i32>().unwrap_or(-1)),
        _ => (auth, -1),
    };
    p.port = port;
    let host = match auth.rsplit_once('@') { Some((u, h)) => { let (un, pw) = u.split_once(':').unwrap_or((u, "")); p.user = un.to_string(); p.pass = pw.to_string(); h } None => auth };
    p.host = host.to_string();
    p
}
/// Percent-decode a URL query component (`%XX` and `+`).
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes(); let mut out = Vec::with_capacity(b.len()); let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = |c: u8| -> Option<u8> { match c { b'0'..=b'9' => Some(c - b'0'), b'a'..=b'f' => Some(c - b'a' + 10), b'A'..=b'F' => Some(c - b'A' + 10), _ => None } };
            if let (Some(x), Some(y)) = (h(b[i+1]), h(b[i+2])) { out.push((x << 4) | y); i += 3; continue; }
        }
        if b[i] == b'+' { out.push(b' '); } else { out.push(b[i]); }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn uri_absolute(p: &ParsedUri) -> String {
    let mut s = String::new();
    if !p.scheme.is_empty() { s.push_str(&p.scheme); s.push_str("://"); }
    if !p.user.is_empty() { s.push_str(&p.user); if !p.pass.is_empty() { s.push(':'); s.push_str(&p.pass); } s.push('@'); }
    s.push_str(&p.host);
    if p.port >= 0 { s.push(':'); s.push_str(&p.port.to_string()); }
    s.push_str(&p.path);
    if !p.query.is_empty() { s.push('?'); s.push_str(&p.query); }
    if !p.fragment.is_empty() { s.push('#'); s.push_str(&p.fragment); }
    s
}
fn uri_domain(p: &ParsedUri) -> String {
    // Domain = host without the leftmost label? WinRT: "www.contoso.com" -> "contoso.com" for 3+ labels; for 2 labels it's the host.
    let parts: Vec<&str> = p.host.split('.').collect();
    if parts.len() >= 3 { parts[1..].join(".") } else { p.host.clone() }
}
fn uri_extension(p: &ParsedUri) -> String {
    let last = p.path.rsplit('/').next().unwrap_or("");
    match last.rfind('.') { Some(i) if i + 1 < last.len() => last[i..].to_string(), _ => String::new() }
}
fn uri_combine_str(base: &ParsedUri, rel: &str) -> String {
    if rel.contains("://") { return rel.to_string(); }
    let mut out = base.clone();
    if rel.starts_with('/') { out.path = rel.to_string(); out.query.clear(); out.fragment.clear(); }
    else { let dir = base.path.rsplit_once('/').map(|(d, _)| d).unwrap_or(""); out.path = format!("{dir}/{rel}"); }
    if let Some(i) = out.path.find('?') { out.query = out.path[i + 1..].to_string(); out.path.truncate(i); }
    if let Some(i) = out.path.find('#') { out.fragment = out.path[i + 1..].to_string(); out.path.truncate(i); }
    uri_absolute(&out)
}
fn make_uri(s: &str) -> *mut RtObj {
    rt_new(vt_uri(), K_URI, Box::into_raw(Box::new(UriData { raw: s.to_string() })) as *mut u8)
}
fn uri_of(this: *mut RtObj) -> ParsedUri { let d = unsafe { &*((*this).ptr as *const UriData) }; parse_uri(&d.raw) }

extern "win64" fn uri_fac_create(_this: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let s = hs_read(h);
    // WinRT validates the scheme; reject obviously invalid URIs.
    let p = parse_uri(&s);
    if p.scheme.is_empty() { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    unsafe { *out = make_uri(&s); } 0
}
extern "win64" fn uri_fac_create_rel(_this: *mut RtObj, base: *mut Hs, rel: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let b = parse_uri(&hs_read(base));
    let combined = uri_combine_str(&b, &hs_read(rel));
    unsafe { *out = make_uri(&combined); } 0
}
extern "win64" fn vt_uri_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IUriRuntimeClassFactory: 0-2 IUnknown, 3-5 IInspectable, 6 CreateUri, 7 CreateWithRelativeUri
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            uri_fac_create as usize, uri_fac_create_rel as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn uri_get_absolute(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn uri_get_display(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn uri_get_domain(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_domain(&uri_of(this))); } 0 }
extern "win64" fn uri_get_extension(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_extension(&uri_of(this))); } 0 }
extern "win64" fn uri_get_fragment(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).fragment); } 0 }
extern "win64" fn uri_get_host(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).host); } 0 }
extern "win64" fn uri_get_password(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).pass); } 0 }
extern "win64" fn uri_get_path(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).path); } 0 }
extern "win64" fn uri_get_query(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).query); } 0 }
extern "win64" fn uri_get_query_parsed(this: *mut RtObj, out: *mut *mut RtObj) -> i32 {
    let p = uri_of(this);
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let pairs: Vec<(String, String)> = p.query.split('&').filter(|s| !s.is_empty()).map(|kv| { let (k, v) = kv.split_once('=').unwrap_or((kv, "")); (pct_decode(k), pct_decode(v)) }).collect();
    unsafe { *out = rt_new(vt_decoder(), K_DECODER, Box::into_raw(Box::new(DecoderData { pairs })) as *mut u8); } 0
}
extern "win64" fn uri_get_raw(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = unsafe { &*((*this).ptr as *const UriData) }; unsafe { hs_out(out, &d.raw); } 0 }
extern "win64" fn uri_get_scheme(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).scheme); } 0 }
extern "win64" fn uri_get_username(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_of(this).user); } 0 }
extern "win64" fn uri_get_port(this: *mut RtObj, out: *mut i32) -> i32 {
    let p = uri_of(this);
    let port = if p.port >= 0 { p.port } else { match p.scheme.as_str() { "http" => 80, "https" => 443, "ftp" => 21, _ => -1 } };
    if !out.is_null() { unsafe { *out = port; } } 0
}
extern "win64" fn uri_get_suspicious(_this: *mut RtObj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }
extern "win64" fn uri_equals(this: *mut RtObj, other: *mut RtObj, out: *mut u8) -> i32 {
    let eq = if other.is_null() || unsafe { (*other).kind } != K_URI { false } else { uri_absolute(&uri_of(this)).eq_ignore_ascii_case(&uri_absolute(&uri_of(other))) };
    if !out.is_null() { unsafe { *out = eq as u8; } } 0
}
extern "win64" fn uri_combine(this: *mut RtObj, rel: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let combined = uri_combine_str(&uri_of(this), &hs_read(rel));
    unsafe { *out = make_uri(&combined); } 0
}
extern "win64" fn uri_to_string(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn uri_canonical(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &uri_absolute(&uri_of(this))); } 0 }
extern "win64" fn vt_uri() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IUriRuntimeClass (17 props + Equals + CombineUri), then
        // IUriRuntimeClassWithAbsoluteCanonicalUri (AbsoluteCanonicalUri, DisplayIri),
        // IStringable (ToString).
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            uri_get_absolute as usize, uri_get_display as usize, uri_get_domain as usize, uri_get_extension as usize, uri_get_fragment as usize,
            uri_get_host as usize, uri_get_password as usize, uri_get_path as usize, uri_get_query as usize, uri_get_query_parsed as usize,
            uri_get_raw as usize, uri_get_scheme as usize, uri_get_username as usize, uri_get_port as usize, uri_get_suspicious as usize,
            uri_equals as usize, uri_combine as usize, uri_canonical as usize, uri_canonical as usize, uri_to_string as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- PropertyValue -------------------------------------------------------------------
fn pv_new(vt: u32, u64v: u64, s: String) -> *mut RtObj { rt_new(vt_pv(), K_PV, Box::into_raw(Box::new(PvData { vt, u64v, s })) as *mut u8) }
extern "win64" fn pv_create_string(_t: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(31 /* VT_LPWSTR */, 0, hs_read(h)); } 0 }
extern "win64" fn pv_create_u32(_t: *mut RtObj, v: u32, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(19, v as u64, String::new()); } 0 }
extern "win64" fn pv_create_i32(_t: *mut RtObj, v: i32, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(3, v as u64, String::new()); } 0 }
extern "win64" fn pv_create_bool(_t: *mut RtObj, v: u8, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(11, v as u64, String::new()); } 0 }
extern "win64" fn pv_create_empty(_t: *mut RtObj, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(0, 0, String::new()); } 0 }
extern "win64" fn pv_create_f64(_t: *mut RtObj, v: f64, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = pv_new(5, v.to_bits(), String::new()); } 0 }
extern "win64" fn pv_noop_factory(_t: *mut RtObj, _v: u64, _out: *mut *mut RtObj) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn vt_pv_statics() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IPropertyValueStatics: 3-5 IInspectable, then CreateEmpty, CreateUInt8,
        // CreateInt16, CreateUInt16, CreateInt32, CreateUInt32, CreateInt64,
        // CreateUInt64, CreateSingle, CreateDouble, CreateChar16, CreateBoolean,
        // CreateString, CreateInspectable, CreateGuid, CreateDateTime, ...
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            pv_create_empty as usize, pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize,
            pv_create_i32 as usize, pv_create_u32 as usize, pv_noop_factory as usize, pv_noop_factory as usize,
            pv_noop_factory as usize, pv_create_f64 as usize, pv_noop_factory as usize, pv_create_bool as usize,
            pv_create_string as usize, pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize,
            pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize, pv_noop_factory as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
fn pv_of(this: *mut RtObj) -> &'static PvData { unsafe { &*((*this).ptr as *const PvData) } }
extern "win64" fn pv_get_type(this: *mut RtObj, out: *mut u32) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).vt; } } 0 }
extern "win64" fn pv_get_u32(this: *mut RtObj, out: *mut u32) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).u64v as u32; } } 0 }
extern "win64" fn pv_get_i32(this: *mut RtObj, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).u64v as i32; } } 0 }
extern "win64" fn pv_get_bool(this: *mut RtObj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { *out = pv_of(this).u64v as u8; } } 0 }
extern "win64" fn pv_get_f64(this: *mut RtObj, out: *mut f64) -> i32 { if !out.is_null() { unsafe { *out = f64::from_bits(pv_of(this).u64v); } } 0 }
extern "win64" fn pv_get_string(this: *mut RtObj, out: *mut *mut Hs) -> i32 { unsafe { hs_out(out, &pv_of(this).s); } 0 }
extern "win64" fn pv_is_numeric(this: *mut RtObj) -> u8 { matches!(pv_of(this).vt, 2..=11) as u8 }
extern "win64" fn pv_noop_out(_this: *mut RtObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn vt_pv() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IPropertyValue: Type, IsNumericScalar, GetUInt8, GetInt16, GetUInt16,
        // GetInt32, GetUInt32, GetInt64, GetUInt64, GetSingle, GetDouble,
        // GetChar16, GetBoolean, GetString, GetGuid, GetDateTime, GetTimeSpan,
        // GetPoint, GetSize, GetRect, GetUInt8Array, ..., GetStringArray, ...
        let mut v: Vec<usize> = vec![pv_noop_out as usize; 50];
        for i in 0..6 { v[i] = [rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize][i]; }
        v[6] = pv_get_type as usize; v[7] = pv_is_numeric as usize;
        v[8] = pv_get_u32 as usize; v[9] = pv_get_i32 as usize; v[10] = pv_get_u32 as usize;
        v[11] = pv_get_i32 as usize; v[12] = pv_get_u32 as usize;
        v[14] = pv_get_f64 as usize; v[15] = pv_get_f64 as usize;
        v[17] = pv_get_bool as usize; v[18] = pv_get_string as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- ValueSet / PropertySet (IMap<HSTRING,IInspectable*>) --------------------------
extern "win64" fn map_lookup(this: *mut RtObj, key: *mut Hs, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &*((*this).ptr as *const MapData) };
    let k = hs_read(key);
    match d.entries.iter().find(|(kk, _)| kk == &k) {
        Some((_, v)) => { unsafe { let o = *v as *mut RtObj; if !o.is_null() { (*o).refs.fetch_add(1, Ordering::SeqCst); } *out = o as *mut c_void; } 0 }
        None => { unsafe { *out = core::ptr::null_mut(); } 0x8007_0057u32 as i32 }
    }
}
extern "win64" fn map_has_key(this: *mut RtObj, key: *mut Hs, out: *mut u8) -> i32 {
    let d = unsafe { &*((*this).ptr as *const MapData) };
    let k = hs_read(key);
    if !out.is_null() { unsafe { *out = d.entries.iter().any(|(kk, _)| kk == &k) as u8; } } 0
}
extern "win64" fn map_insert(this: *mut RtObj, key: *mut Hs, val: *mut RtObj, replaced: *mut u8) -> i32 {
    let d = unsafe { &mut *((*this).ptr as *mut MapData) };
    let k = hs_read(key);
    if let Some((_, v)) = d.entries.iter_mut().find(|(kk, _)| kk == &k) {
        *v = val as u64; if !replaced.is_null() { unsafe { *replaced = 1; } }
    } else { d.entries.push((k, val as u64)); if !replaced.is_null() { unsafe { *replaced = 0; } } }
    0
}
extern "win64" fn map_remove(this: *mut RtObj, key: *mut Hs) -> i32 {
    let d = unsafe { &mut *((*this).ptr as *mut MapData) };
    let k = hs_read(key);
    match d.entries.iter().position(|(kk, _)| kk == &k) { Some(i) => { d.entries.remove(i); 0 } None => 0x8007_0057u32 as i32 }
}
extern "win64" fn map_size(this: *mut RtObj, out: *mut u32) -> i32 {
    let d = unsafe { &*((*this).ptr as *const MapData) };
    if !out.is_null() { unsafe { *out = d.entries.len() as u32; } } 0
}
extern "win64" fn map_clear(this: *mut RtObj) -> i32 { let d = unsafe { &mut *((*this).ptr as *mut MapData) }; d.entries.clear(); 0 }
extern "win64" fn map_get_view(this: *mut RtObj, out: *mut *mut RtObj) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this; } 0 }
extern "win64" fn vt_map() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IMap<K,V>: 3-5 IInspectable, 6 Lookup, 7 Size (propget), 8 HasKey,
        // 9 GetView, 10 Insert, 11 Replace, 12 Clear, 13 Remove.
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            map_lookup as usize, map_size as usize, map_has_key as usize, map_get_view as usize, map_insert as usize, map_insert as usize, map_clear as usize, map_remove as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
fn make_map() -> *mut RtObj { rt_new(vt_map(), K_MAP, Box::into_raw(Box::new(MapData { entries: Vec::new() })) as *mut u8) }

// ---- WwwFormUrlDecoder -------------------------------------------------------------
extern "win64" fn dec_fac_create(_t: *mut RtObj, h: *mut Hs, out: *mut *mut RtObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let q = hs_read(h);
    let pairs: Vec<(String, String)> = q.split('&').filter(|s| !s.is_empty()).map(|kv| { let (k, v) = kv.split_once('=').unwrap_or((kv, "")); (pct_decode(k), pct_decode(v)) }).collect();
    unsafe { *out = rt_new(vt_decoder(), K_DECODER, Box::into_raw(Box::new(DecoderData { pairs })) as *mut u8); } 0
}
extern "win64" fn vt_decoder_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| { let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize, dec_fac_create as usize]; Box::leak(v.into_boxed_slice()).as_ptr() as usize }) as *const usize
}
extern "win64" fn dec_get_first(this: *mut RtObj, name: *mut Hs, out: *mut *mut Hs) -> i32 {
    let d = unsafe { &*((*this).ptr as *const DecoderData) };
    let k = hs_read(name);
    match d.pairs.iter().find(|(kk, _)| kk.eq_ignore_ascii_case(&k)) { Some((_, v)) => { unsafe { hs_out(out, v); } 0 } None => { unsafe { hs_out(out, ""); } 0 } }
}
extern "win64" fn dec_get_size(this: *mut RtObj, out: *mut u32) -> i32 { let d = unsafe { &*((*this).ptr as *const DecoderData) }; if !out.is_null() { unsafe { *out = d.pairs.len() as u32; } } 0 }
extern "win64" fn dec_get_at(this: *mut RtObj, idx: u32, out: *mut *mut RtObj) -> i32 {
    let d = unsafe { &*((*this).ptr as *const DecoderData) };
    if out.is_null() { return 0x8007_0057u32 as i32; }
    match d.pairs.get(idx as usize) { Some(p) => { unsafe { *out = rt_new(vt_entry(), K_ENTRY, Box::into_raw(Box::new(p.clone())) as *mut u8); } 0 } None => 0x8007_0057u32 as i32 }
}
extern "win64" fn dec_first(this: *mut RtObj, out: *mut *mut RtObj) -> i32 { dec_get_at(this, 0, out) }
extern "win64" fn vt_decoder() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWwwFormUrlDecoderRuntimeClass: GetFirstValueByName; IVectorView<Entry>:
        // GetAt, Size, IndexOf, GetMany; IIterable<Entry>: First.
        let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize,
            dec_get_first as usize, dec_get_at as usize, dec_get_size as usize, pv_noop_out as usize, pv_noop_out as usize, dec_first as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn entry_get_name(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = unsafe { &*((*this).ptr as *const (String, String)) }; unsafe { hs_out(out, &d.0); } 0 }
extern "win64" fn entry_get_value(this: *mut RtObj, out: *mut *mut Hs) -> i32 { let d = unsafe { &*((*this).ptr as *const (String, String)) }; unsafe { hs_out(out, &d.1); } 0 }
extern "win64" fn vt_entry() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| { let v: Vec<usize> = vec![rt_qi as usize, rt_addref as usize, rt_release as usize, rt_get_iids as usize, rt_get_class_name as usize, rt_get_trust_level as usize, entry_get_name as usize, entry_get_value as usize]; Box::leak(v.into_boxed_slice()).as_ptr() as usize }) as *const usize
}

// ---- RoGetActivationFactory / RoActivateInstance -----------------------------------
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;

/// Look up a runtime class name; returns (kind, factory vtable) when built in.
fn class_factory(name: &str) -> Option<(u32, *const usize)> {
    match name {
        "Windows.Foundation.Uri" => Some((K_URI_FACTORY, vt_uri_factory())),
        "Windows.Foundation.PropertyValue" => Some((K_PV_STATICS, vt_pv_statics())),
        "Windows.Foundation.Collections.ValueSet" | "Windows.Foundation.Collections.PropertySet" => Some((K_MAP, vt_map())),
        "Windows.Foundation.WwwFormUrlDecoder" => Some((K_DECODER_FACTORY, vt_decoder_factory())),
        _ => None,
    }
}
pub(crate) extern "win64" fn ro_get_activation_factory(class: *mut c_void, iid: *const u8, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = core::ptr::null_mut(); }
    let name = hs_read(class as *mut Hs);
    let Some((kind, vtbl)) = class_factory(&name) else { return REGDB_E_CLASSNOTREG; };
    // Verify the requested interface matches the factory before creating it.
    let ok = match kind {
        K_URI_FACTORY => guid_eq(iid, &IID_IURI_FACTORY),
        K_PV_STATICS => guid_eq(iid, &IID_IPROPERTY_VALUE_STATICS),
        K_MAP => true, // IMap / IPropertySet / IValueSet — accept the collection iids
        K_DECODER_FACTORY => true,
        _ => false,
    };
    if !ok { return E_NOINTERFACE; }
    let obj = match kind {
        K_MAP => make_map(),
        _ => rt_new(vtbl, kind, core::ptr::null_mut()),
    };
    // The factory object itself is returned (refcount 1 owned by the caller).
    unsafe { *out = obj as *mut c_void; }
    0
}
pub(crate) extern "win64" fn ro_activate_instance(class: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let name = hs_read(class as *mut Hs);
    match name.as_str() {
        "Windows.Foundation.Collections.ValueSet" | "Windows.Foundation.Collections.PropertySet" => { unsafe { *out = make_map() as *mut c_void; } 0 }
        "Windows.Foundation.Uri" => { unsafe { *out = core::ptr::null_mut(); } E_NOINTERFACE } // needs a URI: use the factory
        _ => { unsafe { *out = core::ptr::null_mut(); } REGDB_E_CLASSNOTREG }
    }
}

// ---- MSIX / package identity ---------------------------------------------------------
const ERROR_INSUFFICIENT_BUFFER: i32 = 122;
const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;

fn pkg_family() -> Option<String> { std::env::var("WINDULATOR_PACKAGE_FAMILY").ok().filter(|s| !s.is_empty()) }
fn pkg_full() -> Option<String> { std::env::var("WINDULATOR_PACKAGE_FULL_NAME").ok().filter(|s| !s.is_empty()).or_else(|| pkg_family().map(|f| format!("{f}_1.0.0.0_x64__8wekyb3d8bbwe"))) }
fn pkg_aumid() -> Option<String> { std::env::var("WINDULATOR_AUMID").ok().filter(|s| !s.is_empty()).or_else(|| pkg_full().map(|f| { let n = f.split('_').next().unwrap_or(&f).to_string(); format!("{n}!App") })) }
fn pkg_path() -> Option<String> { std::env::var("WINDULATOR_PACKAGE_PATH").ok().filter(|s| !s.is_empty()) }

/// Shared Win32 length-negotiation for Get*Package*Name (wide strings):
/// len is in characters.  Returns (error, required_chars_including_nul).
fn copy_wide_name(value: Option<&str>, len: *mut u32, buf: *mut u16) -> i32 {
    let Some(v) = value else { if !len.is_null() { unsafe { *len = 0; } } return APPMODEL_ERROR_NO_PACKAGE; };
    let w: Vec<u16> = v.encode_utf16().chain(Some(0)).collect();
    let need = w.len() as u32;
    if len.is_null() { return 87; }
    let cap = unsafe { *len };
    if buf.is_null() || cap < need {
        unsafe { *len = need; }
        return ERROR_INSUFFICIENT_BUFFER;
    }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *len = need; }
    0
}
pub(crate) extern "win64" fn k32_get_current_package_full_name(len: *mut u32, buf: *mut u16) -> i32 {
    copy_wide_name(pkg_full().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_current_package_family_name(len: *mut u32, buf: *mut u16) -> i32 {
    copy_wide_name(pkg_family().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_package_family_name(proc: *mut c_void, len: *mut u32, buf: *mut u16) -> i32 {
    let _ = proc;
    copy_wide_name(pkg_family().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_package_full_name(proc: *mut c_void, len: *mut u32, buf: *mut u16) -> i32 {
    let _ = proc;
    copy_wide_name(pkg_full().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_current_app_user_model_id(len: *mut u32, buf: *mut u16) -> i32 {
    copy_wide_name(pkg_aumid().as_deref(), len, buf)
}
pub(crate) extern "win64" fn k32_get_current_package_id(len: *mut u32, buf: *mut u8) -> i32 {
    // PACKAGE_ID (x64): Name@0, Publisher@8, Version@16 (8), Architecture@24,
    // ResourceId@32, PublisherId@40 — 7 pointers/qwords (56 bytes).
    let Some(full) = pkg_full() else { if !len.is_null() { unsafe { *len = 0; } } return APPMODEL_ERROR_NO_PACKAGE; };
    let fam = pkg_family().unwrap_or_default();
    let parts: Vec<&str> = full.split('_').collect();
    let name = parts.first().copied().unwrap_or("");
    let version = parts.get(1).copied().unwrap_or("1.0.0.0");
    let arch = parts.get(2).copied().unwrap_or("x64");
    let pubid = fam.split_once('_').map(|(_, p)| p).unwrap_or("8wekyb3d8bbwe");
    let publisher = format!("CN={name}");
    let need = 56u32;
    if len.is_null() { return 87; }
    let cap = unsafe { *len };
    if buf.is_null() || cap < need { unsafe { *len = need; } return ERROR_INSUFFICIENT_BUFFER; }
    let mk = |s: &str| -> u64 { let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect(); let p = w.as_ptr(); core::mem::forget(w); p as u64 };
    let arch_id: u32 = match arch { "x64" => 9, "x86" => 0, "arm64" => 12, _ => 9 };
    unsafe {
        core::ptr::write_bytes(buf, 0, need as usize);
        *(buf as *mut u64) = mk(name);
        *(buf.add(8) as *mut u64) = mk(&publisher);
        let vp = buf.add(16) as *mut u16;
        let vn: Vec<u16> = version.encode_utf16().chain(Some(0)).collect();
        for (i, u) in vn.iter().take(4).enumerate() { *vp.add(i) = *u; }
        *(buf.add(24) as *mut u32) = arch_id;
        *(buf.add(32) as *mut u64) = 0; // ResourceId = NULL
        *(buf.add(40) as *mut u64) = mk(pubid);
        *len = need;
    }
    0
}
pub(crate) extern "win64" fn k32_get_package_path_by_full_name(full: *const u16, len: *mut u32, buf: *mut u16) -> i32 {
    if full.is_null() { return 87; }
    let f: String = unsafe { let mut n = 0usize; while *full.add(n) != 0 { n += 1; } String::from_utf16_lossy(core::slice::from_raw_parts(full, n)) };
    let cur = pkg_full().unwrap_or_default();
    let path = if !cur.is_empty() && cur.eq_ignore_ascii_case(&f) { pkg_path() } else { None };
    copy_wide_name(path.as_deref(), len, buf)
}
/// AppPolicyGetWindowingModel(processToken, *policy): Win32 app = 0 (AppModel_Win32).
pub(crate) extern "win64" fn k32_app_policy_get_windowing_model(_tok: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() { return 87; }
    unsafe { *out = if pkg_family().is_some() { 1 /* AppModel_Core */ } else { 0 /* AppModel_Win32 */ }; }
    0
}
pub(crate) extern "win64" fn k32_app_policy_get_lifecycle(_tok: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() { return 87; }
    unsafe { *out = if pkg_family().is_some() { 2 /* ProcessLifecycle_ProcessInWoW64? */ } else { 0 } };
    0
}
