//! P3.4 modern shell: COM file dialogs (IFileDialog/IFileOpenDialog/
//! IFileSaveDialog/IShellItem/IShellItemArray), Shell_NotifyIconW tray,
//! OLE drag & drop (RegisterDragDrop/DoDragDrop with IDropTarget callbacks),
//! .lnk parse/create via IShellLinkW + IPersistFile, IFileOperation, and
//! IShellItemImageFactory thumbnails via WIC.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

// ---- GUID helpers -------------------------------------------------------------
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid16 { pub b: [u8; 16] }
fn guid_eq_strip(a: *const c_void, b: [u8; 16]) -> bool {
    if a.is_null() { return false; }
    unsafe { core::slice::from_raw_parts(a as *const u8, 16) == b }
}
const IID_IUNKNOWN: [u8; 16] = [0,0,0,0,0,0,0,0,0xc0,0,0,0,0,0,0,0x46];
const IID_IFILEOPEN_DIALOG: [u8; 16] = [0x88,0x72,0x7c,0xd5, 0xad,0xd4, 0x68,0x47, 0xbe,0x02,0x9d,0x96,0x95,0x32,0xd9,0x60];
const IID_IFILEDIALOG: [u8; 16] = [0x36,0x51,0xf8,0x42, 0x7e,0xdb, 0x9c,0x43, 0x85,0xf1,0xe4,0x07,0x5d,0x13,0x5f,0xc8];
const IID_ISHELLITEM: [u8; 16] = [0xdf,0x17,0x8d,0x43, 0x11,0x9e, 0x4e,0x4e, 0xb0,0xd6,0xa8,0xa5,0x5c,0x5b,0xa8,0xc9];
const IID_ISHELLITEMARRAY: [u8; 16] = [0xba,0x50,0x62,0x1e, 0x8f,0x98, 0x47,0x6a, 0x9a,0xfc,0x1c,0x5c,0x7a,0xd0,0x56,0x0d];

// ---- IShellItem ------------------------------------------------------------------
#[repr(C)]
pub struct ShItem { vtbl: *const usize, refs: AtomicU32, pub path: String }
static SI_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn si_vt() -> *const usize {
    *SI_VT.get_or_init(|| {
        // IShellItem: 0-2 IUnknown, 3 BindToHandler, 4 GetParent, 5 GetDisplayName,
        // 6 GetAttributes, 7 Compare
        let v: Vec<usize> = vec![
            si_qi as usize, si_addref as usize, si_release as usize,
            si_noop as usize, si_noop as usize, si_get_display_name as usize,
            si_get_attributes as usize, si_compare as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn si_qi(this: *mut ShItem, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    if guid_eq_strip(riid, IID_IUNKNOWN) || guid_eq_strip(riid, IID_ISHELLITEM) {
        unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0
    } else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
extern "win64" fn si_addref(this: *mut ShItem) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn si_release(this: *mut ShItem) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } }
    n
}
extern "win64" fn si_noop(_this: *mut ShItem) -> i32 { 0x8000_4005u32 as i32 }
/// GetDisplayName(sig, out): SIGDN_FILESYSPATH=0x80058000, SIGDN_NORMALDISPLAY=0
extern "win64" fn si_get_display_name(this: *mut ShItem, sigdn: u32, out: *mut *mut u16) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let path = unsafe { &(*this).path };
    let s = if sigdn & 0x8000_0000 != 0 { path.clone() } else { path.rsplit(['\\', '/']).next().unwrap_or(path.as_str()).to_string() };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let p = w.as_ptr() as *mut u16; core::mem::forget(w);
    unsafe { *out = p; } 0
}
extern "win64" fn si_get_attributes(this: *mut ShItem, attr: u32) -> u32 {
    let _ = (this, attr);
    0x20 /* FILE_ATTRIBUTE_ARCHIVE */
}
extern "win64" fn si_compare(_this: *mut ShItem, _other: *mut c_void, _hint: u32, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0 }
pub fn make_shell_item(path: &str) -> *mut c_void {
    Box::into_raw(Box::new(ShItem { vtbl: si_vt(), refs: AtomicU32::new(1), path: path.to_string() })) as *mut c_void
}

// ---- IShellItemArray ------------------------------------------------------------
#[repr(C)]
pub struct ShItemArray { vtbl: *const usize, refs: AtomicU32, pub items: Vec<String> }
static SIA_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn sia_vt() -> *const usize {
    *SIA_VT.get_or_init(|| {
        // IShellItemArray: 0-2 IUnknown, 3 BindToHandler, 4 GetPropertyStore,
        // 5 GetPropertyDescriptionList, 6 GetAttributes, 7 GetCount, 8 GetItemAt, 9 EnumItems
        let v: Vec<usize> = vec![
            sia_qi as usize, sia_addref as usize, sia_release as usize,
            sia_noop as usize, sia_noop as usize, sia_noop as usize, sia_noop as usize,
            sia_get_count as usize, sia_get_item_at as usize, sia_noop as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn sia_qi(this: *mut ShItemArray, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    if guid_eq_strip(riid, IID_IUNKNOWN) || guid_eq_strip(riid, IID_ISHELLITEMARRAY) || guid_eq_strip(riid, IID_ISHELLITEM) {
        unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0
    } else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
extern "win64" fn sia_addref(this: *mut ShItemArray) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn sia_release(this: *mut ShItemArray) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } }
    n
}
extern "win64" fn sia_noop(_this: *mut ShItemArray) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn sia_get_count(this: *mut ShItemArray) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).items.len() as u32 } } }
extern "win64" fn sia_get_item_at(this: *mut ShItemArray, idx: u32, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let items = unsafe { &(*this).items };
    match items.get(idx as usize) { Some(p) => { unsafe { *out = make_shell_item(p); } 0 } None => { unsafe { *out = core::ptr::null_mut(); } 0x8007_0057u32 as i32 } }
}

