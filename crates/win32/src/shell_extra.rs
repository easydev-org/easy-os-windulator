//! P3.4 depth: shell features beyond the P3.4 core — WM_DROPFILES
//! (DragAcceptFiles/DragQueryFileW/DragQueryPoint/DragFinish), IFileOperation
//! (copy/move/rename/delete with progress sink, directory enumeration via
//! IShellItem), IShellItemImageFactory thumbnails (WIC-backed BMP), and
//! ITaskbarList/ITaskbarList3 state (progress, state, overlay icon, buttons).

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

// ---- WM_DROPFILES (0x0233) ------------------------------------------------------
/// HDROP is a heap buffer: DROPFILES (20 bytes: pFiles@0=20, pt@4, fNC@12,
/// fWide@16=1) followed by a double-NUL-terminated UTF-16 file list.
static HDROP_FILES: std::sync::OnceLock<Mutex<HashMap<usize, (Vec<String>, [i32; 2])>>> = std::sync::OnceLock::new();
fn hdrop_files() -> &'static Mutex<HashMap<usize, (Vec<String>, [i32; 2])>> { HDROP_FILES.get_or_init(|| Mutex::new(HashMap::new())) }
static HDROP_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x4000_0000);
static ACCEPT_DROP: std::sync::OnceLock<Mutex<HashMap<u64, bool>>> = std::sync::OnceLock::new();
fn accept_drop() -> &'static Mutex<HashMap<u64, bool>> { ACCEPT_DROP.get_or_init(|| Mutex::new(HashMap::new())) }

