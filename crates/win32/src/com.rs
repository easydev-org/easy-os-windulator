//! Minimal real COM runtime (ole32): apartment init state, a class-object
//! registry (`CoRegisterClassObject` / `CoGetClassObject` /
//! `CoCreateInstance`), task allocator (`CoTaskMem*`), GUID conversion and
//! `CoCreateGuid`.
//!
//! A class factory is a COM object whose vtable has QueryInterface/AddRef/
//! Release/CreateInstance at slots 0..3 (IClassFactory).  `CoCreateInstance`
//! looks the CLSID up in the registry, calls `CreateInstance(NULL, riid, ppv)`
//! and returns whatever interface pointer the factory produced.  Test/user code
//! can register its own factory; a few built-in classes are also provided
//! (see `builtin_classes`).

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Guid { pub d1: u32, pub d2: u16, pub d3: u16, pub d4: [u8; 8] }

impl Guid {
    pub fn from_bytes(b: &[u8]) -> Guid {
        Guid {
            d1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            d2: u16::from_le_bytes([b[4], b[5]]),
            d3: u16::from_le_bytes([b[6], b[7]]),
            d4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
        }
    }
    pub fn to_bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&self.d1.to_le_bytes());
        b[4..6].copy_from_slice(&self.d2.to_le_bytes());
        b[6..8].copy_from_slice(&self.d3.to_le_bytes());
        b[8..16].copy_from_slice(&self.d4);
        b
    }
    pub fn to_string_braced(&self) -> String {
        format!("{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
            self.d1, self.d2, self.d3, self.d4[0], self.d4[1], self.d4[2], self.d4[3],
            self.d4[4], self.d4[5], self.d4[6], self.d4[7])
    }
    pub fn parse(s: &str) -> Option<Guid> {
        let t = s.trim().trim_start_matches('{').trim_end_matches('}');
        let parts: Vec<&str> = t.split('-').collect();
        if parts.len() != 5 { return None; }
        let d1 = u32::from_str_radix(parts[0], 16).ok()?;
        let d2 = u16::from_str_radix(parts[1], 16).ok()?;
        let d3 = u16::from_str_radix(parts[2], 16).ok()?;
        if parts[3].len() != 4 || parts[4].len() != 12 { return None; }
        let b34 = u16::from_str_radix(parts[3], 16).ok()?;
        let b4: Vec<u8> = (0..6).map(|i| u8::from_str_radix(&parts[4][i * 2..i * 2 + 2], 16).ok()).collect::<Option<Vec<u8>>>()?;
        Some(Guid { d1, d2, d3, d4: [b34.to_be_bytes()[0], b34.to_be_bytes()[1], b4[0], b4[1], b4[2], b4[3], b4[4], b4[5]] })
    }
}

pub const IID_ICLASSFACTORY: Guid = Guid { d1: 1, d2: 0, d3: 0, d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };

/// One registration from CoRegisterClassObject.
#[derive(Clone)]
struct Reg { clsid: Guid, factory: usize, cookie: u32, ctx: u32, flags: u32 }
static REGISTRY: OnceLock<Mutex<Vec<Reg>>> = OnceLock::new();
static COOKIE: AtomicU32 = AtomicU32::new(0x1000);
static APT: AtomicU32 = AtomicU32::new(0);
fn registry() -> &'static Mutex<Vec<Reg>> { REGISTRY.get_or_init(|| Mutex::new(Vec::new())) }

/// A built-in in-proc COM class: a tiny object implementing IUnknown plus an
/// interface we define, used for testing / simple shell needs.
#[repr(C)]
struct BuiltinObject { vtable: *const usize, refs: AtomicU32, name: String }
unsafe impl Send for BuiltinObject {}
unsafe impl Sync for BuiltinObject {}

