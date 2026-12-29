//! Minimal IShellFolder/IShellView implementation so shell-browsing apps
//! (matepath, file dialogs, explorer-like tools) can call
//! `SHGetDesktopFolder` -> `BindToObject`/`EnumObjects`/`GetDisplayNameOf` and
//! get a real COM vtable instead of an invalid pointer (0x8100).
//!
//! Objects are plain Box-allocated structs whose first word is a static
//! vtable pointer.  Every method follows the x64 COM `__stdcall` calling
//! convention (`extern "win64"` with explicit `this` as the first argument).
//! Directory enumeration is implemented over `windulator_sys` (no std paths).

#![allow(non_snake_case)]
use core::ffi::c_void;
use windulator_sys as sys;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000Eu32 as i32;
const E_FAIL: i32 = 0x8000_4005u32 as i32;

// GUIDs are compared as four little-endian u32 words of the in-memory layout:
//  {data1(le32), data2(le16)+data3(le16) packed as u32, data4[0..4](le32),
//   data4[4..8](le32)}.  For ...-C000-000000000046 the data4 bytes are
//  c0 00 00 00 00 00 00 46 -> words 0x000000C0 and 0x46000000.
// IID_IUnknown {00000000-0000-0000-C000-000000000046}
const IID_IUNKNOWN: [u32; 4] = [0x0000_0000, 0x0000_0000, 0x0000_00C0, 0x4600_0000];
// IID_IShellFolder {000214E6-0000-0000-C000-000000000046}
const IID_ISHELLFOLDER: [u32; 4] = [0x0002_14E6, 0x0000_0000, 0x0000_00C0, 0x4600_0000];

fn guid_of(p: *const c_void) -> [u32; 4] {
    if p.is_null() { return [0; 4]; }
    let w = unsafe { core::slice::from_raw_parts(p as *const u32, 4) };
    [w[0], w[1], w[2], w[3]]
}

/// Directory entry exposed by EnumObjects.
#[derive(Clone)]
pub struct ShellEntry { pub name: String, pub is_dir: bool, pub size: u64 }

#[repr(C)]
pub struct ShellFolder {
    vtbl: *const usize,
    refs: std::sync::atomic::AtomicU32,
    /// Windows path (e.g. "C:\\Users\\user") or "" for the desktop root.
    path: String,
    /// True for the desktop root (enumerates drive letters).
    desktop: bool,
}
#[repr(C)]
pub struct ShellEnumerator {
    vtbl: *const usize,
    refs: std::sync::atomic::AtomicU32,
    entries: Vec<ShellEntry>,
    pos: usize,
}
#[repr(C)]
pub struct ShellEnumIdList { ptr: *const c_void }

unsafe impl Send for ShellFolder {}
unsafe impl Sync for ShellFolder {}
unsafe impl Send for ShellEnumerator {}
unsafe impl Sync for ShellEnumerator {}

// ---- IUnknown (slots 0..2) -------------------------------------------------

pub extern "win64" fn sf_query_interface(this: *mut ShellFolder, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] QueryInterface"); }
    if out.is_null() { return E_INVALIDARG; }
    if this.is_null() { unsafe { *out = core::ptr::null_mut(); } return E_NOINTERFACE; }
    let g = guid_of(riid);
    if g == IID_IUNKNOWN || g == IID_ISHELLFOLDER {
        unsafe { *out = this as *mut c_void; }
        sf_add_ref(this);
        return S_OK;
    }
    unsafe { *out = core::ptr::null_mut(); }
    E_NOINTERFACE
}
pub extern "win64" fn sf_add_ref(this: *mut ShellFolder) -> u32 {
    if this.is_null() { return 0; }
    unsafe { (*this).refs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 }
}
pub extern "win64" fn sf_release(this: *mut ShellFolder) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) };
    if n == 1 {
        unsafe { drop(Box::from_raw(this)); }
        0
    } else { n - 1 }
}

// ---- IShellFolder (slots 3..) ----------------------------------------------

