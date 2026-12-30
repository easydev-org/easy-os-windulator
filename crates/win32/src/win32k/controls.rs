//! Common controls state, messages and rendering (split from win32k.rs).
use super::*;
use super::u32_get_dlg_item;

// ---- P3: common controls state & messages ----------------------------------
// ListView/TreeView/Toolbar/StatusBar/Progress/Tab are modelled as windows with
// a per-control item table; messages mutate the table and InvalidateRect
// triggers a repaint that renders the items into the control DC.

#[derive(Clone)]
pub(crate) struct LvItem { pub(crate) text: String, pub(crate) image: i32, pub(crate) state: u32, pub(crate) lparam: i64, pub(crate) cells: Vec<String> }
#[derive(Clone)]
pub(crate) struct TvItem { pub(crate) text: String, pub(crate) children: Vec<u64>, pub(crate) expanded: bool, pub(crate) state: u32 }
#[derive(Clone)]
pub(crate) struct ToolBtn { pub(crate) id: u32, pub(crate) text: String, pub(crate) state: u32 }
#[derive(Clone)]
pub(crate) struct TabItem { pub(crate) text: String }

#[derive(Default)]
pub(crate) struct ControlData {
    pub(crate) lv_items: Vec<LvItem>,
    pub(crate) lv_sel: Vec<usize>,
    pub(crate) lv_cols: Vec<String>,
    pub(crate) tv_items: HashMap<u64, TvItem>,
    pub(crate) tv_root: u64,
    pub(crate) tb_buttons: Vec<ToolBtn>,
    pub(crate) sb_parts: Vec<String>,
    pub(crate) sb_text: String,
    pub(crate) progress: (i32, i32, i32), // pos, min, max
    pub(crate) tabs: Vec<TabItem>,
    pub(crate) tab_sel: usize,
    pub(crate) edit_text: String,
    pub(crate) caret: usize,
    pub(crate) checked: bool,
    pub(crate) scroll_pos: i32,
    pub(crate) cb_items: Vec<String>,
    pub(crate) cb_sel: i32,
    pub(crate) cb_dropped: bool,
    pub(crate) tv_sel: u64,
}

pub(crate) fn ctl_of(cl: &str) -> bool {
    matches!(cl, "button" | "edit" | "static" | "listbox" | "combobox" | "syslistview32" | "systreeview32"
        | "toolbarwindow32" | "msctls_statusbar32" | "msctls_progress32" | "msctls_trackbar32" | "systabcontrol32"
        | "msctls_hotkey32" | "msctls_updown32" | "systoolbar32")
}

pub(crate) fn control_data(hwnd: u64) -> Option<&'static mut ControlData> {
    // Control state is shared by the window manager and every thread that
    // sends messages to the control; guard the map with a mutex.
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, usize>>> = std::sync::OnceLock::new();
    let map = MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut m = map.lock().unwrap();
    let p = *m.entry(hwnd).or_insert_with(|| Box::into_raw(Box::new(ControlData::default())) as usize);
    Some(unsafe { &mut *(p as *mut ControlData) })
}

// control notification helper
pub(crate) fn notify_parent(hwnd: u64, code: u32) {
    let (parent, id) = { let kk = k().lock().unwrap(); match kk.windows.get(&hwnd) { Some(w) => (w.parent, w.id), None => return } };
    if std::env::var_os("WINDULATOR_TRACE_NOTIFY").is_some() { eprintln!("[notify] hwnd={:#x} code={:#x} id={:#x} -> parent={:#x}", hwnd, code, id, parent); }
    if parent == 0 { return; }
    let (h, w) = (hwnd, id as u64);
    let packed = ((code as u64) << 16) | (id as u64);
    let mut kk = k().lock().unwrap();
    kk.post(parent, 0x0111 /* WM_COMMAND */, packed, h as i64);
    let _ = w;
}

pub(crate) extern "win64" fn u32_create_font_indirect_w(_lplf: *const c_void) -> u64 { 0x4000_0001 }
pub(crate) extern "win64" fn u32_create_font_w(_h: i32, _w: i32, _esc: i32, _ori: i32, _wt: i32, _it: u32, _ul: u32,
    _str: u32, _ca: u32, _cp: u32, _q: u32, _pf: *const u16, _a13: u32, _a14: u32) -> u64 { 0x4000_0002 }

pub(crate) extern "win64" fn u32_dlg_get_item_text_a(dlg: HWND, id: i64, buf: *mut u8, max: i32) -> u32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() || buf.is_null() || max <= 0 { return 0; }
    let s = unsafe { ctl_of_hwnd(h as usize as u64) };
    let b = s.as_bytes();
    let n = b.len().min(max as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}
pub(crate) fn ctl_text_of(hwnd: u64) -> String {
    let kk = k().lock().unwrap();
    let (cls, title) = match kk.windows.get(&hwnd) { Some(w) => (w.class.clone(), w.title.clone()), None => return String::new() };
    drop(kk);
    if cls == "edit" {
        let _ = control_data(hwnd);
        // edit text is stored in the window title for simplicity
    }
    title
}
unsafe fn ctl_of_hwnd(hwnd: u64) -> String { ctl_text_of(hwnd) }


// ---- P3: control message routing -------------------------------------------
pub(crate) fn control_class(hwnd: u64) -> String {
    k().lock().unwrap().windows.get(&hwnd).map(|w| w.class.clone()).unwrap_or_default()
}
fn populate_lv_dispinfo(hwnd: u64) {
    let (parent, id, rows, cols) = {
        let kk = k().lock().unwrap();
        let (p, id) = kk.windows.get(&hwnd).map(|w| (w.parent, w.id)).unwrap_or((0, 0));
        let c = match control_data(hwnd) { Some(c) => c, None => return };
        (p, id, c.lv_items.len(), c.lv_cols.len().max(1))
    };
    if parent == 0 || rows == 0 { return; }
    let mut fills: Vec<(usize, usize, String)> = Vec::new();
    for i in 0..rows {
        let (empty, existing) = { let c = control_data(hwnd).unwrap(); let it = &c.lv_items[i]; (it.text.is_empty() && it.cells.is_empty(), it.cells.len()) };
        if !empty && existing >= cols { continue; }
        for sub in 0..cols {
            let mut di = [0u8; 112];
            unsafe {
                *(di.as_mut_ptr() as *mut u64) = hwnd;
                *(di.as_mut_ptr().add(8) as *mut u64) = id as u64;
                *(di.as_mut_ptr().add(16) as *mut i32) = -177; // LVN_GETDISPINFOW
            }
            let item = unsafe { di.as_mut_ptr().add(24) };
            unsafe { *(item as *mut u32) = 1; *(item.add(4) as *mut i32) = i as i32; *(item.add(8) as *mut i32) = sub as i32; }
            let item_lparam = { let c = control_data(hwnd).unwrap(); c.lv_items.get(i).map(|it| it.lparam).unwrap_or(0) };
            let mut textbuf = [0u16; 260];
            unsafe { *(item.add(24) as *mut *mut u16) = textbuf.as_mut_ptr(); *(item.add(32) as *mut i32) = 260; *(item.add(40) as *mut i64) = item_lparam; *(item.add(12) as *mut u32) = 2; }
            send_message_inner(parent, 0x004E /* WM_NOTIFY */, 0, di.as_ptr() as i64);
            let s = unsafe { win64_wstr(textbuf.as_ptr()) };
            fills.push((i, sub, s));
        }
    }
    if let Some(c) = control_data(hwnd) {
        for (i, sub, s) in fills {
            if let Some(it) = c.lv_items.get_mut(i) {
                if it.cells.len() <= sub { it.cells.resize(sub + 1, String::new()); }
                it.cells[sub] = s;
            }
        }
    }
}