// A minimal IUnknown-compatible vtable for builtin objects (built at runtime
// because function-pointer casts are not const-evaluable).
fn builtin_vtbl() -> *const usize {
    static VT: OnceLock<usize> = OnceLock::new();
    *VT.get_or_init(|| {
        let v = Box::leak(Box::new([
            bi_query_interface as usize,
            bi_add_ref as usize,
            bi_release as usize,
        ]));
        v.as_ptr() as usize
    }) as *const usize
}
extern "win64" fn bi_query_interface(this: *mut c_void, riid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8000_4003u32 as i32; }
    let obj = unsafe { &*(this as *const BuiltinObject) };
    let want = if riid.is_null() { IID_IUNKNOWN } else { unsafe { *riid } };
    if want == IID_IUNKNOWN || want == IID_ICLASSFACTORY {
        bi_add_ref(this);
        unsafe { *out = this; }
        0
    } else {
        unsafe { *out = core::ptr::null_mut(); }
        0x8000_4002u32 as i32 // E_NOINTERFACE
    }
}
extern "win64" fn bi_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const BuiltinObject) };
    obj.refs.fetch_add(1, Ordering::SeqCst) + 1
}
extern "win64" fn bi_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const BuiltinObject) };
    let prev = obj.refs.fetch_sub(1, Ordering::SeqCst);
    if prev == 1 {
        // Do not free: builtin objects are intentionally leaked (process-lifetime).
    }
    prev - 1
}