// ---- IFileDialog / IFileOpenDialog / IFileSaveDialog -----------------------------
#[repr(C)]
pub struct FileDlg {
    vtbl: *const usize, refs: AtomicU32,
    pub title: String, pub file_name: String, pub folder: String, pub filters: Vec<String>,
    pub options: u32, pub results: Vec<String>, pub default_ext: String,
}
static FD_OPEN_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
static FD_SAVE_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
// IModalWindow: IUnknown + Show(3)
// IFileDialog: 0-2 IUnknown, 3 Show, 4 SetFileTypes, 5 SetFileTypeIndex,
// 6 GetFileTypeIndex, 7 Advise, 8 Unadvise, 9 SetOptions, 10 GetOptions,
// 11 SetDefaultFolder, 12 SetFolder, 13 GetFolder, 14 GetCurrentSelection,
// 15 SetFileName, 16 GetFileName, 17 SetTitle, 18 SetOkButtonLabel,
// 19 SetFileNameLabel, 20 GetResult, 21 AddPlace, 22 SetDefaultExtension,
// 23 Close, 24 SetClientGuid, 25 ClearClientData, 26 SetFilter
// IFileOpenDialog: +27 GetResults, 28 GetSelectedItems
// IFileSaveDialog: +27 SetSaveAsItem, 28 SetProperties, 29 SetCollectedProperties,
// 30 GetProperties, 31 ApplyProperties, 32 SetDefaultSaveFolder, 33 SetShearSettings,
// 34 GetProperties, 35 GetProperties...
fn fd_vt(is_save: bool) -> *const usize {
    let cell = if is_save { &FD_SAVE_VT } else { &FD_OPEN_VT };
    *cell.get_or_init(|| {
        let v: Vec<usize> = vec![
            fd_qi as usize, fd_addref as usize, fd_release as usize, // 0-2
            fd_show as usize,          // 3 Show
            fd_set_file_types as usize,// 4
            fd_set_file_type_index as usize, // 5
            fd_get_file_type_index as usize, // 6
            fd_noop as usize, fd_noop as usize, // 7-8 Advise/Unadvise
            fd_set_options as usize,   // 9
            fd_get_options as usize,   // 10
            fd_noop as usize, fd_noop as usize, // 11-12 SetDefaultFolder/SetFolder
            fd_get_folder as usize,    // 13
            fd_noop as usize,          // 14 GetCurrentSelection
            fd_set_file_name as usize, // 15
            fd_get_file_name as usize, // 16
            fd_set_title as usize,     // 17
            fd_noop as usize, fd_noop as usize, // 18-19
            fd_get_result as usize,    // 20
            fd_noop as usize,          // 21 AddPlace
            fd_set_default_ext as usize, // 22
            fd_close as usize,         // 23
            fd_noop as usize, fd_noop as usize, fd_noop as usize, // 24-26
            fd_get_results as usize,   // 27 GetResults
            fd_get_results as usize,   // 28 GetSelectedItems
            fd_noop as usize, fd_noop as usize, fd_noop as usize, fd_noop as usize, fd_noop as usize, fd_noop as usize, fd_noop as usize, fd_noop as usize, fd_noop as usize, fd_noop as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn fd_qi(this: *mut FileDlg, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    let ok = guid_eq_strip(riid, IID_IUNKNOWN) || guid_eq_strip(riid, IID_IFILEDIALOG) || guid_eq_strip(riid, IID_IFILEOPEN_DIALOG);
    if ok { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
    else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
extern "win64" fn fd_addref(this: *mut FileDlg) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn fd_release(this: *mut FileDlg) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } }
    n
}
extern "win64" fn fd_noop(_this: *mut FileDlg) -> i32 { 0 }
extern "win64" fn fd_set_file_types(this: *mut FileDlg, _spec: *const u8, _n: u32) -> i32 { let _ = this; 0 }
extern "win64" fn fd_set_file_type_index(this: *mut FileDlg, _i: u32) -> i32 { 0 }
extern "win64" fn fd_get_file_type_index(this: *mut FileDlg) -> u32 { 0 }
extern "win64" fn fd_set_options(this: *mut FileDlg, o: u32) -> i32 {
    if !this.is_null() { unsafe { (*this).options = o; } }
    // FOS_FORCEFILESYSTEM = 0x40; everything else is accepted as a hint.
    0
}
extern "win64" fn fd_get_options(this: *mut FileDlg) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).options } } }
extern "win64" fn fd_get_folder(this: *mut FileDlg, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn fd_set_file_name(this: *mut FileDlg, name: *const u16) -> i32 {
    if this.is_null() || name.is_null() { return 0x8007_0057u32 as i32; }
    let mut n = 0usize; unsafe { while *name.add(n) != 0 { n += 1; } }
    unsafe { (*this).file_name = String::from_utf16_lossy(core::slice::from_raw_parts(name, n)); }
    0
}
extern "win64" fn fd_get_file_name(this: *mut FileDlg, out: *mut *mut u16) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let s = unsafe { &(*this).file_name };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let p = w.as_ptr() as *mut u16; core::mem::forget(w);
    unsafe { *out = p; } 0
}
extern "win64" fn fd_set_title(this: *mut FileDlg, title: *const u16) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    if !title.is_null() { let mut n = 0usize; unsafe { while *title.add(n) != 0 { n += 1; } } unsafe { (*this).title = String::from_utf16_lossy(core::slice::from_raw_parts(title, n)); } }
    0
}
extern "win64" fn fd_set_default_ext(this: *mut FileDlg, ext: *const u16) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    if !ext.is_null() { let mut n = 0usize; unsafe { while *ext.add(n) != 0 { n += 1; } } unsafe { (*this).default_ext = String::from_utf16_lossy(core::slice::from_raw_parts(ext, n)); } }
    0
}
extern "win64" fn fd_close(_this: *mut FileDlg) -> i32 { 0 }
extern "win64" fn fd_get_result(this: *mut FileDlg, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let p = unsafe { &(*this).results.first().cloned().unwrap_or_else(|| (*this).file_name.clone()) };
    unsafe { *out = make_shell_item(p); } 0
}
extern "win64" fn fd_get_results(this: *mut FileDlg, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let items = unsafe { (*this).results.clone() };
    let arr = Box::into_raw(Box::new(ShItemArray { vtbl: sia_vt(), refs: AtomicU32::new(1), items }));
    unsafe { *out = arr as *mut c_void; } 0
}

