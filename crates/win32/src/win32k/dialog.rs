//! Dialog manager: RT_DIALOG template parsing (DLGTEMPLATE and
//! DLGTEMPLATEEX), real dialog windows with their child controls, the modal
//! `DialogBoxParamW` loop, `EndDialog`, `GetDlgItem`, `IsDialogMessage` and
//! the ANSI/indirect variants.
//!
//! Split out of win32k/mod.rs (P6 dialog work: fixes 7zFM's "Progress Error"
//! which came from the old placeholder DialogBoxParamW that never created a
//! dialog window or its controls).

use super::*;

#[derive(Clone, Debug)]
pub(crate) struct DlgItemTpl {
    pub(crate) style: u32,
    pub(crate) exstyle: u32,
    pub(crate) x: i16,
    pub(crate) y: i16,
    pub(crate) cx: i16,
    pub(crate) cy: i16,
    pub(crate) id: u16,
    pub(crate) class: String,
    pub(crate) title: String,
}

#[derive(Clone, Debug)]
pub(crate) struct DlgTemplate {
    pub(crate) style: u32,
    pub(crate) exstyle: u32,
    pub(crate) x: i16,
    pub(crate) y: i16,
    pub(crate) cx: i16,
    pub(crate) cy: i16,
    pub(crate) title: String,
    pub(crate) items: Vec<DlgItemTpl>,
}

fn rd16(b: &[u8], p: &mut usize) -> Option<u16> {
    if *p + 2 > b.len() { return None; }
    let v = u16::from_le_bytes([b[*p], b[*p + 1]]);
    *p += 2;
    Some(v)
}
fn rd32(b: &[u8], p: &mut usize) -> Option<u32> {
    if *p + 4 > b.len() { return None; }
    let v = u32::from_le_bytes([b[*p], b[*p + 1], b[*p + 2], b[*p + 3]]);
    *p += 4;
    Some(v)
}
fn align4(p: &mut usize) { *p = (*p + 3) & !3; }

/// sz_Or_Ord: 0x0000 = none, 0xFFFF = ordinal (next WORD), else a
/// null-terminated UTF-16 string starting at the current position.
fn read_sz_or_ord(b: &[u8], p: &mut usize) -> Option<Option<u16>> {
    let v = rd16(b, p)?;
    if v == 0 { return Some(None); }
    if v == 0xffff {
        let ord = rd16(b, p)?;
        return Some(Some(ord));
    }
    // rewind one word and read the string
    *p -= 2;
    read_wstr(b, p).map(|_| None)
}

fn read_wstr(b: &[u8], p: &mut usize) -> Option<String> {
    let mut out: Vec<u16> = Vec::new();
    loop {
        let c = rd16(b, p)?;
        if c == 0 { break; }
        out.push(c);
        if out.len() > 4096 { break; }
    }
    Some(String::from_utf16_lossy(&out))
}