pub(crate) fn control_message(hwnd: u64, msg: u32, w: u64, l: i64) -> Option<i64> {
    let cls = control_class(hwnd);
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() && msg != 0x000D && msg != 0x000C { eprintln!("[gui] ctl hwnd={:#x} cls={:?} msg={:#x} w={:#x} l={:#x}", hwnd, cls, msg, w, l); }
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() && msg == 0x4E { eprintln!("[gui] WM_NOTIFY hwnd={:#x} cls={:?} l={:#x}", hwnd, cls, l); }
    if !ctl_of(&cls) && cls != "button" && cls != "edit" { return None; }
    if msg == 0x000f && cls == "syslistview32" {
        populate_lv_dispinfo(hwnd);
        // Owner-data list views receive their item text during WM_PAINT; the
        // composited frame must pick it up (invalidate/repaint the list).
        k().lock().unwrap().composite();
        return Some(0);
    }
    if cls == "edit" { if let Some(r) = edit_message(hwnd, msg, w, l) { return Some(r); } }
    if msg == 0x000D { // WM_GETTEXT
        let text = ctl_text_of(hwnd);
        let wbuf = l as *mut u16;
        let wlen: Vec<u16> = text.encode_utf16().collect();
        if !wbuf.is_null() && w > 0 {
            let n = wlen.len().min(w as usize - 1);
            unsafe { core::ptr::copy_nonoverlapping(wlen.as_ptr(), wbuf, n); *wbuf.add(n) = 0; }
        }
        return Some(wlen.len() as i64);
    }
    if msg == 0x000C { // WM_SETTEXT
        let p = l as *const u16;
        let s = if p.is_null() { String::new() } else { unsafe { win64_wstr(p) } };
        let mut g = k().lock().unwrap();
        if let Some(win) = g.windows.get_mut(&hwnd) { win.title = s; }
        return Some(1);
    }
    // Dispatch by message ranges (avoids const-expr patterns).
    const LVM_FIRST: u32 = 0x1000;
    const TVM_FIRST: u32 = 0x1100;
    const TCM_FIRST: u32 = 0x1300;
    const WM_USER: u32 = 0x400;
    if msg == LVM_FIRST + 4 { return Some(lv_get_item_count(hwnd as HWND) as i64); }
    if msg == LVM_FIRST + 7 { return Some(lv_insert_item_a(hwnd as HWND, w as i32, l as *const u8) as i64); }
    if msg == LVM_FIRST + 77 { return Some(lv_insert_item_w(hwnd as HWND, w as i32, l as *const u8) as i64); }
    if msg == LVM_FIRST + 45 { return Some(lv_get_item_text_a(hwnd as HWND, w as i32, l as *mut u8) as i64); }
    if msg == LVM_FIRST + 115 { return Some(lv_get_item_text_w(hwnd as HWND, w as i32, l as *mut u8) as i64); }
    if msg == LVM_FIRST + 46 || msg == LVM_FIRST + 116 {
        let it = l as *const u8;
        if it.is_null() { return Some(0); }
        let sub = unsafe { *(it.add(8) as *const i32) }.max(0) as usize;
        let wide = msg == LVM_FIRST + 116;
        let psz = unsafe { *(it.add(24) as *const *const u8) } as usize;
        let text = if psz < 0x10000 { String::new() } else if wide { unsafe { win64_wstr(psz as *const u16) } } else { unsafe { win64_cstr(psz as *const u8) } };
        if let Some(c) = control_data(hwnd) {
            if let Some(item) = c.lv_items.get_mut(w as usize) {
                if sub == 0 { item.text = text.clone(); }
                if item.cells.len() <= sub { item.cells.resize(sub + 1, String::new()); }
                item.cells[sub] = text;
                return Some(1);
            }
        }
        return Some(0);
    }
    if msg == LVM_FIRST + 43 {
        let p = l as *const u8;
        if p.is_null() { return Some(0); }
        let (st, mask) = unsafe { (*(p.add(12) as *const u32), *(p.add(16) as *const u32)) };
        return Some(lv_set_item_state(hwnd as HWND, w as i32, st, mask) as i64);
    }
    if msg == LVM_FIRST + 44 { return Some(lv_get_item_state(hwnd as HWND, w as i32, l as u32) as i64); }
    if msg == LVM_FIRST + 50 { return Some(lv_get_selected_count(hwnd as HWND) as i64); }
    if msg == LVM_FIRST + 12 {
        let start = w as i32; let flags = l as u32;
        if flags & 2 != 0 && start < 0 { return Some(lv_get_selected_item(hwnd as HWND, 0) as i64); }
        let cnt = lv_get_item_count(hwnd as HWND);
        let next = if start < 0 { 0 } else { start + 1 };
        return Some(if next < cnt { next as i64 } else { -1 });
    }
    if msg == LVM_FIRST + 8 { return Some(lv_delete_item(hwnd as HWND, w as i32) as i64); }
    if msg == LVM_FIRST + 9 { return Some(lv_delete_all_items(hwnd as HWND) as i64); }
    if msg == LVM_FIRST + 27 { return Some(lv_insert_column_a(hwnd as HWND, w as i32, l as *const u8) as i64); }
    if msg == LVM_FIRST + 97 { return Some(lv_insert_column_w(hwnd as HWND, w as i32, l as *const u8) as i64); }
    if msg == LVM_FIRST + 47 {
        // LVM_SETITEMCOUNT: in owner-data mode (LVS_OWNERDATA) the list does
        // not own item text; the control keeps the count and asks the app via
        // LVN_GETDISPINFO.  Our lv_items vec must still be sized so the
        // control summary / rendering can show rows.
        lv_set_item_count(hwnd as HWND, w as i32);
        if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] LVM_SETITEMCOUNT hwnd={:#x} n={}", hwnd, w as i32); }
        return Some(lv_get_item_count(hwnd as HWND) as i64);
    }
    if msg == LVM_FIRST + 19 { return Some(lv_ensure_visible(hwnd as HWND, w as i32, l as i32) as i64); }
    if msg == TVM_FIRST + 50 { return Some(tv_insert_item_w(hwnd as HWND, l as *mut u8) as i64); }
    if msg == TVM_FIRST + 0 { return Some(tv_insert_item_a(hwnd as HWND, l as *mut u8) as i64); }
    if msg == TVM_FIRST + 62 || msg == TVM_FIRST + 12 { return Some(tv_get_item_w(hwnd as HWND, l as *mut u8) as i64); }
    if msg == TVM_FIRST + 1 { return Some(tv_delete_item(hwnd as HWND, l as u64) as i64); }
    if msg == TVM_FIRST + 5 { return Some(tv_get_count(hwnd as HWND) as i64); }
    if msg == TVM_FIRST + 2 { return Some(tv_expand(hwnd as HWND, l as u64, w as u32) as i64); }
    if msg == TVM_FIRST + 11 { return Some(tv_select_item(hwnd as HWND, l as u64) as i64); }
    if msg == TVM_FIRST + 10 { return Some(tv_get_next_item(hwnd as HWND, l as u64, w as u32) as i64); }
    if msg == TVM_FIRST + 3 { return Some(tv_get_selection(hwnd as HWND) as i64); }
    if msg == WM_USER + 68 || msg == WM_USER + 20 { return Some(tb_add_buttons_w(hwnd as HWND, w as i32, l as *const u8) as i64); }
    if msg == WM_USER + 17 { return Some(tb_set_state(hwnd as HWND, w as u32, l as u32) as i64); }
    if msg == WM_USER + 18 { return Some(tb_get_state(hwnd as HWND, w as u32) as i64); }
    if msg == WM_USER + 24 { return Some(guard_ctl(hwnd, |c| c.tb_buttons.len() as i64).unwrap_or(0)); }
    if msg == WM_USER + 11 {
        let r = sb_set_text_w(hwnd as HWND, w as i32, l as *const u16);
        if w == 0 {
            let p = l as *const u16;
            let s = if p.is_null() { String::new() } else { unsafe { win64_wstr(p) } };
            if let Some(win) = k().lock().unwrap().windows.get_mut(&hwnd) { win.title = s; }
        }
        return Some(r as i64);
    }
    if msg == WM_USER + 4 { return Some(sb_set_parts(hwnd as HWND, w as i32, l as *const i32) as i64); }
    if cls == "msctls_progress32" {
        if msg == WM_USER + 1 { return Some(progress_set_range(hwnd as HWND, (l & 0xffff) as i16 as i32, ((l >> 16) & 0xffff) as i16 as i32) as i64); }
        if msg == WM_USER + 6 { return Some(progress_set_range(hwnd as HWND, l as i32, (l >> 32) as i32) as i64); }
        if msg == WM_USER + 2 { return Some(progress_set_pos(hwnd as HWND, w as i32) as i64); }
        if msg == WM_USER + 8 { return Some(guard_ctl(hwnd, |c| c.progress.0 as i64).unwrap_or(0)); }
    }
    if msg == TCM_FIRST + 62 || msg == TCM_FIRST + 7 { return Some(tab_insert_item_w(hwnd as HWND, w as i32, l as *const u8) as i64); }
    if msg == TCM_FIRST + 4 { return Some(tab_get_item_count(hwnd as HWND) as i64); }
    if msg == TCM_FIRST + 11 { return Some(tab_get_cur_sel(hwnd as HWND) as i64); }
    if msg == TCM_FIRST + 12 { return Some(tab_set_cur_sel(hwnd as HWND, w as i32) as i64); }
    if msg == TCM_FIRST + 60 || msg == TCM_FIRST + 5 {
        let p = l as *mut u8;
        if p.is_null() { return Some(0); }
        let idx = w as usize;
        let text = guard_ctl(hwnd, |c| c.tabs.get(idx).map(|t| t.text.clone()).unwrap_or_default()).unwrap_or_default();
        unsafe {
            let psz = *(p.add(16) as *const *mut u16);
            let cch = *(p.add(24) as *const i32);
            let wlen: Vec<u16> = text.encode_utf16().collect();
            if !psz.is_null() && cch > 0 {
                let n = wlen.len().min(cch as usize - 1);
                core::ptr::copy_nonoverlapping(wlen.as_ptr(), psz, n);
                *psz.add(n) = 0;
            }
        }
        return Some(1);
    }
    if msg == TCM_FIRST + 61 || msg == TCM_FIRST + 6 { return Some(1); }
    if msg == TCM_FIRST + 9 { guard_ctl(hwnd, |c| c.tabs.clear()); return Some(1); }
    // ---- P1-b ComboBox messages (CB_* at 0x0140..) ----
    if (cls == "combobox" || cls == "comboboxex32") && msg == 0x020A {
        // Wheel over a combobox: change selection by one (CBN_SELCHANGE).
        let delta = ((w >> 16) as i16) as i32;
        let c = control_data(hwnd).unwrap();
        if !c.cb_items.is_empty() && delta != 0 {
            let step = if delta > 0 { -1 } else { 1 };
            let cur = if c.cb_sel < 0 { 0 } else { c.cb_sel };
            let next = (cur + step).clamp(0, c.cb_items.len() as i32 - 1);
            if next != c.cb_sel {
                c.cb_sel = next;
                let t = c.cb_items[next as usize].clone();
                if let Some(win) = k().lock().unwrap().windows.get_mut(&hwnd) { win.title = t; }
                notify_parent(hwnd, 1);
            }
        }
        return Some(0);
    }
    if (cls == "syslistview32" || cls == "systreeview32") && msg == 0x020A {
        // Wheel over list/tree: scroll_pos moves by 3 rows; repaint.
        let delta = ((w >> 16) as i16) as i32;
        let c = control_data(hwnd).unwrap();
        c.scroll_pos = (c.scroll_pos - delta / 120 * 3).max(0);
        k().lock().unwrap().composite();
        return Some(0);
    }
    if cls == "combobox" || cls == "comboboxex32" {
        const CB_ADDSTRING: u32 = 0x0143;
        const CB_DELETESTRING: u32 = 0x0144;
        const CB_GETCOUNT: u32 = 0x0146;
        const CB_GETCURSEL: u32 = 0x0147;
        const CB_GETLBTEXT: u32 = 0x0148;
        const CB_GETLBTEXTLEN: u32 = 0x0149;
        const CB_INSERTSTRING: u32 = 0x014A;
        const CB_RESETCONTENT: u32 = 0x014B;
        const CB_FINDSTRING: u32 = 0x014C;
        const CB_SETCURSEL: u32 = 0x014E;
        const CB_SHOWDROPDOWN: u32 = 0x014F;
        const CB_GETDROPPEDCONTROLRECT: u32 = 0x0152;
        const CB_SETDROPPEDWIDTH: u32 = 0x0160;
        let wide = msg == CB_ADDSTRING || msg == CB_INSERTSTRING || msg == CB_GETLBTEXT || msg == CB_GETLBTEXTLEN || msg == CB_FINDSTRING;
        // In-memory CB_ADDSTRING uses the window's title text; the W/A variants
        // take the string from lParam.  Detect by message: CB_ADDSTRING is the
        // ANSI form, CB_ADDSTRINGW? Windows has no W suffix; for Unicode
        // windows the string pointer is UTF-16 (we treat all as UTF-16 when
        // the window is a Unicode control, i.e. always for combobox here).
        match msg {
            CB_ADDSTRING | CB_INSERTSTRING => {
                let text = if l == 0 { String::new() } else { unsafe { win64_wstr(l as *const u16) } };
                let c = control_data(hwnd).unwrap();
                let idx = if msg == CB_INSERTSTRING { (w as i32).clamp(0, c.cb_items.len() as i32) as usize } else { c.cb_items.len() };
                c.cb_items.insert(idx, text);
                return Some(if c.cb_sel < 0 && msg == CB_ADDSTRING { -1 } else { idx as i64 });
            }
            CB_DELETESTRING => {
                let c = control_data(hwnd).unwrap();
                let i = w as i32;
                if i >= 0 && (i as usize) < c.cb_items.len() {
                    c.cb_items.remove(i as usize);
                    if c.cb_sel == i { c.cb_sel = -1; } else if c.cb_sel > i { c.cb_sel -= 1; }
                    return Some(c.cb_items.len() as i64);
                }
                return Some(-1);
            }
            CB_GETCOUNT => return Some(control_data(hwnd).unwrap().cb_items.len() as i64),
            CB_GETCURSEL => return Some(control_data(hwnd).unwrap().cb_sel as i64),
            CB_GETLBTEXT => {
                let c = control_data(hwnd).unwrap();
                let i = w as i32;
                let text = if i >= 0 { c.cb_items.get(i as usize).cloned().unwrap_or_default() } else { String::new() };
                let p = l as *mut u16;
                if !p.is_null() {
                    let wv: Vec<u16> = text.encode_utf16().collect();
                    unsafe { core::ptr::copy_nonoverlapping(wv.as_ptr(), p, wv.len()); *p.add(wv.len()) = 0; }
                }
                return Some(text.encode_utf16().count() as i64);
            }
            CB_GETLBTEXTLEN => {
                let c = control_data(hwnd).unwrap();
                let i = w as i32;
                return Some(c.cb_items.get(i.max(0) as usize).map(|s| s.encode_utf16().count() as i64).unwrap_or(-1));
            }
            CB_RESETCONTENT => { let c = control_data(hwnd).unwrap(); c.cb_items.clear(); c.cb_sel = -1; c.cb_dropped = false; return Some(0); }
            CB_FINDSTRING => {
                let c = control_data(hwnd).unwrap();
                let pat = if l == 0 { String::new() } else { unsafe { win64_wstr(l as *const u16) } };
                let start = (w as i32) + 1;
                for k in 0..c.cb_items.len() {
                    let i = (start as usize + k) % c.cb_items.len();
                    if c.cb_items[i].to_lowercase().starts_with(&pat.to_lowercase()) { return Some(i as i64); }
                }
                return Some(-1);
            }
            CB_SETCURSEL => {
                let c = control_data(hwnd).unwrap();
                let i = w as i32;
                let ok = i == -1 || (i >= 0 && (i as usize) < c.cb_items.len());
                if !ok { return Some(-1); }
                let changed = c.cb_sel != i;
                c.cb_sel = i;
                if changed { notify_parent(hwnd, 1 /* CBN_SELCHANGE */); }
                let t = if i >= 0 { c.cb_items[i as usize].clone() } else { String::new() };
                if let Some(win) = k().lock().unwrap().windows.get_mut(&hwnd) { win.title = t; }
                return Some(i as i64);
            }
            CB_SHOWDROPDOWN => { let c = control_data(hwnd).unwrap(); c.cb_dropped = w != 0; return Some(1); }
            CB_SETDROPPEDWIDTH => { return Some(0); }
            CB_GETDROPPEDCONTROLRECT => {
                let r = l as *mut i32;
                if !r.is_null() {
                    let (x, y, w_, h) = k().lock().unwrap().windows.get(&hwnd).map(|w| (w.rect.0, w.rect.1, w.rect.2 - w.rect.0, w.rect.3 - w.rect.1)).unwrap_or((0, 0, 100, 24));
                    let c = control_data(hwnd).unwrap();
                    let rows = if c.cb_dropped { c.cb_items.len() as i32 } else { 0 };
                    unsafe { *r = x; *r.add(1) = y; *r.add(2) = x + w_; *r.add(3) = y + h + rows * 18; }
                }
                return Some(1);
            }
            _ => {}
        }
        let _ = (wide,);
    }
    if cls == "systreeview32" && msg == 0x0100 {
        // P1-c keyboard navigation in the tree: up/down move the selection
        // between visible items; left/right collapse/expand.
        let c = control_data(hwnd).unwrap();
        let mut items: Vec<u64> = c.tv_items.keys().copied().collect();
        items.sort();
        if items.is_empty() { return Some(0); }
        let cur = c.tv_sel;
        let pos = items.iter().position(|&h| h == cur).unwrap_or(0);
        let next = match w as u32 {
            0x28 /* VK_DOWN */ => (pos + 1).min(items.len() - 1),
            0x26 /* VK_UP */ => pos.saturating_sub(1),
            0x24 /* VK_HOME */ => 0,
            0x23 /* VK_END */ => items.len() - 1,
            0x27 /* VK_RIGHT */ => { if cur != 0 { tv_expand(hwnd as HWND, cur, 2); } pos }
            0x25 /* VK_LEFT */ => { if cur != 0 { tv_expand(hwnd as HWND, cur, 1); } pos }
            _ => pos,
        };
        let h = items[next];
        if h != cur {
            c.tv_sel = h;
            if let Some(it) = c.tv_items.get_mut(&h) { it.state |= 2; }
            notify_parent(hwnd, 0xFFFF_F9F0 /* TVN_SELCHANGEDW */);
            k().lock().unwrap().composite();
        }
        return Some(0);
    }
    if cls == "button" && msg == 0x00F0 { return Some(button_get_check(hwnd as HWND) as i64); }
    if cls == "button" && msg == 0x00F1 { return Some(button_set_check(hwnd as HWND, w as i32) as i64); }
    if cls == "button" && msg == 0x00F5 /* BM_CLICK */ {
        let cur = button_get_check(hwnd as HWND);
        button_set_check(hwnd as HWND, if cur != 0 { 0 } else { 1 });
        notify_parent(hwnd, 0 /* BN_CLICKED */);
        return Some(0);
    }
    // Keyboard navigation for controls.
    if msg == 0x0100 /* WM_KEYDOWN */ {
        match cls.as_str() {
            "systabcontrol32" => {
                let count = tab_get_item_count(hwnd as HWND);
                let cur = tab_get_cur_sel(hwnd as HWND);
                let next = match w as u32 {
                    0x27 /* VK_RIGHT */ => if count > 0 { (cur + 1) % count } else { 0 },
                    0x25 /* VK_LEFT */ => if count > 0 { (cur - 1 + count) % count } else { 0 },
                    _ => cur,
                };
                tab_set_cur_sel(hwnd as HWND, next);
                return Some(0);
            }
            "syslistview32" => {
                let count = lv_get_item_count(hwnd as HWND);
                let cur = lv_get_selected_item(hwnd as HWND, 0);
                let next = match w as u32 {
                    0x28 /* VK_DOWN */ => if cur + 1 < count { cur + 1 } else { cur },
                    0x26 /* VK_UP */ => if cur > 0 { cur - 1 } else { 0 },
                    0x24 /* VK_HOME */ => 0,
                    0x23 /* VK_END */ => (count - 1).max(0),
                    _ => cur,
                };
                if next >= 0 && next < count {
                    lv_set_item_state(hwnd as HWND, cur, 0, 2);
                    lv_set_item_state(hwnd as HWND, next, 2, 2);
                }
                return Some(0);
            }
            "msctls_progress32" => {
                let delta = if w as u32 == 0x27 || w as u32 == 0x28 { 1 } else if w as u32 == 0x25 || w as u32 == 0x26 { -1 } else { 0 };
                if delta != 0 {
                    if let Some(c) = control_data(hwnd) { c.progress.0 = (c.progress.0 + delta).clamp(c.progress.1, c.progress.2); }
                }
                return Some(0);
            }
            _ => {}
        }
    }
    // Mouse clicks inside controls.
    if msg == 0x0201 /* WM_LBUTTONDOWN */ || msg == 0x0202 /* WM_LBUTTONUP */ {
        let x = (l & 0xffff) as i16 as i32;
        let y = ((l >> 16) & 0xffff) as i16 as i32;
        match cls.as_str() {
            "syslistview32" => {
                if let Some(c) = control_data(hwnd) {
                    let mut row_y = if c.lv_cols.is_empty() { 4 } else { 26 };
                    for (i, _) in c.lv_items.iter().enumerate() {
                        if y >= row_y && y < row_y + 18 {
                            if msg == 0x0201 {
                                c.lv_sel.clear();
                                for it in c.lv_items.iter_mut() { it.state &= !2; }
                                c.lv_sel.push(i);
                                c.lv_items[i].state |= 2;
                                // Send LVN_ITEMCHANGED (WM_NOTIFY, NMHDR) to the parent so
                                // apps like 7zFM update their selection/status bar.
                                let parent = k().lock().unwrap().windows.get(&hwnd).map(|w| w.parent).unwrap_or(0);
                                if parent != 0 {
                                    let id = k().lock().unwrap().windows.get(&hwnd).map(|w| w.id).unwrap_or(0);
                                    let mut nmhdr = [0u8; 32];
                                    unsafe {
                                        *(nmhdr.as_mut_ptr() as *mut u64) = hwnd;
                                        *(nmhdr.as_mut_ptr().add(8) as *mut u64) = id as u64;
                                        *(nmhdr.as_mut_ptr().add(16) as *mut i32) = -101; // LVN_ITEMCHANGED
                                        // NMLISTVIEW: NMHDR(24) + iItem(4) + iSubItem(4) = 32; newState at 44, oldState at 48, changed at 52
                                    }
                                    let mut nmlv = [0u8; 64];
                                    nmlv[..24].copy_from_slice(&nmhdr[..24]);
                                    unsafe {
                                        *(nmlv.as_mut_ptr().add(24) as *mut i32) = i as i32;
                                        *(nmlv.as_mut_ptr().add(32) as *mut u32) = 2; // uNewState LVIS_SELECTED
                                        *(nmlv.as_mut_ptr().add(36) as *mut u32) = 0;
                                        *(nmlv.as_mut_ptr().add(40) as *mut u32) = 0xF000; // uChanged LVIF_STATE
                                    }
                                    // Must drop the control_data borrow before SendMessage (locks k()).
                                    let _ = c;
                                    send_message_inner(parent, 0x004E, 0, nmlv.as_ptr() as i64);
                                }
                            }
                            break;
                        }
                        row_y += 18;
                    }
                }
                return Some(0);
            }
            "systabcontrol32" => {
                if msg == 0x0201 {
                    if let Some(c) = control_data(hwnd) {
                        let idx = (x / 72) as usize;
                        if idx < c.tabs.len() { c.tab_sel = idx; notify_parent(hwnd, 0xFFFF_FDD9 /* TCN_SELCHANGE */); }
                    }
                }
                return Some(0);
            }
            "toolbarwindow32" | "systoolbar32" => {
                if msg == 0x0201 {
                    let idx = (x - 4) / 26;
                    let id = control_data(hwnd).and_then(|c| c.tb_buttons.get(idx.max(0) as usize).map(|b| b.id));
                    if let Some(id) = id { notify_parent(hwnd, id); }
                }
                return Some(0);
            }
            "button" => {
                if msg == 0x0201 {
                    let cur = button_get_check(hwnd as HWND);
                    button_set_check(hwnd as HWND, if cur != 0 { 0 } else { 1 });
                    notify_parent(hwnd, 0);
                }
                return Some(0);
            }
            "combobox" | "comboboxex32" => {
                if msg == 0x0201 {
                    let c = control_data(hwnd).unwrap();
                    if c.cb_dropped {
                        let idx = ((y - 24) / 18) as i32;
                        if idx >= 0 && (idx as usize) < c.cb_items.len() {
                            let changed = c.cb_sel != idx;
                            c.cb_sel = idx;
                            c.cb_dropped = false;
                            let t = c.cb_items[idx as usize].clone();
                            if let Some(win) = k().lock().unwrap().windows.get_mut(&hwnd) { win.title = t; }
                            if changed { notify_parent(hwnd, 1 /* CBN_SELCHANGE */); }
                            k().lock().unwrap().composite();
                        } else {
                            c.cb_dropped = false;
                        }
                    } else {
                        c.cb_dropped = true;
                    }
                }
                return Some(0);
            }
            "systreeview32" => {
                if msg == 0x0201 {
                    let c = control_data(hwnd).unwrap();
                    let mut items: Vec<u64> = c.tv_items.keys().copied().collect();
                    items.sort();
                    let idx = ((y - 4) / 18) as usize;
                    if idx < items.len() {
                        let h = items[idx];
                        c.tv_sel = h;
                        for (k, it) in c.tv_items.iter_mut() { if *k == h { it.state |= 2; } else { it.state &= !2; } }
                        notify_parent(hwnd, 0xFFFF_F9F0 /* TVN_SELCHANGEDW */);
                        k().lock().unwrap().composite();
                    }
                }
                return Some(0);
            }
            "msctls_progress32" => {
                if msg == 0x0201 {
                    if let Some(c) = control_data(hwnd) {
                        let (w_, _h) = { let kk = k().lock().unwrap(); kk.windows.get(&hwnd).map(|w| (w.client.2 - w.client.0, 0)).unwrap_or((100, 0)) };
                        let span = (c.progress.2 - c.progress.1).max(1);
                        let frac = (x.clamp(0, w_.max(1)) as f32) / (w_.max(1) as f32);
                        c.progress.0 = c.progress.1 + (frac * span as f32) as i32;
                    }
                }
                return Some(0);
            }
            _ => {}
        }
    }
    None
}
// ---- ListView --------------------------------------------------------------
pub(crate) extern "win64" fn lv_get_item_count(hwnd: HWND) -> i32 {
    control_data(hwnd as u64).map(|c| c.lv_items.len() as i32).unwrap_or(0)
}
pub(crate) extern "win64" fn lv_set_item_count(hwnd: HWND, n: i32) {
    if let Some(c) = control_data(hwnd as u64) {
        let n = n.max(0) as usize;
        c.lv_items.resize_with(n, || LvItem { text: String::new(), image: 0, state: 0, lparam: 0, cells: Vec::new() });
    }
    notify_parent(hwnd as u64, 0);
}
pub(crate) extern "win64" fn lv_insert_item_a(hwnd: HWND, idx: i32, item: *const u8) -> i32 {
    if item.is_null() { return -1; }
    unsafe {
        // LVITEMA x64: mask@0 (4), iItem@4, iSubItem@8, state@12, stateMask@16,
        // pszText@24, cchTextMax@32, iImage@36, lParam@40
        let psz = *(item.add(24) as *const *const u8) as usize;
        let text = if psz < 0x10000 { String::new() } else { win64_cstr(psz as *const u8) };
        let image = *(item.add(36) as *const i32);
        let lparam = *(item.add(40) as *const i64);
        if let Some(c) = control_data(hwnd as u64) {
            let at = if idx < 0 || idx as usize > c.lv_items.len() { c.lv_items.len() } else { idx as usize };
            c.lv_items.insert(at, LvItem { text, image, state: 0, lparam, cells: Vec::new() });
            return at as i32;
        }
    }
    -1
}
pub(crate) extern "win64" fn lv_insert_item_w(hwnd: HWND, idx: i32, item: *const u8) -> i32 {
    if item.is_null() { return -1; }
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] lv_insert_item_w hwnd={:p} idx={}", hwnd, idx); }
    unsafe {
        let psz = *(item.add(24) as *const *const u16) as usize;
        let text = if psz < 0x10000 { String::new() } else { win64_wstr(psz as *const u16) };
        let image = *(item.add(36) as *const i32);
        let lparam = *(item.add(40) as *const i64);
        if let Some(c) = control_data(hwnd as u64) {
            let at = if idx < 0 || idx as usize > c.lv_items.len() { c.lv_items.len() } else { idx as usize };
            c.lv_items.insert(at, LvItem { text, image, state: 0, lparam, cells: Vec::new() });
            return at as i32;
        }
    }
    -1
}
pub(crate) extern "win64" fn lv_set_item_text_a(hwnd: HWND, idx: i32, item: *const u8) -> i32 {
    if item.is_null() { return 0; }
    unsafe {
        let text = { let p = *(item.add(24) as *const *const u8); if p.is_null() { String::new() } else { win64_cstr(p) } };
        if let Some(c) = control_data(hwnd as u64) {
            if let Some(it) = c.lv_items.get_mut(idx as usize) { it.text = text; return 1; }
        }
    }
    0
}
pub(crate) extern "win64" fn lv_set_item_text_w(hwnd: HWND, idx: i32, item: *const u8) -> i32 {
    if item.is_null() { return 0; }
    unsafe {
        let text = { let p = *(item.add(24) as *const *const u16); if p.is_null() { String::new() } else { win64_wstr(p) } };
        if let Some(c) = control_data(hwnd as u64) {
            if let Some(it) = c.lv_items.get_mut(idx as usize) { it.text = text; return 1; }
        }
    }
    0
}
pub(crate) extern "win64" fn lv_get_item_text_a(hwnd: HWND, idx: i32, item: *mut u8) -> i32 {
    if item.is_null() { return 0; }
    unsafe {
        if let Some(c) = control_data(hwnd as u64) {
            if let Some(it) = c.lv_items.get(idx as usize) {
                let psz = *(item.add(24) as *const *mut u8);
                let cch = *(item.add(32) as *const i32);
                if !psz.is_null() && cch > 0 {
                    let b = it.text.as_bytes();
                    let n = b.len().min(cch as usize - 1);
                    core::ptr::copy_nonoverlapping(b.as_ptr(), psz, n);
                    *psz.add(n) = 0;
                }
                return it.text.len() as i32;
            }
        }
    }
    0
}
pub(crate) extern "win64" fn lv_get_item_text_w(hwnd: HWND, idx: i32, item: *mut u8) -> i32 {
    if item.is_null() { return 0; }
    unsafe {
        if let Some(c) = control_data(hwnd as u64) {
            if let Some(it) = c.lv_items.get(idx as usize) {
                let psz = *(item.add(24) as *const *mut u16);
                let cch = *(item.add(32) as *const i32);
                let w: Vec<u16> = it.text.encode_utf16().collect();
                if !psz.is_null() && cch > 0 {
                    let n = w.len().min(cch as usize - 1);
                    core::ptr::copy_nonoverlapping(w.as_ptr(), psz, n);
                    *psz.add(n) = 0;
                }
                return w.len() as i32;
            }
        }
    }
    0
}
pub(crate) extern "win64" fn lv_delete_item(hwnd: HWND, idx: i32) -> i32 {
    if let Some(c) = control_data(hwnd as u64) {
        if (idx as usize) < c.lv_items.len() { c.lv_items.remove(idx as usize); return 1; }
    }
    0
}
pub(crate) extern "win64" fn lv_delete_all_items(hwnd: HWND) -> i32 {
    if let Some(c) = control_data(hwnd as u64) { c.lv_items.clear(); c.lv_sel.clear(); }
    1
}
pub(crate) extern "win64" fn lv_get_selected_count(hwnd: HWND) -> i32 {
    control_data(hwnd as u64).map(|c| c.lv_sel.len() as i32).unwrap_or(0)
}
pub(crate) extern "win64" fn lv_get_selected_item(hwnd: HWND, idx: i32) -> i32 {
    control_data(hwnd as u64).and_then(|c| c.lv_sel.get(idx as usize).copied()).map(|v| v as i32).unwrap_or(-1)
}
pub(crate) extern "win64" fn lv_set_item_state(hwnd: HWND, idx: i32, state: u32, mask: u32) -> i32 {
    if let Some(c) = control_data(hwnd as u64) {
        if let Some(it) = c.lv_items.get_mut(idx as usize) {
            it.state = (it.state & !mask) | (state & mask);
            if state & 0x2 != 0 /* LVIS_SELECTED */ {
                if !c.lv_sel.contains(&(idx as usize)) { c.lv_sel.push(idx as usize); }
            } else if mask & 0x2 != 0 {
                c.lv_sel.retain(|&i| i != idx as usize);
            }
            return 1;
        }
    }
    0
}
pub(crate) extern "win64" fn lv_get_item_state(hwnd: HWND, idx: i32, mask: u32) -> u32 {
    control_data(hwnd as u64).and_then(|c| c.lv_items.get(idx as usize)).map(|it| it.state & mask).unwrap_or(0)
}
pub(crate) extern "win64" fn lv_insert_column(hwnd: HWND, idx: i32, col: *const u8) -> i32 {
    if col.is_null() { return -1; }
    unsafe {
        let psz = *(col.add(24) as *const *const u8);
        let text = if psz.is_null() { String::new() } else { win64_cstr(psz) };
        if let Some(c) = control_data(hwnd as u64) {
            let at = if idx < 0 || idx as usize > c.lv_cols.len() { c.lv_cols.len() } else { idx as usize };
            c.lv_cols.insert(at, text);
            return at as i32;
        }
    }
    -1
}
pub(crate) extern "win64" fn lv_insert_column_a(hwnd: HWND, idx: i32, col: *const u8) -> i32 {
    if col.is_null() { return -1; }
    unsafe {
        let psz = *(col.add(16) as *const *const u8) as usize;
        let text = if psz < 0x10000 { String::new() } else { win64_cstr(psz as *const u8) };
        if let Some(c) = control_data(hwnd as u64) {
            let at = if idx < 0 || idx as usize > c.lv_cols.len() { c.lv_cols.len() } else { idx as usize };
            c.lv_cols.insert(at, text);
            return at as i32;
        }
    }
    -1
}
pub(crate) extern "win64" fn lv_insert_column_w(hwnd: HWND, idx: i32, col: *const u8) -> i32 {
    if col.is_null() { return -1; }
    unsafe {
        let psz = *(col.add(16) as *const *const u16) as usize;
        let text = if psz < 0x10000 { String::new() } else { win64_wstr(psz as *const u16) };
        if let Some(c) = control_data(hwnd as u64) {
            let at = if idx < 0 || idx as usize > c.lv_cols.len() { c.lv_cols.len() } else { idx as usize };
            c.lv_cols.insert(at, text);
            return at as i32;
        }
    }
    -1
}
pub(crate) extern "win64" fn lv_ensure_visible(hwnd: HWND, idx: i32, _partial: i32) -> i32 {
    if let Some(c) = control_data(hwnd as u64) {
        if (idx as usize) < c.lv_items.len() { c.scroll_pos = idx.max(0); return 1; }
    }
    0
}