/// Show(): runs the scripted file-browser flow (same modal loop shape as the
/// classic GetOpenFileNameW dialog).  The initial directory is the virtual
/// Documents folder; scripted clicks select a row in the file list, OK
/// confirms.  The selected file(s) become `results` (IShellItem paths).
extern "win64" fn fd_show(this: *mut FileDlg, _owner: *mut c_void) -> i32 {
    if this.is_null() { return 0x8000_4001u32 as i32; }
    // Current directory: C:\Users\user\Documents under the virtual drive when
    // it exists (else the host known folder); list its files.
    let mut dir = windulator_desktop::known_folder("documents");
    let win_base = "C:\\Users\\user\\Documents";
    let host_base = windulator_desktop::host_path(win_base);
    let base = if windulator_sys::fs::metadata(&host_base).map(|m| m.is_dir()).unwrap_or(false) { dir = std::path::PathBuf::from(&host_base); win_base.to_string() + "" } else { dir.to_string_lossy().replace('/', "\\") };
    let mut entries: Vec<String> = Vec::new();
    if let Ok(rd) = windulator_sys::fs::read_dir(&dir) {
        for e in rd.flatten() { let n = e.file_name().to_string_lossy().into_owned(); if e.metadata().map(|m| !m.is_dir()).unwrap_or(false) { entries.push(n); } }
    }
    entries.sort();
    let dlg = unsafe { &mut *this };
    // Default choice: first entry (or typed file name if set).
    let mut selected: Option<usize> = if !dlg.file_name.is_empty() { None } else if !entries.is_empty() { Some(0) } else { None };
    let row_h = 20i32; let list_y = 60i32; let list_x = 20i32; let list_w = 360i32;
    let ok_x = 300i32; let ok_y = 360i32; let ok_w = 80i32; let ok_h = 26i32;
    loop {
        let Some(ev) = crate::win32k::script_pull() else { break; };
        if let Some(rest) = ev.strip_prefix("click:") {
            let mut it = rest.split(',');
            let cx: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let cy: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            if cx >= ok_x && cx < ok_x + ok_w && cy >= ok_y && cy < ok_y + ok_h { break; }
            if cx >= list_x && cx < list_x + list_w && cy >= list_y && cy < list_y + row_h * entries.len() as i32 {
                let idx = ((cy - list_y) / row_h) as usize;
                if idx < entries.len() { selected = Some(idx); }
            }
        } else if let Some(rest) = ev.strip_prefix("key:") {
            let vk: u32 = rest.trim().parse().unwrap_or(0);
            if vk == 0x0d { break; }
            if vk == 0x1b { return 0x8007_04c7u32 as i32; /* ERROR_CANCELLED */ }
        }
    }
    if let Some(i) = selected {
        dlg.results = vec![format!("{base}\\{}", entries[i])];
    } else if !dlg.file_name.is_empty() {
        let mut name = dlg.file_name.clone();
        if !dlg.default_ext.is_empty() && !name.contains('.') { name.push('.'); name.push_str(&dlg.default_ext); }
        dlg.results = vec![format!("{base}\\{name}")];
    } else { return 0x8007_04c7u32 as i32; }
    0
}