/// Parse a dialog template in either classic DLGTEMPLATE or DLGTEMPLATEEX
/// form.  Returns None for malformed templates.
pub(crate) fn parse_dialog_template(b: &[u8]) -> Option<DlgTemplate> {
    let mut p = 0usize;
    let mut ex = false;
    let mut help_id_ignored = 0u32;
    if b.len() >= 4 && u16::from_le_bytes([b[0], b[1]]) == 1 && u16::from_le_bytes([b[2], b[3]]) == 0xffff {
        ex = true;
        p = 4;
        help_id_ignored = rd32(b, &mut p)?;
    }
    // Classic DLGTEMPLATE: style first, then exStyle.  DLGTEMPLATEEX: the
    // header already carried helpID, then exStyle, then style.
    let (style, exstyle) = if ex {
        let e = rd32(b, &mut p)?;
        let s = rd32(b, &mut p)?;
        (s, e)
    } else {
        let s = rd32(b, &mut p)?;
        let e = rd32(b, &mut p)?;
        (s, e)
    };
    let _ = help_id_ignored;
    let cdit = rd16(b, &mut p)? as usize;
    let x = rd16(b, &mut p)? as i16;
    let y = rd16(b, &mut p)? as i16;
    let cx = rd16(b, &mut p)? as i16;
    let cy = rd16(b, &mut p)? as i16;
    // menu, window class, title
    read_sz_or_ord(b, &mut p)?;
    read_sz_or_ord(b, &mut p)?;
    let mut title = String::new();
    let tv = rd16(b, &mut p)?;
    if tv == 0xffff {
        let _ord = rd16(b, &mut p)?;
    } else if tv != 0 {
        p -= 2;
        title = read_wstr(b, &mut p)?;
    }
    if style & 0x40 != 0 {
        // DS_SETFONT
        if ex {
            let _pt = rd16(b, &mut p)?;
            let _wt = rd16(b, &mut p)?;
            let _it = rd16(b, &mut p)?;
            let _cs = rd16(b, &mut p)?;
            let _face = read_wstr(b, &mut p)?;
        } else {
            let _pt = rd16(b, &mut p)?;
            let _face = read_wstr(b, &mut p)?;
        }
    }
    let mut items = Vec::with_capacity(cdit.min(256));
    for _ in 0..cdit {
        align4(&mut p);
        if ex {
            let _help = rd32(b, &mut p)?;
        }
        let ist = rd32(b, &mut p)?;
        let iex = rd32(b, &mut p)?;
        let ix = rd16(b, &mut p)? as i16;
        let iy = rd16(b, &mut p)? as i16;
        let icx = rd16(b, &mut p)? as i16;
        let icy = rd16(b, &mut p)? as i16;
        let id = if ex { rd32(b, &mut p)? as u16 } else { rd16(b, &mut p)? };
        // class: sz_Or_Ord; ordinal 0x80..0x85 = system control classes
        let cv = rd16(b, &mut p)?;
        let class = if cv == 0xffff {
            let ord = rd16(b, &mut p)?;
            match ord {
                0x80 => "button".to_string(),
                0x81 => "edit".to_string(),
                0x82 => "static".to_string(),
                0x83 => "listbox".to_string(),
                0x84 => "scrollbar".to_string(),
                0x85 => "combobox".to_string(),
                _ => String::new(),
            }
        } else if cv == 0 {
            "static".to_string()
        } else {
            p -= 2;
            read_wstr(b, &mut p)?
        };
        // title: sz_Or_Ord
        let mut ititle = String::new();
        let tv = rd16(b, &mut p)?;
        if tv == 0xffff {
            let _ord = rd16(b, &mut p)?;
        } else if tv != 0 {
            p -= 2;
            ititle = read_wstr(b, &mut p)?;
        }
        let extra = rd16(b, &mut p)? as usize;
        p += extra;
        if p > b.len() { return None; }
        items.push(DlgItemTpl { style: ist, exstyle: iex, x: ix, y: iy, cx: icx, cy: icy, id, class, title: ititle });
    }
    Some(DlgTemplate { style, exstyle, x, y, cx, cy, title, items })
}

/// Fetch the template bytes for DialogBoxParam/CreateDialogParam.
fn template_bytes(inst: u64, tmpl: *const u16) -> Option<Vec<u8>> {
    let addr = tmpl as usize;
    if addr == 0 { return None; }
    if addr < 0x10000 {
        // integer resource id
        let (ptr, size) = crate::rsrc::dialog_template(inst, tmpl)?;
        if ptr.is_null() || size == 0 { return None; }
        Some(unsafe { core::slice::from_raw_parts(ptr, size as usize) }.to_vec())
    } else {
        // in-memory DLGTEMPLATE*: read enough bytes to cover the item table.
        // We copy a conservative fixed window and let the parser stop on its
        // own bounds checks.
        let n = 64 * 1024usize;
        let mut v = Vec::with_capacity(n);
        for i in 0..n / 2 {
            let w = unsafe { *(tmpl.add(i)) };
            v.extend_from_slice(&w.to_le_bytes());
            if i > 64 && w == 0 && i > 2048 { break; }
        }
        Some(v)
    }
}