/// Convert a Windows path to a list of (name, is_dir, size) entries.
fn list_dir(path: &str, desktop: bool) -> Vec<ShellEntry> {
    let mut out = Vec::new();
    if desktop {
        // Desktop root: the usual drive + special folders.
        for d in ["C:\\", "C:\\Users", "C:\\Users\\user", "C:\\Users\\user\\Documents", "C:\\Users\\user\\Desktop", "C:\\Windows", "D:\\"] {
            out.push(ShellEntry { name: d.to_string(), is_dir: true, size: 0 });
        }
        return out;
    }
    let hp = win_path(path);
    if let Some(rd) = sys::fs_read_dir(&hp) {
        for (name, is_dir, size) in rd {
            out.push(ShellEntry { name, is_dir, size });
        }
    }
    out
}
fn win_path(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        s = s[2..].to_string();
        if s.is_empty() { s = "/".into(); }
        if !s.starts_with('/') { s.insert(0, '/'); }
    }
    match sys::fs_canonicalize(&s) { Some(c) => c, None => s }
}
/// Parse a PIDL for the desktop folder: our PIDLs are UTF-16 strings in the
/// od:) format, either a single path or (name1, name2, ...) parts; we accept
/// the plain path form we emit from `GetDisplayNameOf` and the "(...)" list.
fn pidl_to_string(pidl: *const c_void) -> String {
    if pidl.is_null() { return String::new(); }
    let mut n = 0usize;
    unsafe { while n < 1024 && *(pidl as *const u16).add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(pidl as *const u16, n) })
}

/// IShellFolder::ParseDisplayName(this, hwnd, pbc, pszDisplayName, pchEaten, ppidl, pdwAttributes)
pub extern "win64" fn sf_parse_display_name(this: *mut ShellFolder, _hwnd: u64, _pbc: *mut c_void, name: *const u16, eaten: *mut u32, pidl: *mut *mut c_void, _attr: *mut u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] ParseDisplayName"); }
    if this.is_null() || name.is_null() || pidl.is_null() { return E_INVALIDARG; }
    let s = wstr(name);
    let base = unsafe { (*this).path.clone() };
    let full = if s.is_empty() { base } else if base.is_empty() { s.clone() } else { format!("{}\\{}", base.trim_end_matches('\\'), s) };
    let w: Vec<u16> = full.encode_utf16().chain(Some(0)).collect();
    let p = unsafe { sys::libc::malloc(w.len() * 2) } as *mut u16;
    if p.is_null() { return E_OUTOFMEMORY; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); *pidl = p as *mut c_void; }
    if !eaten.is_null() { unsafe { *eaten = s.encode_utf16().count() as u32; } }
    S_OK
}

/// IShellFolder::EnumObjects(this, hwnd, flags, ppEnum) — returns an
/// IEnumIDList whose Next yields PIDLs (UTF-16 strings) of each entry.
pub extern "win64" fn sf_enum_objects(this: *mut ShellFolder, _hwnd: u64, _flags: u32, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] EnumObjects"); }
    if this.is_null() || out.is_null() { return E_INVALIDARG; }
    let (path, desktop) = unsafe { ((*this).path.clone(), (*this).desktop) };
    let entries = list_dir(&path, desktop);
    let obj = Box::new(ShellEnumerator { vtbl: enum_vtbl(), refs: std::sync::atomic::AtomicU32::new(1), entries, pos: 0 });
    unsafe { *out = Box::into_raw(obj) as *mut c_void; }
    S_OK
}

/// IShellFolder::BindToObject(this, pidl, pbc, riid, ppv)
pub extern "win64" fn sf_bind_to_object(this: *mut ShellFolder, pidl: *const c_void, _pbc: *mut c_void, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] BindToObject"); }
    if out.is_null() { return E_INVALIDARG; }
    let g = guid_of(riid);
    if g != IID_IUNKNOWN && g != IID_ISHELLFOLDER { unsafe { *out = core::ptr::null_mut(); } return E_NOINTERFACE; }
    let base = if this.is_null() { String::new() } else { unsafe { (*this).path.clone() } };
    let part = pidl_to_string(pidl);
    let path = if base.is_empty() { part } else if part.is_empty() { base } else { format!("{}\\{}", base.trim_end_matches('\\'), part.trim_start_matches('\\')) };
    let obj = Box::new(ShellFolder { vtbl: shell_folder_vtbl(), refs: std::sync::atomic::AtomicU32::new(1), path, desktop: false });
    unsafe { *out = Box::into_raw(obj) as *mut c_void; }
    S_OK
}

/// IShellFolder::BindToStorage -> not implemented.
pub extern "win64" fn sf_bind_to_storage(_this: *mut ShellFolder, _pidl: *const c_void, _pbc: *mut c_void, _riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] BindToStorage"); }
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    E_NOTIMPL
}

/// IShellFolder::CompareIDs(this, lparam, pidl1, pidl2)
pub extern "win64" fn sf_compare_ids(_this: *mut ShellFolder, _lparam: u64, a: *const c_void, b: *const c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] CompareIDs"); }
    let x = pidl_to_string(a); let y = pidl_to_string(b);
    if x.eq_ignore_ascii_case(&y) { S_OK } else { 1 }
}

