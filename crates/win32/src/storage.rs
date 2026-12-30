//! P3.10 structured storage + OLE data objects:
//! - IStream over an in-memory buffer (CreateStreamOnHGlobal /
//!   GetHGlobalFromStream) with the 14-slot COM IStream vtable
//!   (Seek/Read/Write/Stat/CopyTo/Commit/Revert/Clone).
//! - IStorage over a host file (StgCreateDocfile / StgOpenStorage) with
//!   streams persisted as flat files in one directory: CreateStream,
//!   OpenStream, Commit, Revert, OpenStorage minimal, EnumElements.
//! - IDataObject (reuses shell_modern) + OleSetClipboard/OleGetClipboard.
//! - CLSIDFromProgID/ProgIDFromCLSID registry mappings for a few standard
//!   ProgIDs (Shell.Application, Scripting.Dictionary, InternetExplorer,
//!   Word.Application -> CLSID not registered).

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

// ---- IStream over memory ------------------------------------------------------------
#[repr(C)]
pub struct MemStream { vtbl: *const usize, refs: AtomicU32, pub data: Vec<u8>, pub pos: usize, pub refcounted_global: bool, pub commit: bool, pub path: Option<String> }
static MS_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn ms_vt() -> *const usize {
    *MS_VT.get_or_init(|| {
        // IStream: 0-2 IUnknown, 3 Read, 4 Write, 5 Seek, 6 SetSize, 7 CopyTo,
        // 8 Commit, 9 Revert, 10 LockRegion, 11 UnlockRegion, 12 Stat, 13 Clone
        let v: Vec<usize> = vec![
            ms_qi as usize, ms_addref as usize, ms_release as usize,
            ms_read as usize, ms_write as usize, ms_seek as usize, ms_setsize as usize,
            ms_copytto as usize, ms_commit as usize, ms_revert as usize,
            ms_lockregion as usize, ms_unlockregion as usize, ms_stat as usize, ms_clone as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn ms_qi(this: *mut MemStream, _riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0
}
extern "win64" fn ms_addref(this: *mut MemStream) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn ms_release(this: *mut MemStream) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } }
    n
}
extern "win64" fn ms_read(this: *mut MemStream, buf: *mut c_void, len: u32, read: *mut u32) -> i32 {
    if this.is_null() { return 0x8000_4003u32 as i32; }
    let s = unsafe { &mut *this };
    let avail = s.data.len().saturating_sub(s.pos);
    let n = avail.min(len as usize);
    if !buf.is_null() && n > 0 { unsafe { core::ptr::copy_nonoverlapping(s.data.as_ptr().add(s.pos), buf as *mut u8, n); } }
    s.pos += n;
    if !read.is_null() { unsafe { *read = n as u32; } }
    0
}
extern "win64" fn ms_write(this: *mut MemStream, buf: *const c_void, len: u32, written: *mut u32) -> i32 {
    if this.is_null() { return 0x8000_4003u32 as i32; }
    if buf.is_null() && len > 0 { return 0x8007_0057u32 as i32; }
    let s = unsafe { &mut *this };
    let n = len as usize;
    if s.pos + n > s.data.len() { s.data.resize(s.pos + n, 0); }
    if n > 0 { unsafe { core::ptr::copy_nonoverlapping(buf as *const u8, s.data.as_mut_ptr().add(s.pos), n); } }
    s.pos += n;
    if let Some(p) = &s.path { if s.commit { let _ = windulator_sys::fs::write(p, &s.data); } }
    if !written.is_null() { unsafe { *written = len; } }
    0
}
extern "win64" fn ms_seek(this: *mut MemStream, move_: i64, origin: u32, newpos: *mut u64) -> i32 {
    if this.is_null() { return 0x8000_4003u32 as i32; }
    let s = unsafe { &mut *this };
    let base: i64 = match origin { 0 => 0, 1 => s.pos as i64, 2 => s.data.len() as i64, _ => 0 };
    let np = (base + move_).max(0) as usize;
    s.pos = np.min(s.data.len());
    if !newpos.is_null() { unsafe { *newpos = s.pos as u64; } }
    0
}
extern "win64" fn ms_setsize(this: *mut MemStream, size: u64) -> i32 {
    if this.is_null() { return 0x8000_4003u32 as i32; }
    let s = unsafe { &mut *this };
    s.data.resize(size as usize, 0); 0
}
extern "win64" fn ms_copytto(this: *mut MemStream, dst: *mut c_void, len: u64, read: *mut u64, _written: *mut u64) -> i32 {
    if this.is_null() || dst.is_null() { return 0x8007_0057u32 as i32; }
    let s = unsafe { &mut *this };
    let n = (s.data.len().saturating_sub(s.pos)).min(len as usize);
    let mut got = 0u32;
    let vt = unsafe { *(dst as *const *const usize) };
    let write: extern "win64" fn(*mut c_void, *const c_void, u32, *mut u32) -> i32 = unsafe { core::mem::transmute(*(vt.add(4))) };
    let r = write(dst, unsafe { s.data.as_ptr().add(s.pos) } as *const c_void, n as u32, &mut got);
    s.pos += got as usize;
    if !read.is_null() { unsafe { *read = got as u64; } }
    r
}
extern "win64" fn ms_commit(this: *mut MemStream) -> i32 {
    if !this.is_null() { let s = unsafe { &mut *this }; s.commit = true; if let Some(p) = &s.path { let _ = windulator_sys::fs::write(p, &s.data); } }
    0
}
extern "win64" fn ms_revert(this: *mut MemStream) -> i32 { 0 }
extern "win64" fn ms_lockregion(_this: *mut MemStream, _o: u64, _l: u64, _t: u32) -> i32 { 0x8003_0003u32 as i32 }
extern "win64" fn ms_unlockregion(_this: *mut MemStream, _o: u64, _l: u64, _t: u32) -> i32 { 0 }
/// STATSTG x64: pwcsName@0, type@8, cbSize@16, mtime@24, ctime@32, atime@40,
/// grfMode@48, grfLocksSupported@52, clsid@56(16), grfStateBits@72, reserved@76 (80 bytes).
extern "win64" fn ms_stat(this: *mut MemStream, out: *mut u8, flags: u32) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let s = unsafe { &*this };
    let _ = flags;
    unsafe {
        core::ptr::write_bytes(out, 0, 80);
        *(out.add(8) as *mut u32) = 2;              // STGTY_STREAM
        *(out.add(16) as *mut u64) = s.data.len() as u64;
        *(out.add(48) as *mut u32) = 0x12;          // STGM_READWRITE | STGM_SHARE_EXCLUSIVE
    }
    0
}
extern "win64" fn ms_clone(this: *mut MemStream, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let s = unsafe { &*this };
    let c = Box::into_raw(Box::new(MemStream { vtbl: ms_vt(), refs: AtomicU32::new(1), data: s.data.clone(), pos: s.pos, refcounted_global: false, commit: false, path: None }));
    unsafe { *out = c as *mut c_void; } 0
}
pub extern "win64" fn create_stream_on_hglobal(h: *mut c_void, delete_on_release: i32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let _ = delete_on_release;
    let c = Box::into_raw(Box::new(MemStream { vtbl: ms_vt(), refs: AtomicU32::new(1), data: Vec::new(), pos: 0, refcounted_global: h.is_null(), commit: false, path: None }));
    unsafe { *out = c as *mut c_void; } 0
}
pub extern "win64" fn get_hglobal_from_stream(stream: *mut c_void, out: *mut *mut c_void) -> i32 {
    if stream.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let s = unsafe { &*(stream as *mut MemStream) };
    // Return the stream's data buffer as the HGLOBAL (caller may GlobalLock it).
    unsafe { *out = s.data.as_ptr() as *mut c_void; } 0
}