pub fn create_file_dialog(save: bool) -> *mut c_void {
    Box::into_raw(Box::new(FileDlg { vtbl: fd_vt(save), refs: AtomicU32::new(1), title: String::new(), file_name: String::new(), folder: String::new(), filters: Vec::new(), options: 0, results: Vec::new(), default_ext: String::new() })) as *mut c_void
}
/// Hook for CoCreateInstance: CLSID_FileOpenDialog / CLSID_FileSaveDialog.
pub fn create_by_clsid(clsid: &crate::com::Guid) -> Option<*mut c_void> {
    // CLSID_FileOpenDialog {dc1c5a9c-e88a-4dde-a5a1-60f82a20aef7}
    if clsid.d1 == 0xdc1c_5a9c && clsid.d2 == 0xe88a && clsid.d3 == 0x4dde && clsid.d4 == [0xa5,0xa1,0x60,0xf8,0x2a,0x20,0xae,0xf7] { return Some(create_file_dialog(false)); }
    // CLSID_FileSaveDialog {c0b4e2f3-ba21-4773-8dba-335ec946eb8b}
    if clsid.d1 == 0xc0b4_e2f3 && clsid.d2 == 0xba21 && clsid.d3 == 0x4773 && clsid.d4 == [0x8d,0xba,0x33,0x5e,0xc9,0x46,0xeb,0x8b] { return Some(create_file_dialog(true)); }
    None
}

// ---- Tray icons (Shell_NotifyIconW) ----------------------------------------------
#[derive(Clone)]
pub struct TrayIcon { pub hwnd: u64, pub id: u32, pub callback: u32, pub tip: String, pub icon: u64 }
static TRAY: std::sync::OnceLock<Mutex<Vec<TrayIcon>>> = std::sync::OnceLock::new();
fn tray() -> &'static Mutex<Vec<TrayIcon>> { TRAY.get_or_init(|| Mutex::new(Vec::new())) }
pub fn tray_count() -> usize { tray().lock().unwrap().len() }
pub fn tray_tip(hwnd: u64, id: u32) -> Option<String> { tray().lock().unwrap().iter().find(|t| t.hwnd == hwnd && t.id == id).map(|t| t.tip.clone()) }
pub fn tray_list() -> Vec<TrayIcon> { tray().lock().unwrap().clone() }

// ---- OLE drag & drop ------------------------------------------------------------
static DROP_TARGET: std::sync::OnceLock<Mutex<HashMap<u64, u64>>> = std::sync::OnceLock::new();
fn drop_targets() -> &'static Mutex<HashMap<u64, u64>> { DROP_TARGET.get_or_init(|| Mutex::new(HashMap::new())) }
// IDropTarget vtable: 0-2 IUnknown, 3 DragEnter, 4 DragOver, 5 DragLeave, 6 Drop
// IDataObject vtable: 0-2 IUnknown, 3 GetData, 4 GetDataHere, 5 QueryGetData,
// 6 GetCanonicalFormatEtc, 7 SetData, 8 EnumFormatEtc, 9 DAdvise, 10 DUnadvise, 11 EnumDAdvise
#[repr(C)]
pub struct DataObject { vtbl: *const usize, refs: AtomicU32, pub files: Vec<String>, pub text: String }
static DO_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn do_vt() -> *const usize {
    *DO_VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            do_qi as usize, do_addref as usize, do_release as usize,
            do_get_data as usize, do_noop as usize, do_query_get_data as usize,
            do_noop as usize, do_noop as usize, do_noop as usize, do_noop as usize,
            do_noop as usize, do_noop as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn do_qi(this: *mut DataObject, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; }
    let _ = riid; 0
}
extern "win64" fn do_addref(this: *mut DataObject) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn do_release(this: *mut DataObject) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } }
    n
}
extern "win64" fn do_noop(_this: *mut DataObject) -> i32 { 0x8000_4005u32 as i32 }
/// GetData(FORMATETC*, STGMEDIUM*): CF_HDROP=15 (DROPFILES + double-NUL list),
/// CF_UNICODETEXT=13.  FORMATETC x64: cfFormat@0(u16), ptd@8, dwAspect@16, lindex@20, tymed@24.
extern "win64" fn do_get_data(this: *mut DataObject, fmt: *const u8, medium: *mut u8) -> i32 {
    if this.is_null() || fmt.is_null() || medium.is_null() { return 0x8007_0057u32 as i32; }
    let cf = unsafe { *(fmt as *const u16) } as u32;
    let files = unsafe { (*this).files.clone() };
    let text = unsafe { (*this).text.clone() };
    let (data, tymed): (Vec<u8>, u32) = if cf == 15 && !files.is_empty() {
        // DROPFILES (20 bytes): pFiles@0 = 20, pt@4, fNC@12, fWide@16 = 1
        let mut d = vec![0u8; 20];
        d[0..4].copy_from_slice(&20u32.to_le_bytes());
        d[16..20].copy_from_slice(&1u32.to_le_bytes());
        for f in &files { for u in f.encode_utf16() { d.extend_from_slice(&u.to_le_bytes()); } d.extend_from_slice(&0u16.to_le_bytes()); }
        d.extend_from_slice(&0u16.to_le_bytes());
        (d, 1)
    } else if cf == 13 && !text.is_empty() {
        let mut d = Vec::new();
        for u in text.encode_utf16().chain(Some(0)) { d.extend_from_slice(&u.to_le_bytes()); }
        (d, 1)
    } else { return 0x8004_00c0u32 as i32 /* DATA_E_FORMATETC */ };
    // STGMEDIUM x64: tymed@0, union@8 (hgblob.hGlobal / hBitmap...), pUnkForRelease@16
    let p = data.as_ptr() as u64; core::mem::forget(data);
    unsafe { *(medium as *mut u32) = tymed; *(medium.add(8) as *mut u64) = p; *(medium.add(16) as *mut u64) = 0; }
    0
}
extern "win64" fn do_query_get_data(_this: *mut DataObject, _fmt: *const u8) -> i32 { 0 /* S_OK */ }
pub fn make_data_object(files: Vec<String>, text: String) -> *mut c_void {
    Box::into_raw(Box::new(DataObject { vtbl: do_vt(), refs: AtomicU32::new(1), files, text })) as *mut c_void
}