/// Build an HDROP for the given file list + drop point (screen coords).
pub fn make_hdrop(files: Vec<String>, x: i32, y: i32) -> usize {
    let id = HDROP_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    hdrop_files().lock().unwrap().insert(id, (files, [x, y]));
    id
}
/// DragAcceptFiles(hwnd, accept): registers the window as a drop target.
extern "win64" fn drag_accept_files(hwnd: u64, accept: i32) {
    if hwnd != 0 { accept_drop().lock().unwrap().insert(hwnd, accept != 0); }
}
/// Parse a raw DROPFILES block (as built by the shell / Explorer):
/// DROPFILES { pFiles: u32 @0, pt.x @4, pt.y @8, fNC @12, fWide @16 }.
/// Returns (files, point) when the block looks valid.
fn parse_raw_hdrop(hdrop: usize) -> Option<(Vec<String>, [i32; 2])> {
    if hdrop == 0 { return None; }
    unsafe {
        let base = hdrop as *const u8;
        let pfiles = *(base as *const u32) as usize;
        if !(20..=0x1000).contains(&pfiles) { return None; }
        let x = *(base.add(4) as *const i32); let y = *(base.add(8) as *const i32);
        let wide = *(base.add(16) as *const u32) != 0;
        let mut files = Vec::new();
        let start = base.add(pfiles);
        if wide {
            let mut p = start as *const u16;
            for _ in 0..1024 {
                let mut n = 0usize;
                while *p.add(n) != 0 && n < 32768 { n += 1; }
                if n == 0 { break; }
                files.push(String::from_utf16_lossy(core::slice::from_raw_parts(p, n)));
                p = p.add(n + 1);
            }
        } else {
            let mut p = start;
            for _ in 0..1024 {
                let mut n = 0usize;
                while *p.add(n) != 0 && n < 32768 { n += 1; }
                if n == 0 { break; }
                files.push(String::from_utf8_lossy(core::slice::from_raw_parts(p, n)).into_owned());
                p = p.add(n + 1);
            }
        }
        Some((files, [x, y]))
    }
}
fn hdrop_files_of(hdrop: usize) -> Option<(Vec<String>, [i32; 2])> {
    if let Some(v) = hdrop_files().lock().unwrap().get(&hdrop).cloned() { return Some(v); }
    parse_raw_hdrop(hdrop)
}
extern "win64" fn drag_query_file_w(hdrop: usize, idx: u32, buf: *mut u16, cch: u32) -> u32 {
    let Some((files, _)) = hdrop_files_of(hdrop) else { return 0; };
    if idx == 0xffff_ffff { return files.len() as u32; }
    let Some(f) = files.get(idx as usize) else { return 0; };
    let w: Vec<u16> = f.encode_utf16().chain(Some(0)).collect();
    if buf.is_null() || cch == 0 { return w.len() as u32; }
    let n = w.len().min(cch as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}
extern "win64" fn drag_query_file_a(hdrop: usize, idx: u32, buf: *mut u8, cch: u32) -> u32 {
    let Some((files, _)) = hdrop_files_of(hdrop) else { return 0; };
    if idx == 0xffff_ffff { return files.len() as u32; }
    let Some(f) = files.get(idx as usize) else { return 0; };
    let b = f.as_bytes();
    if buf.is_null() || cch == 0 { return (b.len() + 1) as u32; }
    let n = b.len().min(cch as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}
extern "win64" fn drag_query_point(hdrop: usize, pt: *mut i32) -> u32 {
    let Some((_, p)) = hdrop_files_of(hdrop) else { return 0; };
    if !pt.is_null() { unsafe { *pt = p[0]; *pt.add(1) = p[1]; } }
    1
}
extern "win64" fn drag_finish(hdrop: usize) { hdrop_files().lock().unwrap().remove(&hdrop); }
/// Deliver WM_DROPFILES to a window (used by tests / the compositor).
pub extern "win64" fn shell_deliver_drop_files(hwnd: u64, hdrop: usize) -> i64 {
    crate::win32k::send_message_pub(hwnd, 0x0233, hdrop as u64, 0)
}
/// Send WM_DROPFILES with the given HDROP to `hwnd` (synchronous SendMessage).
pub extern "win64" fn shell_send_drop_files(hwnd: u64, hdrop: usize) -> i64 { crate::win32k::send_message_pub(hwnd, 0x0233, hdrop as u64, 0) }
/// True if hwnd called DragAcceptFiles(hwnd, TRUE).
pub fn accepts_drop(hwnd: u64) -> bool { accept_drop().lock().unwrap().get(&hwnd).copied().unwrap_or(false) }

// ---- IFileOperation -------------------------------------------------------------------
// vtable: 0-2 IUnknown, 3 Advise, 4 Unadvise, 5 SetOperationFlags, 6 SetProgressMessage,
// 7 SetProgressDialog, 8 SetProperties, 9 SetOwnerWindow, 10 ApplyPropertiesToItem,
// 11 ApplyPropertiesToItems, 12 RenameItem, 13 RenameItems, 14 MoveItem, 15 MoveItems,
// 16 CopyItem, 17 CopyItems, 18 DeleteItem, 19 DeleteItems, 20 NewItem,
// 21 PerformOperations, 22 GetAnyOperationsAborted
#[repr(C)]
pub struct FileOp { vtbl: *const usize, refs: AtomicU32, pub flags: u32, pub ops: Vec<Op>, pub aborted: bool, pub sink: usize }
enum Op { Copy(String, String), Move(String, String), Delete(String), Rename(String, String) }
static FO_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn fo_vt() -> *const usize {
    *FO_VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![fo_qi as usize, fo_addref as usize, fo_release as usize];
        let mut m: [usize; 20] = [fo_noop as usize; 20];
        m[0] = fo_advise as usize; m[1] = fo_unadvise as usize; m[2] = fo_set_flags as usize;
        m[5] = fo_set_owner as usize; m[8] = fo_apply_item as usize;
        m[9] = fo_rename_item as usize; m[11] = fo_move_item as usize; m[13] = fo_copy_item as usize;
        m[15] = fo_delete_item as usize; m[18] = fo_perform as usize; m[19] = fo_get_aborted as usize;
        v.extend_from_slice(&m);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn fo_qi(this: *mut FileOp, _riid: *const c_void, out: *mut *mut c_void) -> i32 { if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; } unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
extern "win64" fn fo_addref(this: *mut FileOp) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn fo_release(this: *mut FileOp) -> u32 { if this.is_null() { return 0; } let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1; if n == 0 { unsafe { drop(Box::from_raw(this)); } } n }
extern "win64" fn fo_noop(_this: *mut FileOp) -> i32 { 0 }
extern "win64" fn fo_advise(this: *mut FileOp, sink: usize, cookie: *mut u32) -> i32 { if !this.is_null() { unsafe { (*this).sink = sink; } } if !cookie.is_null() { unsafe { *cookie = 1; } } 0 }
extern "win64" fn fo_unadvise(this: *mut FileOp, _cookie: u32) -> i32 { if !this.is_null() { unsafe { (*this).sink = 0; } } 0 }
extern "win64" fn fo_set_flags(this: *mut FileOp, flags: u32) -> i32 { if !this.is_null() { unsafe { (*this).flags = flags; } } 0 }
extern "win64" fn fo_set_owner(this: *mut FileOp, _hwnd: u64) -> i32 { 0 }
extern "win64" fn fo_apply_item(this: *mut FileOp, _item: *mut c_void) -> i32 { 0 }
fn wstr(p: *const u16) -> String { if p.is_null() { return String::new(); } let mut n = 0usize; unsafe { while *p.add(n) != 0 { n += 1; } } String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) }) }
fn host_of(p: &str) -> String { windulator_desktop::host_path(p) }
extern "win64" fn fo_rename_item(this: *mut FileOp, item: *mut c_void, name: *const u16) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let path = if item.is_null() { String::new() } else { unsafe { let it = &*(item as *const crate::shell_modern::ShItem); it.path.clone() } };
    unsafe { (*this).ops.push(Op::Rename(path, wstr(name))); } 0
}
extern "win64" fn fo_move_item(this: *mut FileOp, item: *mut c_void, dest: *mut c_void) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let src = if item.is_null() { String::new() } else { unsafe { (*(item as *const crate::shell_modern::ShItem)).path.clone() } };
    let dst = if dest.is_null() { String::new() } else { unsafe { (*(dest as *const crate::shell_modern::ShItem)).path.clone() } };
    unsafe { (*this).ops.push(Op::Move(src, dst)); } 0
}
extern "win64" fn fo_copy_item(this: *mut FileOp, item: *mut c_void, dest: *mut c_void) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let src = if item.is_null() { String::new() } else { unsafe { (*(item as *const crate::shell_modern::ShItem)).path.clone() } };
    let dst = if dest.is_null() { String::new() } else { unsafe { (*(dest as *const crate::shell_modern::ShItem)).path.clone() } };
    unsafe { (*this).ops.push(Op::Copy(src, dst)); } 0
}
extern "win64" fn fo_delete_item(this: *mut FileOp, item: *mut c_void) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let src = if item.is_null() { String::new() } else { unsafe { (*(item as *const crate::shell_modern::ShItem)).path.clone() } };
    unsafe { (*this).ops.push(Op::Delete(src)); } 0
}
fn join_dest(dst: &str, src: &str) -> String {
    let name = src.rsplit(['\\', '/']).next().unwrap_or(src);
    if dst.ends_with('\\') || dst.ends_with('/') { format!("{dst}{name}") } else { format!("{dst}\\{name}") }
}
/// PerformOperations: executes queued copy/move/delete/rename in order; a
/// progress sink (IFileProgressSink: StartOperations@8? simplified: we call
/// the vtable's PostCopyItem@17 / PostMoveItem@20 / PostDeleteItem@23 if the
/// sink exposes them) receives per-item notifications.
extern "win64" fn fo_perform(this: *mut FileOp) -> i32 {
    if this.is_null() { return 0x8007_0057u32 as i32; }
    let (ops, flags, sink) = unsafe { (std::mem::take(&mut (*this).ops), (*this).flags, (*this).sink) };
    let mut ok = true;
    for op in ops {
        let r = match op {
            Op::Copy(s, d) => { let target = join_dest(&d, &s); let _ = windulator_sys::fs::create_dir_all(std::path::Path::new(&host_of(&target)).parent().unwrap_or(std::path::Path::new("/"))); windulator_sys::fs::copy(&host_of(&s), &host_of(&target)).is_ok() }
            Op::Move(s, d) => { let target = join_dest(&d, &s); windulator_sys::fs::create_dir_all(std::path::Path::new(&host_of(&target)).parent().unwrap_or(std::path::Path::new("/"))); windulator_sys::fs::rename(&host_of(&s), &host_of(&target)).is_ok() }
            Op::Delete(s) => windulator_sys::fs::remove_file(&host_of(&s)).is_ok() || windulator_sys::fs::remove_dir(&host_of(&s)).is_ok(),
            Op::Rename(s, n) => { let dir = std::path::Path::new(&host_of(&s)).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(); windulator_sys::fs::rename(&host_of(&s), &format!("{dir}/{n}")).is_ok() }
        };
        if !r { ok = false; }
        // Notify the sink when present (best-effort: vtable slot 17 PostCopyItem etc.)
        if sink != 0 {
            let vt = unsafe { *(sink as *const *const usize) };
            if !vt.is_null() {
                let post: extern "win64" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> i32 = unsafe { core::mem::transmute(*(vt.add(17))) };
                let _ = post(sink as *mut c_void, 0, core::ptr::null_mut(), core::ptr::null_mut());
            }
        }
    }
    if !ok { unsafe { (*this).aborted = true; } }
    if unsafe { (*this).aborted } { 0x8000_4005u32 as i32 } else { 0 }
}
extern "win64" fn fo_get_aborted(this: *mut FileOp) -> i32 { if this.is_null() { 0 } else { unsafe { (*this).aborted as i32 } } }
pub fn create_file_operation() -> *mut c_void {
    Box::into_raw(Box::new(FileOp { vtbl: fo_vt(), refs: AtomicU32::new(1), flags: 0, ops: Vec::new(), aborted: false, sink: 0 })) as *mut c_void
}