// ---- TreeView --------------------------------------------------------------
pub(crate) extern "win64" fn tv_insert_item_w(hwnd: HWND, item: *mut u8) -> u64 {
    if item.is_null() { return 0; }
    unsafe {
        // TVITEMW x64: mask@0, hItem@8, state@16, stateMask@20, pszText@24,
        // cchTextMax@32, iImage@36, iSelectedImage@40, cChildren@44, lParam@48
        let hitem = *(item.add(8) as *const u64);
        let psz = *(item.add(24) as *const *mut u16);
        let text = if psz.is_null() { String::new() } else { win64_wstr(psz) };
        if let Some(c) = control_data(hwnd as u64) {
            let id = if hitem != 0 { hitem } else { 0x1000 + c.tv_items.len() as u64 + 1 };
            if c.tv_root == 0 { c.tv_root = id; }
            c.tv_items.insert(id, TvItem { text, children: Vec::new(), expanded: false, state: 0 });
            *(item.add(8) as *mut u64) = id;
            return id;
        }
    }
    0
}
pub(crate) extern "win64" fn tv_insert_item_a(hwnd: HWND, item: *mut u8) -> u64 {
    if item.is_null() { return 0; }
    unsafe {
        let hitem = *(item.add(8) as *const u64);
        let psz = *(item.add(24) as *const *mut u8);
        let text = if psz.is_null() { String::new() } else { win64_cstr(psz) };
        if let Some(c) = control_data(hwnd as u64) {
            let id = if hitem != 0 { hitem } else { 0x1000 + c.tv_items.len() as u64 + 1 };
            if c.tv_root == 0 { c.tv_root = id; }
            c.tv_items.insert(id, TvItem { text, children: Vec::new(), expanded: false, state: 0 });
            *(item.add(8) as *mut u64) = id;
            return id;
        }
    }
    0
}
pub(crate) extern "win64" fn tv_get_item_w(hwnd: HWND, item: *mut u8) -> i32 {
    if item.is_null() { return 0; }
    unsafe {
        let hitem = *(item.add(8) as *const u64);
        if let Some(c) = control_data(hwnd as u64) {
            if let Some(it) = c.tv_items.get(&hitem) {
                let psz = *(item.add(24) as *const *mut u16);
                let cch = *(item.add(32) as *const i32);
                let w: Vec<u16> = it.text.encode_utf16().collect();
                if !psz.is_null() && cch > 0 {
                    let n = w.len().min(cch as usize - 1);
                    core::ptr::copy_nonoverlapping(w.as_ptr(), psz, n);
                    *psz.add(n) = 0;
                }
                *(item.add(16) as *mut u32) = it.state;
                return 1;
            }
        }
    }
    0
}
pub(crate) extern "win64" fn tv_delete_item(hwnd: HWND, hitem: u64) -> i32 {
    if let Some(c) = control_data(hwnd as u64) { c.tv_items.remove(&hitem); return 1; }
    0
}
pub(crate) extern "win64" fn tv_delete_all_items(hwnd: HWND) -> i32 {
    if let Some(c) = control_data(hwnd as u64) { c.tv_items.clear(); c.tv_root = 0; }
    1
}
pub(crate) extern "win64" fn tv_get_count(hwnd: HWND) -> u32 {
    control_data(hwnd as u64).map(|c| c.tv_items.len() as u32).unwrap_or(0)
}
pub(crate) extern "win64" fn tv_expand(hwnd: HWND, hitem: u64, code: u32) -> i32 {
    if let Some(c) = control_data(hwnd as u64) {
        if let Some(it) = c.tv_items.get_mut(&hitem) {
            match code { 1 => it.expanded = true, 2 => it.expanded = false, 3 => it.expanded = !it.expanded, _ => {} }
            let _ = it;
            return 1;
        }
    }
    0
}
pub(crate) extern "win64" fn tv_select_item(hwnd: HWND, hitem: u64) -> i32 {
    if let Some(c) = control_data(hwnd as u64) { c.tv_sel = hitem; }
    if let Some(c) = control_data(hwnd as u64) {
        if let Some(it) = c.tv_items.get_mut(&hitem) { it.state |= 0x2; return 1; }
    }
    0
}
pub(crate) extern "win64" fn tv_get_selection(hwnd: HWND) -> u64 {
    if let Some(c) = control_data(hwnd as u64) {
        for (id, it) in c.tv_items.iter() { if it.state & 2 != 0 { return *id; } }
    }
    0
}
pub(crate) extern "win64" fn tv_get_next_item(hwnd: HWND, hitem: u64, code: u32) -> u64 {
    if let Some(c) = control_data(hwnd as u64) {
        let ids: Vec<u64> = c.tv_items.keys().copied().collect();
        if code == 1 /* TVGN_CHILD */ || code == 0 /* ROOT */ { return if code == 0 { c.tv_root } else { *ids.first().unwrap_or(&0) }; }
        if let Some(pos) = ids.iter().position(|&x| x == hitem) {
            return if code == 5 /* NEXT */ || code == 3 /* NEXT_VISIBLE */ { ids.get(pos + 1).copied().unwrap_or(0) } else { 0 };
        }
    }
    0
}