/// TEB->ReservedForOle (x64 TEB +0x1758) points at a per-thread SOleTlsData
/// whose `dwFlags` (+0x14) describes the COM apartment: OLETLS_APARTMENTTHREADED
/// = 0x80 for STA, OLETLS_MULTITHREADED mask 0x140 for MTA.  Edge/WebView2's
/// EmbeddedBrowserWebView checks these bits (RVA 0x6125c0) and fails with
/// CO_E_NOTINITIALIZED (0x800401f0) when the pointer is missing.
const TEB_RESERVED_FOR_OLE: usize = 0x1758;
const OLETLS_APARTMENTTHREADED: u32 = 0x80;
const OLETLS_MULTITHREADED: u32 = 0x140;
fn current_teb() -> *mut u8 {
    let p: u64;
    unsafe { core::arch::asm!("mov {}, gs:[0x30]", out(reg) p); }
    p as *mut u8
}
unsafe fn ole_tls(create: bool) -> *mut u32 {
    let teb = current_teb();
    if teb.is_null() { return core::ptr::null_mut(); }
    let slot = teb.add(TEB_RESERVED_FOR_OLE) as *mut *mut u8;
    let mut p = *slot;
    if p.is_null() && create {
        let layout = std::alloc::Layout::from_size_align(0x40, 8).unwrap();
        p = std::alloc::alloc_zeroed(layout);
        if p.is_null() { return core::ptr::null_mut(); }
        *slot = p;
    }
    if p.is_null() { return core::ptr::null_mut(); }
    p.add(0x14) as *mut u32
}
fn set_ole_flags(flags: u32) {
    unsafe {
        let f = ole_tls(true);
        if !f.is_null() { *f = flags; }
    }
}
pub extern "win64" fn co_initialize_ex(_reserved: *mut c_void, coinit: u32) -> i32 {
    // P5.8: real Windows rejects a second CoInitializeEx with a different
    // apartment mode on the same thread with RPC_E_CHANGED_MODE (0x80010106).
    static MODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let m = coinit & 0xff;
    let prev = MODE.swap(m, Ordering::SeqCst);
    if prev != 0 && prev != m { MODE.store(prev, Ordering::SeqCst); return 0x8001_0106u32 as i32; }
    APT.fetch_add(1, Ordering::SeqCst);
    // STA when COINIT_APARTMENTTHREADED (0x2) is set, otherwise MTA.
    let flags = if m & 0x2 != 0 { OLETLS_APARTMENTTHREADED } else { OLETLS_MULTITHREADED };
    set_ole_flags(flags);
    0 // S_OK
}
pub extern "win64" fn co_initialize(_reserved: *mut c_void) -> i32 { co_initialize_ex(_reserved, 2) }
pub extern "win64" fn co_uninitialize() {
    APT.fetch_sub(1, Ordering::SeqCst);
    if APT.load(Ordering::SeqCst) == 0 {
        unsafe { let f = ole_tls(false); if !f.is_null() { *f = 0; } }
    }
}
/// True when COM has been initialized on this process (OleGetClipboard and
/// friends fail with E_INVALIDARG on real Windows without CoInitializeEx).
pub(crate) fn com_is_initialized() -> bool { APT.load(Ordering::SeqCst) > 0 }
pub extern "win64" fn co_register_class_object(clsid: *const Guid, factory: *mut c_void, ctx: u32, flags: u32, cookie: *mut u32) -> i32 {
    if clsid.is_null() || factory.is_null() { return 0x8000_4003u32 as i32; }
    let g = unsafe { *clsid };
    let c = COOKIE.fetch_add(1, Ordering::SeqCst);
    registry().lock().unwrap().push(Reg { clsid: g, factory: factory as usize, cookie: c, ctx, flags });
    if !cookie.is_null() { unsafe { *cookie = c; } }
    0
}
pub extern "win64" fn co_revoke_class_object(cookie: u32) -> i32 {
    registry().lock().unwrap().retain(|r| r.cookie != cookie);
    0
}
/// Call IClassFactory::CreateInstance(factory, outer, riid, ppv) at vtable[3].
pub extern "win64" fn co_get_class_object(clsid: *const Guid, ctx: u32, _reserved: *mut c_void, riid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    if clsid.is_null() || ppv.is_null() { return 0x8000_4003u32 as i32; }
    let g = unsafe { *clsid };
    let reg = {
        let r = registry().lock().unwrap();
        r.iter().rev().find(|r| r.clsid == g && (ctx == 0x17 /* CLSCTX_ALL */ || ctx == 0 || (r.ctx & ctx) != 0)).cloned()
    };
    let Some(reg) = reg else {
        unsafe { *ppv = core::ptr::null_mut(); }
        return 0x8004_0154u32 as i32; // REGDB_E_CLASSNOTREG
    };
    let factory = reg.factory;
    // CoGetClassObject returns the class factory itself, QueryInterface'd to
    // the requested IID (usually IID_IClassFactory or IID_IUnknown).
    let vt = unsafe { *(factory as *const *const usize) };
    if vt.is_null() { return 0x8000_4003u32 as i32; }
    let qi: extern "win64" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*vt) };
    let want = if riid.is_null() { &IID_ICLASSFACTORY as *const Guid } else { riid };
    qi(factory as *mut c_void, want, ppv)
}
// ---- CLSID_ShellLink minimal object (IUnknown + IPersistFile + IShellLinkW) ----
const IID_IUNKNOWN: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_IPERSIST: Guid = Guid { d1: 0x0000_010c, d2: 0, d3: 0, d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_IPERSISTFILE: Guid = Guid { d1: 0x0000_010b, d2: 0, d3: 0, d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_ISHELLLINKW: Guid = Guid { d1: 0x0002_1401, d2: 0, d3: 0, d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_ISHELLLINK: Guid = Guid { d1: 0x0002_14ee, d2: 0, d3: 0, d4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46] };
#[repr(C)]
struct ShellLink { vtbl: *const usize, refs: AtomicU32 }
static SHELLLINK_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn shelllink_vt() -> *const usize {
    *SHELLLINK_VT.get_or_init(|| {
        // 3 IUnknown + 5 IPersist + 8 IPersistFile + 20 IShellLinkW (first 20 of 21)
        let mut v: Vec<usize> = vec![shelllink_qi as usize, shelllink_addref as usize, shelllink_release as usize];
        for _ in 0..5 { v.push(shelllink_ok as usize); }        // IPersist
        for _ in 0..8 { v.push(shelllink_ok as usize); }        // IPersistFile
        for _ in 0..21 { v.push(shelllink_ok as usize); }       // IShellLinkW
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn shelllink_ok(_this: *mut ShellLink) -> i32 { 0 }
extern "win64" fn shelllink_qi(this: *mut ShellLink, riid: *const Guid, out: *mut *mut c_void) -> i32 {
    if riid.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    let g = unsafe { *riid };
    let ok = g == IID_IUNKNOWN || g == IID_IPERSIST || g == IID_IPERSISTFILE || g == IID_ISHELLLINKW || g == IID_ISHELLLINK;
    if ok { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
    else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
extern "win64" fn shelllink_addref(this: *mut ShellLink) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn shelllink_release(this: *mut ShellLink) -> u32 {
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1 };
    if n == 0 { drop(unsafe { Box::from_raw(this) }); }
    n
}
fn shelllink_create_instance(riid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    let obj = Box::into_raw(Box::new(ShellLink { vtbl: shelllink_vt(), refs: AtomicU32::new(1) }));
    let hr = shelllink_qi(obj, riid, ppv);
    if hr < 0 { shelllink_release(obj); }
    hr
}
pub extern "win64" fn co_create_instance(clsid: *const Guid, outer: *mut c_void, ctx: u32, riid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    if clsid.is_null() || ppv.is_null() { return 0x8000_4003u32 as i32; }
    let g = unsafe { *clsid };
    // Built-in class?  (CLSID {00000000-0000-0000-0000-000000000001} -> named object)
    let reg = {
        let r = registry().lock().unwrap();
        r.iter().rev().find(|r| r.clsid == g).map(|r| r.factory)
    };
    // P4.3: registry-driven COM activation.  Look for
    // HKCR/HKCU/HKLM\Software\Classes\CLSID\{guid}\InprocServer32 (default
    // value = DLL path).  Load the DLL, call DllGetClassObject(clsid, riid,
    // &factory) and IClassFactory::CreateInstance(outer, riid, ppv).
    if reg.is_none() {
        if let Some(hr) = crate::com_registry_activate(&g, outer, riid, ppv) { return hr; }
    }
    let Some(factory) = reg else {
        // CLSID_FileOpenDialog / CLSID_FileSaveDialog (modern COM file dialogs).
        // P3.4 depth: CLSID_FileOperation {3ad05575-8857-4850-9277-11b85bdb8e09},
        // CLSID_TaskbarList {56fdf344-fd6d-11d0-958a-006097c9a090}.
        if g.d1 == 0x3ad0_5575 && g.d2 == 0x8857 && g.d3 == 0x4850 && g.d4 == [0x92,0x77,0x11,0xb8,0x5b,0xdb,0x8e,0x09] {
            let obj = crate::shell_extra::create_file_operation();
            let vt = unsafe { *(obj as *const *const usize) };
            let qi: extern "win64" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*vt) };
            let hr = qi(obj, riid, ppv);
            if hr < 0 { let rel: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*(vt.add(2))) }; rel(obj); }
            return hr;
        }
        if g.d1 == 0x56fd_f344 && g.d2 == 0xfd6d && g.d3 == 0x11d0 && g.d4 == [0x95,0x8a,0x00,0x60,0x97,0xc9,0xa0,0x90] {
            let obj = crate::shell_extra::create_taskbar_list();
            let vt = unsafe { *(obj as *const *const usize) };
            let qi: extern "win64" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*vt) };
            let hr = qi(obj, riid, ppv);
            if hr < 0 { let rel: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*(vt.add(2))) }; rel(obj); }
            return hr;
        }
        if let Some(obj) = crate::shell_modern::create_by_clsid(&g) {
            let vt = unsafe { *(obj as *const *const usize) };
            if vt.is_null() { return 0x8000_4005u32 as i32; }
            let qi: extern "win64" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*vt) };
            return qi(obj, riid, ppv);
        }
        // CLSID_ShellLink {00021401-0000-0000-c000-000000000046}: real
        // IShellLinkW + IPersistFile (.lnk read/write, MS-SHLLINK).
        if g.d1 == 0x0002_1401 && g.d2 == 0 && g.d3 == 0 && g.d4 == [0xc0, 0, 0, 0, 0, 0, 0, 0x46] {
            return crate::shell_modern::shelllink_real_create(riid as *const c_void, ppv);
        }
        // CLSID_WICImagingFactory {cacaf262-9370-4615-a13b-9f5539da4c0a}: the
        // WIC factory (windowscodecs.dll) — in-proc server on Windows.
        if g.d1 == 0xcaca_f262 && g.d2 == 0x9370 && g.d3 == 0x4615 && g.d4 == [0xa1,0x3b,0x9f,0x55,0x39,0xda,0x4c,0x0a] {
            let obj = crate::win32k::wic_factory() as *mut c_void;
            if obj.is_null() { return 0x8000_4005u32 as i32; }
            // obj is a WicObj; call its QueryInterface directly.
            let vt = unsafe { *(obj as *const *const usize) };
            let qi: extern "win64" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*vt) };
            return qi(obj, riid, ppv);
        }
        if g.d1 == 0 && g.d2 == 0 && g.d3 == 0 && g.d4[0..7] == [0, 0, 0, 0, 0, 0, 0] && g.d4[7] == 1 {
            // Built-in test object.
            let obj = Box::into_raw(Box::new(BuiltinObject { vtable: builtin_vtbl(), refs: AtomicU32::new(1), name: "windulator.builtin".into() }));
            let vt = unsafe { *((obj as *mut c_void) as *const *const usize) };
            let qi: extern "win64" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*vt) };
            let hr = qi(obj as *mut c_void, riid, ppv);
            // The initial reference is owned by the caller; release our temp ref.
            return hr;
        }
        unsafe { *ppv = core::ptr::null_mut(); }
        return 0x8004_0154u32 as i32;
    };
    // Builtin factory objects are also supported if registered.
    let _ = outer;
    let vt = unsafe { *(factory as *const *const usize) };
    if vt.is_null() { return 0x8000_4003u32 as i32; }
    let create: extern "win64" fn(*mut c_void, *mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { core::mem::transmute(*vt.add(3)) };
    create(factory as *mut c_void, outer, riid, ppv)
}