/// IShellFolder::CreateViewObject -> not implemented (no views).
pub extern "win64" fn sf_create_view_object(_this: *mut ShellFolder, _hwnd: u64, _riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] CreateViewObject"); }
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    E_NOTIMPL
}

/// IShellFolder::GetAttributesOf(this, cidl, apidl, rgfInOut)
pub extern "win64" fn sf_get_attributes_of(this: *mut ShellFolder, cidl: u32, apidl: *const *const c_void, rgf: *mut u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] GetAttributesOf cidl={}", cidl); }
    if rgf.is_null() { return E_INVALIDARG; }
    let want = unsafe { *rgf };
    let base = if this.is_null() { String::new() } else { unsafe { (*this).path.clone() } };
    // Attributes of the first item (matepath asks one PIDL at a time).
    let mut attr: u32 = 0;
    if cidl > 0 && !apidl.is_null() {
        let part = pidl_to_string(unsafe { *apidl });
        let full = if base.is_empty() { part } else if part.is_empty() { base } else { format!("{}/{}", base.trim_end_matches('/'), part.trim_start_matches('/')) };
        // SFGAO_FILESYSTEM is always true; FOLDER/HASSUBFOLDER/BROWSABLE for dirs.
        attr |= 0x4000_0000; // SFGAO_FILESYSTEM
        match sys::stat(&win_path(&full)) {
            Some(m) if m.is_dir() => {
                attr |= 0x2000_0000; // SFGAO_FOLDER
                attr |= 0x8000_0000; // SFGAO_HASSUBFOLDER
                attr |= 0x0800_0000; // SFGAO_BROWSABLE
                attr |= 0x1000_0000; // SFGAO_FILESYSANCESTOR
            }
            Some(_) => {}
            None => { attr = 0; }
        }
    }
    unsafe { *rgf = want & attr; }
    S_OK
}

/// IShellFolder::GetUIObjectOf -> not implemented.
pub extern "win64" fn sf_get_ui_object_of(_this: *mut ShellFolder, _hwnd: u64, _cidl: u32, _apidl: *const *const c_void, _riid: *const c_void, _res: *mut u32, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] GetUIObjectOf"); }
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    E_NOTIMPL
}

/// IShellFolder::GetDisplayNameOf(this, pidl, flags, out) -> STRRET (strret
/// is a 272-byte union: uType@0, pOleStr@8 for STRRET_WSTR / cStr@4).
pub extern "win64" fn sf_get_display_name_of(this: *mut ShellFolder, pidl: *const c_void, _flags: u32, out: *mut u8) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] GetDisplayNameOf"); }
    if this.is_null() || out.is_null() { return E_INVALIDARG; }
    let base = unsafe { (*this).path.clone() };
    let part = pidl_to_string(pidl);
    let name = if part.is_empty() { base.clone() } else { part.rsplit(['\\', '/']).next().unwrap_or(&part).to_string() };
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let p = unsafe { sys::libc::malloc(w.len() * 2) } as *mut u16;
    if p.is_null() { return E_OUTOFMEMORY; }
    unsafe {
        core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        // STRRET: uType = STRRET_WSTR (0), pOleStr at offset 8.
        core::ptr::write_bytes(out, 0, 272);
        *(out as *mut u32) = 0;
        *(out.add(8) as *mut *mut u16) = p;
    }
    S_OK
}

/// IShellFolder::SetNameOf -> not implemented.
pub extern "win64" fn sf_set_name_of(_this: *mut ShellFolder, _hwnd: u64, _pidl: *const c_void, _name: *const u16, _flags: u32, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] SetNameOf"); }
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    E_NOTIMPL
}

// ---- IEnumIDList -----------------------------------------------------------