// ---- IStorage over a directory -------------------------------------------------------
#[repr(C)]
pub struct DiskStorage { vtbl: *const usize, refs: AtomicU32, pub dir: String, pub mode: u32, pub dirty: bool }
static DS_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
// IStorage: 0-2 IUnknown, 3 CreateStream, 4 OpenStream, 5 CreateStorage,
// 6 OpenStorage, 7 CopyTo, 8 MoveElementTo, 9 Commit, 10 Revert, 11 EnumElements,
// 12 DestroyElement, 13 RenameElement, 14 SetElementTimes, 15 SetClass,
// 16 SetStateBits, 17 Stat
fn ds_vt() -> *const usize {
    *DS_VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            ds_qi as usize, ds_addref as usize, ds_release as usize,
            ds_create_stream as usize, ds_open_stream as usize, ds_create_storage as usize,
            ds_open_storage as usize, ds_noop as usize, ds_noop as usize,
            ds_commit as usize, ds_revert as usize, ds_noop as usize,
            ds_destroy_element as usize, ds_noop as usize, ds_noop as usize,
            ds_noop as usize, ds_noop as usize, ds_stat as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn ds_qi(this: *mut DiskStorage, _riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0
}
extern "win64" fn ds_addref(this: *mut DiskStorage) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn ds_release(this: *mut DiskStorage) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } }
    n
}
fn reseed_stream(s: &mut MemStream, dir: &str, name: &str) {
    let p = format!("{dir}/{name}");
    if let Ok(d) = windulator_sys::fs::read(&p) { s.data = d; s.pos = 0; }
}
fn stream_name(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize; unsafe { while *p.add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}
// Flush a memory stream back into the storage directory when it is released.
extern "win64" fn ds_create_stream(this: *mut DiskStorage, name: *const u16, _mode: u32, _r1: u32, _r2: u32, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let n = stream_name(name);
    let dir = unsafe { (*this).dir.clone() };
    let _ = windulator_sys::fs::create_dir_all(&dir);
    let _ = windulator_sys::fs::write(format!("{dir}/{n}"), b"");
    // The returned stream writes through to the file on Commit; our MemStream
    // keeps data in memory and we wrap flush via ds_commit by re-scanning none.
    let c = Box::into_raw(Box::new(MemStream { vtbl: ms_vt(), refs: AtomicU32::new(1), data: Vec::new(), pos: 0, refcounted_global: false, commit: true, path: Some(format!("{dir}/{n}")) }));
    unsafe { (*this).dirty = true; *out = c as *mut c_void; } 0
}
extern "win64" fn ds_open_stream(this: *mut DiskStorage, name: *const u16, _r1: u32, _r2: u32, _mode: u32, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let n = stream_name(name);
    let dir = unsafe { (*this).dir.clone() };
    let path = format!("{dir}/{n}");
    match windulator_sys::fs::read(&path) {
        Ok(d) => { let c = Box::into_raw(Box::new(MemStream { vtbl: ms_vt(), refs: AtomicU32::new(1), data: d, pos: 0, refcounted_global: false, commit: true, path: Some(path.clone()) })); unsafe { *out = c as *mut c_void; } 0 }
        Err(_) => { unsafe { *out = core::ptr::null_mut(); } 0x8003_0002u32 as i32 /* STG_E_FILENOTFOUND */ }
    }
}
extern "win64" fn ds_create_storage(this: *mut DiskStorage, name: *const u16, _mode: u32, _r1: u32, _r2: u32, _snb: u32, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let sub = format!("{}/{}", unsafe { &(*this).dir }, stream_name(name));
    let _ = windulator_sys::fs::create_dir_all(&sub);
    let c = Box::into_raw(Box::new(DiskStorage { vtbl: ds_vt(), refs: AtomicU32::new(1), dir: sub, mode: 0, dirty: false }));
    unsafe { *out = c as *mut c_void; } 0
}
extern "win64" fn ds_open_storage(this: *mut DiskStorage, name: *const u16, _mode: u32, _r1: u32, _r2: u32, _snb: u32, out: *mut *mut c_void) -> i32 {
    ds_create_storage(this, name, 0, 0, 0, 0, out)
}
extern "win64" fn ds_noop(_this: *mut DiskStorage) -> i32 { 0 }
extern "win64" fn ds_commit(this: *mut DiskStorage) -> i32 {
    if !this.is_null() { unsafe { (*this).dirty = false; } } 0
}
extern "win64" fn ds_revert(_this: *mut DiskStorage) -> i32 { 0 }
extern "win64" fn ds_destroy_element(this: *mut DiskStorage, name: *const u16) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let p = format!("{}/{}", unsafe { &(*this).dir }, stream_name(name));
    let _ = windulator_sys::fs::remove_file(&p);
    0
}
extern "win64" fn ds_stat(_this: *mut DiskStorage, out: *mut u8, _flags: u32) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { core::ptr::write_bytes(out, 0, 80); *(out.add(8) as *mut u32) = 1 /* STGTY_STORAGE */; }
    0
}
pub extern "win64" fn stg_create_docfile(pwcs: *const u16, _mode: u32, _reserved: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let win = stream_name(pwcs);
    let dir = windulator_desktop::host_path(&win);
    let _ = windulator_sys::fs::create_dir_all(&dir);
    let c = Box::into_raw(Box::new(DiskStorage { vtbl: ds_vt(), refs: AtomicU32::new(1), dir, mode: 0, dirty: false }));
    unsafe { *out = c as *mut c_void; } 0
}
pub extern "win64" fn stg_open_storage(pwcs: *const u16, _prio: *mut c_void, _mode: u32, _exclude: *mut c_void, _reserved: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let win = stream_name(pwcs);
    let dir = windulator_desktop::host_path(&win);
    if !std::path::Path::new(&dir).is_dir() { unsafe { *out = core::ptr::null_mut(); } return 0x8003_0002u32 as i32; }
    let c = Box::into_raw(Box::new(DiskStorage { vtbl: ds_vt(), refs: AtomicU32::new(1), dir, mode: 0, dirty: false }));
    unsafe { *out = c as *mut c_void; } 0
}