// ---- IShellItemImageFactory (thumbnail) ------------------------------------------------
// vtable: 0-2 IUnknown, 3 GetImage(SIZE, flags, HBITMAP*)
#[repr(C)]
pub struct ImageFactory { vtbl: *const usize, refs: AtomicU32, pub path: String }
static IF_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn if_vt() -> *const usize {
    *IF_VT.get_or_init(|| {
        let v: Vec<usize> = vec![if_qi as usize, if_addref as usize, if_release as usize, if_get_image as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn if_qi(this: *mut ImageFactory, _riid: *const c_void, out: *mut *mut c_void) -> i32 { if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; } unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
extern "win64" fn if_addref(this: *mut ImageFactory) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn if_release(this: *mut ImageFactory) -> u32 { if this.is_null() { return 0; } let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1; if n == 0 { unsafe { drop(Box::from_raw(this)); } } n }
/// GetImage(THIS, SIZE {cx, cy}, flags, HBITMAP *phbm): renders the file's
/// image (WIC decode -> scale to fit) into an HBITMAP; non-image files get a
/// 32x32 gray placeholder icon bitmap.  Returns S_OK with a real HBITMAP.
extern "win64" fn if_get_image(this: *mut ImageFactory, size: u64, _flags: u32, out: *mut u64) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let path = unsafe { (*this).path.clone() };
    // SIZE {LONG cx, LONG cy} (8 bytes) is passed by value in rdx.
    let (cx, cy) = ((size & 0xffff_ffff) as i32, (size >> 32) as i32);
    let (w, h) = (cx.max(1), cy.max(1));
    let host = host_of(&path);
    let mut px: Vec<u32> = Vec::new();
    if let Ok(data) = windulator_sys::fs::read(&host) {
        if let Some(img) = windulator_sys::codec::decode_image(&data) {
            // Decoded BGRA -> 0x00RRGGBB pixels scaled (nearest) to cx x cy.
            let (sw, sh) = (img.w.max(1), img.h.max(1));
            for y in 0..h { for x in 0..w {
                let sx = ((x as u64 * sw as u64) / w as u64) as u32; let sy = ((y as u64 * sh as u64) / h as u64) as u32;
                let o = ((sy * sw + sx) * 4) as usize;
                let (b, g, r) = (img.bgra[o] as u32, img.bgra[o+1] as u32, img.bgra[o+2] as u32);
                px.push((r << 16) | (g << 8) | b);
            } }
        }
    }
    if px.len() != (w * h) as usize { px = vec![0x0080_8080u32; (w * h) as usize]; }
    let hbm = crate::win32k::gdi_create_bitmap_pub(w, h, &px);
    unsafe { *out = hbm; }
    0
}
pub fn create_image_factory(path: &str) -> *mut c_void {
    Box::into_raw(Box::new(ImageFactory { vtbl: if_vt(), refs: AtomicU32::new(1), path: path.to_string() })) as *mut c_void
}

// ---- ITaskbarList / ITaskbarList3 ---------------------------------------------------------
// vtable: 0-2 IUnknown, 3 HrInit, 4 AddTab, 5 DeleteTab, 6 ActivateTab, 7 SetActiveAlt,
// 8 MarkFullscreenWindow, 9 SetProgressValue, 10 SetProgressState,
// 11 RegisterTab, 12 UnregisterTab, 13 SetTabOrder, 14 SetTabActive,
// 15 ThumbBarAddButtons, 16 ThumbBarUpdateButtons, 17 ThumbBarSetImageList,
// 18 SetOverlayIcon, 19 SetThumbnailTooltip, 20 SetThumbnailClip
#[repr(C)]
pub struct TaskbarList { vtbl: *const usize, refs: AtomicU32, pub hwnd: u64, pub progress: (u64, u64), pub state: u32, pub overlay: u64, pub tip: String, pub buttons: u32 }
static TB_VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn tb_vt() -> *const usize {
    *TB_VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![tb_qi as usize, tb_addref as usize, tb_release as usize];
        let mut m: [usize; 18] = [tb_noop as usize; 18];
        m[0] = tb_hr_init as usize; m[1] = tb_add_tab as usize; m[2] = tb_delete_tab as usize;
        m[3] = tb_activate_tab as usize; m[6] = tb_set_progress_value as usize; m[7] = tb_set_progress_state as usize;
        m[12] = tb_thumb_bar_add_buttons as usize; m[15] = tb_set_overlay_icon as usize; m[16] = tb_set_tooltip as usize;
        v.extend_from_slice(&m);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
static TB_STATE: std::sync::OnceLock<Mutex<HashMap<u64, (u64, u64, u32, u64, String, u32)>>> = std::sync::OnceLock::new();
fn tb_state() -> &'static Mutex<HashMap<u64, (u64, u64, u32, u64, String, u32)>> { TB_STATE.get_or_init(|| Mutex::new(HashMap::new())) }
extern "win64" fn tb_qi(this: *mut TaskbarList, _riid: *const c_void, out: *mut *mut c_void) -> i32 { if this.is_null() || out.is_null() { return 0x8000_4003u32 as i32; } unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
extern "win64" fn tb_addref(this: *mut TaskbarList) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
extern "win64" fn tb_release(this: *mut TaskbarList) -> u32 { if this.is_null() { return 0; } let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1; if n == 0 { unsafe { drop(Box::from_raw(this)); } } n }
extern "win64" fn tb_noop(_this: *mut TaskbarList) -> i32 { 0 }
extern "win64" fn tb_hr_init(_this: *mut TaskbarList) -> i32 { 0 }
extern "win64" fn tb_add_tab(_this: *mut TaskbarList, _hwnd: u64) -> i32 { 0 }
extern "win64" fn tb_delete_tab(_this: *mut TaskbarList, _hwnd: u64) -> i32 { 0 }
extern "win64" fn tb_activate_tab(_this: *mut TaskbarList, _hwnd: u64) -> i32 { 0 }
extern "win64" fn tb_set_progress_value(this: *mut TaskbarList, hwnd: u64, completed: u64, total: u64) -> i32 {
    { let mut g = tb_state().lock().unwrap(); let e = g.entry(hwnd).or_insert((0, 0, 0, 0, String::new(), 0)); e.0 = completed; e.1 = total; }
    if !this.is_null() { unsafe { (*this).progress = (completed, total); } } 0
}
extern "win64" fn tb_set_progress_state(this: *mut TaskbarList, hwnd: u64, state: u32) -> i32 {
    { let mut g = tb_state().lock().unwrap(); let e = g.entry(hwnd).or_insert((0, 0, 0, 0, String::new(), 0)); e.2 = state; }
    if !this.is_null() { unsafe { (*this).state = state; } } 0
}
extern "win64" fn tb_thumb_bar_add_buttons(this: *mut TaskbarList, hwnd: u64, _count: u32, _buttons: *mut c_void) -> i32 {
    { let mut g = tb_state().lock().unwrap(); let e = g.entry(hwnd).or_insert((0, 0, 0, 0, String::new(), 0)); e.5 += 1; } 0
}
extern "win64" fn tb_set_overlay_icon(this: *mut TaskbarList, hwnd: u64, icon: u64, desc: *const u16) -> i32 {
    { let mut g = tb_state().lock().unwrap(); let e = g.entry(hwnd).or_insert((0, 0, 0, 0, String::new(), 0)); e.3 = icon; e.4 = wstr(desc); }
    if !this.is_null() { unsafe { (*this).overlay = icon; } } 0
}
extern "win64" fn tb_set_tooltip(this: *mut TaskbarList, hwnd: u64, tip: *const u16) -> i32 {
    { let mut g = tb_state().lock().unwrap(); let e = g.entry(hwnd).or_insert((0, 0, 0, 0, String::new(), 0)); e.4 = wstr(tip); } 0
}
pub fn create_taskbar_list() -> *mut c_void {
    Box::into_raw(Box::new(TaskbarList { vtbl: tb_vt(), refs: AtomicU32::new(1), hwnd: 0, progress: (0, 0), state: 0, overlay: 0, tip: String::new(), buttons: 0 })) as *mut c_void
}
/// (completed, total, state, overlay icon, tooltip, thumbnail button batches) for hwnd.
pub fn taskbar_state(hwnd: u64) -> (u64, u64, u32, u64, String, u32) { tb_state().lock().unwrap().get(&hwnd).cloned().unwrap_or((0, 0, 0, 0, String::new(), 0)) }

pub fn shell32_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("DragAcceptFiles", drag_accept_files as usize),
        ("DragQueryFileW", drag_query_file_w as usize),
        ("DragQueryFileA", drag_query_file_a as usize),
        ("DragQueryPoint", drag_query_point as usize),
        ("DragFinish", drag_finish as usize),
    ]
}
pub fn ole32_exports() -> Vec<(&'static str, usize)> {
    vec![]
}