fn dlg_to_px(v: i16) -> i32 { (v as i32) * 2 }

fn create_dialog_from_bytes(inst: u64, bytes: &[u8], parent: u64, proc: u64, param: i64, modal: bool) -> HWND {
    let tpl = match parse_dialog_template(bytes) {
        Some(t) => t,
        None => return core::ptr::null_mut(),
    };
    let dw = dlg_to_px(tpl.cx).max(60);
    let dh = dlg_to_px(tpl.cy).max(40);
    // Center modal dialogs over the parent (or at 0,0 without a parent).
    let (dx, dy) = if parent != 0 {
        let g = k().lock().unwrap();
        if let Some(pw) = g.windows.get(&parent) {
            let pcx = (pw.client.0 + pw.client.2) / 2;
            let pcy = (pw.client.1 + pw.client.3) / 2;
            ((pcx - dw / 2).max(0), (pcy - dh / 2).max(0))
        } else { (80, 80) }
    } else { (80, 80) };
    // Dialog window class: "#32770" (registered with no class proc so that
    // create_window_common does not send WM_CREATE to the dialog proc; the
    // dialog proc is installed on the window right after creation).
    {
        let mut g = k().lock().unwrap();
        g.classes.entry("#32770".into()).or_insert(Class { name: "#32770".into(), proc: 0, class_extra: 0, wnd_extra: 0 });
    }
    let mut style = tpl.style | 0x8000_0000; // WS_POPUP
    if modal { style |= 0x1000_0000; } // WS_VISIBLE
    let hwnd = create_window_common(tpl.exstyle, "#32770", "#32770".into(), &tpl.title, style,
        dx, dy, dw, dh, parent, 0, core::ptr::null_mut(), true);
    let dlg = hwnd as u64;
    if dlg == 0 { return hwnd; }
    {
        let mut g = k().lock().unwrap();
        if let Some(w) = g.windows.get_mut(&dlg) { w.proc = proc; }
    }
    // Create child controls from the template.
    let mut first_focus = 0u64;
    for it in &tpl.items {
        let cls_raw = if it.class.is_empty() { "static".to_string() } else { it.class.clone() };
        let cls_l = cls_raw.to_ascii_lowercase();
        let ist = it.style | 0x4000_0000; // WS_CHILD
        let px = dlg_to_px(it.x);
        let py = dlg_to_px(it.y);
        let pw = dlg_to_px(it.cx).max(1);
        let ph = dlg_to_px(it.cy).max(1);
        let child = create_window_common(it.exstyle, &cls_raw, cls_l.clone(), &it.title, ist,
            px, py, pw, ph, dlg, it.id as u64, core::ptr::null_mut(), true);
        let ch = child as u64;
        if ch == 0 { continue; }
        if cls_l == "msctls_progress32" {
            if let Some(c) = control_data(ch) { c.progress = (0, 0, 100); }
        }
        if first_focus == 0 && (ist & 0x0001_0000 != 0) && (ist & 0x1000_0000 != 0) {
            first_focus = ch;
        }
    }
    if first_focus != 0 {
        let mut g = k().lock().unwrap();
        g.focus = first_focus;
    }
    if modal {
        let mut g = k().lock().unwrap();
        if let Some(w) = g.windows.get_mut(&dlg) { w.visible = true; }
        // Disable the owner (parent/owner top-level window) while the modal
        // dialog is up, like Windows; re-enabled when the dialog ends.
        let owner = g.windows.get(&dlg).map(|w| w.owner).unwrap_or(0);
        if owner != 0 { if let Some(ow) = g.windows.get_mut(&owner) { ow.modal_disabled = true; } }
        g.composite();
    }
    // WM_INITDIALOG(hwndDlg, wParam=first focus, lParam=param).  The dialog
    // proc returns TRUE if it processed the message; the return value is
    // ignored by Windows except for focus selection, which we already did.
    if proc != 0 {
        let _ = call_wndproc(proc, dlg, 0x0110 /* WM_INITDIALOG */, first_focus, param);
    }
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() {
        eprintln!("[gui] dialog created hwnd={:#x} title={:?} items={} modal={} proc={:#x}", dlg, tpl.title, tpl.items.len(), modal, proc);
    }
    hwnd
}