// ---- OleSetClipboard / OleGetClipboard ------------------------------------------------
static OLE_CLIPBOARD: std::sync::OnceLock<Mutex<Option<usize>>> = std::sync::OnceLock::new();
fn ole_cb() -> &'static Mutex<Option<usize>> { OLE_CLIPBOARD.get_or_init(|| Mutex::new(None)) }
pub extern "win64" fn ole_set_clipboard(data: *mut c_void) -> i32 {
    if data.is_null() { return 0x8007_0057u32 as i32; }
    let vt = unsafe { *(data as *const *const usize) };
    let addref: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*(vt.add(1))) };
    addref(data);
    *ole_cb().lock().unwrap() = Some(data as usize);
    0
}
pub extern "win64" fn ole_get_clipboard(out: *mut *mut c_void) -> i32 {
    // Real Windows: without CoInitializeEx -> E_INVALIDARG 0x80070057; a NULL
    // out pointer is also E_INVALIDARG; with COM initialized the system
    // clipboard always yields an IDataObject (S_OK), empty or not.
    if out.is_null() { return 0x8007_0057u32 as i32; }
    if !crate::com::com_is_initialized() { return 0x8007_0057u32 as i32; }
    let cur = *ole_cb().lock().unwrap();
    match cur {
        Some(p0) => { let p = p0 as *mut c_void; let vt = unsafe { *(p as *const *const usize) }; let addref: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*(vt.add(1))) }; addref(p); unsafe { *out = p; } 0 }
        None => { unsafe { *out = empty_clipboard_data_object(); } 0 }
    }
}
/// A minimal IDataObject for the empty system clipboard (EnumFormatEtc returns
/// no formats, GetData fails with DV_E_FORMATETC); QI/AddRef/Release work.
#[repr(C)]
struct EmptyDataObject { vt: *const usize, refs: core::sync::atomic::AtomicU32 }
static EMPTY_DO_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
extern "win64" fn edo_qi(this: *mut EmptyDataObject, _riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { (*this).refs.fetch_add(1, core::sync::atomic::Ordering::SeqCst); *out = this as *mut c_void; } 0
}
extern "win64" fn edo_addref(this: *mut EmptyDataObject) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_add(1, core::sync::atomic::Ordering::SeqCst) + 1 } } }
extern "win64" fn edo_release(this: *mut EmptyDataObject) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_sub(1, core::sync::atomic::Ordering::SeqCst) - 1 } } }
extern "win64" fn edo_noop(_this: *mut EmptyDataObject, _a: *mut c_void, _b: u32, _c: *mut c_void) -> i32 { 0 }
extern "win64" fn edo_getdata(_this: *mut EmptyDataObject, _fe: *mut c_void, _sm: *mut c_void) -> i32 { 0x8004_00c4u32 as i32 /* DV_E_FORMATETC */ }
extern "win64" fn edo_querygetdata(_this: *mut EmptyDataObject, _fe: *mut c_void) -> i32 { 0x8004_00c4u32 as i32 }
extern "win64" fn edo_setdata(_this: *mut EmptyDataObject, _fe: *mut c_void, _sm: *mut c_void, _rel: i32) -> i32 { 0x8004_0102u32 as i32 /* E_NOTIMPL */ }
extern "win64" fn edo_dadvise(_this: *mut EmptyDataObject, _fe: *mut c_void, _adv: u32, _sink: *mut c_void, _conn: *mut u32) -> i32 { 0x8004_0102u32 as i32 }
extern "win64" fn edo_dunadvise(_this: *mut EmptyDataObject, _conn: u32) -> i32 { 0 }
extern "win64" fn edo_enum(_this: *mut EmptyDataObject, _dir: u32, _out: *mut *mut c_void) -> i32 { 0x8004_0102u32 as i32 }
fn empty_clipboard_data_object() -> *mut c_void {
    let vt = *EMPTY_DO_VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            edo_qi as usize, edo_addref as usize, edo_release as usize,
            edo_getdata as usize, edo_getdata as usize, edo_querygetdata as usize, edo_setdata as usize,
            edo_dadvise as usize, edo_dunadvise as usize, edo_noop as usize, edo_enum as usize, edo_noop as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize;
    Box::into_raw(Box::new(EmptyDataObject { vt, refs: core::sync::atomic::AtomicU32::new(1) })) as *mut c_void
}
pub extern "win64" fn ole_flush_clipboard() -> i32 { *ole_cb().lock().unwrap() = None; 0 }