static TASK_ALLOCS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<usize>>> = std::sync::OnceLock::new();
fn task_allocs() -> &'static std::sync::Mutex<std::collections::HashSet<usize>> {
    TASK_ALLOCS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}
pub extern "win64" fn co_task_mem_alloc(cb: usize) -> *mut c_void {
    // Allocate through the CRT heap (same allocator the guest's own malloc/free
    // uses) so pointers handed out here can be freed by either side.
    let n = cb.max(1) + 16;
    let base = unsafe { crate::seh_bridge::crt_malloc(n) };
    if base.is_null() { return core::ptr::null_mut(); }
    unsafe {
        core::ptr::write_unaligned(base as *mut usize, n);
        core::ptr::write_bytes(base.add(16), 0, cb.max(1));
        let out = base.add(16) as *mut c_void;
        task_allocs().lock().unwrap().insert(out as usize);
        out
    }
}
pub extern "win64" fn co_task_mem_free(pv: *mut c_void) {
    if pv.is_null() { return; }
    // Only free pointers this allocator handed out; foreign pointers (e.g.
    // from a different allocator) are ignored rather than corrupting the heap.
    if !task_allocs().lock().unwrap().remove(&(pv as usize)) { return; }
    unsafe { crate::seh_bridge::crt_free((pv as *mut u8).sub(16)); }
}
pub extern "win64" fn co_task_mem_realloc(pv: *mut c_void, cb: usize) -> *mut c_void {
    let newp = co_task_mem_alloc(cb);
    if !pv.is_null() && !newp.is_null() {
        unsafe {
            let base = (pv as *mut u8).sub(16);
            let old = core::ptr::read_unaligned(base as *const usize);
            let n = old.saturating_sub(16).min(cb);
            core::ptr::copy_nonoverlapping(pv as *const u8, newp as *mut u8, n);
        }
        co_task_mem_free(pv);
    }
    newp
}