/// DoDragDrop(IDataObject*, IDropTarget*, allowedEffects, *effect):
/// runs the drag loop: DragEnter, DragOver, Drop (or DragLeave if cancelled);
/// the drop target sees the data object and returns the effect.
pub fn do_drag_drop_pub(data: *mut c_void, target: *mut c_void, effects: u32, out: *mut u32) -> i32 { ole_do_drag_drop(data, target, effects, out) }
extern "win64" fn ole_do_drag_drop(_data: *mut c_void, target: *mut c_void, effects: u32, out: *mut u32) -> i32 {
    if target.is_null() {
        if !out.is_null() { unsafe { *out = 0; } }
        return 0x0004_0101; // DRAGDROP_S_CANCEL
    }
    let vt = unsafe { *(target as *const *const usize) };
    if vt.is_null() { return 0x0004_0101; }
    let drag_enter: extern "win64" fn(*mut c_void, *mut c_void, u32, u32, *mut u32) -> i32 = unsafe { core::mem::transmute(*(vt.add(3))) };
    let drag_over: extern "win64" fn(*mut c_void, u32, u32, *mut u32) -> i32 = unsafe { core::mem::transmute(*(vt.add(4))) };
    let drag_leave: extern "win64" fn(*mut c_void) -> i32 = unsafe { core::mem::transmute(*(vt.add(5))) };
    let drop_fn: extern "win64" fn(*mut c_void, *mut c_void, u32, u32, *mut u32) -> i32 = unsafe { core::mem::transmute(*(vt.add(6))) };
    let mut effect: u32 = 0;
    // POINTL {x, y} at (0, 0); DWORD effect in r9.
    let pt: [i32; 2] = [16, 16];
    let hr = drag_enter(target, _data, 1 /* MK_LBUTTON */, pt.as_ptr() as u32, &mut effect);
    if hr < 0 { return 0x0004_0101; }
    let _ = drag_over(target, 1, 0, &mut effect);
    if effects & effect == 0 { let _ = drag_leave(target); if !out.is_null() { unsafe { *out = 0; } } return 0x0004_0101; }
    let hr2 = drop_fn(target, _data, 1, pt.as_ptr() as u32, &mut effect);
    if !out.is_null() { unsafe { *out = effect; } }
    if hr2 < 0 { 0x0004_0101 } else { 0x0004_0100 /* DRAGDROP_S_DROP */ }
}
pub fn register_drop_target(hwnd: u64, target: u64) -> i32 { drop_targets().lock().unwrap().insert(hwnd, target); 0 }
pub fn revoke_drop_target(hwnd: u64) -> i32 { drop_targets().lock().unwrap().remove(&hwnd); 0 }
pub fn drop_target_of(hwnd: u64) -> Option<u64> { drop_targets().lock().unwrap().get(&hwnd).copied() }

/// SHCreateItemFromParsingName(path, pbc, riid, ppv): IShellItem for a path.
pub extern "win64" fn sh_create_item_from_parsing_name(path: *const u16, _pbc: *mut c_void, _riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if path.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let mut n = 0usize; unsafe { while *path.add(n) != 0 { n += 1; } }
    let s = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(path, n) });
    // IID_IShellItemImageFactory {bcc18b79-ba16-442f-80c4-8a59c30c463b}
    if guid_eq_strip(_riid, [0x79,0x8b,0xc1,0xbc, 0x16,0xba, 0x2f,0x44, 0x80,0xc4,0x8a,0x59,0xc3,0x0c,0x46,0x3b]) {
        unsafe { *out = crate::shell_extra::create_image_factory(&s); }
        return 0;
    }
    unsafe { *out = make_shell_item(&s); } 0
}