// ---- Toolbar / StatusBar / Progress / Tab ----------------------------------
pub(crate) extern "win64" fn tb_add_buttons_w(hwnd: HWND, n: i32, buttons: *const u8) -> i32 {
    if buttons.is_null() || n <= 0 { return 0; }
    unsafe {
        // TBBUTTON x64: iBitmap@0, idCommand@4, fsState@8, fsStyle@12, bReserved@14,
        // dwData@16(i64), iString@24(i64)
        let base = { guard_ctl(hwnd as u64, |c| c.tb_buttons.len() as i32).unwrap_or(0) };
        if let Some(c) = control_data(hwnd as u64) {
            for i in 0..n as usize {
                let p = buttons.add(i * 32);
                let id = *(p.add(4) as *const i32) as u32;
                let state = *(p.add(8) as *const i32) as u32;
                let istr = *(p.add(16) as *const i64);
                let text = if istr != 0 { format!("#{}", istr) } else { String::new() };
                c.tb_buttons.push(ToolBtn { id, text, state });
            }
            let total = c.tb_buttons.len() as i32;
            return total;
        }
        base
    }
}
pub(crate) fn guard_ctl<T, F: FnOnce(&mut ControlData) -> T>(hwnd: u64, f: F) -> Option<T> {
    control_data(hwnd).map(f)
}
pub(crate) extern "win64" fn tb_set_state(hwnd: HWND, id: u32, state: u32) -> i32 {
    guard_ctl(hwnd as u64, |c| {
        for b in c.tb_buttons.iter_mut() { if b.id == id { b.state = state; return 1; } }
        0
    }).unwrap_or(0)
}
pub(crate) extern "win64" fn tb_get_state(hwnd: HWND, id: u32) -> u32 {
    guard_ctl(hwnd as u64, |c| c.tb_buttons.iter().find(|b| b.id == id).map(|b| b.state).unwrap_or(0)).unwrap_or(0)
}
pub(crate) extern "win64" fn sb_set_text_w(hwnd: HWND, part: i32, text: *const u16) -> i32 {
    let s = if text.is_null() { String::new() } else { unsafe { win64_wstr(text) } };
    guard_ctl(hwnd as u64, |c| { if part == 0 { c.sb_text = s.clone(); } while c.sb_parts.len() <= part.max(0) as usize { c.sb_parts.push(String::new()); } if part >= 0 { c.sb_parts[part as usize] = s; } 1 }).unwrap_or(0)
}
pub(crate) extern "win64" fn sb_set_text_a(hwnd: HWND, part: i32, text: *const u8) -> i32 {
    let s = if text.is_null() { String::new() } else { unsafe { win64_cstr(text) } };
    guard_ctl(hwnd as u64, |c| { while c.sb_parts.len() <= part.max(0) as usize { c.sb_parts.push(String::new()); } if part >= 0 { c.sb_parts[part as usize] = s; } 1 }).unwrap_or(0)
}
pub(crate) extern "win64" fn sb_set_parts(hwnd: HWND, n: i32, edges: *const i32) -> i32 {
    let _ = edges;
    guard_ctl(hwnd as u64, |c| { while c.sb_parts.len() < n.max(0) as usize { c.sb_parts.push(String::new()); } 1 }).unwrap_or(0)
}
pub(crate) extern "win64" fn progress_set_range(hwnd: HWND, low: i32, high: i32) -> i32 {
    guard_ctl(hwnd as u64, |c| { c.progress.1 = low; c.progress.2 = high; 0 }).unwrap_or(0)
}
pub(crate) extern "win64" fn progress_set_pos(hwnd: HWND, pos: i32) -> i32 {
    guard_ctl(hwnd as u64, |c| { let old = c.progress.0; c.progress.0 = pos; old }).unwrap_or(0)
}
pub(crate) extern "win64" fn tab_insert_item_w(hwnd: HWND, idx: i32, item: *const u8) -> i32 {
    if item.is_null() { return -1; }
    unsafe {
        let psz = *(item.add(16) as *const *const u16);
        let text = if psz.is_null() { String::new() } else { win64_wstr(psz) };
        guard_ctl(hwnd as u64, |c| {
            let at = if idx < 0 || idx as usize > c.tabs.len() { c.tabs.len() } else { idx as usize };
            c.tabs.insert(at, TabItem { text });
            at as i32
        }).unwrap_or(-1)
    }
}
pub(crate) extern "win64" fn tab_get_item_count(hwnd: HWND) -> i32 {
    guard_ctl(hwnd as u64, |c| c.tabs.len() as i32).unwrap_or(0)
}
pub(crate) extern "win64" fn tab_get_cur_sel(hwnd: HWND) -> i32 {
    guard_ctl(hwnd as u64, |c| c.tab_sel as i32).unwrap_or(0)
}
pub(crate) extern "win64" fn tab_set_cur_sel(hwnd: HWND, idx: i32) -> i32 {
    guard_ctl(hwnd as u64, |c| { let old = c.tab_sel as i32; c.tab_sel = idx.max(0) as usize; old }).unwrap_or(0)
}
pub(crate) extern "win64" fn tab_set_cur_focus(hwnd: HWND, idx: i32) -> i32 { if idx >= 0 { notify_parent(hwnd as u64, 0xFFFF_FFFE); } idx }
pub(crate) extern "win64" fn edit_set_sel(hwnd: HWND, _start: i32, _end: i32) {
    let _ = hwnd;
}
pub(crate) extern "win64" fn button_get_check(hwnd: HWND) -> i32 {
    // BS_AUTOCHECKBOX toggles state; state lives in window's menu-like userdata.
    let mut kk = k().lock().unwrap();
    if let Some(w) = kk.windows.get_mut(&(hwnd as u64)) { return (w.style >> 16 & 1) as i32; }
    0
}
pub(crate) extern "win64" fn button_set_check(hwnd: HWND, check: i32) -> i32 {
    let mut kk = k().lock().unwrap();
    if let Some(w) = kk.windows.get_mut(&(hwnd as u64)) {
        let old = ((w.style >> 16) & 1) as i32;
        w.style = (w.style & !0x1_0000) | ((check & 1) as u32) << 16;
        return old;
    }
    0
}