/// Modal dialog message loop: pumps the thread's message queue, routes
/// keyboard default handling (Enter -> IDOK, Esc -> IDCANCEL) and returns
/// when EndDialog was called.
fn dialog_modal_loop(dlg: u64) -> i64 {
    {
        let mut g = k().lock().unwrap();
        g.modal_depth += 1;
        g.modal_in_dialog = true;
        g.modal_hwnd = dlg;
    }
    loop {
        let next = pump_next(true);
        match next {
            Some(m) => {
                if m.message == 0x0012 { // WM_QUIT
                    break;
                }
                if m.message == 0x0100 { // WM_KEYDOWN
                    let vk = m.wParam as u32;
                    if vk == 0x0d { // VK_RETURN
                        send_message_inner(dlg, 0x0111 /* WM_COMMAND */, 1 /* IDOK */, 0);
                    } else if vk == 0x1b { // VK_ESCAPE
                        send_message_inner(dlg, 0x0111 /* WM_COMMAND */, 2 /* IDCANCEL */, 0);
                    } else {
                        send_message_inner(m.hwnd, m.message, m.wParam, m.lParam);
                    }
                } else {
                    send_message_inner(m.hwnd, m.message, m.wParam, m.lParam);
                }
            }
            None => {
                let g = k().lock().unwrap();
                if g.dialog_done || g.quit { break; }
                drop(g);
                windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(1));
            }
        }
        if k().lock().unwrap().dialog_done { break; }
    }
    let (r, quit_before) = { let mut g = k().lock().unwrap(); g.modal_depth = g.modal_depth.saturating_sub(1);
        if g.modal_depth == 0 { g.modal_in_dialog = false; g.modal_hwnd = 0; }
        let owner = g.windows.get(&dlg).map(|w| w.owner).unwrap_or(0);
        if owner != 0 { if let Some(ow) = g.windows.get_mut(&owner) { ow.modal_disabled = false; } }
        (g.dialog_result, g.quit) };
    // Destroying the dialog must not be mistaken for the application's main
    // window being destroyed (DefWindowProc(WM_DESTROY) posts WM_QUIT for
    // top-level windows; a dialog closing never ends the app's message loop).
    let _ = u32_destroy_window(dlg as HWND);
    if !quit_before { k().lock().unwrap().quit = false; }
    r
}

extern "win64" fn u32_dialog_box_param_w(inst: u64, tmpl: *const u16, parent: HWND, proc: u64, param: i64) -> i64 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] DialogBoxParamW tmpl={:p} proc={:#x}", tmpl, proc); }
    let bytes = match template_bytes(inst, tmpl) {
        Some(b) => b,
        None => return -1,
    };
    {
        let mut g = k().lock().unwrap();
        g.dialog_done = false;
        g.dialog_result = 0;
    }
    let h = create_dialog_from_bytes(inst, &bytes, parent as u64, proc, param, true);
    if h.is_null() { return -1; }
    dialog_modal_loop(h as u64)
}

extern "win64" fn u32_create_dialog_param_w(inst: u64, tmpl: *const u16, parent: HWND, proc: u64, param: i64) -> HWND {
    let bytes = match template_bytes(inst, tmpl) {
        Some(b) => b,
        None => return core::ptr::null_mut(),
    };
    create_dialog_from_bytes(inst, &bytes, parent as u64, proc, param, false)
}

extern "win64" fn u32_dialog_box_indirect_param_w(inst: u64, tmpl: *const u16, parent: HWND, proc: u64, param: i64) -> i64 {
    let bytes = match template_bytes(inst, tmpl) {
        Some(b) => b,
        None => return -1,
    };
    {
        let mut g = k().lock().unwrap();
        g.dialog_done = false;
        g.dialog_result = 0;
    }
    let h = create_dialog_from_bytes(inst, &bytes, parent as u64, proc, param, true);
    if h.is_null() { return -1; }
    dialog_modal_loop(h as u64)
}