pub extern "win64" fn co_create_guid(out: *mut Guid) -> i32 {
    if out.is_null() { return 0x8000_4003u32 as i32; }
    let mut b = [0u8; 16];
    if windulator_sys::fs::File::open("/dev/urandom").and_then(|mut f| { use std::io::Read; f.read_exact(&mut b) }).is_err() {
        let t = windulator_sys::time::SystemTime::now().duration_since(windulator_sys::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        let p = windulator_sys::process::id() as u64;
        b[..8].copy_from_slice(&t.to_le_bytes());
        b[8..16].copy_from_slice(&p.to_le_bytes());
    }
    b[6] = (b[6] & 0x0f) | 0x40; // version 4
    b[8] = (b[8] & 0x3f) | 0x80; // variant
    unsafe { *out = Guid::from_bytes(&b); }
    0
}
pub extern "win64" fn co_clsid_from_string(s: *const u16, out: *mut Guid) -> i32 {
    if s.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let mut n = 0usize;
    unsafe { while *s.add(n) != 0 { n += 1; } }
    let text = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(s, n) });
    match Guid::parse(&text) {
        Some(g) => { unsafe { *out = g; } 0 }
        None => 0x8007_0057u32 as i32, // CO_E_CLASSSTRING
    }
}
pub extern "win64" fn co_string_from_guid2(guid: *const Guid, buf: *mut u16, len: i32) -> i32 {
    if guid.is_null() || buf.is_null() || len <= 0 { return 0; }
    let s = unsafe { (*guid).to_string_braced() };
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.len() + 1 > len as usize { return 0; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    (w.len() + 1) as i32
}
pub extern "win64" fn co_get_malloc(_reserved: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8000_4003u32 as i32; }
    // Return a minimal IMalloc-like object: vtable with AddRef/Release/Alloc.
    unsafe { *out = core::ptr::null_mut(); }
    0x8000_4005u32 as i32 // E_NOINTERFACE (no allocator object)
}
pub extern "win64" fn co_initialize_security(_a: *mut c_void, _b: u32, _c: *mut c_void, _d: u32, _e: *mut c_void, _f: u32, _g: *mut c_void, _h: *mut c_void, _i: *mut c_void) -> i32 { 0 }
pub extern "win64" fn co_free_unused_libraries() {}
#[no_mangle]
pub extern "win64" fn co_create_instance_ex(clsid: *const Guid, outer: *mut c_void, ctx: u32, server_info: *mut c_void, riid: *const Guid, ppv: *mut *mut c_void) -> i32 {
    let _ = server_info;
    co_create_instance(clsid, outer, ctx, riid, ppv)
}
pub extern "win64" fn co_release_unused_libraries() {}