/// One-line summary of a control's state for WINDULATOR_WINDOWS_DUMP.
pub(crate) fn control_summary(hwnd: u64, cls: &str) -> String {
    match control_data(hwnd) {
        Some(c) => match cls {
            "syslistview32" => format!("lv_items={} lv_sel={} cols={} cells={} texts=[{}]",
                c.lv_items.len(), c.lv_sel.len(), c.lv_cols.len(),
                c.lv_items.iter().map(|i| i.cells.len()).sum::<usize>(),
                c.lv_items.iter().take(8).map(|i| if i.text.is_empty() { i.cells.join(",") } else { i.text.clone() }).collect::<Vec<_>>().join("|")),
            "systreeview32" => format!("tv_items={}", c.tv_items.len()),
            "toolbarwindow32" | "systoolbar32" => format!("tb_buttons={}", c.tb_buttons.len()),
            "msctls_statusbar32" => format!("sb_parts={} sb_text={:?}", c.sb_parts.len(), c.sb_parts.join("|")),
            "msctls_progress32" => format!("progress={}", c.progress.0),
            "systabcontrol32" => format!("tabs={} sel={}", c.tabs.len(), c.tab_sel),
            _ => String::new(),
        },
        None => String::new(),
    }
}

// ---- edit control: text editing + clipboard messages -----------------------