// ---- Shell_NotifyIconW / Shell_NotifyIconA ------------------------------------------
/// NOTIFYICONDATAW x64 (976 bytes on modern SDK; we read the fields we need):
/// cbSize@0, hWnd@8, uID@16, uFlags@20, uCallbackMessage@24, hIcon@32,
/// szTip@40 (128 wchar = 256 bytes), dwState@296, dwStateMask@300,
/// szInfo@304 (256 wchar), uVersion@816 or uTimeout@816, szInfoTitle@820...
extern "win64" fn shell_notify_icon_w(_op: u32, data: *const u8) -> i32 {
    if data.is_null() { return 0; }
    unsafe {
        let hwnd = *(data.add(8) as *const u64);
        let id = *(data.add(16) as *const u32);
        let flags = *(data.add(20) as *const u32);
        let cb = *(data.add(24) as *const u32);
        let hicon = *(data.add(32) as *const u64);
        let tip = if flags & 0x4 != 0 { let p = data.add(40) as *const u16; let mut n = 0usize; while n < 128 && *p.add(n) != 0 { n += 1; } String::from_utf16_lossy(core::slice::from_raw_parts(p, n)) } else { String::new() };
        let mut t = tray().lock().unwrap();
        match _op {
            0 /* NIM_ADD */ | 1 /* NIM_MODIFY */ => {
                if let Some(e) = t.iter_mut().find(|e| e.hwnd == hwnd && e.id == id) {
                    e.tip = tip; e.icon = hicon; e.callback = cb;
                } else {
                    t.push(TrayIcon { hwnd, id, callback: cb, tip, icon: hicon });
                }
            }
            2 /* NIM_DELETE */ => { t.retain(|e| !(e.hwnd == hwnd && e.id == id)); }
            3 /* NIM_SETFOCUS */ | 4 /* NIM_SETVERSION */ => {}
            _ => {}
        }
    }
    1
}
extern "win64" fn shell_notify_icon_a(op: u32, data: *const u8) -> i32 { shell_notify_icon_w(op, data) }
extern "win64" fn shell_notify_icon_get_rect(_data: *const u8, rc: *mut i32) -> i32 {
    if !rc.is_null() { unsafe { for i in 0..4 { *rc.add(i) = 0; } } }
    0x8000_4005u32 as i32
}
pub fn shell32_modern_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("Shell_NotifyIconW", shell_notify_icon_w as usize),
        ("Shell_NotifyIconA", shell_notify_icon_a as usize),
        ("Shell_NotifyIcon", shell_notify_icon_w as usize),
        ("Shell_NotifyIconGetRect", shell_notify_icon_get_rect as usize),
        ("SHCreateItemFromParsingName", sh_create_item_from_parsing_name as usize),
    ]
}