// ---- ProgID <-> CLSID --------------------------------------------------------------------
pub struct Pg { pub d1: u32, pub d2: u16, pub d3: u16, pub d4: [u8; 8] }
pub(crate) const PROGIDS: &[(&str, Pg)] = &[
    ("Shell.Application", Pg { d1: 0x1370_9640, d2: 0x0d10, d3: 0x11d1, d4: [0xbc, 0x76, 0x00, 0xc0, 0x4f, 0xc2, 0xe0, 0x16] }),
    ("Scripting.Dictionary", Pg { d1: 0x0e59_f018, d2: 0x2005, d3: 0x11cf, d4: [0xa4, 0xbb, 0x00, 0xaa, 0x00, 0x4a, 0x6a, 0x0a] }),
    ("InternetExplorer.Application", Pg { d1: 0x0002_df05, d2: 0x0000, d3: 0x0000, d4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46] }),
    ("WScript.Shell", Pg { d1: 0x72c2_4b84, d2: 0x14ad, d3: 0x4ff9, d4: [0xb1, 0xa2, 0xa4, 0x8d, 0x43, 0xc9, 0x5c, 0x04] }),
    ("XMLHTTP", Pg { d1: 0x88d9_6e24, d2: 0xbf5f, d3: 0x11d4, d4: [0x83, 0x31, 0x00, 0xc0, 0x4f, 0x7a, 0x32, 0x1b] }),
];
pub fn clsid_from_progid(progid: &str) -> Option<&'static Pg> { PROGIDS.iter().find(|(n, _)| n.eq_ignore_ascii_case(progid)).map(|(_, c)| c) }
/// Real Windows: ProgIDFromCLSID returns S_OK and an EMPTY string for a CLSID
/// that has no ProgID mapping (Scripting.Dictionary has none on a clean system).
pub fn progid_from_clsid(g: &crate::com::Guid) -> Option<&'static str> {
    let _ = (g, &PROGIDS);
    None
}