/// Edit control state is stored in ControlData.edit_text; the window title
/// mirrors it so GetWindowText/ctl_text_of keep working.
fn edit_sync_title(hwnd: u64, text: &str) {
    let mut kk = k().lock().unwrap();
    if let Some(win) = kk.windows.get_mut(&hwnd) { win.title = text.to_string(); win.dirty = true; }
}
pub(crate) fn edit_message(hwnd: u64, msg: u32, w: u64, l: i64) -> Option<i64> {
    let ctl = control_data(hwnd)?;
    if ctl.edit_text.is_empty() {
        // initial text comes from the window title
        ctl.edit_text = k().lock().unwrap().windows.get(&hwnd).map(|x| x.title.clone()).unwrap_or_default();
    }
    match msg {
        0x0102 /* WM_CHAR */ => {
            let ch = w as u32;
            if ch >= 0x20 && ch != 0x7f {
                let mut t = ctl.edit_text.clone();
                let pos = ctl.caret.min(t.len());
                t.insert(pos, ch as u8 as char);
                ctl.caret = pos + 1;
                ctl.edit_text = t.clone();
                edit_sync_title(hwnd, &t);
                // notify parent of change
                notify_parent(hwnd, 0x0100 /* EN_CHANGE */);
            } else if ch == 0x08 {
                let pos = ctl.caret;
                if pos > 0 { ctl.edit_text.remove(pos - 1); ctl.caret = pos - 1; let t = ctl.edit_text.clone(); edit_sync_title(hwnd, &t); notify_parent(hwnd, 0x0100); }
            }
            return Some(0);
        }
        0x0301 /* WM_COPY */ => {
            let t = ctl.edit_text.clone();
            let mut kk = k().lock().unwrap();
            kk.clipboard = if ctl.caret > 0 { t } else { String::new() };
            return Some(0);
        }
        0x0302 /* WM_PASTE */ => {
            let clip = { k().lock().unwrap().clipboard.clone() };
            let mut t = ctl.edit_text.clone();
            let pos = ctl.caret.min(t.len());
            t.insert_str(pos, &clip);
            ctl.caret = pos + clip.len();
            ctl.edit_text = t.clone();
            edit_sync_title(hwnd, &t);
            notify_parent(hwnd, 0x0100);
            return Some(0);
        }
        0x0303 /* WM_CLEAR */ => {
            ctl.edit_text.clear(); ctl.caret = 0;
            edit_sync_title(hwnd, "");
            notify_parent(hwnd, 0x0100);
            return Some(0);
        }
        0x0304 /* WM_UNDO */ | 0x0305 /* WM_CUT */ => {
            if msg == 0x0305 {
                let t = ctl.edit_text.clone();
                k().lock().unwrap().clipboard = t;
                ctl.edit_text.clear(); ctl.caret = 0;
                edit_sync_title(hwnd, "");
                notify_parent(hwnd, 0x0100);
            }
            return Some(0);
        }
        _ => None,
    }
}
pub(crate) fn edit_text_of(hwnd: u64) -> Option<String> {
    control_data(hwnd).map(|c| c.edit_text.clone())
}