// ---- IShellLinkW + IPersistFile (.lnk) -----------------------------------------
// COM identity rules: the object exposes two interface pointers with different
// vtables.  The IShellLinkW pointer has IUnknown + 21 IShellLinkW methods; the
// IPersistFile pointer (returned by QueryInterface) has IUnknown + 5 IPersistFile
// methods (GetClassID, IsDirty, Load, Save, SaveCompleted, GetCurFile).  Both
// headers point back to the same ShellLinkObj.
#[repr(C)]
pub struct ShellLinkObj {
    vtbl: *const usize, refs: AtomicU32,
    pf_vtbl: *const usize,
    pub path: String, pub args: String, pub wd: String, pub desc: String, pub icon: String, pub icon_idx: i32, pub show: i32,
}
static SL_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
static SL_PF_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn sl_vt() -> *const usize {
    *SL_VT.get_or_init(|| {
        // IShellLinkW: 0-2 IUnknown, 3 GetPath, 4 GetIDList, 5 SetIDList,
        // 6 GetDescription, 7 SetDescription, 8 GetWorkingDirectory,
        // 9 SetWorkingDirectory, 10 GetArguments, 11 SetArguments, 12 GetHotKey,
        // 13 SetHotKey, 14 GetShowCmd, 15 SetShowCmd, 16 GetIconLocation,
        // 17 SetIconLocation, 18 SetRelativePath, 19 Resolve, 20 SetPath,
        // 21 SetIDList_? (21 total)
        let mut w: [usize; 21] = [sl_noop as usize; 21];
        w[0] = sl_get_path as usize; w[3] = sl_get_description as usize; w[4] = sl_set_description as usize;
        w[5] = sl_get_working_directory as usize; w[6] = sl_set_working_directory as usize;
        w[7] = sl_get_arguments as usize; w[8] = sl_set_arguments as usize;
        w[11] = sl_get_show_cmd as usize; w[12] = sl_set_show_cmd as usize;
        w[13] = sl_get_icon_location as usize; w[14] = sl_set_icon_location as usize;
        w[17] = sl_set_path as usize;
        let mut v: Vec<usize> = vec![sl_qi as usize, sl_addref as usize, sl_release as usize];
        v.extend_from_slice(&w);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
fn sl_pf_vt() -> *const usize {
    *SL_PF_VT.get_or_init(|| {
        // IPersist (GetClassID = 3); IPersistFile (IsDirty=4, Load=5, Save=6,
        // SaveCompleted=7, GetCurFile=8)
        let v: Vec<usize> = vec![
            sl_qi as usize, sl_addref as usize, sl_release as usize,
            sl_get_class_id as usize, sl_noop as usize, sl_persist_load as usize,
            sl_persist_save as usize, sl_noop as usize, sl_noop as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn sl_qi(this: *mut ShellLinkObj, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; }
    let pers = guid_eq_strip(riid, [0x0c,0x01,0x00,0x00,0,0,0,0,0xc0,0,0,0,0,0,0,0x46]);
    let pf = guid_eq_strip(riid, [0x0b,0x01,0x00,0x00,0,0,0,0,0xc0,0,0,0,0,0,0,0x46]);
    let slw = guid_eq_strip(riid, [0xf9,0x14,0x02,0x00,0,0,0,0,0xc0,0,0,0,0,0,0,0x46]);
    let sl = guid_eq_strip(riid, [0xee,0x14,0x02,0x00,0,0,0,0,0xc0,0,0,0,0,0,0,0x46]);
    if guid_eq_strip(riid, IID_IUNKNOWN) || slw || sl {
        unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0
    } else if pf || pers {
        unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = (this as *mut u8).add(16) as *mut c_void; } 0
    } else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
extern "win64" fn sl_addref(this: *mut ShellLinkObj) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn sl_release(this: *mut ShellLinkObj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } }
    n
}
extern "win64" fn sl_noop(_this: *mut ShellLinkObj) -> i32 { 0 }
/// GetClassID for the IPersistFile pointer: the pointer is &obj.pf_vtbl so the
/// owning object is at (this - 16).
fn sl_obj_from_pf(pf: *mut c_void) -> *mut ShellLinkObj { unsafe { (pf as *mut u8).sub(16) as *mut ShellLinkObj } }
extern "win64" fn sl_get_class_id(pf: *mut c_void, out: *mut u8) -> i32 {
    let _ = sl_obj_from_pf(pf);
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let b: [u8; 16] = [0x01,0x14,0x02,0x00,0,0,0,0,0xc0,0,0,0,0,0,0,0x46];
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, 16); } 0
}
fn wstr(p: *const u16) -> String { if p.is_null() { return String::new(); } let mut n = 0usize; unsafe { while *p.add(n) != 0 { n += 1; } } String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) }) }
fn put_wstr(s: &str, buf: *mut u16, cch: i32) -> i32 {
    if buf.is_null() || cch <= 0 { return 0; }
    let w: Vec<u16> = s.encode_utf16().take(cch as usize - 1).collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); *buf.add(w.len()) = 0; }
    w.len() as i32
}
extern "win64" fn sl_get_path(this: *mut ShellLinkObj, buf: *mut u16, cch: i32, _flags: u32, _fd: *mut c_void) -> i32 { if this.is_null() { return 0; } let p = unsafe { &(*this).path }; put_wstr(p, buf, cch) }
extern "win64" fn sl_set_path(this: *mut ShellLinkObj, path: *const u16) -> i32 { if this.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).path = wstr(path); } 0 }
extern "win64" fn sl_get_description(this: *mut ShellLinkObj, buf: *mut u16, cch: i32) -> i32 { if this.is_null() { return 0; } let p = unsafe { &(*this).desc }; put_wstr(p, buf, cch) }
extern "win64" fn sl_set_description(this: *mut ShellLinkObj, s: *const u16) -> i32 { if this.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).desc = wstr(s); } 0 }
extern "win64" fn sl_get_working_directory(this: *mut ShellLinkObj, buf: *mut u16, cch: i32) -> i32 { if this.is_null() { return 0; } let p = unsafe { &(*this).wd }; put_wstr(p, buf, cch) }
extern "win64" fn sl_set_working_directory(this: *mut ShellLinkObj, s: *const u16) -> i32 { if this.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).wd = wstr(s); } 0 }
extern "win64" fn sl_get_arguments(this: *mut ShellLinkObj, buf: *mut u16, cch: i32) -> i32 { if this.is_null() { return 0; } let p = unsafe { &(*this).args }; put_wstr(p, buf, cch) }
extern "win64" fn sl_set_arguments(this: *mut ShellLinkObj, s: *const u16) -> i32 { if this.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).args = wstr(s); } 0 }
extern "win64" fn sl_get_show_cmd(this: *mut ShellLinkObj, out: *mut i32) -> i32 { if this.is_null() { return 0x8007_0057u32 as i32; } if !out.is_null() { unsafe { *out = (*this).show; } } 0 }
extern "win64" fn sl_set_show_cmd(this: *mut ShellLinkObj, v: i32) -> i32 { if this.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).show = v; } 0 }
extern "win64" fn sl_get_icon_location(this: *mut ShellLinkObj, buf: *mut u16, cch: i32, idx: *mut i32) -> i32 { if this.is_null() { return 0; } if !idx.is_null() { unsafe { *idx = (*this).icon_idx; } } let p = unsafe { &(*this).icon }; put_wstr(p, buf, cch) }
extern "win64" fn sl_set_icon_location(this: *mut ShellLinkObj, s: *const u16, idx: i32) -> i32 { if this.is_null() { return 0x8007_0057u32 as i32; } unsafe { (*this).icon = wstr(s); (*this).icon_idx = idx; } 0 }