pub extern "win64" fn ole_initialize(_reserved: *mut c_void) -> i32 {
    APT.fetch_add(1, Ordering::SeqCst);
    0 // S_OK
}
pub extern "win64" fn ole_uninitialize() { APT.fetch_sub(1, Ordering::SeqCst); }
pub extern "win64" fn ole_register_drag_drop(hwnd: *mut c_void, drop: *mut c_void) -> i32 { crate::shell_modern::register_drop_target(hwnd as u64, drop as u64) }
pub extern "win64" fn ole_revoke_drag_drop(hwnd: *mut c_void) -> i32 { crate::shell_modern::revoke_drop_target(hwnd as u64) }
pub extern "win64" fn ole_do_drag_drop(data: *mut c_void, drop: *mut c_void, effects: u32, out: *mut u32) -> i32 { crate::shell_modern::do_drag_drop_pub(data, drop, effects, out) }
/// ReleaseStgMedium(pmedium): free the union payload for HGLOBAL/TYMED_HGLOBAL.
pub extern "win64" fn ole_release_stg_medium(medium: *mut u8) -> i32 {
    if medium.is_null() { return 0; }
    // STGMEDIUM x64: tymed@0 (u32), union@8 (u64), pUnkForRelease@16.
    let ty = unsafe { *(medium as *const u32) };
    let h = unsafe { *(medium.add(8) as *const u64) };
    if h != 0 && (ty == 1 /* TYMED_HGLOBAL */ || ty == 2 /* TYMED_FILE */) {
        unsafe { crate::seh_bridge::crt_free(h as *mut u8); }
    }
    unsafe { *(medium.add(8) as *mut u64) = 0; }
    0
}

pub fn table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("OleInitialize", ole_initialize as usize),
        ("OleUninitialize", ole_uninitialize as usize),
        ("RegisterDragDrop", ole_register_drag_drop as usize),
        ("RevokeDragDrop", ole_revoke_drag_drop as usize),
        ("DoDragDrop", ole_do_drag_drop as usize),
        ("ReleaseStgMedium", ole_release_stg_medium as usize),
        ("CoInitialize", co_initialize as usize),
        ("CoInitializeEx", co_initialize_ex as usize),
        ("CoUninitialize", co_uninitialize as usize),
        ("CoRegisterClassObject", co_register_class_object as usize),
        ("CoRevokeClassObject", co_revoke_class_object as usize),
        ("CoGetClassObject", co_get_class_object as usize),
        ("CoCreateInstance", co_create_instance as usize),
        ("CoCreateInstanceEx", co_create_instance_ex as usize),
        ("CoTaskMemAlloc", co_task_mem_alloc as usize),
        ("CoTaskMemFree", co_task_mem_free as usize),
        ("CoTaskMemRealloc", co_task_mem_realloc as usize),
        ("CoCreateGuid", co_create_guid as usize),
        ("CLSIDFromString", co_clsid_from_string as usize),
        ("IIDFromString", co_clsid_from_string as usize),
        ("StringFromGUID2", co_string_from_guid2 as usize),
        ("CoInitializeSecurity", co_initialize_security as usize),
        ("CoFreeUnusedLibraries", co_free_unused_libraries as usize),
        ("CoReleaseUnusedLibraries", co_release_unused_libraries as usize),
        ("CoGetMalloc", co_get_malloc as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