extern "win64" fn u32_create_dialog_indirect_param_w(inst: u64, tmpl: *const u16, parent: HWND, proc: u64, param: i64) -> HWND {
    let bytes = match template_bytes(inst, tmpl) {
        Some(b) => b,
        None => return core::ptr::null_mut(),
    };
    create_dialog_from_bytes(inst, &bytes, parent as u64, proc, param, false)
}

/// Convert an ANSI resource name/id pointer to a temporary UTF-16 buffer and
/// call the wide entry point.  Integer ids are passed through unchanged.
fn ansi_tmpl_to_wide(tmpl: *const u8, buf: &mut Vec<u16>) -> *const u16 {
    let a = tmpl as usize;
    if a == 0 || a < 0x10000 { return tmpl as *const u16; }
    let mut n = 0usize;
    while n < 256 && unsafe { *tmpl.add(n) } != 0 { n += 1; }
    let s = unsafe { core::slice::from_raw_parts(tmpl, n) };
    buf.extend(s.iter().map(|&c| c as u16));
    buf.push(0);
    buf.as_ptr()
}

extern "win64" fn u32_dialog_box_param_a(inst: u64, tmpl: *const u8, parent: HWND, proc: u64, param: i64) -> i64 {
    let mut buf = Vec::new();
    let w = ansi_tmpl_to_wide(tmpl, &mut buf);
    u32_dialog_box_param_w(inst, w, parent, proc, param)
}
extern "win64" fn u32_create_dialog_param_a(inst: u64, tmpl: *const u8, parent: HWND, proc: u64, param: i64) -> HWND {
    let mut buf = Vec::new();
    let w = ansi_tmpl_to_wide(tmpl, &mut buf);
    u32_create_dialog_param_w(inst, w, parent, proc, param)
}
extern "win64" fn u32_dialog_box_indirect_param_a(inst: u64, tmpl: *const u8, parent: HWND, proc: u64, param: i64) -> i64 {
    let mut buf = Vec::new();
    let w = ansi_tmpl_to_wide(tmpl, &mut buf);
    u32_dialog_box_indirect_param_w(inst, w, parent, proc, param)
}
extern "win64" fn u32_create_dialog_indirect_param_a(inst: u64, tmpl: *const u8, parent: HWND, proc: u64, param: i64) -> HWND {
    let mut buf = Vec::new();
    let w = ansi_tmpl_to_wide(tmpl, &mut buf);
    u32_create_dialog_indirect_param_w(inst, w, parent, proc, param)
}

extern "win64" fn u32_end_dialog(dlg: HWND, result: i64) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] EndDialog hwnd={:p} result={}", dlg, result); }
    let mut g = k().lock().unwrap();
    g.dialog_result = result;
    g.dialog_done = true;
    if let Some(w) = g.windows.get_mut(&(dlg as u64)) { w.visible = false; }
    1
}

pub(crate) extern "win64" fn u32_get_dlg_item(dlg: HWND, id: i64) -> HWND {
    let g = k().lock().unwrap();
    let d = dlg as u64;
    let want = (id as u32) & 0xffff;
    for w in g.windows.values() {
        if w.parent == d && w.id == want { return w.hwnd as HWND; }
    }
    core::ptr::null_mut()
}

extern "win64" fn u32_get_dlg_ctrl_id(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.id as i32).unwrap_or(0)
}

extern "win64" fn u32_def_dlg_proc_w(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 {
    def_window_proc_inner(hwnd as u64, msg, wparam, lparam)
}
extern "win64" fn u32_def_dlg_proc_a(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 {
    u32_def_dlg_proc_w(hwnd, msg, wparam, lparam)
}

extern "win64" fn u32_set_dlg_item_text_a(dlg: HWND, id: i64, text: *const u8) -> i32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    u32_set_window_text_a(h, text)
}

extern "win64" fn u32_get_dlg_item_int(dlg: HWND, id: i64, translated: *mut i32, _signed: i32) -> u32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    let mut buf = [0u16; 64];
    let n = u32_get_window_text_w(h, buf.as_mut_ptr(), buf.len() as i32);
    let s = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    let t = s.trim();
    if let Ok(v) = t.parse::<i64>() {
        if !translated.is_null() { unsafe { *translated = 1; } }
        return v as u32;
    }
    if !translated.is_null() { unsafe { *translated = 0; } }
    0
}