/// MS-SHLLINK writer: header 0x4c bytes + LinkInfo (local base path, ANSI) +
/// StringData (NAME_STRING, working dir, COMMAND_LINE_ARGUMENTS,
/// ICON_LOCATION as unicode strings).
fn build_lnk(sl: &ShellLinkObj) -> Vec<u8> {
    let mut d = Vec::new();
    let mut hdr = [0u8; 0x4c];
    hdr[0..4].copy_from_slice(&0x4cu32.to_le_bytes());
    hdr[4..20].copy_from_slice(&[0x01,0x14,0x02,0x00,0,0,0,0,0xc0,0,0,0,0,0,0,0x46]);
    let flags: u32 = 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x40 | 0x80;
    hdr[20..24].copy_from_slice(&flags.to_le_bytes());
    hdr[60..64].copy_from_slice(&1u32.to_le_bytes());
    hdr[64..68].copy_from_slice(&0x20u32.to_le_bytes());
    d.extend_from_slice(&hdr);
    let base = sl.path.as_bytes();
    let vol = [0x14u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let base_off = 0x1c + vol.len() as u32;
    let suffix_off = base_off + base.len() as u32 + 1;
    let li_size = suffix_off + 1;
    d.extend_from_slice(&li_size.to_le_bytes());
    d.extend_from_slice(&0x1cu32.to_le_bytes());
    d.extend_from_slice(&1u32.to_le_bytes());
    d.extend_from_slice(&0x1cu32.to_le_bytes());
    d.extend_from_slice(&base_off.to_le_bytes());
    d.extend_from_slice(&0u32.to_le_bytes());
    d.extend_from_slice(&suffix_off.to_le_bytes());
    d.extend_from_slice(&vol);
    d.extend_from_slice(base); d.push(0);
    d.push(0);
    let mut push_w = |s: &str| { let w: Vec<u16> = s.encode_utf16().collect(); d.extend_from_slice(&(w.len() as u16).to_le_bytes()); for u in w { d.extend_from_slice(&u.to_le_bytes()); } };
    // StringData order (MS-SHLLINK): NAME, RELATIVE_PATH, WORKING_DIR,
    // COMMAND_LINE_ARGUMENTS, ICON_LOCATION.
    push_w(&sl.desc);
    push_w("");
    push_w(&sl.wd);
    push_w(&sl.args);
    push_w(&sl.icon);
    d
}
/// Load: parse a .lnk (MS-SHLLINK) into the object fields.
fn parse_lnk_into(sl: &mut ShellLinkObj, data: &[u8]) {
    let (base, args) = windulator_desktop::parse_lnk(data).unwrap_or_default();
    if !base.is_empty() { sl.path = base; }
    sl.args = args;
    if data.len() < 0x4c { return; }
    let flags = u32::from_le_bytes(data[20..24].try_into().unwrap_or([0; 4]));
    let wide = flags & 0x80 != 0;
    let mut off = u32::from_le_bytes(data[0..4].try_into().unwrap_or([0; 4])) as usize;
    if flags & 0x1 != 0 && off + 2 <= data.len() { let n = u16::from_le_bytes([data[off], data[off+1]]) as usize; off += 2 + n; }
    if flags & 0x2 != 0 && off + 4 <= data.len() { let n = u32::from_le_bytes(data[off..off+4].try_into().unwrap_or([0;4])) as usize; off += n; }
    let mut read_str = |off: &mut usize| -> String {
        if *off + 2 > data.len() { return String::new(); }
        let count = u16::from_le_bytes([data[*off], data[*off+1]]) as usize; *off += 2;
        if wide {
            let n = count * 2; if *off + n > data.len() { return String::new(); }
            let u: Vec<u16> = (0..count).map(|i| u16::from_le_bytes([data[*off + i*2], data[*off + i*2 + 1]])).collect();
            *off += n; String::from_utf16_lossy(&u)
        } else {
            let n = count; if *off + n > data.len() { return String::new(); }
            let s = String::from_utf8_lossy(&data[*off..*off+n]).into_owned(); *off += n; s
        }
    };
    // StringData order: NAME (0x4), RELATIVE_PATH (0x8), WORKING_DIR (0x10),
    // COMMAND_LINE_ARGUMENTS (0x20), ICON_LOCATION (0x40).
    if flags & 0x4 != 0 { sl.desc = read_str(&mut off); }
    if flags & 0x8 != 0 { let _rel = read_str(&mut off); }
    if flags & 0x10 != 0 { sl.wd = read_str(&mut off); }
    if flags & 0x20 != 0 { let a = read_str(&mut off); if !a.is_empty() { sl.args = a; } }
    if flags & 0x40 != 0 { sl.icon = read_str(&mut off); }
}
extern "win64" fn sl_persist_load(pf: *mut c_void, name: *const u16, _mode: u32) -> i32 {
    let this = sl_obj_from_pf(pf);
    if this.is_null() || name.is_null() { return 0x8007_0057u32 as i32; }
    let s = wstr(name);
    let host = windulator_desktop::host_path(&s);
    match windulator_sys::fs::read(&host) {
        Ok(d) => { parse_lnk_into(unsafe { &mut *this }, &d); 0 }
        Err(_) => 0x8003_0054u32 as i32,
    }
}
extern "win64" fn sl_persist_save(pf: *mut c_void, name: *const u16, _remember: i32) -> i32 {
    let this = sl_obj_from_pf(pf);
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let s = wstr(name);
    let host = windulator_desktop::host_path(&s);
    let d = build_lnk(unsafe { &*this });
    if let Some(dir) = std::path::Path::new(&host).parent() { let _ = windulator_sys::fs::create_dir_all(dir); }
    match windulator_sys::fs::write(&host, &d) { Ok(_) => 0, Err(_) => 0x8003_0054u32 as i32 }
}
pub fn shelllink_real_create(riid: *const c_void, ppv: *mut *mut c_void) -> i32 {
    let obj = Box::into_raw(Box::new(ShellLinkObj { vtbl: sl_vt(), refs: AtomicU32::new(1), pf_vtbl: sl_pf_vt(), path: String::new(), args: String::new(), wd: String::new(), desc: String::new(), icon: String::new(), icon_idx: 0, show: 1 }));
    let hr = sl_qi(obj, riid, ppv);
    if hr < 0 { sl_release(obj); }
    hr
}