pub extern "win64" fn enum_query_interface(this: *mut ShellEnumerator, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    // IID_IEnumIDList {000214F2-0000-0000-C000-000000000046}
    const IID_IENUMIDLIST: [u32; 4] = [0x0002_14F2, 0, 0x0000_00C0, 0x4600_0000];
    if out.is_null() { return E_INVALIDARG; }
    let g = guid_of(riid);
    if g == IID_IUNKNOWN || g == IID_IENUMIDLIST {
        unsafe { *out = this as *mut c_void; }
        enum_add_ref(this);
        S_OK
    } else { unsafe { *out = core::ptr::null_mut(); } E_NOINTERFACE }
}
pub extern "win64" fn enum_add_ref(this: *mut ShellEnumerator) -> u32 {
    if this.is_null() { return 0; }
    unsafe { (*this).refs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 }
}
pub extern "win64" fn enum_release(this: *mut ShellEnumerator) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) };
    if n == 1 { unsafe { drop(Box::from_raw(this)); } 0 } else { n - 1 }
}
pub extern "win64" fn enum_next(this: *mut ShellEnumerator, celt: u32, out: *mut *mut c_void, fetched: *mut u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] EnumNext"); }
    if this.is_null() { return E_INVALIDARG; }
    let e = unsafe { &mut *this };
    let mut n = 0u32;
    for i in 0..celt {
        if e.pos >= e.entries.len() { break; }
        let entry = &e.entries[e.pos];
        let w: Vec<u16> = entry.name.encode_utf16().chain(Some(0)).collect();
        let p = unsafe { sys::libc::malloc(w.len() * 2) } as *mut u16;
        if p.is_null() { break; }
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); *out.add(i as usize) = p as *mut c_void; }
        e.pos += 1; n += 1;
    }
    if !fetched.is_null() { unsafe { *fetched = n; } }
    if n == celt { S_OK } else { S_FALSE }
}
pub extern "win64" fn enum_skip(this: *mut ShellEnumerator, celt: u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] EnumSkip"); }
    if this.is_null() { return E_INVALIDARG; }
    let e = unsafe { &mut *this };
    e.pos = (e.pos + celt as usize).min(e.entries.len());
    S_OK
}
pub extern "win64" fn enum_reset(this: *mut ShellEnumerator) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] EnumReset"); }
    if this.is_null() { return E_INVALIDARG; }
    unsafe { (*this).pos = 0; }
    S_OK
}
pub extern "win64" fn enum_clone(this: *mut ShellEnumerator, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() { eprintln!("[shell] EnumClone"); }
    if this.is_null() || out.is_null() { return E_INVALIDARG; }
    let e = unsafe { &*this };
    let c = Box::new(ShellEnumerator { vtbl: enum_vtbl(), refs: std::sync::atomic::AtomicU32::new(1), entries: e.entries.clone(), pos: e.pos });
    unsafe { *out = Box::into_raw(c) as *mut c_void; }
    S_OK
}

static SHELL_FOLDER_VTBL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
static ENUM_VTBL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Vtable slot array stored in a Box so the addresses stay valid; built once.
fn shell_folder_vtbl() -> *const usize {
    let p = SHELL_FOLDER_VTBL.get_or_init(|| {
        let mut a: Vec<usize> = vec![0; 16];
        a[0] = sf_query_interface as usize;
        a[1] = sf_add_ref as usize;
        a[2] = sf_release as usize;
        a[3] = sf_parse_display_name as usize;
        a[4] = sf_enum_objects as usize;
        a[5] = sf_bind_to_object as usize;
        a[6] = sf_bind_to_storage as usize;
        a[7] = sf_compare_ids as usize;
        a[8] = sf_create_view_object as usize;
        a[9] = sf_get_attributes_of as usize;
        a[10] = sf_get_ui_object_of as usize;
        a[11] = sf_get_display_name_of as usize;
        a[12] = sf_set_name_of as usize;
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    });
    *p as *const usize
}
fn enum_vtbl() -> *const usize {
    let p = ENUM_VTBL.get_or_init(|| {
        let mut a: Vec<usize> = vec![0; 8];
        a[0] = enum_query_interface as usize;
        a[1] = enum_add_ref as usize;
        a[2] = enum_release as usize;
        a[3] = enum_next as usize;
        a[4] = enum_skip as usize;
        a[5] = enum_reset as usize;
        a[6] = enum_clone as usize;
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    });
    *p as *const usize
}

fn wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    unsafe { while n < 4096 && *p.add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}

/// SHGetDesktopFolder(out): returns a real IShellFolder COM object.
#[no_mangle]
pub extern "win64" fn shell_get_desktop_folder(out: *mut *mut c_void) -> i32 {
    if out.is_null() { return E_INVALIDARG; }
    let vt = shell_folder_vtbl();
    if std::env::var_os("WINDULATOR_TRACE_SHELL").is_some() {
        unsafe { eprintln!("[shell] desktop vtbl={:p} slots={:x?}", vt, core::slice::from_raw_parts(vt, 4)); }
    }
    let obj = Box::new(ShellFolder { vtbl: vt, refs: std::sync::atomic::AtomicU32::new(1), path: String::new(), desktop: true });
    unsafe { *out = Box::into_raw(obj) as *mut c_void; }
    S_OK
}