extern "win64" fn u32_set_dlg_item_int(dlg: HWND, id: i64, value: u32, _signed: i32) -> i32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    let s: Vec<u16> = value.to_string().encode_utf16().chain(Some(0)).collect();
    u32_set_window_text_w(h, s.as_ptr());
    1
}

/// IsDialogMessageW: keyboard navigation for dialogs.  Returns TRUE when the
/// message was consumed (Enter/Esc/Tab).
extern "win64" fn u32_is_dialog_message_w(dlg: HWND, msg: *const WinMsg) -> i32 {
    if dlg.is_null() || msg.is_null() { return 0; }
    let m = unsafe { *msg };
    if m.message == 0x0100 {
        let vk = m.wParam as u32;
        if vk == 0x0d {
            send_message_inner(dlg as u64, 0x0111, 1, 0);
            return 1;
        }
        if vk == 0x1b {
            send_message_inner(dlg as u64, 0x0111, 2, 0);
            return 1;
        }
        if vk == 0x09 {
            // Tab: cycle focus among visible WS_TABSTOP children.
            let d = dlg as u64;
            let mut g = k().lock().unwrap();
            let mut stops: Vec<u64> = g.windows.values()
                .filter(|w| w.parent == d && w.visible && (w.style & 0x0001_0000 != 0))
                .map(|w| w.hwnd).collect();
            stops.sort();
            if !stops.is_empty() {
                let cur = stops.iter().position(|h| *h == g.focus).unwrap_or(usize::MAX);
                let shift = m.wParam == 0 && false;
                let _ = shift;
                let next = if cur == usize::MAX { 0 } else { (cur + 1) % stops.len() };
                g.focus = stops[next];
            }
            return 1;
        }
    }
    0
}
extern "win64" fn u32_is_dialog_message_a(dlg: HWND, msg: *const WinMsg) -> i32 {
    u32_is_dialog_message_w(dlg, msg)
}

/// Register the dialog-manager exports into the user32 symbol table.
pub(crate) fn dialog_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("DialogBoxParamW", u32_dialog_box_param_w as usize),
        ("DialogBoxParamA", u32_dialog_box_param_a as usize),
        ("DialogBoxIndirectParamW", u32_dialog_box_indirect_param_w as usize),
        ("DialogBoxIndirectParamA", u32_dialog_box_indirect_param_a as usize),
        ("CreateDialogParamW", u32_create_dialog_param_w as usize),
        ("CreateDialogParamA", u32_create_dialog_param_a as usize),
        ("CreateDialogIndirectParamW", u32_create_dialog_indirect_param_w as usize),
        ("CreateDialogIndirectParamA", u32_create_dialog_indirect_param_a as usize),
        ("EndDialog", u32_end_dialog as usize),
        ("GetDlgItem", u32_get_dlg_item as usize),
        ("GetDlgCtrlID", u32_get_dlg_ctrl_id as usize),
        ("DefDlgProcW", u32_def_dlg_proc_w as usize),
        ("DefDlgProcA", u32_def_dlg_proc_a as usize),
        ("SetDlgItemTextA", u32_set_dlg_item_text_a as usize),
        ("GetDlgItemInt", u32_get_dlg_item_int as usize),
        ("SetDlgItemInt", u32_set_dlg_item_int as usize),
        ("IsDialogMessageW", u32_is_dialog_message_w as usize),
        ("IsDialogMessageA", u32_is_dialog_message_a as usize),
        ("IsDialogMessage", u32_is_dialog_message_w as usize),
    ]
}
