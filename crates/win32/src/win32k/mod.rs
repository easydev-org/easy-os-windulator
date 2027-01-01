//! windulator-win32k — the user-mode window manager, message queues, GDI
//! software rasterizer and screen framebuffer (the Windows `win32k` equivalent
//! for the base-linux backend).
//!
//! Scope: enough of user32/gdi32/comctl32/comdlg32 for classic Win32 GUI
//! programs: window classes, top-level and child windows, a per-thread message
//! queue, `GetMessage`/`PeekMessage`/`DispatchMessage`, `SendMessage`/
//! `PostMessage`, `DefWindowProc` defaults (paint, close, destroy, quit),
//! timers, menus (basic), controls (Button/Edit/Static), GDI DCs with an RGBA
//! software surface, solid brushes/pens, a built-in 8x8 bitmap font for
//! `TextOutW`/`DrawTextW`, `BitBlt`, and a 1024x768 screen framebuffer that can
//! be written to a PPM (`WINDULATOR_FRAMEBUFFER=<path>`).
//!
//! Synthetic input can be scripted via `WINDULATOR_INPUT` (one event per line:
//! `key:<vk>`, `char:<code>`, `click:<x>,<y>`, `timer`) for headless tests.

#![allow(non_snake_case)]

mod gdi;
mod controls;
mod dialog;
mod filedlg;
pub mod d2d;
mod dwrite;
mod wic;
mod theme;
mod dpi;
mod d3d;
mod d3d9;
pub mod dcomp;
mod ipc;
mod ndr;
mod input;
pub fn wic_factory() -> *mut c_void { wic::create_factory() }
mod np4;
pub use np4::compat_exports;
pub(crate) use dialog::u32_get_dlg_item;
pub(crate) use gdi::*;
pub(crate) use controls::*;


use core::ffi::c_void;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::OnceLock;

pub type HWND = *mut c_void;
/// Hook installed by kernel32 so win32k's MsgWaitForMultipleObjects can wait on
/// kernel32 synchronization objects without a crate dependency cycle.
pub type WaitFn = extern "win64" fn(u32, *const HWND, i32, u32) -> u32;
pub static WAIT_FN: OnceLock<Mutex<Option<WaitFn>>> = OnceLock::new();
pub fn set_wait_fn(f: WaitFn) {
    if let Some(m) = WAIT_FN.get() { *m.lock().unwrap() = Some(f); } else { let _ = WAIT_FN.set(Mutex::new(Some(f))); }
}
pub type HDC = *mut c_void;
type POINT = (i32, i32);
type RECT = (i32, i32, i32, i32);

pub const SCREEN_W: i32 = 1024;
pub const SCREEN_H: i32 = 768;

// ---- objects ---------------------------------------------------------------

struct Class { name: String, proc: u64, class_extra: i32, wnd_extra: i32 }
struct Window {
    hwnd: u64,
    class: String,
    title: String,
    rect: RECT,
    client: RECT,
    parent: u64,
    visible: bool,
    style: u32,
    proc: u64,
    id: u32,
    menu: u64,
    dc: Option<u64>,       // backing DC for this window's client area
    children: Vec<u64>,
    destroyed: bool,
    enabled: bool,
    userdata: u64,
    dlg_id: i32,
    dirty: bool,
    extra: u64,   // heap buffer of cbWndExtra bytes (zeroed), 0 if none
    /// Scrollbar state per orientation (0=H, 1=V): [min, max, pos, page, enabled]
    scroll: [[i32; 5]; 2],
    exstyle: u32,
    instance: u64,
    owner: u64,
    /// Set while a modal dialog owned by this window is running.
    modal_disabled: bool,
    // ---- WS_EX_LAYERED (P4 layered windows) ----
    /// Alpha value 0..255 used for LWA_ALPHA (default 255 = opaque).
    layered_alpha: u8,
    /// LWA_COLORKEY colour, if the window was created with SetLayeredWindowAttributes(..., LWA_COLORKEY).
    layered_colorkey: Option<u32>,
    /// Raw premultiplied BGRA pixels supplied by UpdateLayeredWindow (None = use the DC).
    layered_pixels: Option<(i32, i32, Vec<u32>)>,
    /// Screen position of the layered surface (from UpdateLayeredWindow pptDst).
    layered_pos: (i32, i32),
}
#[derive(Clone)]
struct MenuItem { id: u32, text: String, flags: u32, submenu: u64, state: u32, ftype: u32, data: u64 }
#[derive(Clone)]
struct PopupItem { id: u32, text: String, enabled: bool, checked: bool, sep: bool, submenu: u64 }
#[derive(Clone)]
struct MsgBoxState { hwnd: u64, owner: u64, x: i32, y: i32, w: i32, h: i32, text: String, caption: String, done: bool, result: i32 }
#[derive(Clone)]
struct PopupMenu {
    menu: u64, owner: u64,
    x: i32, y: i32, w: i32, h: i32,
    sel: Option<usize>,
    items: Vec<PopupItem>,
}
struct ImageList { w: i32, h: i32, count: usize, flags: u32, icons: Vec<u64> }
#[derive(Clone)]
struct MsgEvent { hwnd: u64, msg: u32, wparam: u64, lparam: i64, time: u64, pt: POINT }

struct GdiObj { kind: u8, color: u32, width: i32, face: String }
struct Dc {
    w: i32, h: i32,
    px: Vec<u32>,           // RGBA (0x00RRGGBB), row-major
    sel_brush: u64, sel_pen: u64, sel_font: u64,
    text_color: u32, bk_color: u32, bk_mode: i32,
    window: u64,            // owning window (0 for memory DC)
    cursor_x: i32, cursor_y: i32,
    sel_bitmap: u64,
    text_align: u32,        // TA_* flags (SetTextAlign): 0=top-left, 1=right, 2=center, 4=bottom, 8=baseline
    saved: Vec<SavedDc>,    // SaveDC/RestoreDC stack
}
#[derive(Clone, Copy)]
struct SavedDc {
    sel_brush: u64, sel_pen: u64, sel_font: u64,
    text_color: u32, bk_color: u32, bk_mode: i32,
    cursor_x: i32, cursor_y: i32, sel_bitmap: u64, text_align: u32,
}

struct K {
    classes: HashMap<String, Class>,
    /// Atom -> class name (RegisterClass returns a 16-bit atom; CreateWindowEx
    /// accepts either a name pointer or an atom).
    atom_classes: HashMap<u16, String>,
    next_atom: u16,
    windows: HashMap<u64, Window>,
    order: Vec<u64>,        // z-order, top-level
    next_hwnd: u64,
    queue: VecDeque<MsgEvent>,
    quit: bool,
    quit_code: i32,
    gdi: HashMap<u64, GdiObj>,
    dcs: HashMap<u64, Dc>,
    next_obj: u64,
    next_dc: u64,
    cursor: POINT,
    focus: u64,
    capture: u64,
    timers: Vec<(u64, u64, u32, u64)>, // (hwnd, id, elapse, proc)
    next_timer: u64,
    tick: u64,
    frame: Vec<u32>,
    frame_dirty: bool,
    menu_items: HashMap<u64, Vec<MenuItem>>,
    next_menu: u64,
    clipboard: String,
    clipboard_formats: HashMap<u32, Vec<u8>>,
    clipboard_names: HashMap<String, u32>,
    next_clipboard_fmt: u32,
    image_lists: HashMap<u64, ImageList>,
    next_image_list: u64,
    monitors: Vec<(i32, i32, i32, i32)>,
    input_script: Vec<String>,
    input_pos: usize,
    last_error: u32,
    mouse_down: bool,
    bitmaps: HashMap<u64, Bitmap>,
    props: HashMap<u64, HashMap<String, u64>>, // SetPropW/GetPropW: hwnd -> atom/name -> handle
    dialog_result: i64,
    dialog_done: bool,
    modal_depth: u32,
    /// True while the modal dialog's own message loop is pumping.
    modal_in_dialog: bool,
    /// Dialog window currently in a modal loop (for input routing).
    modal_hwnd: u64,
    /// Drag-move/drag-size state: (hwnd, mode, start_cursor_x, start_cursor_y, start_rect).
    drag: Option<(u64, u8, i32, i32, (i32, i32, i32, i32))>,
    /// Window rect before a drag-resize started (restored when size < minimum).
    drag_orig: (i32, i32, i32, i32),
    popup: Option<PopupMenu>,
    popup_result: u32,
    popup_done: bool,
    key_state: [u8; 256],     // low bit = down, high bit = toggled
    key_async: [u8; 256],     // GetAsyncKeyState (down=0x80)
    accel: HashMap<u64, Vec<(u32, u32, u32)>>, // accel handle -> (virt, cmd, flags)
    msgbox: Option<MsgBoxState>,
    filedlg: Option<filedlg::FileDlgState>,
    clipboard_owner: u64,
    clipboard_open: bool,
    clipboard_has_text: bool,
    active: u64,
    taskdlg: Option<theme::TaskDialogState>,
}
struct Bitmap { w: i32, h: i32, px: Vec<u32>, dib: Option<usize>, top_down: bool }

static KERNEL: OnceLock<Mutex<K>> = OnceLock::new();
fn k() -> &'static Mutex<K> { KERNEL.get_or_init(|| Mutex::new(K::new())) }
/// Pull the next scripted input event (WINDULATOR_INPUT lines) for modal loops
/// owned by other modules (COM file dialogs, TaskDialog, drag-drop).
pub fn script_pull() -> Option<String> {
    let mut g = k().lock().unwrap();
    if g.quit || g.input_pos >= g.input_script.len() { return None; }
    let e = g.input_script[g.input_pos].clone(); g.input_pos += 1; Some(e)
}

impl K {
    fn new() -> K {
        let mut kl = K {
            classes: HashMap::new(), atom_classes: HashMap::new(), next_atom: 0xC001,
            windows: HashMap::new(), order: Vec::new(),
            next_hwnd: 0x10000, queue: VecDeque::new(), quit: false, quit_code: 0,
            gdi: HashMap::new(), dcs: HashMap::new(), next_obj: 0x2000, next_dc: 0x3000,
            cursor: (0, 0), focus: 0, capture: 0, timers: Vec::new(), next_timer: 1, tick: 0,
            frame: vec![0x000000u32; (SCREEN_W * SCREEN_H) as usize], frame_dirty: false,
            menu_items: HashMap::new(), next_menu: 0x5000, clipboard: String::new(),
            clipboard_formats: HashMap::new(), clipboard_names: HashMap::new(), next_clipboard_fmt: 0xC000,
            image_lists: HashMap::new(), next_image_list: 0x1000,
            monitors: vec![(0, 0, SCREEN_W, SCREEN_H)],
            input_script: Vec::new(), input_pos: 0, last_error: 0, mouse_down: false,
            bitmaps: HashMap::new(), props: HashMap::new(), dialog_result: 0, dialog_done: false, modal_depth: 0,
            modal_in_dialog: false, modal_hwnd: 0, drag: None, drag_orig: (0, 0, 0, 0),
            popup: None, popup_result: 0, popup_done: false,
            key_state: [0; 256], key_async: [0; 256], accel: HashMap::new(), msgbox: None, filedlg: None, clipboard_owner: 0, clipboard_open: false, clipboard_has_text: false, active: 0, taskdlg: None,
        };
        // default system classes
        for name in ["button", "edit", "static", "listbox", "combobox", "scrollbar"] {
            kl.classes.insert(name.into(), Class { name: name.into(), proc: 0, class_extra: 0, wnd_extra: 0 });
        }
        if let Ok(script) = std::env::var("WINDULATOR_INPUT") {
            kl.input_script = script.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        }
        kl
    }
    fn new_obj(&mut self, o: GdiObj) -> u64 { let h = self.next_obj; self.next_obj += 1; self.gdi.insert(h, o); h }
    fn new_dc(&mut self, w: i32, h: i32, window: u64) -> u64 {
        let hdc = self.next_dc; self.next_dc += 1;
        let (b, p, f) = self.default_pen_brush();
        self.dcs.insert(hdc, Dc { w, h, px: vec![0x00c0c0c0; (w.max(1) * h.max(1)) as usize], sel_brush: b, sel_pen: p, sel_font: f, text_color: 0x000000, bk_color: 0x00ffffff, bk_mode: 1, window, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() });
        hdc
    }
    fn default_pen_brush(&mut self) -> (u64, u64, u64) {
        let b = self.new_obj(GdiObj { kind: 1, color: 0x00ffffff, width: 1, face: String::new() });
        let p = self.new_obj(GdiObj { kind: 2, color: 0x000000, width: 1, face: String::new() });
        let f = self.new_obj(GdiObj { kind: 3, color: 16, width: 0, face: "system".into() });
        (b, p, f)
    }
    fn register_class_atom(&mut self, name: &str) -> u16 {
        // Re-registering the same class name returns the same atom (Windows
        // semantics if the class already exists).
        for (a, n) in &self.atom_classes { if n == name { return *a; } }
        let a = self.next_atom;
        self.next_atom = self.next_atom.wrapping_add(1).max(0xC001);
        self.atom_classes.insert(a, name.to_string());
        a
    }
    fn class_proc(&self, class: &str) -> u64 {
        self.classes.get(&class.to_ascii_lowercase()).map(|c| c.proc).unwrap_or(0)
    }
    fn screen_to_window(&self, hwnd: u64) -> Option<(i32, i32)> {
        let w = self.windows.get(&hwnd)?;
        Some((w.client.0, w.client.1))
    }
    /// Raise `hwnd` to the top of the z-order (or to the bottom).
    fn z_raise(&mut self, hwnd: u64) {
        self.order.retain(|x| *x != hwnd);
        // Topmost windows always sit above normal ones: order = bottom..top.
        let topmost = self.windows.get(&hwnd).map(|w| w.exstyle & 0x8 != 0).unwrap_or(false);
        if topmost { self.order.push(hwnd); return; }
        // Insert directly below the lowest topmost window (i.e. at the top of
        // the normal band).
        let mut idx = self.order.len();
        for (i, h) in self.order.iter().enumerate() {
            if self.windows.get(h).map(|w| w.exstyle & 0x8 != 0).unwrap_or(false) { idx = i; break; }
        }
        self.order.insert(idx, hwnd);
    }
    fn z_lower(&mut self, hwnd: u64) {
        self.order.retain(|x| *x != hwnd);
        self.order.insert(0, hwnd);
    }
    /// Insert `hwnd` directly after `after` (the Win32 SetWindowPos hWndInsertAfter semantics).
    /// HWND_TOP = 0, HWND_BOTTOM = 1, HWND_TOPMOST = (HWND)-1, HWND_NOTOPMOST = (HWND)-2.
    fn z_insert_after(&mut self, hwnd: u64, after: u64) {
        if after == 0 { self.z_raise(hwnd); return; }
        if after == 1 { self.z_lower(hwnd); return; }
        if after == u64::MAX { // HWND_TOPMOST
            if let Some(w) = self.windows.get_mut(&hwnd) { w.exstyle |= 0x8; }
            self.z_raise(hwnd); return;
        }
        if after == u64::MAX - 1 { // HWND_NOTOPMOST
            if let Some(w) = self.windows.get_mut(&hwnd) { w.exstyle &= !0x8; }
            self.z_raise(hwnd); return;
        }
        self.order.retain(|x| *x != hwnd);
        if let Some(pos) = self.order.iter().position(|x| *x == after) {
            // Win32: the window is placed *above* hWndInsertAfter (i.e. later in bottom..top).
            self.order.insert(pos + 1, hwnd);
        } else {
            self.z_raise(hwnd);
        }
    }
    /// True when an ancestor of `hwnd` has WS_CLIPCHILDREN (0x02000000): the
    /// parent's own client pixels must not paint over child windows.
    fn ancestor_clips_children(&self, hwnd: u64) -> bool {
        let mut cur = hwnd;
        let mut depth = 0;
        while depth < 64 {
            let Some(w) = self.windows.get(&cur) else { return false; };
            if w.style & 0x0200_0000 != 0 { return true; }
            if w.parent == 0 { break; }
            cur = w.parent; depth += 1;
        }
        false
    }
    fn composite(&mut self) {
        // Draw all visible top-level windows (and their children) into frame.
        let order = self.order.clone();
        for hwnd in order {
            self.composite_window(hwnd, 0, 0, &[]);
        }
        // Popup menu is composed on top of all windows (it is an owned popup
        // window in Win32, drawn above the owner and its children).
        if self.popup.is_some() { self.draw_popup(); }
        if self.msgbox.is_some() { self.draw_msgbox(); }
        if self.taskdlg.is_some() { self.draw_taskdialog(); }
        self.frame_dirty = true;
        present_backend().present(SCREEN_W, SCREEN_H, &self.frame);
    }
    fn composite_window(&mut self, hwnd: u64, ox: i32, oy: i32, clip: &[RECT]) {
        let (visible, rect, dc_h, children, is_child, cls, title, id, style) = match self.windows.get(&hwnd) {
            Some(w) => (w.visible, w.rect, w.dc, w.children.clone(), w.parent != 0, w.class.clone(), w.title.clone(), w.id, w.style),
            None => return,
        };
        if !visible && !is_child { return; }
        // Effective clip for this window's own pixels: inherited clip plus, when
        // an ancestor has WS_CLIPCHILDREN, the union of sibling/child rects is
        // applied at paint time below (children paint after the parent).
        let my_clip: Vec<RECT> = clip.to_vec();
        // P4: WS_EX_LAYERED windows.  The window's surface is either the raw
        // premultiplied BGRA pixels from UpdateLayeredWindow or its backing DC
        // (alpha = LWA_ALPHA); pixels matching LWA_COLORKEY are transparent.
        let layered = match self.windows.get(&hwnd) {
            Some(w) => w.exstyle & 0x0008_0000 != 0,
            None => false,
        };
        if layered {
            let (lay_alpha, colorkey, lay_px, lay_pos) = match self.windows.get(&hwnd) {
                Some(w) => (w.layered_alpha, w.layered_colorkey, w.layered_pixels.clone(), w.layered_pos),
                None => return,
            };
            let has_lay_px = lay_px.is_some();
            let (px, pw, ph) = match lay_px {
                Some((lw, lh, lp)) => (lp, lw, lh),
                None => match dc_h.and_then(|h| self.dcs.get(&h)) {
                    Some(d) => (d.px.clone(), d.w, d.h),
                    None => (vec![], 0, 0),
                },
            };
            let (lx, ly) = lay_pos;
            for y in 0..ph {
                let sy = ly + y;
                if sy < 0 || sy >= SCREEN_H { continue; }
                for x in 0..pw {
                    let sx = lx + x;
                    if sx < 0 || sx >= SCREEN_W { continue; }
                    let mut skip = false;
                    for r in my_clip.iter() {
                        if sx >= r.0 && sx < r.2 && sy >= r.1 && sy < r.3 { skip = true; break; }
                    }
                    if skip { continue; }
                    let s = px[(y * pw + x) as usize];
                    // UpdateLayeredWindow supplies premultiplied BGRA pixels:
                    // the RGB channels are already multiplied by alpha, so the
                    // composite is src + dst*(1 - a/255).  Plain DC pixels use
                    // the window alpha as a straight multiplier.
                    let a = if has_lay_px { (s >> 24) & 0xff } else { lay_alpha as u32 };
                    let rgb = s & 0x00ff_ffff;
                    if let Some(ck) = colorkey {
                        if rgb == (ck & 0x00ff_ffff) { continue; }
                    }
                    let dst_i = (sy * SCREEN_W + sx) as usize;
                    let d = self.frame[dst_i];
                    if a == 0 { continue; }
                    let (sr, sg, sb) = ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff);
                    let (dr, dg, db) = ((d >> 16) & 0xff, (d >> 8) & 0xff, d & 0xff);
                    let (r, g, b) = if has_lay_px {
                        let inv = 255 - a;
                        ((sr + (dr * inv + 127) / 255).min(255), (sg + (dg * inv + 127) / 255).min(255), (sb + (db * inv + 127) / 255).min(255))
                    } else if a >= 255 { (sr, sg, sb) } else {
                        ((sr * a + dr * (255 - a) + 127) / 255, (sg * a + dg * (255 - a) + 127) / 255, (sb * a + db * (255 - a) + 127) / 255)
                    };
                    self.frame[dst_i] = (r << 16) | (g << 8) | b;
                }
            }
            return;
        }
        // P3.3 DWM: dark/caption-colored title bar + rounded corners for top-level windows.
        if !is_child {
            let _ = theme::paint_window_chrome(&mut self.frame, hwnd, rect, &title);
        }
        // P4: DWM backdrop (Mica/Acrylic/BlurBehind): the window's default
        // background pixels (white) show the backdrop tint instead of white.
        let backdrop_tint = if !is_child { theme::window_backdrop_tint(hwnd) } else { None };
        if let Some(dc_h) = dc_h {
            if is_child {
                if let Some(dc) = self.dcs.get_mut(&dc_h) {
                    // Only the built-in control classes are repainted by the
                    // window manager.  Application-defined child windows (e.g.
                    // Scintilla) paint their own DC during WM_PAINT; wiping it
                    // here would erase everything the app drew.
                    let builtin = matches!(cls.as_str(),
                        "button" | "static" | "msctls_statusbar32" | "toolbarwindow32" | "systoolbar32"
                        | "edit" | "syslistview32" | "systreeview32" | "msctls_trackbar32"
                        | "msctls_progress32" | "systabcontrol32" | "combobox" | "comboboxex32"
                        | "rebarwindow32" | "scrollbar" | "listbox");
                    let bg = match cls.as_str() {
                        "button" | "static" | "msctls_statusbar32" | "toolbarwindow32" | "systoolbar32" => 0x00d4d0c8,
                        "edit" => 0x00ffffff,
                        "syslistview32" => 0x00ffffff,
                        "systreeview32" => 0x00ffffff,
                        "msctls_trackbar32" => 0x00d4d0c8,
                        _ => 0x00ffffff,
                    };
                    if builtin {
                    for p in dc.px.iter_mut() { *p = bg; }
                    let (w, h) = (dc.w, dc.h);
                    if (cls == "button" || cls == "static") && !title.is_empty() {
                        let tx = (w - (title.chars().count() as i32 * 8)) / 2;
                        draw_text(dc, tx.max(4), (h - 8) / 2, &title, 0x000000, None, 1);
                        if cls == "button" { rect_outline(dc, 0, 0, w, h, 0x000000, 1); }
                    } else if cls == "syslistview32" {
                        if let Some(c) = control_data(hwnd) {
                            let mut y = 4;
                            // header
                            if !c.lv_cols.is_empty() {
                                fill_rect(dc, 1, 1, w - 1, 22, 0x00f0f0f0);
                                rect_outline(dc, 1, 1, w - 1, 22, 0x00808080, 1);
                                let mut x = 6;
                                for col in c.lv_cols.iter() {
                                    draw_text(dc, x, 6, col, 0x000000, None, 1);
                                    x += 120;
                                }
                                y = 26;
                            }
                            for (i, it) in c.lv_items.iter().enumerate() {
                                if y + 16 > h { break; }
                                if c.lv_sel.contains(&i) || it.state & 2 != 0 {
                                    fill_rect(dc, 1, y, w - 1, y + 16, 0x003399ff);
                                }
                                let display = if !it.cells.is_empty() { it.cells.join("  ") } else { it.text.clone() };
                                draw_text(dc, 20, y + 4, &display, 0x000000, None, 1);
                                y += 18;
                            }
                        }
                    } else if cls == "toolbarwindow32" || cls == "systoolbar32" {
                        if let Some(c) = control_data(hwnd) {
                            let mut x = 4;
                            for b in c.tb_buttons.iter() {
                                if x + 24 > w { break; }
                                let pressed = b.state & 0x02 != 0 || b.state & 0x04 != 0;
                                let col = if pressed { 0x00b0b0b0 } else { 0x00e0e0e0 };
                                fill_rect(dc, x, 3, x + 22, h - 3, col);
                                rect_outline(dc, x, 3, x + 22, h - 3, 0x00808080, 1);
                                draw_text(dc, x + 4, (h - 8) / 2, "T", 0x000000, None, 1);
                                x += 26;
                            }
                        }
                    } else if cls == "msctls_statusbar32" {
                        if let Some(c) = control_data(hwnd) {
                            let mut x = 6;
                            for part in c.sb_parts.iter() {
                                draw_text(dc, x, (h - 8) / 2, part, 0x000000, None, 1);
                                x += 80;
                            }
                        }
                    } else if cls == "msctls_progress32" {
                        if let Some(c) = control_data(hwnd) {
                            let (pos, mn, mx) = c.progress;
                            let span = (mx - mn).max(1);
                            let frac = ((pos - mn).clamp(0, span)) as f32 / span as f32;
                            let fillw = (frac * (w - 4) as f32) as i32;
                            if fillw > 0 { fill_rect(dc, 2, 2, 2 + fillw, h - 2, 0x0000c000); }
                            rect_outline(dc, 1, 1, w - 1, h - 1, 0x00808080, 1);
                        }
                    } else if cls == "systabcontrol32" {
                        if let Some(c) = control_data(hwnd) {
                            let mut x = 4;
                            for (i, t) in c.tabs.iter().enumerate() {
                                let col = if i == c.tab_sel { 0x00ffffff } else { 0x00e8e8e8 };
                                fill_rect(dc, x, 2, x + 70, 22, col);
                                rect_outline(dc, x, 2, x + 70, 22, 0x00808080, 1);
                                draw_text(dc, x + 6, 8, &t.text, 0x000000, None, 1);
                                x += 72;
                            }
                        }
                    } else if cls == "edit" && !title.is_empty() {
                        draw_text(dc, 4, (h - 8) / 2, &title, 0x000000, None, 1);
                    } else if cls == "combobox" || cls == "comboboxex32" {
                        if let Some(c) = control_data(hwnd) {
                            rect_outline(dc, 0, 0, w - 1, h - 1, 0x00808080, 1);
                            // dropdown arrow box
                            fill_rect(dc, w - 16, 1, w - 1, h - 1, 0x00e0e0e0);
                            draw_text(dc, w - 13, (h - 8) / 2, "v", 0x000000, None, 1);
                            if c.cb_sel >= 0 {
                                if let Some(t) = c.cb_items.get(c.cb_sel as usize) {
                                    draw_text(dc, 4, (h - 8) / 2, t, 0x000000, None, 1);
                                }
                            }
                            // Dropped list is painted below the control in
                            // composite_window's caller via the frame; here we
                            // draw it into the DC beyond h using the frame
                            // buffer coordinates.  Since the DC is only h tall,
                            // we extend the window rect instead (see cb rect).
                        }
                    } else if cls == "systreeview32" {
                        if let Some(c) = control_data(hwnd) {
                            let mut y = 4;
                            let mut n = 0;
                            let mut items: Vec<u64> = c.tv_items.keys().copied().collect();
                            items.sort();
                            for hitem in items {
                                if y + 16 > h || n > 40 { break; }
                                let it = &c.tv_items[&hitem];
                                if c.tv_sel == hitem || it.state & 2 != 0 {
                                    fill_rect(dc, 1, y, w - 1, y + 16, 0x003399ff);
                                }
                                draw_text(dc, 8, y + 4, &it.text, 0x000000, None, 1);
                                y += 18; n += 1;
                            }
                        }
                    }
                    }
                }
            }
        }
        if let Some(dc_h) = dc_h {
            let (cx, cy) = (rect.0 + ox, rect.1 + oy);
            let (w, h, px) = match self.dcs.get(&dc_h) { Some(d) => (d.w, d.h, d.px.clone()), None => (0, 0, vec![]) };
            if w <= 0 || h <= 0 { return; }
            // WS_CLIPCHILDREN: this window's own pixels are masked out where its
            // visible children live.  WS_CLIPSIBLINGS: masked out where a higher
            // sibling overlaps.
            let mut holes: Vec<RECT> = Vec::new();
            if style & 0x0200_0000 != 0 {
                for c in children.iter() {
                    if let Some(cw) = self.windows.get(c) { if cw.visible { holes.push(cw.rect); } }
                }
            }
            if style & 0x0400_0000 != 0 {
                if let Some(parent) = self.windows.get(&hwnd).map(|w| w.parent) {
                    if parent != 0 {
                        if let Some(pw) = self.windows.get(&parent) {
                            let after = pw.children.iter().position(|x| *x == hwnd).map(|i| i + 1).unwrap_or(pw.children.len());
                            for c in pw.children.iter().skip(after) {
                                if let Some(cw) = self.windows.get(c) { if cw.visible { holes.push(cw.rect); } }
                            }
                        }
                    }
                }
            }
            for y in 0..h {
                let sy = cy + y;
                if sy < 0 || sy >= SCREEN_H { continue; }
                for x in 0..w {
                    let sx = cx + x;
                    if sx < 0 || sx >= SCREEN_W { continue; }
                    let mut skip = false;
                    for r in my_clip.iter().chain(holes.iter()) {
                        if sx >= r.0 && sx < r.2 && sy >= r.1 && sy < r.3 { skip = true; break; }
                    }
                    if skip { continue; }
                    let mut c = px[(y * w + x) as usize];
                    if let Some(tint) = backdrop_tint {
                        if c & 0x00ff_ffff == 0x00ff_ffff { c = tint; }
                    }
                    self.frame[(sy * SCREEN_W + sx) as usize] = c;
                }
            }
        }
        // P4: DWM thumbnails targeting this window: draw the source window's
        // DC pixels scaled into rcDestination with opacity.
        if !is_child {
            let thumbs = theme::thumbnails_for(hwnd);
            if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() && !thumbs.is_empty() {
                eprintln!("[dwm] composite hwnd={:#x} thumbs={} rect={:?} frame={}x{}", hwnd, thumbs.len(), rect, SCREEN_W, SCREEN_H);
            }
            for th in thumbs {
                let (dx0, dy0, dx1, dy1) = th.dest_rect;
                let (dw, dh) = (dx1 - dx0, dy1 - dy0);
                if dw <= 0 || dh <= 0 { continue; }
                let src = self.windows.get(&th.src).and_then(|w| w.dc).and_then(|h| self.dcs.get(&h));
                let Some(src) = src else { continue; };
                let (sw, sh, spx) = (src.w, src.h, src.px.clone());
                let (sx0, sy0, sx1, sy1) = th.src_rect.unwrap_or((0, 0, sw, sh));
                let (ssw, ssh) = ((sx1 - sx0).max(1), (sy1 - sy0).max(1));
                let a = th.opacity as u32;
                for y in 0..dh {
                    let ty = dy0 + y;
                    if ty < 0 || ty >= SCREEN_H { continue; }
                    let sy = sy0 + (y as i64 * ssh as i64 / dh as i64) as i32;
                    if sy < 0 || sy >= sh { continue; }
                    for x in 0..dw {
                        let tx = dx0 + x;
                        if tx < 0 || tx >= SCREEN_W { continue; }
                        let sx = sx0 + (x as i64 * ssw as i64 / dw as i64) as i32;
                        if sx < 0 || sx >= sw { continue; }
                        let c = spx[(sy * sw + sx) as usize];
                        let di = (ty * SCREEN_W + tx) as usize;
                        let d = self.frame[di];
                        if a >= 255 { self.frame[di] = c; }
                        else {
                            let bl = |sc: u32, dc: u32| -> u32 { (sc * a + dc * (255 - a) + 127) / 255 };
                            let r = bl((c >> 16) & 0xff, (d >> 16) & 0xff);
                            let g = bl((c >> 8) & 0xff, (d >> 8) & 0xff);
                            let b = bl(c & 0xff, d & 0xff);
                            self.frame[di] = (r << 16) | (g << 8) | b;
                        }
                    }
                }
            }
        }
        // Children paint above the parent; each child inherits this window's
        // clip (so a child never draws outside its parent's clipped region).
        for c in children { self.composite_window(c, ox, oy, &my_clip); }
    }
    /// Paint the active popup menu into the composited frame.
    fn draw_popup(&mut self) {
        let Some(p) = self.popup.clone() else { return };
        // Use a scratch DC the size of the screen backed by the frame.
        let mut dc = Dc { w: SCREEN_W, h: SCREEN_H, px: core::mem::take(&mut self.frame),
            sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0x000000, bk_color: 0x00ffffff,
            bk_mode: 1, window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() };
        // window background + 1px border (classic menu look)
        fill_rect(&mut dc, p.x, p.y, p.x + p.w, p.y + p.h, 0x00f0f0f0);
        rect_outline(&mut dc, p.x, p.y, p.x + p.w - 1, p.y + p.h - 1, 0x00a0a0a0, 1);
        let mut row = p.y + 3;
        for (i, it) in p.items.iter().enumerate() {
            let y0 = row;
            if it.sep {
                fill_rect(&mut dc, p.x + 26, y0 + 8, p.x + p.w - 6, y0 + 9, 0x00c0c0c0);
                row += 16;
                continue;
            }
            let selected = p.sel == Some(i);
            if selected {
                fill_rect(&mut dc, p.x + 2, y0, p.x + p.w - 2, y0 + 20, 0x003399ff);
            }
            if it.checked {
                draw_text(&mut dc, p.x + 8, y0 + 4, "\u{2713}", 0x000000, None, 1);
            }
            let color = if !it.enabled { 0x00808080 } else if selected { 0x00ffffff } else { 0x000000 };
            draw_text(&mut dc, p.x + 26, y0 + 4, &it.text, color, None, 1);
            if it.submenu != 0 {
                draw_text(&mut dc, p.x + p.w - 18, y0 + 4, ">", color, None, 1);
            }
            row += 22;
        }
        self.frame = dc.px;
        // Test hook: snapshot the composed frame while the popup is open.
        if let Ok(path) = std::env::var("WINDULATOR_POPUP_DUMP") {
            let mut buf: Vec<u8> = Vec::with_capacity(self.frame.len() * 3 + 16);
            buf.extend_from_slice(format!("P6\n{} {} 255\n", SCREEN_W, SCREEN_H).as_bytes());
            for &p in &self.frame { buf.push(((p >> 16) & 0xff) as u8); buf.push(((p >> 8) & 0xff) as u8); buf.push((p & 0xff) as u8); }
            let _ = windulator_sys::fs::write(&path, &buf);
        }
    }
    fn post(&mut self, hwnd: u64, msg: u32, wparam: u64, lparam: i64) {
        self.queue.push_back(MsgEvent { hwnd, msg, wparam, lparam, time: self.tick, pt: self.cursor });
    }
    fn find_window(&self, hwnd: u64) -> Option<&Window> { self.windows.get(&hwnd) }
}

/// Display-server presentation boundary.
///
/// The window manager (`K`) owns windows, DCs, menus and the desktop state in
/// process; *presenting* the composited frame is the one operation that
/// differs between backends:
///
///  * on base-linux the in-process surface writes a PPM file
///    (`WINDULATOR_FRAMEBUFFER=<path>`) so gates can inspect rendered output;
///  * on a microkernel backend (easyos) a separate display-server process
///    receives the frame over a shared memory frame buffer / endpoint IPC
///    (and input events come back from it).
///
/// A backend implements `Present`; `windesktop` (Linux) is the reference.
pub trait Present: Send + Sync {
    /// The screen was recomposited: `frame` is RGBA `width x height`.
    fn present(&self, width: i32, height: i32, frame: &[u32]);
}

/// Linux reference backend: writes the frame to `$WINDULATOR_FRAMEBUFFER`
/// (PPM P6) via the host-OS boundary crate.
pub struct FilePresent { path: Option<String> }

impl Present for FilePresent {
    fn present(&self, width: i32, height: i32, frame: &[u32]) {
        let Some(path) = &self.path else { return };
        let mut buf: Vec<u8> = Vec::with_capacity(15 + frame.len() * 3 + 1);
        buf.extend_from_slice(format!("P6\n{} {} 255\n", width, height).as_bytes());
        for p in frame {
            buf.push(((*p >> 16) & 0xff) as u8);
            buf.push(((*p >> 8) & 0xff) as u8);
            buf.push((*p & 0xff) as u8);
        }
        let _ = windulator_sys::fs::write(path, &buf);
    }
}

fn present_backend() -> &'static dyn Present {
    static B: OnceLock<Box<dyn Present>> = OnceLock::new();
    B.get_or_init(|| Box::new(FilePresent { path: std::env::var("WINDULATOR_FRAMEBUFFER").ok() })).as_ref()
}

// ---- Win32 sanitized user32 exports ---------------------------------------

fn win64_wstr(p: *const u16) -> String {
    let a = p as usize;
    if p.is_null() || a < 0x10000 || a > 0x0000_7fff_ffff_ffff { return String::new(); }
    let mut n = 0usize;
    while n < 4096 && unsafe { core::ptr::read_volatile(p.add(n)) } != 0 { n += 1; }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}
fn win64_cstr(p: *const u8) -> String {
    let a = p as usize;
    if p.is_null() || a < 0x10000 || a > 0x0000_7fff_ffff_ffff { return String::new(); }
    let mut n = 0usize;
    while n < 4096 && unsafe { core::ptr::read_volatile(p.add(n)) } != 0 { n += 1; }
    String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_owned()
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WNDCLASSEXW {
    cbSize: u32, style: u32, lpfnWndProc: u64, cbClsExtra: i32, cbWndExtra: i32,
    hInstance: u64, hIcon: u64, hCursor: u64, hbrBackground: u64,
    lpszMenuName: *const u16, lpszClassName: *const u16, hIconSm: u64,
}

extern "win64" fn u32_register_class_w(cls: *const u8) -> u16 {
    if cls.is_null() { return 0; }
    let wc = unsafe { *(cls as *const WNDCLASSEXW) };
    let name = win64_wstr(wc.lpszClassName).to_ascii_lowercase();
    if name.is_empty() { return 0; }
    let mut g = k().lock().unwrap();
    let disp = win64_wstr(wc.lpszClassName);
    g.classes.insert(name.clone(), Class { name: disp.clone(), proc: wc.lpfnWndProc, class_extra: wc.cbClsExtra, wnd_extra: wc.cbWndExtra });
    g.register_class_atom(&name)
}
extern "win64" fn u32_register_class_a(cls: *const u8) -> u16 {
    // WNDCLASSA x64: style@0, lpfnWndProc@8, cbClsExtra@16, cbWndExtra@20,
    // hInstance@24, hIcon@32, hCursor@40, hbrBackground@48, lpszMenuName@56,
    // lpszClassName@64 (0x40).
    if cls.is_null() { return 0; }
    let proc = unsafe { *(cls.add(8) as *const u64) };
    let name_p = unsafe { *(cls.add(0x40) as *const *const u8) };
    let name = win64_cstr(name_p).to_ascii_lowercase();
    if name.is_empty() { return 0; }
    let cb_wnd = unsafe { *(cls.add(0x14) as *const i32) };
    let cb_cls = unsafe { *(cls.add(0x10) as *const i32) };
    k().lock().unwrap().classes.insert(name, Class { name: win64_cstr(name_p), proc, class_extra: cb_cls, wnd_extra: cb_wnd });
    1
}
extern "win64" fn u32_register_class_ex_a(cls: *const u8) -> u16 {
    // WNDCLASSEXA: cbSize@0 + same fields as WNDCLASSEXW.
    if cls.is_null() { return 0; }
    let wc = unsafe { *(cls as *const WNDCLASSEXW) };
    // lpszClassName is a char* in the A variant: read the pointer at offset 64.
    let name_p = unsafe { *(cls.add(64) as *const *const u8) };
    let name = win64_cstr(name_p).to_ascii_lowercase();
    if name.is_empty() { return 0; }
    let mut g = k().lock().unwrap();
    let disp = win64_cstr(name_p);
    g.classes.insert(name.clone(), Class { name: disp, proc: wc.lpfnWndProc, class_extra: wc.cbClsExtra, wnd_extra: wc.cbWndExtra });
    g.register_class_atom(&name)
}
extern "win64" fn u32_unregister_class_a(cls: *const u8, _hinst: u64) -> i32 {
    let name = win64_cstr(cls).to_ascii_lowercase();
    k().lock().unwrap().classes.remove(&name); 1
}
extern "win64" fn u32_register_class_w_old(cls: *const u8) -> u16 {
    // WNDCLASSW x64: style@0, lpfnWndProc@8, cbClsExtra@16, cbWndExtra@20,
    // hInstance@24, hIcon@32, hCursor@40, hbrBackground@48, lpszMenuName@56,
    // lpszClassName@64 (0x40), hIconSm@72.
    if cls.is_null() { return 0; }
    let proc = unsafe { *(cls.add(8) as *const u64) };
    let name_p = unsafe { *(cls.add(0x40) as *const *const u16) };
    let name = win64_wstr(name_p).to_ascii_lowercase();
    if name.is_empty() { return 0; }
    let cb_wnd = unsafe { *(cls.add(0x14) as *const i32) };
    let cb_cls = unsafe { *(cls.add(0x10) as *const i32) };
    let mut g = k().lock().unwrap();
    let disp = win64_wstr(name_p);
    g.classes.insert(name.clone(), Class { name: disp, proc, class_extra: cb_cls, wnd_extra: cb_wnd });
    g.register_class_atom(&name)
}
extern "win64" fn u32_unregister_class_w(cls: *const u16, _hinst: u64) -> i32 {
    let name = win64_wstr(cls).to_ascii_lowercase();
    k().lock().unwrap().classes.remove(&name); 1
}

/// Resolve a class name argument (pointer to string or a 16-bit class atom,
/// where the whole pointer value is < 0x10000).
fn class_name_from_arg(p: *const u16, atom_classes: &HashMap<u16, String>) -> String {
    let a = p as usize;
    if a != 0 && a < 0x10000 {
        return atom_classes.get(&(a as u16)).cloned().unwrap_or_default();
    }
    win64_wstr(p)
}
extern "win64" fn u32_create_window_ex_w(
    exstyle: u32, class: *const u16, title: *const u16, style: u32,
    x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: u64, _inst: u64, param: *mut c_void,
) -> HWND {
    let a = class as usize;
    let cls = if a != 0 && a < 0x10000 {
        // Class atom: Unknown atom -> 0 (Windows fails CreateWindow with NULL).
        k().lock().unwrap().atom_classes.get(&(a as u16)).cloned().unwrap_or_default()
    } else { win64_wstr(class) };
    if cls.is_empty() { crate::set_last_error_win(1400); return core::ptr::null_mut(); }
    let cls_l = cls.to_ascii_lowercase();
    let title = win64_wstr(title);
    create_window_common(exstyle, &cls, cls_l, &title, style, x, y, w, h, parent as u64, menu, param, true)
}
extern "win64" fn u32_create_window_ex_a(
    exstyle: u32, class: *const u8, title: *const u8, style: u32,
    x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: u64, _inst: u64, param: *mut c_void,
) -> HWND {
    let a = class as usize;
    let cls = if a != 0 && a < 0x10000 {
        k().lock().unwrap().atom_classes.get(&(a as u16)).cloned().unwrap_or_default()
    } else { win64_cstr(class) };
    if cls.is_empty() { crate::set_last_error_win(1400); return core::ptr::null_mut(); }
    let cls_l = cls.to_ascii_lowercase();
    let title = win64_cstr(title);
    create_window_common(exstyle, &cls, cls_l, &title, style, x, y, w, h, parent as u64, menu, param, false)
}

fn create_window_common(
    exstyle: u32, cls_raw: &str, cls_l: String, title: &str, style: u32,
    x: i32, y: i32, w: i32, h: i32, parent: u64, menu: u64, _param: *mut c_void, wide: bool,
) -> HWND {
    let _exstyle = exstyle;
    let mut g = k().lock().unwrap();
    let proc = g.class_proc(&cls_l);
    let wnd_extra = g.classes.get(&cls_l).map(|c| c.wnd_extra.max(0) as usize).unwrap_or(0);
    let hwnd = g.next_hwnd; g.next_hwnd += 0x10;
    // CW_USEDEFAULT (0x80000000) on a top-level window: pick a cascade position
    // and default size (Windows default: 800x600-ish, cascaded by window count).
    let (x, y, w, h) = if parent == 0 && (x == i32::MIN || y == i32::MIN) {
        let n = g.order.len() as i32;
        let dx = 80 + (n % 8) * 24;
        let dy = 60 + (n % 8) * 24;
        let ww = if w == i32::MIN || w <= 0 { 720 } else { w };
        let hh = if h == i32::MIN || h <= 0 { 480 } else { h };
        (dx, dy, ww, hh)
    } else {
        let ww = if w <= 0 || w == i32::MIN { 100 } else { w };
        let hh = if h <= 0 || h == i32::MIN { 30 } else { h };
        (x, y, ww, hh)
    };
    // Child coordinates are relative to the parent's client area.
    let (ax, ay) = if parent != 0 {
        let p = g.windows.get(&parent).map(|w| (w.client.0, w.client.1)).unwrap_or((0, 0));
        (p.0 + x, p.1 + y)
    } else { (x, y) };
    let (cw, ch) = (w.max(1), h.max(1));
    let (b, p, f) = g.default_pen_brush();
    let dc = g.new_dc(cw, ch, hwnd);
    if let Some(d) = g.dcs.get_mut(&dc) { d.sel_brush = b; d.sel_pen = p; d.sel_font = f; d.bk_color = 0x00ffffff; }
    let cls_trace = cls_l.clone();
    let win = Window {
        hwnd, class: cls_l.clone(), title: title.to_string(),
        rect: (ax, ay, ax + cw, ay + ch), client: (ax, ay, ax + cw, ay + ch),
        parent, visible: style & 0x1000_0000 != 0, /* WS_VISIBLE */
        style, proc, id: (menu as u32) & 0x7fff_ffff, menu,
        dc: Some(dc), children: Vec::new(), destroyed: false,
        enabled: true, userdata: 0, dlg_id: (menu as u32 & 0xffff) as i32, dirty: false,
        extra: if wnd_extra > 0 { let v = vec![0u8; wnd_extra]; let p = v.as_ptr() as u64; std::mem::forget(v); p } else { 0 },
        scroll: [[0, 0, 0, 0, 1], [0, 0, 0, 0, 1]],
        exstyle: _exstyle, instance: 0,
        owner: if parent != 0 && (style & 0x4000_0000 /* WS_CHILD */ == 0) { parent } else { 0 },
        modal_disabled: false,
        layered_alpha: 255,
        layered_colorkey: None,
        layered_pixels: None,
        layered_pos: (ax, ay),
    };
    g.windows.insert(hwnd, win);
    dpi::win_track_created(hwnd, (ax, ay, ax + cw, ay + ch));
    if parent != 0 {
        if let Some(pw) = g.windows.get_mut(&parent) { pw.children.push(hwnd); }
    } else {
        g.order.push(hwnd);
    }
    let _ = wide; let _ = (cls_raw, cls_l);
    // WM_CREATE
    let proc_ = proc;
    drop(g);
    if proc_ != 0 {
        // Build a real CREATESTRUCTW for WM_NCCREATE / WM_CREATE.
        let title_w: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let cls_w: Vec<u16> = cls_raw.encode_utf16().chain(Some(0)).collect();
        let mut cs = [0u8; 80];
        unsafe {
            *(cs.as_mut_ptr() as *mut u64) = _param as u64; // lpCreateParams
            *(cs.as_mut_ptr().add(16) as *mut u64) = menu; // hMenu
            *(cs.as_mut_ptr().add(24) as *mut u64) = parent; // hwndParent
            *(cs.as_mut_ptr().add(32) as *mut i32) = h; // cy
            *(cs.as_mut_ptr().add(36) as *mut i32) = w; // cx
            *(cs.as_mut_ptr().add(40) as *mut i32) = y; // y
            *(cs.as_mut_ptr().add(44) as *mut i32) = x; // x
            *(cs.as_mut_ptr().add(48) as *mut u32) = style; // style
            *(cs.as_mut_ptr().add(56) as *mut u64) = title_w.as_ptr() as u64; // lpszName
            *(cs.as_mut_ptr().add(64) as *mut u64) = cls_w.as_ptr() as u64; // lpszClass
            *(cs.as_mut_ptr().add(72) as *mut u32) = _exstyle; // dwExStyle
        }
        let csp = cs.as_mut_ptr() as i64;
        send_message_inner(hwnd, 0x0081 /* WM_NCCREATE */, 0, csp);
        send_message_inner(hwnd, 0x0001 /* WM_CREATE */, 0, csp);
    }
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] CreateWindow cls={:?} title={:?} style={:#x} rect=({},{},{},{}) parent={:#x} id={:#x}", cls_trace, title, style, ax, ay, ax+cw, ay+ch, parent, menu); }
    hwnd as HWND
}

extern "win64" fn u32_destroy_window(hwnd: HWND) -> i32 {
    let h = hwnd as u64;
    {
        let mut g = k().lock().unwrap();
        if let Some(w) = g.windows.get_mut(&h) {
            w.destroyed = true; w.visible = false;
        }
        if let Some(w) = g.windows.get(&h) {
            let ch = w.children.clone();
            for c in ch { g.windows.get_mut(&c).map(|x| x.destroyed = true); }
        }
        if let Some(w) = g.windows.remove(&h) {
            if w.extra != 0 { unsafe { drop(Vec::from_raw_parts(w.extra as *mut u8, 0x10000, 0x10000)); } }
        }
        g.props.remove(&h);
        g.order.retain(|x| *x != h);
        for w in g.windows.values_mut() { w.children.retain(|x| *x != h); }
        if g.focus == h { g.focus = 0; }
    }
    send_message_inner(h, 0x0002, 0, 0); // WM_DESTROY
    drop(k().lock());
    1
}
extern "win64" fn u32_show_window(hwnd: HWND, cmd: i32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] ShowWindow hwnd={:p} cmd={}", hwnd, cmd); }
    let show = cmd != 0; // SW_HIDE=0
    // ShowWindow commands (winuser.h): 0 HIDE, 1 SHOWNORMAL, 2 SHOWMINIMIZED,
    // 3 SHOWMAXIMIZED, 4 SHOWNOACTIVATE, 5 SHOW, 6 MINIMIZE, 7 SHOWMINNOACTIVE,
    // 8 SHOWNA, 9 RESTORE, 10 SHOWDEFAULT, 11 FORCEMINIMIZE.
    let noactivate = matches!(cmd, 4 | 7 | 8);
    let topmost = cmd == 8; // SW_SHOWNA: show in current state, no activate
    {
        let mut g = k().lock().unwrap();
        let (was_visible, is_top, is_topmost) = match g.windows.get(&(hwnd as u64)) {
            Some(w) => (w.visible, w.parent == 0, w.exstyle & 0x8 != 0),
            None => return 0,
        };
        if let Some(w) = g.windows.get_mut(&(hwnd as u64)) { w.visible = show; }
        if show && is_top {
            // First show raises to the top of the z-order (above other windows);
            // an already-visible window is not reordered (Win32 ShowWindow).
            if !was_visible && !is_topmost { g.z_raise(hwnd as u64); }
            if topmost { if let Some(w) = g.windows.get_mut(&(hwnd as u64)) { w.exstyle |= 0x8; } g.z_raise(hwnd as u64); }
        }
        g.composite();
    }
    // NOTE: ShowWindow changes visibility + z-order only; activation is driven
    // explicitly by SetForegroundWindow/SetActiveWindow/SetWindowPos (without
    // SWP_NOACTIVATE) so headless probes keep deterministic active-window state.
    let _ = noactivate;
    // WM_SIZE with the window's real client size (LOWORD=width, HIWORD=height)
    // and wParam = SIZE_RESTORED (0) / SIZE_MAXIMIZED (2) / SIZE_MINIMIZED (1).
    let (cw, ch, wparam) = {
        let g = k().lock().unwrap();
        match g.windows.get(&(hwnd as u64)) {
            Some(w) => (w.client.2 - w.client.0, w.client.3 - w.client.1,
                        if !show { 1 } else if cmd == 3 /* SW_MAXIMIZE */ { 2 } else { 0 }),
            None => (0, 0, 0),
        }
    };
    let lparam = (((ch as u32 & 0xffff) << 16) | (cw as u32 & 0xffff)) as i64;
    send_message_inner(hwnd as u64, 0x0005, wparam as u64, lparam);
    let proc = k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.proc).unwrap_or(0);
    if proc != 0 { send_message_inner(hwnd as u64, 0x000f, 0, 0); } // WM_PAINT
    1
}
extern "win64" fn u32_update_window(hwnd: HWND) -> i32 {
    k().lock().unwrap().composite();
    send_message_inner(hwnd as u64, 0x000f, 0, 0);
    1
}

fn call_wndproc(proc: u64, hwnd: u64, msg: u32, wparam: u64, lparam: i64) -> i64 {
    if proc == 0 {
        return def_window_proc_inner(hwnd, msg, wparam, lparam);
    }
    let f: extern "win64" fn(u64, u32, u64, i64) -> i64 = unsafe { core::mem::transmute(proc) };
    f(hwnd, msg, wparam, lparam)
}

fn def_window_proc_inner(hwnd: u64, msg: u32, wparam: u64, lparam: i64) -> i64 {
    match msg {
        0x0002 => { // WM_DESTROY -> PostQuitMessage(0)
            let mut g = k().lock().unwrap(); g.quit = true; g.quit_code = 0; 0
        }
        0x0010 => { // WM_CLOSE -> DestroyWindow
            let _ = u32_destroy_window(hwnd as HWND); 0
        }
        0x000f => { // WM_PAINT: paint background for controls
            let mut g = k().lock().unwrap();
            let (cls, dc_h) = match g.windows.get(&hwnd) { Some(w) => (w.class.clone(), w.dc), None => return 0 };
            let title = g.windows.get(&hwnd).map(|w| w.title.clone()).unwrap_or_default();
            if let Some(dc_h) = dc_h {
                if let Some(dc) = g.dcs.get_mut(&dc_h) {
                    let bg = match cls.as_str() {
                        "button" => 0x00d4d0c8, "edit" => 0x00ffffff, "static" => 0x00d4d0c8,
                        _ => 0x00ffffff,
                    };
                    for p in dc.px.iter_mut() { *p = bg; }
                    if cls == "button" || cls == "static" {
                        if !title.is_empty() {
                            let (w, h) = (dc.w, dc.h);
                            let tx = (w - (title.chars().count() as i32 * 8)) / 2;
                            draw_text(dc, tx.max(4), (h - 8) / 2, &title, 0x000000, None, 1);
                        }
                    }
                }
                g.composite();
            }
            0
        }
        0x0083 => 0, // WM_NCCALCSIZE
        0x0084 => { // WM_NCHITTEST: border/caption/client from the screen point
            let (h, style, r) = { let g = k().lock().unwrap(); match g.windows.get(&hwnd) { Some(w) => (w.hwnd, w.style, w.rect), None => (hwnd, 0, (0,0,0,0)) } };
            let lp = lparam;
            let x = (lp & 0xffff) as i16 as i32; let y = ((lp >> 16) & 0xffff) as i16 as i32;
            let resizable = style & 0x0004_0000 != 0;
            let caption = style & 0x00C0_0000 == 0x00C0_0000;
            let b = 5;
            let _ = h;
            if resizable && x >= r.2 - b && y >= r.3 - b { 17 /* HTBOTTOMRIGHT */ }
            else if resizable && x >= r.2 - b { 11 /* HTRIGHT */ }
            else if resizable && y >= r.3 - b { 15 /* HTBOTTOM */ }
            else if resizable && x < r.0 + b { 10 /* HTLEFT */ }
            else if resizable && y < r.1 + b { 12 /* HTTOP */ }
            else if caption && y < r.1 + 26 { 2 /* HTCAPTION */ }
            else { 1 /* HTCLIENT */ }
        }
        _ => 0,
    }
}

fn send_message_inner(hwnd: u64, msg: u32, wparam: u64, lparam: i64) -> i64 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() && msg != 0x0100 && msg != 0x0102 { eprintln!("[gui] SendMessage hwnd={:#x} msg={:#x} w={:#x} l={:#x}", hwnd, msg, wparam, lparam); }
    // Edit control text lives in ControlData; keep it in sync with WM_SETTEXT.
    if msg == 0x000C {
        let cls = k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.class.clone()).unwrap_or_default();
        if cls == "edit" {
            let s = if lparam == 0 { String::new() } else { win64_wstr(lparam as *const u16) };
            if let Some(c) = controls::control_data(hwnd as u64) { c.edit_text = s.clone(); c.caret = s.len(); }
        }
    }
    if let Some(r) = control_message(hwnd, msg, wparam, lparam) { return r; }
    let proc = k().lock().unwrap().windows.get(&hwnd).map(|w| w.proc);
    match proc {
        Some(p) => call_wndproc(p, hwnd, msg, wparam, lparam),
        None => def_window_proc_inner(hwnd, msg, wparam, lparam),
    }
}

extern "win64" fn u32_def_window_proc_w(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 {
    def_window_proc_inner(hwnd as u64, msg, wparam, lparam)
}
extern "win64" fn u32_def_window_proc_a(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 { u32_def_window_proc_w(hwnd, msg, wparam, lparam) }

pub fn send_message_pub(hwnd: u64, msg: u32, wparam: u64, lparam: i64) -> i64 { send_message_inner(hwnd, msg, wparam, lparam) }
extern "win64" fn u32_send_message_w(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 {
    send_message_inner(hwnd as u64, msg, wparam, lparam)
}
extern "win64" fn u32_send_message_a(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 { u32_send_message_w(hwnd, msg, wparam, lparam) }
extern "win64" fn u32_post_message_w(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i32 {
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    let t = g.tick;
    let cur = g.cursor;
    g.queue.push_back(MsgEvent { hwnd: h, msg, wparam, lparam, time: t, pt: cur });
    1
}
extern "win64" fn u32_post_message_a(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i32 { u32_post_message_w(hwnd, msg, wparam, lparam) }
extern "win64" fn u32_post_quit_message(code: i32) { let mut g = k().lock().unwrap(); g.quit = true; g.quit_code = code; }

#[repr(C)]
#[derive(Clone, Copy)]
struct WinMsg { hwnd: u64, message: u32, _pad: u32, wParam: u64, lParam: i64, time: u32, _pad2: u32, pt: (i32, i32) }

fn parse_num(t: &str) -> u32 {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) { u32::from_str_radix(h, 16).unwrap_or(0) } else { t.parse().unwrap_or(0) }
}
/// Deepest visible window (descending into children) containing screen point.
fn hit_test_deep(g: &K, x: i32, y: i32) -> u64 {
    let mut target = 0u64;
    for h in g.order.iter().rev() {
        if let Some(w) = g.windows.get(h) {
            if w.visible && x >= w.client.0 && x < w.client.2 && y >= w.client.1 && y < w.client.3 {
                target = *h;
                let mut parent = *h;
                loop {
                    let mut found = 0u64;
                    if let Some(pw) = g.windows.get(&parent) {
                        for c in pw.children.iter() {
                            if let Some(cw) = g.windows.get(c) {
                                if cw.visible && x >= cw.rect.0 && x < cw.rect.2 && y >= cw.rect.1 && y < cw.rect.3 { found = *c; }
                            }
                        }
                    }
                    if found == 0 { break; }
                    target = found; parent = found;
                }
                break;
            }
        }
    }
    target
}
fn pump_next(remove: bool) -> Option<WinMsg> {
    let mut g = k().lock().unwrap();
    g.tick += 1;
    // Fire due timers (default 16ms tick); stop once quit was requested so
    // queued input/messages drain and WM_QUIT is finally returned.
    let now = g.tick;
    // Timer due handling: a timer's period (`elapse` in ms) is compared with
    // the elapsed ticks.  Tick == 1 ms (the message loop sleeps ~2ms when
    // idle, and the pump advances tick by 1 per call), so a 500ms timer fires
    // every 500 ticks instead of on every pump call (which would starve the
    // app in a WM_TIMER/WM_COMMAND storm).
    let due: Vec<(u64, u64, u32, u64)> = if g.quit { Vec::new() } else {
        g.timers.iter().filter(|t| t.2 > 0 && now.wrapping_sub(t.3) >= t.2.max(1) as u64).cloned().collect()
    };
    for (hwnd, id, elapse, _) in due {
        g.timers.retain(|t| !(t.0 == hwnd && t.1 == id));
        g.timers.push((hwnd, id, elapse, now));
        let ev = MsgEvent { hwnd, msg: 0x0113, wparam: id as u64, lparam: 0, time: now, pt: g.cursor };
        g.queue.push_back(ev);
    }
    // Deliver WM_PAINT for invalidated windows (one per pump call, top-level
    // or child, mimicking the Windows message loop).
    if !g.quit {
        let dirty: Option<u64> = g.windows.iter().find(|(_, w)| w.dirty && w.visible).map(|(h, _)| *h);
        if let Some(h) = dirty {
            if let Some(w) = g.windows.get_mut(&h) { w.dirty = false; }
            let t = g.tick; let cur = g.cursor;
            g.queue.push_back(MsgEvent { hwnd: h, msg: 0x000f, wparam: 0, lparam: 0, time: t, pt: cur });
        }
    }
    // Synthetic input script: held back while a modal dialog is running so
    // scripted clicks reach the application window after the dialog closes.
    // If the app exited its message loop while the dialog was up, release the
    // remaining input right after the modal loop unwinds.
    // Ordering: scripted input is only injected when the queue is empty, so a
    // WM_CHAR generated by TranslateMessage for a previous keydown is
    // delivered before the next keydown is injected.
    // Timers and self-posted wake-up messages can keep the queue non-empty
    // forever, so scripted input must not wait for a completely empty queue:
    // only pending keyboard/mouse input has to drain first (so a WM_CHAR
    // generated by TranslateMessage is delivered before the next key).
    let pending_input = g.queue.iter().any(|e| (0x0100..=0x0109).contains(&e.msg) || (0x0201..=0x020e).contains(&e.msg));
    let pending_paint = g.queue.iter().any(|e| e.msg == 0x000f);
    let only_timers = g.queue.iter().all(|e| e.msg == 0x0113);
    // P4.0 modal input queue: while a modal dialog is running, the dialog's
    // own message loop drains the shared queue first and only then injects
    // the next scripted event.  The application's outer loop must not consume
    // scripted events while the dialog is up, but it still drains messages
    // already queued for other windows.
    if g.modal_depth > 0 && !g.dialog_done { g.modal_in_dialog = true; }
    let modal_blocked = g.modal_depth > 0 && !g.dialog_done && !g.modal_in_dialog;
    if !g.quit && !modal_blocked && !pending_input && !pending_paint && (g.queue.is_empty() || only_timers) && g.input_pos < g.input_script.len() {
        let ev = g.input_script[g.input_pos].clone();
        g.input_pos += 1;
        let focus = if g.focus != 0 { g.focus } else { g.order.first().copied().unwrap_or(0) };
        if let Some(rest) = ev.strip_prefix("key:") {
            'key: {
            let vk: u32 = parse_num(rest.trim());
            // P4.0 modal input queue: keyboard input goes to the modal dialog
            // (or its focused child), never to the disabled owner.
            if g.modal_depth > 0 && !g.dialog_done && g.modal_hwnd != 0 {
                let dlg = g.modal_hwnd;
                let focus = if g.focus != 0 && (g.focus == dlg || g.windows.get(&dlg).map(|d| d.children.contains(&g.focus)).unwrap_or(false)) { g.focus } else { dlg };
                g.focus = focus;
                if vk < 256 { g.key_state[vk as usize] |= 0x01; g.key_async[vk as usize] |= 0x80; }
                let cur = g.cursor; let t = g.tick;
                let lp = 1u64 | (((vk & 0xff) as u64) << 16) | (1u64 << 30);
                g.queue.push_back(MsgEvent { hwnd: focus, msg: 0x0100 /* WM_KEYDOWN */, wparam: vk as u64, lparam: lp as i64, time: t, pt: cur });
                if vk < 256 { g.key_state[vk as usize] &= !0x01; g.key_async[vk as usize] &= !0x80; }
                g.queue.push_back(MsgEvent { hwnd: focus, msg: 0x0101 /* WM_KEYUP */, wparam: vk as u64, lparam: (lp | (1 << 30) | (1 << 31)) as i64, time: t, pt: cur });
                break 'key;
            }
            let cur = g.cursor; let t = g.tick;
            if vk < 256 { g.key_state[vk as usize] |= 0x01; g.key_async[vk as usize] |= 0x80; }
            // P3.6: hotkey match (RegisterHotKey) takes precedence over WM_KEYDOWN.
            if input::try_hotkey(&mut g, vk) {
                // consumed as WM_HOTKEY
            } else if vk == 0x73 /* VK_F4 */ && g.key_async[0x12] & 0x80 != 0 {
                // Alt+F4: WM_SYSCOMMAND SC_CLOSE (0xF060) to the active window.
                let target = if g.active != 0 { g.active } else { focus };
                g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0112, wparam: 0xF060, lparam: 0, time: t, pt: cur });
            } else if input::try_menu_mnemonic(&mut g, vk) {
                // consumed as WM_COMMAND from the Alt+letter mnemonic
            } else if vk == 0x20 /* VK_SPACE */ && g.key_async[0x12] & 0x80 != 0 {
                // Alt+Space: WM_SYSCOMMAND SC_KEYMENU (0xF100)
                let target = if g.active != 0 { g.active } else { focus };
                g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0112, wparam: 0xF100, lparam: 0x20, time: t, pt: cur });
            } else {
                // WM_KEYDOWN (or WM_SYSKEYDOWN when Alt is held)
                let lparam = 1u64 | (((vk & 0xff) as u64) << 16) | ((if g.key_async[0x12] & 0x80 != 0 { 1u64 << 29 } else { 0 }) | ((if g.key_async[0x12] & 0x80 != 0 { 1u64 << 31 } else { 0 })));
                let msg = if g.key_async[0x12] & 0x80 != 0 { 0x0104 /* WM_SYSKEYDOWN */ } else { 0x0100 };
                g.queue.push_back(MsgEvent { hwnd: focus, msg, wparam: vk as u64, lparam: lparam as i64, time: t, pt: cur });
            }
            }
        } else if let Some(rest) = ev.strip_prefix("keyup:") {
            let vk: u32 = parse_num(rest.trim());
            let cur = g.cursor; let t = g.tick;
            if vk < 256 { g.key_state[vk as usize] &= !0x01; g.key_async[vk as usize] &= !0x80; }
            let lparam = 1u64 | (((vk & 0xff) as u64) << 16) | (1u64 << 30) | (1u64 << 31);
            g.queue.push_back(MsgEvent { hwnd: focus, msg: 0x0101, wparam: vk as u64, lparam: lparam as i64, time: t, pt: cur });
        } else if let Some(rest) = ev.strip_prefix("char:") {
            let c: u64 = rest.trim().parse().unwrap_or(0);
            let cur = g.cursor; let t = g.tick;
            g.queue.push_back(MsgEvent { hwnd: focus, msg: 0x0102, wparam: c, lparam: 1, time: t, pt: cur });
        } else if let Some(rest) = ev.strip_prefix("wheel:") {
            // wheel:delta[,x,y] -> WM_MOUSEWHEEL to the focus window (or the
            // window under the cursor); screen coords packed in lParam.
            let mut it = rest.split(',');
            let delta: i64 = it.next().unwrap_or("120").trim().parse().unwrap_or(120);
            let x: i32 = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(g.cursor.0);
            let y: i32 = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(g.cursor.1);
            let cur = (x, y); let t = g.tick;
            let mut target = if g.focus != 0 { g.focus } else { g.capture };
            // Wheel messages on built-in controls are delivered to the parent.
            if let Some(w) = g.windows.get(&target) {
                if controls::ctl_of(&w.class) && w.parent != 0 { target = w.parent; }
            }
            let wparam = (((delta as i64) & 0xffff) as u64) << 16;
            let lparam = ((y as i64 & 0xffff) << 16) | (x as i64 & 0xffff);
            g.queue.push_back(MsgEvent { hwnd: target, msg: 0x020A, wparam, lparam, time: t, pt: cur });
        } else if let Some(rest) = ev.strip_prefix("mousemove:") {
            let mut it = rest.split(',');
            let x: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let y: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            g.cursor = (x, y);
            let t = g.tick;
            // P4.0 drag-move / drag-resize: while a drag is active the move
            // resizes/moves the window and no WM_MOUSEMOVE is queued.
            if let Some((dh, mode, sx, sy, r0)) = g.drag {
                let (dx, dy) = (x - sx, y - sy);
                if mode == 0 {
                    if let Some(w) = g.windows.get_mut(&dh) {
                        let nx = r0.0 + dx; let ny = r0.1 + dy;
                        let (rw, rh) = (r0.2 - r0.0, r0.3 - r0.1);
                        w.rect.0 = nx; w.rect.1 = ny; w.rect.2 = nx + rw; w.rect.3 = ny + rh;
                        w.client.0 = nx; w.client.1 = ny; w.client.2 = nx + rw; w.client.3 = ny + rh;
                    }
                } else {
                    let min_w = 80; let min_h = 40;
                    let mut nw = r0.2 - r0.0; let mut nh = r0.3 - r0.1;
                    if mode == 1 || mode == 3 { nw = (nw + dx).max(min_w); }
                    if mode == 2 || mode == 3 { nh = (nh + dy).max(min_h); }
                    if let Some(w) = g.windows.get_mut(&dh) {
                        w.rect.2 = w.rect.0 + nw; w.rect.3 = w.rect.1 + nh;
                        w.client.2 = w.client.0 + nw; w.client.3 = w.client.1 + nh;
                        let dc = w.dc;
                        if let Some(dc_h) = dc { if let Some(d) = g.dcs.get_mut(&dc_h) { d.w = nw.max(1); d.h = nh.max(1); d.px.resize((nw.max(1) * nh.max(1)) as usize, 0); } }
                    }
                }
                g.composite();
                // fall through to the end of the branch without queuing input
            } else {
            let (target, lx, ly) = if g.capture != 0 {
                let (ox, oy) = g.windows.get(&g.capture).map(|w| (w.rect.0, w.rect.1)).unwrap_or((0, 0));
                (g.capture, x - ox, y - oy)
            } else if g.focus != 0 {
                (g.focus, x, y)
            } else {
                // No focus: route to the topmost visible window under the pointer.
                let mut t = 0u64; let mut lx = x; let mut ly = y;
                for h in g.order.iter().rev() {
                    if let Some(w) = g.windows.get(h) {
                        if w.visible && x >= w.rect.0 && x < w.rect.2 && y >= w.rect.1 && y < w.rect.3 { t = *h; lx = x - w.rect.0; ly = y - w.rect.1; break; }
                    }
                }
                (t, lx, ly)
            };
            let lparam = ((ly as i64 & 0xffff) << 16) | (lx as i64 & 0xffff);
            let md = if g.mouse_down { 1u64 } else { 0 };
            input::track_mouse_move(&mut g, x, y);
            input::send_set_cursor(&mut g, target, lx, ly);
            g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0200, wparam: md, lparam, time: t, pt: (x, y) });
            }
        } else if let Some(rest) = ev.strip_prefix("ime:") {
            // P3.6: scripted IME composition -> WM_IME_START/COMPOSITION/END.
            input::script_ime(&mut g, rest);
        } else if let Some(rest) = ev.strip_prefix("unichar:") {
            input::script_unichar(&mut g, parse_num(rest));
        } else if let Some(rest) = ev.strip_prefix("conkey:") {
            // conkey:<vk>[:<char>[:<ctrlstate>]] -> INPUT_RECORD pair for ReadConsoleInputW
            let mut it = rest.split(':');
            let vk = parse_num(it.next().unwrap_or("0")) as u16;
            let ch = it.next().map(|s| parse_num(s) as u16).unwrap_or(0);
            let ctrl = it.next().map(|s| parse_num(s)).unwrap_or(0);
            crate::con_input_push_key(vk, ch, ctrl);
        } else if let Some(rest) = ev.strip_prefix("mouseup:") {
            let mut it = rest.split(',');
            let x: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let y: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            g.cursor = (x, y);
            let drag = g.drag.take();
            let target = if g.capture != 0 { g.capture } else { hit_test_deep(&g, x, y) };
            if let Some((dh, _, _, _, _)) = drag {
                let t = g.tick;
                g.queue.push_back(MsgEvent { hwnd: dh, msg: 0x0005 /* WM_SIZE */, wparam: 0, lparam: 0, time: t, pt: (x, y) });
            }
            if target != 0 {
                let (ox, oy) = g.windows.get(&target).map(|w| (w.client.0, w.client.1)).unwrap_or((0, 0));
                let (lx, ly) = (x - ox, y - oy);
                let t = g.tick;
                let lp = ((ly as i64 & 0xffff) << 16) | (lx as i64 & 0xffff);
                g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0202 /* WM_LBUTTONUP */, wparam: 0, lparam: lp, time: t, pt: (x, y) });
            }
            g.mouse_down = false;
        } else if let Some(rest) = ev.strip_prefix("click:") {
            'click: {
            let mut it = rest.split(',');
            let x: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let y: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            g.cursor = (x, y);
            // find the deepest visible window containing the point
            let mut target = 0u64;
            let mut local_x = x; let mut local_y = y;
            for h in g.order.clone() {
                if let Some(w) = g.windows.get(&h) {
                    if w.visible && x >= w.client.0 && x < w.client.2 && y >= w.client.1 && y < w.client.3 {
                        target = h;
                        // Descend into children repeatedly (nested containers:
                        // panel -> rebar -> toolbar / combobox).
                        let mut parent_h = h;
                        loop {
                            let mut found = 0u64;
                            if let Some(pw) = g.windows.get(&parent_h) {
                                for c in pw.children.clone() {
                                    if let Some(cw) = g.windows.get(&c) {
                                        if cw.visible && x >= cw.rect.0 && x < cw.rect.2 && y >= cw.rect.1 && y < cw.rect.3 {
                                            found = c;
                                            local_x = x - cw.rect.0;
                                            local_y = y - cw.rect.1;
                                        }
                                    }
                                }
                            }
                            if found == 0 { break; }
                            target = found;
                            parent_h = found;
                        }
                    }
                }
            }
            // A captured window receives all mouse input (client coords relative
            // to it) until ReleaseCapture.
            let (target, local_x, local_y) = if g.capture != 0 {
                let (ox, oy) = g.windows.get(&g.capture).map(|w| (w.rect.0, w.rect.1)).unwrap_or((0, 0));
                (g.capture, x - ox, y - oy)
            } else { (target, local_x, local_y) };
            // P4.0 modal input queue: while a modal dialog is active, mouse
            // input outside the dialog is discarded (the dialog and its
            // children are the only windows that can receive input).
            if g.modal_depth > 0 && !g.dialog_done && g.modal_hwnd != 0 {
                let dlg = g.modal_hwnd;
                let inside = g.windows.get(&dlg).map(|d| x >= d.rect.0 && x < d.rect.2 && y >= d.rect.1 && y < d.rect.3).unwrap_or(false);
                let in_child = g.windows.get(&dlg).map(|d| d.children.iter().any(|c| g.windows.get(c).map(|cw| cw.visible && x >= cw.rect.0 && x < cw.rect.2 && y >= cw.rect.1 && y < cw.rect.3).unwrap_or(false))).unwrap_or(false);
                if !inside && !in_child { break 'click; }
            }
            // P4.0 drag borders: a click on a resizable top-level window's
            // border/corner starts a drag-resize; a click on its caption (when
            // the window has WS_CAPTION and no app-drawn title) starts a drag-move.
            if g.capture == 0 && target != 0 {
                let is_top = g.windows.get(&target).map(|w| w.parent == 0).unwrap_or(false);
                if is_top {
                    if let Some(w) = g.windows.get(&target) {
                        let r = w.rect;
                        let style = w.style;
                        let resizable = style & 0x0004_0000 /* WS_THICKFRAME */ != 0;
                        let caption = style & 0x00C0_0000 /* WS_CAPTION */ == 0x00C0_0000;
                        let border = 5;
                        let right = x >= r.2 - border && x < r.2 && y >= r.1 && y < r.3;
                        let bottom = y >= r.3 - border && y < r.3 && x >= r.0 && x < r.2;
                        let on_left = x >= r.0 && x < r.0 + border && y >= r.1 && y < r.3;
                        let on_top = y >= r.1 && y < r.1 + border && x >= r.0 && x < r.2;
                        if resizable && (right || bottom) && !on_left && !on_top {
                            let mode = if right && bottom { 3 } else if right { 1 } else { 2 };
                            g.drag = Some((target, mode, x, y, (r.0, r.1, r.2, r.3)));
                            break 'click;
                        }
                        if resizable && (on_left || on_top) {
                            // left/top edges: move the opposite corner (unsupported resize direction: treat as move)
                            g.drag = Some((target, 0, x, y, (r.0, r.1, r.2, r.3)));
                            break 'click;
                        }
                        // caption drag-move: within the 26px caption band at the top
                        // of a top-level window (excluding border), only when no
                        // child window covers the point.
                        let over_child = g.windows.get(&target).map(|w| w.children.iter().any(|c| g.windows.get(c).map(|cw| cw.visible && x >= cw.rect.0 && x < cw.rect.2 && y >= cw.rect.1 && y < cw.rect.3).unwrap_or(false))).unwrap_or(false);
                        if caption && !over_child && y >= r.1 && y < r.1 + 26 && x >= r.0 + border && x < r.2 - border {
                            // Only top-level windows whose client area starts at the
                            // rect origin (no chrome offset) treat the band as caption.
                            g.drag = Some((target, 0, x, y, (r.0, r.1, r.2, r.3)));
                            break 'click;
                        }
                    }
                }
            }
            let lparam = ((local_y as i64 & 0xffff) << 16) | (local_x as i64 & 0xffff);
            let t = g.tick;
            if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] click ({},{}) -> target={:#x} local=({},{})", x, y, target, local_x, local_y); }
            if g.capture == 0 && target != 0 { set_focus_inner(&mut g, target); }
            input::send_set_cursor(&mut g, target, local_x, local_y);
            g.mouse_down = true;
            g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0201, wparam: 1, lparam, time: t, pt: (x, y) });
            g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0202, wparam: 0, lparam, time: t + 1, pt: (x, y) });
            g.mouse_down = false;
            }
        } else if ev == "timer" {
            g.timers.push((focus, 1, 16, now));
            // Also mark the focused window dirty so WM_PAINT is delivered
            // again after idle work (Scintilla styles/paints on its timer).
            if focus != 0 { if let Some(w) = g.windows.get_mut(&focus) { w.dirty = true; } }
        } else if ev == "quit" {
            g.quit = true;
        }
    }
    if let Some(ev) = g.queue.pop_front() {
        if !remove { g.queue.push_front(ev.clone()); }
        return Some(WinMsg { hwnd: ev.hwnd, message: ev.msg, _pad: 0, wParam: ev.wparam, lParam: ev.lparam, time: ev.time as u32, _pad2: 0, pt: ev.pt });
    }
    if g.quit {
        return Some(WinMsg { hwnd: 0, message: 0x0012 /* WM_QUIT */, _pad: 0, wParam: g.quit_code as u64, lParam: 0, time: g.tick as u32, _pad2: 0, pt: (0, 0) });
    }
    None
}

extern "win64" fn u32_get_message_w(msg: *mut WinMsg, _hwnd: HWND, _min: u32, _max: u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] GetMessage"); }
    input::note_ui_thread();
    if msg.is_null() { return 0; }
    loop {
        if let Some(m) = pump_next(true) {
            if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] GetMessage ret hwnd={:#x} msg={:#x}", m.hwnd, m.message); }
            unsafe { *msg = m; }
            if m.message == 0x0012 { return 0; }
            return 1;
        }
        windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(2));
        // No pending messages and no quit: stop waiting for headless tests once
        // the queue is drained (matches PeekMessage-only apps and avoids hangs).
        let g = k().lock().unwrap();
        if g.queue.is_empty() && g.input_pos >= g.input_script.len() && !g.quit {
            // Keep blocking only when there is a visible window; otherwise stop.
            // WINDULATOR_GETMESSAGE_BLOCK=1 forces blocking (never a spurious 0)
            // for frameworks like WPF that treat GetMessage()==0 as WM_QUIT.
            if g.order.is_empty() && std::env::var_os("WINDULATOR_GETMESSAGE_BLOCK").is_none() { return 0; }
        }
    }
}
extern "win64" fn u32_peek_message_w(msg: *mut WinMsg, _hwnd: HWND, _min: u32, _max: u32, remove: u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] PeekMessage remove={}", remove); }
    if msg.is_null() { return 0; }
    match pump_next(remove != 0) {
        Some(m) => { unsafe { *msg = m; } 1 }
        None => 0,
    }
}
extern "win64" fn u32_translate_message(msg: *const WinMsg) -> i32 {
    if msg.is_null() { return 0; }
    let m = unsafe { *msg };
    // WM_KEYDOWN / WM_SYSKEYDOWN -> translate to WM_CHAR for printable keys.
    if m.message == 0x0100 || m.message == 0x0104 {
        let vk = m.wParam as u32 & 0xff;
        let shift = { let g = k().lock().unwrap(); g.key_state[0x10] & 0x01 };
        if let Some(ch) = vk_to_char(vk, shift) {
            let mut g = k().lock().unwrap();
            let lp = (1u64 << 24) | (1u64 << 29) | (1u64 << 31);
            let target = if m.hwnd != 0 { m.hwnd } else { g.focus };
            let (t, c) = (g.tick, g.cursor);
            g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0102, wparam: ch as u64, lparam: lp as i64, time: t, pt: c });
            return 1;
        }
    }
    0
}
/// Built-in controls do not receive WM_MOUSEWHEEL / WM_VSCROLL themselves:
/// Windows sends them to the parent (the control id is in the high word of
/// wParam for scrollbar notifications; WM_MOUSEWHEEL keeps the screen point).
fn route_control_notify(m: &WinMsg) -> (u64, u32, u64, i64) {
    let mut hwnd = m.hwnd; let mut msg = m.message; let mut wp = m.wParam; let mut lp = m.lParam;
    if msg == 0x020A {
        let cls = k().lock().unwrap().windows.get(&hwnd).map(|w| w.class.clone()).unwrap_or_default();
        if controls::ctl_of(&cls) {
            if let Some(parent) = k().lock().unwrap().windows.get(&hwnd).map(|w| w.parent) {
                if parent != 0 { hwnd = parent; }
            }
        }
    } else if msg == 0x0114 /* WM_VSCROLL */ || msg == 0x0115 /* WM_HSCROLL */ {
        let cls = k().lock().unwrap().windows.get(&hwnd).map(|w| w.class.clone()).unwrap_or_default();
        if controls::ctl_of(&cls) {
            if let Some((parent, id)) = k().lock().unwrap().windows.get(&hwnd).map(|w| (w.parent, w.id)) {
                if parent != 0 {
                    // Scrollbar notifications carry the control id in the high word.
                    let code = wp & 0xffff;
                    wp = code | ((id as u64 & 0xffff) << 16);
                    hwnd = parent;
                }
            }
        }
    }
    let _ = (&mut msg, &mut lp);
    (hwnd, msg, wp, lp)
}
extern "win64" fn u32_dispatch_message_w(msg: *const WinMsg) -> i64 {
    if msg.is_null() { return 0; }
    let m = unsafe { *msg };
    let (h, mm, wp, lp) = route_control_notify(&m);
    send_message_inner(h, mm, wp, lp)
}
extern "win64" fn u32_begin_paint(hwnd: HWND, ps: *mut u8) -> HDC {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] BeginPaint hwnd={:p}", hwnd); }
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    let (dc, rc) = match g.windows.get(&h) {
        Some(w) => (w.dc.unwrap_or(0), (w.client.0, w.client.1, w.client.2, w.client.3)),
        None => (0, (0, 0, 0, 0)),
    };
    if std::env::var_os("WINDULATOR_TRACE_PAINT").is_some() { eprintln!("[paint] BeginPaint hwnd={:#x} dc={:#x} rc={:?}", h, dc, rc); }
    if !ps.is_null() {
        // PAINTSTRUCT (x64): hdc@0, fErase@8, rcPaint@12 (4 ints), fRestore@28,
        // fIncUpdate@32, rgbReserved@36.  rcPaint must cover the whole client
        // area: Scintilla's WndPaint uses ps.rcPaint as the paint rectangle and
        // draws nothing when it is empty.
        unsafe {
            core::ptr::write_bytes(ps, 0, 72);
            *(ps as *mut u64) = dc as u64;
            *(ps.add(8) as *mut i32) = 0;
            *(ps.add(12) as *mut i32) = rc.0;
            *(ps.add(16) as *mut i32) = rc.1;
            *(ps.add(20) as *mut i32) = rc.2;
            *(ps.add(24) as *mut i32) = rc.3;
        }
    }
    dc as HDC
}
extern "win64" fn u32_end_paint(hwnd: HWND, _ps: *mut u8) -> i32 {
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    if std::env::var_os("WINDULATOR_PAINT_DUMP").is_some() {
        if let Some(w) = g.windows.get(&h) {
            let (w_, h_, dc_h) = (w.rect.2 - w.rect.0, w.rect.3 - w.rect.1, w.dc);
            let mut nonwhite = 0usize;
            let mut dark = 0usize;
            if let Some(dc) = dc_h.and_then(|d| g.dcs.get(&d)) {
                nonwhite = dc.px.iter().filter(|&&p| (p & 0x00ff_ffff) != 0x00ff_ffff).count();
                dark = dc.px.iter().filter(|&&p| (p & 0x00ff_ffff) < 0x00404040).count();
                let first = dc.px.iter().enumerate().find(|(_, &p)| (p & 0x00ff_ffff) < 0x00404040).map(|(i, _)| (i as i32 % dc.w, i as i32 / dc.w));
                eprintln!("[paint] EndPaint hwnd={:#x} cls={:?} size={}x{} dc={:?} nonwhite={} dark={} first_dark={:?} rect=({},{},{},{})", h, w.class, w_, h_, dc_h, nonwhite, dark, first, w.rect.0, w.rect.1, w.rect.2, w.rect.3);
            }
        }
    }
    g.composite();
    1
}
extern "win64" fn u32_get_dc(hwnd: HWND) -> HDC {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] GetDC hwnd={:p}", hwnd); }
    let g = k().lock().unwrap();
    let h = if hwnd.is_null() { 0 } else { hwnd as u64 };
    if h == 0 {
        // screen DC: create one over the frame
        drop(g);
        let mut g = k().lock().unwrap();
        let d = g.new_dc(SCREEN_W, SCREEN_H, 0);
        return d as HDC;
    }
    g.windows.get(&h).and_then(|w| w.dc).unwrap_or(0) as HDC
}
extern "win64" fn u32_release_dc(hwnd: HWND, _dc: HDC) -> i32 {
    let mut g = k().lock().unwrap();
    if !hwnd.is_null() { let _ = hwnd; g.composite(); }
    1
}
extern "win64" fn u32_get_client_rect(hwnd: HWND, rc: *mut i32) -> i32 {
    if rc.is_null() { return 0; }
    let g = k().lock().unwrap();
    let w = match g.windows.get(&(hwnd as u64)) { Some(w) => w, None => { unsafe { *rc = 0; *(rc.add(1)) = 0; *(rc.add(2)) = 100; *(rc.add(3)) = 100; } return 1; } };
    unsafe { *rc = 0; *(rc.add(1)) = 0; *(rc.add(2)) = w.client.2 - w.client.0; *(rc.add(3)) = w.client.3 - w.client.1; }
    1
}
extern "win64" fn u32_get_window_rect(hwnd: HWND, rc: *mut i32) -> i32 {
    if rc.is_null() { return 0; }
    let g = k().lock().unwrap();
    if let Some(w) = g.windows.get(&(hwnd as u64)) {
        unsafe { *rc = w.rect.0; *(rc.add(1)) = w.rect.1; *(rc.add(2)) = w.rect.2; *(rc.add(3)) = w.rect.3; }
    }
    1
}
extern "win64" fn u32_set_window_text_w(hwnd: HWND, text: *const u16) -> i32 {
    let s = win64_wstr(text);
    let mut g = k().lock().unwrap();
    if let Some(w) = g.windows.get_mut(&(hwnd as u64)) { w.title = s; }
    1
}
extern "win64" fn u32_set_window_text_a(hwnd: HWND, text: *const u8) -> i32 {
    let s = win64_cstr(text);
    let mut g = k().lock().unwrap();
    if let Some(w) = g.windows.get_mut(&(hwnd as u64)) { w.title = s; }
    1
}
extern "win64" fn u32_get_class_name_w(hwnd: HWND, buf: *mut u16, max: i32) -> i32 {
    if buf.is_null() || max <= 0 { return 0; }
    let cls = k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.class.clone()).unwrap_or_default();
    let w: Vec<u16> = cls.encode_utf16().collect();
    let n = w.len().min(max as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as i32
}
extern "win64" fn u32_get_class_name_a(hwnd: HWND, buf: *mut u8, max: i32) -> i32 {
    if buf.is_null() || max <= 0 { return 0; }
    let cls = k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.class.clone()).unwrap_or_default();
    let b = cls.as_bytes();
    let n = b.len().min(max as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as i32
}
extern "win64" fn u32_enum_child_windows(parent: HWND, cb: u64, lparam: i64) -> i32 {
    if cb == 0 { return 0; }
    let kids: Vec<u64> = k().lock().unwrap().windows.get(&(parent as u64)).map(|w| w.children.clone()).unwrap_or_default();
    let f: extern "win64" fn(u64, i64) -> i32 = unsafe { core::mem::transmute(cb) };
    for h in kids { if f(h, lparam) == 0 { break; } }
    1
}

extern "win64" fn u32_get_window_text_w(hwnd: HWND, buf: *mut u16, max: i32) -> i32 {
    let g = k().lock().unwrap();
    let s = g.windows.get(&(hwnd as u64)).map(|w| w.title.clone()).unwrap_or_default();
    let w: Vec<u16> = s.encode_utf16().collect();
    if buf.is_null() || max <= 0 { return w.len() as i32; }
    let n = w.len().min(max as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as i32
}
extern "win64" fn u32_set_window_pos(hwnd: HWND, _after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32 {
    let mut g = k().lock().unwrap();
    // Z-order: SWP_NOZORDER (0x0004) keeps the current order; otherwise the
    // window is inserted relative to hWndInsertAfter (0=TOP, 1=BOTTOM,
    // 2=TOPMOST, 3=NOTOPMOST, or a sibling HWND).  Top-level windows only.
    let is_top = g.windows.get(&(hwnd as u64)).map(|w| w.parent == 0).unwrap_or(false);
    if flags & 0x0004 == 0 && is_top {
        g.z_insert_after(hwnd as u64, _after as u64);
    }
    // SWP_NOACTIVATE (0x0010): do not activate the window when shown/raised.
    let activate = flags & 0x0010 == 0 && is_top && (flags & 0x0080 /* SWP_HIDEWINDOW */ == 0);
    // For child windows, x/y are relative to the parent's client area.
    let parent = g.windows.get(&(hwnd as u64)).map(|w| w.parent).unwrap_or(0);
    let (px, py) = if parent != 0 { g.windows.get(&parent).map(|p| (p.client.0, p.client.1)).unwrap_or((0, 0)) } else { (0, 0) };
    let mut dc_resize: Option<(u64, i32, i32)> = None;
    if let Some(w) = g.windows.get_mut(&(hwnd as u64)) {
        if flags & 0x0002 != 0 { // SWP_NOMOVE
        } else {
            let abs_x = px + x; let abs_y = py + y;
            let dx = abs_x - w.rect.0; let dy = abs_y - w.rect.1;
            w.rect.0 = abs_x; w.rect.1 = abs_y; w.rect.2 += dx; w.rect.3 += dy;
            w.client.0 += dx; w.client.1 += dy; w.client.2 += dx; w.client.3 += dy;
        }
        if flags & 0x0001 == 0 { // !SWP_NOSIZE
            let dw = cx - (w.rect.2 - w.rect.0); let dh = cy - (w.rect.3 - w.rect.1);
            w.rect.2 += dw; w.rect.3 += dh; w.client.2 += dw; w.client.3 += dh;
            // Resize backing DC (deferred to avoid a second mutable borrow)
            dc_resize = w.dc.map(|dc_h| (dc_h, (w.rect.2 - w.rect.0).max(1), (w.rect.3 - w.rect.1).max(1)));
        }
        // SWP_SHOWWINDOW (0x40) / SWP_HIDEWINDOW (0x80).
        if flags & 0x40 != 0 { w.visible = true; }
        if flags & 0x80 != 0 { w.visible = false; }
    }
    if let Some((dc_h, nw, nh)) = dc_resize {
        if let Some(dc) = g.dcs.get_mut(&dc_h) { dc.w = nw; dc.h = nh; dc.px.resize((nw * nh) as usize, 0x00c0c0c0); }
    }
    // Notify the window of its new size (WM_SIZE) only after the lock is
    // released so handlers can query geometry / create children.
    let do_size = flags & 0x0001 == 0;
    let (wc, hc) = if do_size { (cx, cy) } else { (0, 0) };
    drop(g);
    if do_size && hc != 0 {
        send_message_inner(hwnd as u64, 0x0005 /* WM_SIZE */, 0, ((hc as i64 & 0xffff) << 16) | (wc as i64 & 0xffff));
    }
    if activate && !hwnd.is_null() {
        // Raise to foreground + activate (SetWindowPos without SWP_NOACTIVATE).
        let _ = crate::win32k::input::foreground_set(hwnd as u64);
    }
    k().lock().unwrap().composite();
    // P3.5: report WM_DPICHANGED when the window lands on a different-DPI monitor.
    if !hwnd.is_null() { dpi::notify_dpi_change(hwnd as u64); }
    1
}
extern "win64" fn u32_move_window(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32 {
    let r = u32_set_window_pos(hwnd, core::ptr::null_mut(), x, y, w, h, if repaint != 0 { 0 } else { 0x0004 });
    let _ = r; 1
}
extern "win64" fn u32_is_window_visible(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.visible as i32).unwrap_or(0)
}
extern "win64" fn u32_enable_window(hwnd: HWND, enable: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    if let Some(w) = g.windows.get_mut(&h) {
        let was = w.enabled;
        w.enabled = enable != 0;
        if was != w.enabled {
            // EN_CHANGE-like notifications are not sent for EnableWindow; just
            // make sure the window repaints.
            w.dirty = true;
        }
        return was as i32;
    }
    0
}
extern "win64" fn u32_invalidate_rect(hwnd: HWND, _rc: *const c_void, erase: i32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] InvalidateRect hwnd={:p} erase={}", hwnd, erase); }
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    if let Some(w) = g.windows.get_mut(&h) { w.dirty = true; }
    1
}
extern "win64" fn u32_get_shell_window() -> HWND { core::ptr::null_mut() }
extern "win64" fn u32_get_desktop_window() -> HWND { 0x100 as HWND }
extern "win64" fn u32_get_foreground_window() -> HWND {
    let fg = crate::win32k::input::foreground_get();
    if fg != 0 { return fg as HWND; }
    let g = k().lock().unwrap();
    g.order.last().map(|h| *h as HWND).unwrap_or(core::ptr::null_mut())
}
extern "win64" fn u32_set_active_window(hwnd: HWND) -> HWND {
    let mut g = k().lock().unwrap();
    let old = g.active;
    let new = hwnd as u64;
    g.active = new;
    if new != 0 { crate::win32k::input::set_foreground_raw(new); }
    let t = g.tick; let cur = g.cursor;
    if old != new {
        if old != 0 { g.queue.push_back(MsgEvent { hwnd: old, msg: 0x0006 /* WM_ACTIVATE */, wparam: 0, lparam: new as i64, time: t, pt: cur }); }
        if new != 0 { g.queue.push_back(MsgEvent { hwnd: new, msg: 0x0006 /* WM_ACTIVATE */, wparam: 1, lparam: old as i64, time: t, pt: cur }); }
    }
    old as HWND
}
extern "win64" fn u32_get_active_window() -> HWND { k().lock().unwrap().active as HWND }
/// Change keyboard focus: send WM_KILLFOCUS to the old window and WM_SETFOCUS
/// to the new one (both posted so the message loop delivers them; SetFocus
/// itself is documented as queuing these notifications).
fn set_focus_inner(g: &mut K, hwnd: u64) -> u64 {
    let old = g.focus;
    if old == hwnd { return old; }
    g.focus = hwnd;
    // Notify synchronously (like SendMessage) so applications that set focus
    // and immediately query state see consistent results; our window procs do
    // not call SetFocus re-entrantly.
    old
}
extern "win64" fn u32_set_focus(hwnd: HWND) -> HWND {
    let old = { let mut g = k().lock().unwrap(); set_focus_inner(&mut g, hwnd as u64) };
    // Notifications are posted (like Windows' queued focus messages) so a
    // SetFocus from inside a control message cannot re-enter send_message
    // while the control-data map is borrowed.
    let mut g = k().lock().unwrap();
    let t = g.tick; let cur = g.cursor;
    if old != 0 { g.queue.push_back(MsgEvent { hwnd: old, msg: 0x0008 /* WM_KILLFOCUS */, wparam: hwnd as u64, lparam: 0, time: t, pt: cur }); }
    if hwnd as u64 != 0 { g.queue.push_back(MsgEvent { hwnd: hwnd as u64, msg: 0x0007 /* WM_SETFOCUS */, wparam: old, lparam: 0, time: t, pt: cur }); }
    old as HWND
}
/// Deliver pending focus notifications now (SendMessage/SetFocus in Windows
/// processes focus changes before returning when the target is the same
/// thread; scripted probes rely on the callbacks having run).
extern "win64" fn u32_flush_focus() -> i32 {
    let msgs: Vec<MsgEvent> = { let mut g = k().lock().unwrap(); let (mut a, mut b) = (Vec::new(), Vec::new()); g.queue.retain(|e| { if e.msg == 0x0007 || e.msg == 0x0008 { (if e.msg == 0x0007 { &mut a } else { &mut b }).push(e.clone()); false } else { true } }); a.extend(b); a };
    for m in msgs { let _ = send_message_inner(m.hwnd, m.msg, m.wparam, m.lparam); }
    1
}
extern "win64" fn u32_get_focus() -> HWND { k().lock().unwrap().focus as HWND }
extern "win64" fn u32_set_capture(hwnd: HWND) -> HWND {
    let old = { let mut g = k().lock().unwrap(); let old = g.capture; let new = hwnd as u64; if old != new { g.capture = new; } old };
    if old != hwnd as u64 && old != 0 { let _ = send_message_inner(old, 0x0215 /* WM_CAPTURECHANGED */, hwnd as u64, 0); }
    old as HWND
}
extern "win64" fn u32_release_capture() -> i32 {
    let old = { let mut g = k().lock().unwrap(); let old = g.capture; g.capture = 0; old };
    if old != 0 { let _ = send_message_inner(old, 0x0215 /* WM_CAPTURECHANGED */, 0, 0); }
    1
}
extern "win64" fn u32_set_timer(hwnd: HWND, id: u64, elapse: u32, proc: u64) -> u64 {
    let mut g = k().lock().unwrap();
    let id = if id == 0 { g.next_timer } else { id };
    if id == g.next_timer { g.next_timer += 1; }
    let now = g.tick;
    g.timers.retain(|t| !(t.0 == hwnd as u64 && t.1 == id));
    g.timers.push((hwnd as u64, id, elapse, now));
    let _ = proc;
    id
}
extern "win64" fn u32_kill_timer(hwnd: HWND, id: u64) -> i32 {
    k().lock().unwrap().timers.retain(|t| !(t.0 == hwnd as u64 && t.1 == id)); 1
}
extern "win64" fn u32_register_window_message_w(name: *const u16) -> u32 {
    // RegisterWindowMessageW: unique (0xC000..0xFFFF) id per distinct name.
    // Returning the same id for every name makes unrelated framework messages
    // (e.g. WPF Dispatcher's queue-wake message vs its other registered
    // messages) collide.
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static MAP: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    let n = if name.is_null() { String::new() } else {
        let mut v = Vec::new(); let mut i = 0isize;
        loop { let c = unsafe { *name.offset(i) }; if c == 0 { break; } v.push(c); i += 1; }
        String::from_utf16_lossy(&v)
    };
    let m = MAP.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = m.lock().unwrap();
    if let Some(&id) = g.get(&n) { return id; }
    let id = 0xC000 + (g.len() as u32);
    g.insert(n, id);
    id
}
/// Draw the active message box into the composited frame (a real window:
/// caption bar, text, OK button with focus ring).
impl K {
    fn draw_msgbox(&mut self) {
        let Some(m) = self.msgbox.clone() else { return };
        let mut dc = Dc { w: SCREEN_W, h: SCREEN_H, px: core::mem::take(&mut self.frame),
            sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0x000000, bk_color: 0x00ffffff,
            bk_mode: 1, window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() };
        // window frame + title bar
        fill_rect(&mut dc, m.x, m.y, m.x + m.w, m.y + m.h, 0x00f0f0f0);
        rect_outline(&mut dc, m.x, m.y, m.x + m.w - 1, m.y + m.h - 1, 0x00808080, 1);
        fill_rect(&mut dc, m.x + 1, m.y + 1, m.x + m.w - 1, m.y + 24, 0x00309ce6);
        draw_text(&mut dc, m.x + 8, m.y + 5, &m.caption, 0x00ffffff, None, 1);
        // text lines (wrap at ~ m.w - 32 px)
        let mut y = m.y + 36;
        for line in m.text.split('\n') {
            draw_text(&mut dc, m.x + 16, y, line, 0x000000, None, 1);
            y += 20;
        }
        // OK button
        let bw = 78; let bh = 24;
        let bx = m.x + (m.w - bw) / 2; let by = m.y + m.h - bh - 12;
        fill_rect(&mut dc, bx, by, bx + bw, by + bh, 0x00e1e1e1);
        rect_outline(&mut dc, bx, by, bx + bw - 1, by + bh - 1, 0x00808080, 1);
        let (tw, _) = crate::font::measure("OK", 16);
        draw_text(&mut dc, bx + (bw - tw) / 2, by + 4, "OK", 0x000000, None, 1);
        self.frame = dc.px;
        if let Ok(path) = std::env::var("WINDULATOR_POPUP_DUMP") {
            let mut buf: Vec<u8> = Vec::with_capacity(self.frame.len() * 3 + 16);
            buf.extend_from_slice(format!("P6\n{} {} 255\n", SCREEN_W, SCREEN_H).as_bytes());
            for &p in &self.frame { buf.push(((p >> 16) & 0xff) as u8); buf.push(((p >> 8) & 0xff) as u8); buf.push((p & 0xff) as u8); }
            let _ = windulator_sys::fs::write(&path, &buf);
        }
    }
}
impl K {
    fn draw_taskdialog(&mut self) {
        let Some(t) = self.taskdlg.clone() else { return };
        let mut dc = Dc { w: SCREEN_W, h: SCREEN_H, px: core::mem::take(&mut self.frame),
            sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0x000000, bk_color: 0x00ffffff,
            bk_mode: 1, window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() };
        fill_rect(&mut dc, t.x, t.y, t.x + t.w, t.y + t.h, 0x00ffffff);
        rect_outline(&mut dc, t.x, t.y, t.x + t.w - 1, t.y + t.h - 1, 0x00808080, 1);
        fill_rect(&mut dc, t.x + 1, t.y + 1, t.x + t.w - 1, t.y + 26, 0x00f0f0f0);
        draw_text(&mut dc, t.x + 10, t.y + 6, &t.title, 0x000000, None, 1);
        let mut y = t.y + 40;
        if !t.main.is_empty() { draw_text(&mut dc, t.x + 16, y, &t.main, 0x000000, None, 1); y += 26; }
        if !t.content.is_empty() {
            for line in t.content.split('\n') { draw_text(&mut dc, t.x + 16, y, line, 0x000000, None, 1); y += 20; }
        }
        let nbtn = t.buttons.len() as i32; let bw = 80; let bh = 24; let gap = 8;
        let total = nbtn * bw + (nbtn - 1).max(0) * gap;
        let bx0 = t.x + t.w - total - 16; let by = t.y + t.h - bh - 12;
        for (i, (_id, label)) in t.buttons.iter().enumerate() {
            let bx = bx0 + i as i32 * (bw + gap);
            fill_rect(&mut dc, bx, by, bx + bw, by + bh, 0x00e1e1e1);
            rect_outline(&mut dc, bx, by, bx + bw - 1, by + bh - 1, 0x00808080, 1);
            draw_text(&mut dc, bx + 12, by + 4, label, 0x000000, None, 1);
        }
        if !t.verify.is_empty() {
            let vx = t.x + 16; let vy = t.y + t.h - bh - 16;
            rect_outline(&mut dc, vx, vy, vx + 14, vy + 14, 0x00808080, 1);
            draw_text(&mut dc, vx + 22, vy, &t.verify, 0x000000, None, 1);
        }
        self.frame = dc.px;
        if let Ok(path) = std::env::var("WINDULATOR_POPUP_DUMP") {
            let mut buf: Vec<u8> = Vec::with_capacity(self.frame.len() * 3 + 16);
            buf.extend_from_slice(format!("P6\n{} {} 255\n", SCREEN_W, SCREEN_H).as_bytes());
            for &p in &self.frame { buf.push(((p >> 16) & 0xff) as u8); buf.push(((p >> 8) & 0xff) as u8); buf.push((p & 0xff) as u8); }
            let _ = windulator_sys::fs::write(&path, &buf);
        }
    }
}
fn msgbox_modal_loop(owner: u64, text: &str, caption: &str, typ: u32) -> i32 {
    // Estimate size from the text.
    let widest = text.split('\n').map(|l| crate::font::measure(l, 16).0).max().unwrap_or(80);
    let lines = text.split('\n').count() as i32;
    let w = (widest + 48).clamp(140, 520);
    let h = (48 + lines * 20 + 44).clamp(110, 420);
    let (ox, oy) = if owner != 0 {
        let g = k().lock().unwrap();
        g.windows.get(&owner).map(|pw| ((pw.client.0 + pw.client.2) / 2 - w / 2, (pw.client.1 + pw.client.3) / 2 - h / 2)).unwrap_or(((SCREEN_W - w) / 2, (SCREEN_H - h) / 2))
    } else { ((SCREEN_W - w) / 2, (SCREEN_H - h) / 2) };
    let (x, y) = (ox.max(0), oy.max(0));
    let state = MsgBoxState { hwnd: 0, owner, x, y, w, h, text: text.to_string(), caption: caption.to_string(), done: false, result: 1 };
    {
        let mut g = k().lock().unwrap();
        g.msgbox = Some(state.clone());
        g.composite();
    }
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() {
        eprintln!("[gui] MessageBoxW caption={:?} text={:?} type={:#x} at ({},{}) {}x{}", caption, text, typ, x, y, w, h);
    }
    // Modal loop: Enter / Escape / click on the OK button (or anywhere in the
    // dialog) closes with IDOK (1).  Without scripted input the first timer /
    // quit event dismisses it (headless apps should not hang).
    let bx = x + (w - 78) / 2; let by = y + h - 24 - 12;
    let mut result = 1;
    loop {
        let ev = {
            let mut g = k().lock().unwrap();
            if g.quit { g.msgbox = None; return 1; }
            if g.input_pos >= g.input_script.len() {
                // no more scripted input: close the dialog (like pressing OK)
                g.msgbox = None; g.composite(); return 1;
            }
            let e = g.input_script[g.input_pos].clone();
            g.input_pos += 1;
            e
        };
        if let Some(rest) = ev.strip_prefix("click:") {
            let mut it = rest.split(',');
            let cx: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let cy: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            if cx >= bx && cx < bx + 78 && cy >= by && cy < by + 24 { result = 1; break; }
            if cx >= x && cx < x + w && cy >= y && cy < y + h { continue; } // click inside elsewhere
            continue;
        } else if let Some(rest) = ev.strip_prefix("key:") {
            let vk: u32 = rest.trim().parse().unwrap_or(0);
            if vk == 0x0d { result = 1; break; }      // VK_RETURN -> IDOK
            if vk == 0x1b { result = 2; break; }      // VK_ESCAPE -> IDCANCEL
            continue;
        } else {
            continue; // timer / char: ignored
        }
    }
    {
        let mut g = k().lock().unwrap();
        g.msgbox = None;
        g.composite();
    }
    result
}
extern "win64" fn u32_message_box_w(_hwnd: HWND, text: *const u16, cap: *const u16, typ: u32) -> i32 {
    let t = win64_wstr(text);
    let c = win64_wstr(cap);
    eprintln!("{}: {}", c, t);
    msgbox_modal_loop(_hwnd as u64, &t, &c, typ)
}
extern "win64" fn u32_message_box_a(_hwnd: HWND, text: *const u8, cap: *const u8, typ: u32) -> i32 {
    let t = win64_cstr(text);
    let c = win64_cstr(cap);
    eprintln!("{}: {}", c, t);
    msgbox_modal_loop(_hwnd as u64, &t, &c, typ)
}
extern "win64" fn u32_message_box_w2(text: *const u16, cap: *const u16, typ: u32) -> i32 {
    u32_message_box_w(core::ptr::null_mut(), text, cap, typ)
}
extern "win64" fn u32_get_system_metrics(idx: i32) -> i32 {
    match idx {
        0 => SCREEN_W, 1 => SCREEN_H,          // SM_CXSCREEN / SM_CYSCREEN
        4 => 23, 5 => 23,                      // SM_CYCAPTION / SM_CYSIZEFRAME-ish
        11 => 32, 12 => 32,                    // SM_CXICON / SM_CYICON
        32 => 1, 33 => 1,                      // SM_MOUSEPRESENT / SM_DEBUG
        49 => 16, 50 => 16,                    // SM_CXSMICON / SM_CYSMICON
        _ => 0,
    }
}
// P3: WinForms needs window-metrics helpers, DPI hosting no-ops, a window
// station handle and a device-caps query.
// P3: WinForms/Win32 helpers.
extern "win64" fn u32_map_window_points(from: HWND, to: HWND, pts: *mut i32, n: u32) -> i32 {
    if pts.is_null() { return 0; }
    let g = k().lock().unwrap();
    let origin = |h: HWND| -> (i32, i32) {
        if h.is_null() { return (0, 0); }
        g.windows.get(&(h as u64)).map(|w| (w.client.0, w.client.1)).unwrap_or((0, 0))
    };
    let (fx, fy) = origin(from);
    let (tx, ty) = origin(to);
    let (dx, dy) = (fx - tx, fy - ty);
    for i in 0..n as usize {
        unsafe { *pts.add(i * 2) += dx; *pts.add(i * 2 + 1) += dy; }
    }
    0
}
extern "win64" fn u32_get_user_object_information_w(h: u64, idx: i32, buf: *mut u8, len: u32, needed: *mut u32) -> i32 {
    // UOI_FLAGS=1 (USEROBJECTFLAGS: fInherit, fReserved, dwFlags=WSF_VISIBLE=1),
    // UOI_NAME=2 ("WinSta0"), UOI_TYPE=3 ("WindowStation").
    if !needed.is_null() { unsafe { *needed = 0; } }
    match idx {
        1 => { if !buf.is_null() && len >= 12 { unsafe { core::ptr::write_bytes(buf, 0, 12); *(buf.add(8) as *mut u32) = 1; } } if !needed.is_null() { unsafe { *needed = 12; } } 1 }
        2 => { let w: Vec<u16> = "WinSta0\0".encode_utf16().collect(); if !buf.is_null() && (len as usize) >= w.len() * 2 { unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len()); } } if !needed.is_null() { unsafe { *needed = (w.len() * 2) as u32; } } 1 }
        3 => { let w: Vec<u16> = "WindowStation\0".encode_utf16().collect(); if !buf.is_null() && (len as usize) >= w.len() * 2 { unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len()); } } if !needed.is_null() { unsafe { *needed = (w.len() * 2) as u32; } } 1 }
        _ => { let _ = h; 1 }
    }
}
extern "win64" fn gdi_create_dc_w(_driver: *const u16, _dev: *const u16, _out: *const u16, _in: *const u8) -> u64 {
    // A memory DC covering the screen.
    let mut g = k().lock().unwrap();
    let id = g.next_dc; g.next_dc += 1;
    g.dcs.insert(id, Dc { w: SCREEN_W, h: SCREEN_H, px: vec![0; (SCREEN_W * SCREEN_H) as usize], sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0, bk_color: 0xffffff, bk_mode: 2, window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() });
    id
}
extern "win64" fn gdi_get_palette_entries(_h: u64, _start: u32, _count: u32, _out: *mut u8) -> u32 { 0 }
extern "win64" fn gdi_get_object_type(h: u64) -> u32 {
    // OBJ_DC=3, OBJ_BRUSH=2, OBJ_PEN=1, OBJ_FONT=6, OBJ_BITMAP=7.  Handles from
    // this implementation: DCs live in K.dcs, everything else unknown -> 0.
    let g = k().lock().unwrap();
    if g.dcs.contains_key(&h) { return 3; }
    0
}
extern "win64" fn u32_adjust_window_rect_ex(rc: *mut i32, style: u32, _ex: u32, _menu: i32) -> i32 {
    if rc.is_null() { return 0; }
    // Approximate the non-client frame: caption 23 + border 8 on each side.
    let has_caption = style & 0x00c0_0000 != 0; // WS_CAPTION
    let top = if has_caption { 31 } else { 8 };
    unsafe { *rc.add(1) -= top; *rc.add(3) += top + 8; *rc.add(0) -= 8; *rc.add(2) += 8; }
    1
}
extern "win64" fn u32_adjust_window_rect(rc: *mut i32, style: u32, _menu: i32) -> i32 {
    u32_adjust_window_rect_ex(rc, style, 0, 0)
}
extern "win64" fn u32_dpi_ctx_equal(a: i64, b: i64) -> i32 { if a == b { 1 } else { 0 } }
extern "win64" fn u32_dpi_hosting_get() -> i32 { 0 }
extern "win64" fn u32_dpi_hosting_set(_v: i32) -> i32 { 0 }
extern "win64" fn u32_get_process_window_station() -> u64 { 0x7700 }
extern "win64" fn u32_create_icon_from_resource_ex(_data: *const u8, _len: u32, _f: u32, _w: i32, _h: i32, _planes: u32, _bpp: u32) -> u64 { 0x7710 }
extern "win64" fn gdi_get_device_caps(_hdc: u64, idx: i32) -> i32 {
    match idx {
        8 /* HORZRES */ => 1024,
        10 /* VERTRES */ => 768,
        12 /* BITSPIXEL */ => 32,
        14 /* PLANES */ => 1,
        88 /* LOGPIXELSX */ => 96,
        90 /* LOGPIXELSY */ => 96,
        _ => 0,
    }
}
extern "win64" fn u32_system_parameters_info_w(act: u32, _p: u32, pv: *mut c_void, _f: u32) -> i32 {
    // SPI_GETWORKAREA (0x30) / SPI_GETCLIENTAREAANIMATION etc.  Fill the
    // work-area rectangle for the few queries that modern apps (Notepad4)
    // make before CreateWindow; other queries just report success.
    if act == 0x0030 && !pv.is_null() {
        let rc = pv as *mut i32;
        unsafe { *rc = 0; *rc.add(1) = 0; *rc.add(2) = SCREEN_W; *rc.add(3) = SCREEN_H - 40; }
    }
    1
}
extern "win64" fn u32_load_icon_w(inst: u64, name: *const u16) -> u64 {
    // IDI_APPLICATION (32512) etc. are system ids; resource-backed icons in
    // the executable are found by id or name in RT_GROUP_ICON.
    let h = crate::rsrc::crt_load_icon_w(inst, name);
    if h != 0 { return h; }
    name as u64
}
extern "win64" fn u32_load_icon_a(inst: u64, name: *const u8) -> u64 {
    let h = crate::rsrc::crt_load_icon_a(inst, name);
    if h != 0 { return h; }
    name as u64
}
extern "win64" fn u32_load_cursor_w(inst: u64, name: *const u16) -> u64 {
    let h = crate::rsrc::crt_load_cursor_w(inst, name);
    if h != 0 { return h; }
    name as u64
}
extern "win64" fn u32_load_cursor_a(inst: u64, name: *const u8) -> u64 {
    let h = crate::rsrc::crt_load_cursor_a(inst, name);
    if h != 0 { return h; }
    name as u64
}
extern "win64" fn u32_load_bitmap_w(inst: u64, name: *const u16) -> u64 { crate::rsrc::crt_load_bitmap_w(inst, name) }
extern "win64" fn u32_load_bitmap_a(inst: u64, name: *const u8) -> u64 { crate::rsrc::crt_load_bitmap_a(inst, name) }
extern "win64" fn u32_load_menu_w(inst: u64, name: *const u16) -> u64 { crate::rsrc::crt_load_menu_w(inst, name) }
extern "win64" fn u32_load_menu_a(inst: u64, name: *const u8) -> u64 { crate::rsrc::crt_load_menu_a(inst, name) }
extern "win64" fn u32_load_string_w(inst: u64, id: u32, buf: *mut u16, max: i32) -> i32 { crate::rsrc::crt_load_string_w(inst, id, buf, max) }
extern "win64" fn u32_load_string_a(inst: u64, id: u32, buf: *mut u8, max: i32) -> i32 { crate::rsrc::crt_load_string_a(inst, id, buf, max) }
extern "win64" fn u32_set_dlg_item_text_w(dlg: HWND, id: i64, text: *const u16) -> i32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    u32_set_window_text_w(h, text)
}
extern "win64" fn u32_get_dlg_item_text_w(dlg: HWND, id: i64, buf: *mut u16, max: i32) -> i32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    u32_get_window_text_w(h, buf, max)
}
extern "win64" fn u32_create_menu() -> u64 {
    let mut g = k().lock().unwrap();
    let h = g.next_menu; g.next_menu += 1;
    g.menu_items.insert(h, Vec::new());
    h
}
extern "win64" fn u32_create_popup_menu() -> u64 { u32_create_menu() }
fn menu_item_from_flags(flags: u32, id: u64, text: String, submenu: u64) -> MenuItem {
    // MF_* flags: POPUP 0x10, CHECKED 0x8, GRAYED 0x1, DISABLED 0x2, CHECKED 0x8,
    // SEPARATOR 0x800, OWNERDRAW 0x100, STRING 0x0.
    let mut ftype = 0u32;
    if flags & 0x10 != 0 { ftype |= 0x10; }         // MFT_OWNERDRAW-ish marker for submenu
    if flags & 0x800 != 0 { ftype |= 0x800; }       // MFT_SEPARATOR
    let mut state = 0u32;
    if flags & 0x8 != 0 { state |= 0x8; }           // MFS_CHECKED
    if flags & 0x3 != 0 { state |= 0x3; }           // MFS_GRAYED/DISABLED
    if flags & 0x4 != 0 { state |= 0x4; }           // MFS_HILITE
    MenuItem { id: id as u32, text, flags, submenu, state, ftype, data: 0 }
}
extern "win64" fn u32_append_menu_w(menu: u64, flags: u32, id: u64, item: *const u16) -> i32 {
    let s = win64_wstr(item);
    let mut g = k().lock().unwrap();
    let it = menu_item_from_flags(flags, id, s, 0);
    g.menu_items.entry(menu).or_default().push(it);
    1
}
extern "win64" fn u32_append_menu_a(menu: u64, flags: u32, id: u64, item: *const u8) -> i32 {
    let s = win64_cstr(item);
    let mut g = k().lock().unwrap();
    let it = menu_item_from_flags(flags, id, s, 0);
    g.menu_items.entry(menu).or_default().push(it);
    1
}
extern "win64" fn u32_insert_menu_w(menu: u64, pos: u32, flags: u32, id: u64, item: *const u16) -> i32 {
    let s = win64_wstr(item);
    let mut g = k().lock().unwrap();
    let it = menu_item_from_flags(flags, id, s, 0);
    let v = g.menu_items.entry(menu).or_default();
    let i = (pos as usize).min(v.len());
    v.insert(i, it);
    1
}
extern "win64" fn u32_insert_menu_a(menu: u64, pos: u32, flags: u32, id: u64, item: *const u8) -> i32 {
    let s = win64_cstr(item);
    let mut g = k().lock().unwrap();
    let it = menu_item_from_flags(flags, id, s, 0);
    let v = g.menu_items.entry(menu).or_default();
    let i = (pos as usize).min(v.len());
    v.insert(i, it);
    1
}
extern "win64" fn u32_append_menu_item_w(menu: u64, flags: u32, id: u64, item: *const u16) -> i32 { u32_append_menu_w(menu, flags, id, item) }
extern "win64" fn u32_destroy_menu(menu: u64) -> i32 { k().lock().unwrap().menu_items.remove(&menu); 1 }
extern "win64" fn u32_set_menu(hwnd: HWND, menu: u64) -> i32 {
    if let Some(w) = k().lock().unwrap().windows.get_mut(&(hwnd as u64)) { w.menu = menu; }
    1
}
/// Find a top-level menu item whose text has an `&X` mnemonic matching `ch`
/// (case-insensitive).  Returns (item index, command id).
pub(crate) fn menu_mnemonic_lookup(menu: u64, ch: char) -> Option<(usize, u64)> {
    let g = k().lock().unwrap();
    let items = g.menu_items.get(&menu)?;
    let want = ch.to_ascii_lowercase();
    for (i, it) in items.iter().enumerate() {
        let b = it.text.as_bytes();
        for k in 0..b.len().saturating_sub(1) {
            if b[k] == b'&' && b[k + 1] != b'&' {
                if (b[k + 1] as char).to_ascii_lowercase() == want { return Some((i, it.id as u64)); }
                break;
            }
        }
    }
    None
}
extern "win64" fn u32_get_menu(hwnd: HWND) -> u64 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.menu).unwrap_or(0)
}
extern "win64" fn u32_get_system_menu(hwnd: HWND, _revert: i32) -> u64 { u32_get_menu(hwnd) }
extern "win64" fn u32_get_sub_menu(menu: u64, pos: i32) -> u64 {
    k().lock().unwrap().menu_items.get(&menu).and_then(|v| v.get(pos.max(0) as usize)).map(|m| m.submenu).unwrap_or(0)
}
extern "win64" fn u32_track_popup_menu_ex(menu: u64, flags: u32, x: i32, y: i32, hwnd: HWND, rc: *const c_void) -> i32 {
    // TrackPopupMenuEx(hMenu, uFlags, x, y, hWnd, lptpm) has no nReserved.
    u32_track_popup_menu(menu, flags, x, y, 0, hwnd, rc)
}
extern "win64" fn u32_call_window_proc_w(prev: u64, hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 {
    if prev == 0 { return def_window_proc_inner(hwnd as u64, msg, wparam, lparam); }
    let f: extern "win64" fn(u64, u32, u64, i64) -> i64 = unsafe { core::mem::transmute(prev) };
    f(hwnd as u64, msg, wparam, lparam)
}
extern "win64" fn u32_call_window_proc_a(prev: u64, hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 { u32_call_window_proc_w(prev, hwnd, msg, wparam, lparam) }
extern "win64" fn u32_get_class_info_w(_inst: u64, name: *const u16, wc: *mut u8) -> i32 {
    if wc.is_null() { return 0; }
    let cls = win64_wstr(name).to_ascii_lowercase();
    let g = k().lock().unwrap();
    let Some(c) = g.classes.get(&cls) else { return 0; };
    unsafe {
        // WNDCLASSW x64: style@0, lpfnWndProc@8, cbClsExtra@16, cbWndExtra@20,
        // hInstance@24, hIcon@32, hCursor@40, hbrBackground@48, lpszMenuName@56,
        // lpszClassName@64.
        *(wc.add(8) as *mut u64) = c.proc;
    }
    1
}
extern "win64" fn u32_get_capture() -> HWND { k().lock().unwrap().capture as HWND }
/// Map a virtual-key to a character (US layout, unshifted/shifted) the way
/// TranslateMessage does for WM_CHAR.  Returns None for non-printable keys.
fn vk_to_char(vk: u32, shift_down: u8) -> Option<char> {
    let shift = shift_down & 0x01 != 0;
    match vk {
        0x30..=0x39 => { // '0'..'9' + shifted symbols
            if !shift { Some((b'0' + (vk - 0x30) as u8) as char) }
            else { Some(match vk { 0x30 => ')', 0x31 => '!', 0x32 => '@', 0x33 => '#', 0x34 => '$', 0x35 => '%', 0x36 => '^', 0x37 => '&', 0x38 => '*', _ => '(' }) }
        }
        0x41..=0x5a => { // 'A'..'Z'
            let c = (b'a' + (vk - 0x41) as u8) as char;
            Some(if shift { c.to_ascii_uppercase() } else { c })
        }
        0x20 => Some(' '),
        0x0d => Some('\r'),
        0x09 => Some('\t'),
        0x08 => Some('\u{8}'),
        _ => None,
    }
}

extern "win64" fn u32_get_key_state(vk: i32) -> i16 {
    if vk < 0 || vk > 255 { return 0; }
    let g = k().lock().unwrap();
    let st = g.key_state[vk as usize];
    let mut r: i16 = 0;
    if st & 0x01 != 0 { r |= 0x8000u16 as i16; }
    if st & 0x02 != 0 { r |= 0x0001; }
    r
}
extern "win64" fn u32_get_key_state2(vk: i32) -> i16 {
    // internal helper for callers that need the raw state byte
    if vk < 0 || vk > 255 { return 0; }
    k().lock().unwrap().key_state[vk as usize] as i16
}
extern "win64" fn u32_get_async_key_state(vk: i32) -> i16 {
    if vk < 0 || vk > 255 { return 0; }
    let g = k().lock().unwrap();
    if g.key_async[vk as usize] & 0x80 != 0 { 0x8000u16 as i16 } else { 0 }
}
extern "win64" fn u32_get_keyboard_state(out: *mut u8) -> i32 {
    if out.is_null() { return 0; }
    let g = k().lock().unwrap();
    for i in 0..256 { unsafe { *out.add(i) = g.key_state[i]; } }
    1
}
extern "win64" fn u32_set_keyboard_state(state: *const u8) -> i32 {
    if state.is_null() { return 0; }
    let mut g = k().lock().unwrap();
    for i in 0..256 { g.key_state[i] = unsafe { *state.add(i) }; }
    1
}
extern "win64" fn u32_is_zoomed(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| (w.style & 0x0100_0000 != 0) as i32).unwrap_or(0)
}
extern "win64" fn u32_load_accelerators_w(inst: u64, name: *const u16) -> u64 {
    // RT_ACCELERATOR = 9: an array of ACCEL { fVirt(u8), key(u16), cmd(u16) }.
    let mut handle = 0x9001u64;
    if !name.is_null() {
        if let Some((ptr, size)) = crate::rsrc::raw_resource(inst, 9, name) {
            let bytes = unsafe { core::slice::from_raw_parts(ptr, size as usize) };
            let mut v = Vec::new();
            for ch in bytes.chunks(6) {
                if ch.len() < 6 { break; }
                let fvirt = ch[0] as u32;
                let key = u16::from_le_bytes([ch[2], ch[3]]) as u32;
                let cmd = u16::from_le_bytes([ch[4], ch[5]]) as u32;
                v.push((key, cmd, fvirt));
            }
            let mut g = k().lock().unwrap();
            let h = g.accel.len() as u64 + 0x9001;
            g.accel.insert(h, v);
            handle = h;
        }
    }
    handle
}
extern "win64" fn u32_send_dlg_item_message_w(dlg: HWND, id: i64, msg: u32, wparam: u64, lparam: i64) -> i64 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    send_message_inner(h as u64, msg, wparam, lparam)
}
extern "win64" fn u32_send_dlg_item_message_a(dlg: HWND, id: i64, msg: u32, wparam: u64, lparam: i64) -> i64 {
    u32_send_dlg_item_message_w(dlg, id, msg, wparam, lparam)
}
extern "win64" fn u32_check_dlg_button(dlg: HWND, id: i64, check: i32) -> i32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    let mut g = k().lock().unwrap();
    if let Some(w) = g.windows.get_mut(&(h as u64)) { w.userdata = if check != 0 { 1 } else { 0 }; }
    1
}
extern "win64" fn u32_is_dlg_button_checked(dlg: HWND, id: i64) -> i32 {
    let h = u32_get_dlg_item(dlg, id);
    if h.is_null() { return 0; }
    let g = k().lock().unwrap();
    g.windows.get(&(h as u64)).map(|w| if w.userdata != 0 { 1 } else { 0 }).unwrap_or(0)
}
extern "win64" fn u32_check_radio_button(dlg: HWND, first: i64, last: i64, check: i64) -> i32 {
    for id in first..=last {
        let h = u32_get_dlg_item(dlg, id);
        if h.is_null() { continue; }
        let mut g = k().lock().unwrap();
        if let Some(w) = g.windows.get_mut(&(h as u64)) { w.userdata = if id == check { 1 } else { 0 }; }
    }
    1
}
/// WINDOWPLACEMENT (x64): length@0, flags@4, showCmd@8, ptMinPosition@12,
/// ptMaxPosition@20, rcNormalPosition@28.
extern "win64" fn u32_get_window_placement(hwnd: HWND, wp: *mut u8) -> i32 {
    if wp.is_null() { return 0; }
    let g = k().lock().unwrap();
    let Some(w) = g.windows.get(&(hwnd as u64)) else { return 0; };
    unsafe {
        // showCmd: SW_SHOWNORMAL (1) when visible, SW_HIDE (0) otherwise.
        *(wp.add(8) as *mut u32) = if w.visible { 1 } else { 0 };
        *(wp.add(12) as *mut i32) = w.rect.0; *(wp.add(16) as *mut i32) = w.rect.1;
        *(wp.add(20) as *mut i32) = w.rect.0; *(wp.add(24) as *mut i32) = w.rect.1;
        *(wp.add(28) as *mut i32) = w.rect.0; *(wp.add(32) as *mut i32) = w.rect.1;
        *(wp.add(36) as *mut i32) = w.rect.2; *(wp.add(40) as *mut i32) = w.rect.3;
    }
    1
}
extern "win64" fn u32_set_window_placement(hwnd: HWND, wp: *const u8) -> i32 {
    if wp.is_null() { return 0; }
    let (show_cmd, l, t, r, b) = unsafe { (
        *(wp.add(8) as *const u32),
        *(wp.add(28) as *const i32), *(wp.add(32) as *const i32),
        *(wp.add(36) as *const i32), *(wp.add(40) as *const i32)) };
    // showCmd: SW_HIDE=0, SW_SHOWNORMAL=1, SW_SHOWMINIMIZED=2, SW_SHOWMAXIMIZED=3.
    let flags = if show_cmd == 0 { 0x80 } else { 0x40 };
    u32_set_window_pos(hwnd, core::ptr::null_mut(), l, t, r - l, b - t, flags);
    if show_cmd != 0 {
        let mut g = k().lock().unwrap();
        if let Some(w) = g.windows.get_mut(&(hwnd as u64)) { w.visible = true; }
        g.composite();
    }
    1
}

extern "win64" fn u32_get_menu_item_count(menu: u64) -> i32 {
    k().lock().unwrap().menu_items.get(&menu).map(|v| v.len() as i32).unwrap_or(-1)
}
/// MENUITEMINFOW x64 layout (80 bytes):
/// cbSize@0, fMask@4, fType@8, fState@12, wID@16, hSubMenu@24,
/// hbmpChecked@32, hbmpUnchecked@40, dwItemData@48, dwTypeData@56, cch@64, hbmpItem@72.
const MIIM_STATE: u32 = 0x1;
const MIIM_ID: u32 = 0x2;
const MIIM_SUBMENU: u32 = 0x4;
const MIIM_CHECKMARKS: u32 = 0x8;
const MIIM_TYPE: u32 = 0x10;
const MIIM_DATA: u32 = 0x20;
const MIIM_STRING: u32 = 0x40;
const MIIM_BITMAP: u32 = 0x80;
const MIIM_FTYPE: u32 = 0x100;
extern "win64" fn u32_get_menu_item_info_w(menu: u64, item: u32, bypos: i32, mii: *mut u8) -> i32 {
    if mii.is_null() { return 0; }
    let g = k().lock().unwrap();
    let Some(items) = g.menu_items.get(&menu) else { return 0; };
    let idx = if bypos != 0 { item as usize } else { items.iter().position(|m| m.id == item).unwrap_or(usize::MAX) };
    let Some(m) = items.get(idx) else { return 0; };
    unsafe {
        let p = mii;
        let mask = *(p as *const u32).add(1);
        if mask & MIIM_FTYPE != 0 { *(p.add(8) as *mut u32) = m.ftype; }
        if mask & MIIM_TYPE != 0 {
            let ty = *(p.add(8) as *const u32);
            // MIIM_TYPE with MFT_STRING requests the text.
            if ty & 0x10 == 0 && ty & 0x800 == 0 {
                let buf = *(p.add(56) as *const *mut u16);
                let cch = *(p.add(64) as *const u32) as usize;
                let w: Vec<u16> = m.text.encode_utf16().collect();
                if !buf.is_null() && cch > 0 {
                    let n = w.len().min(cch - 1);
                    core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n);
                    *buf.add(n) = 0;
                }
                *(p.add(64) as *mut u32) = w.len() as u32;
            }
        }
        if mask & MIIM_STRING != 0 {
            let buf = *(p.add(56) as *const *mut u16);
            let cch = *(p.add(64) as *const u32) as usize;
            let w: Vec<u16> = m.text.encode_utf16().collect();
            if !buf.is_null() && cch > 0 {
                let n = w.len().min(cch - 1);
                core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n);
                *buf.add(n) = 0;
            }
            *(p.add(64) as *mut u32) = w.len() as u32;
        }
        if mask & MIIM_STATE != 0 { *(p.add(12) as *mut u32) = m.state; }
        if mask & MIIM_ID != 0 { *(p.add(16) as *mut u32) = m.id; }
        if mask & MIIM_SUBMENU != 0 { *(p.add(24) as *mut u64) = m.submenu; }
        if mask & MIIM_DATA != 0 { *(p.add(48) as *mut u64) = m.data; }
    }
    1
}
extern "win64" fn u32_set_menu_item_info_w(menu: u64, item: u32, bypos: i32, mii: *mut u8) -> i32 {
    if mii.is_null() { return 0; }
    let mut g = k().lock().unwrap();
    let Some(items) = g.menu_items.get_mut(&menu) else { return 0; };
    let idx = if bypos != 0 { item as usize } else { items.iter().position(|m| m.id == item).unwrap_or(usize::MAX) };
    let Some(m) = items.get_mut(idx) else { return 0; };
    unsafe {
        let p = mii;
        let mask = *(p as *const u32).add(1);
        if mask & MIIM_FTYPE != 0 { m.ftype = *(p.add(8) as *const u32); }
        if mask & MIIM_STATE != 0 { m.state = *(p.add(12) as *const u32); }
        if mask & MIIM_ID != 0 { m.id = *(p.add(16) as *const u32); }
        if mask & MIIM_SUBMENU != 0 { m.submenu = *(p.add(24) as *const u64); }
        if mask & MIIM_DATA != 0 { m.data = *(p.add(48) as *const u64); }
        if mask & (MIIM_STRING | MIIM_TYPE) != 0 {
            let buf = *(p.add(56) as *const *const u16);
            if !buf.is_null() {
                let cch = *(p.add(64) as *const u32) as usize;
                if cch > 0 {
                    let sl = core::slice::from_raw_parts(buf, cch.min(1024));
                    let end = sl.iter().position(|&c| c == 0).unwrap_or(sl.len());
                    m.text = String::from_utf16_lossy(&sl[..end]);
                }
            }
        }
    }
    1
}
extern "win64" fn u32_insert_menu_item_w(menu: u64, item: u32, bypos: i32, mii: *mut u8) -> i32 {
    if mii.is_null() { return 0; }
    let mut g = k().lock().unwrap();
    let it = unsafe {
        let p = mii;
        let mask = *(p as *const u32).add(1);
        let ftype = if mask & (MIIM_FTYPE | MIIM_TYPE) != 0 { *(p.add(8) as *const u32) } else { 0 };
        let state = if mask & MIIM_STATE != 0 { *(p.add(12) as *const u32) } else { 0 };
        let id = if mask & MIIM_ID != 0 { *(p.add(16) as *const u32) } else { 0 };
        let sub = if mask & MIIM_SUBMENU != 0 { *(p.add(24) as *const u64) } else { 0 };
        let data = if mask & MIIM_DATA != 0 { *(p.add(48) as *const u64) } else { 0 };
        let mut text = String::new();
        if mask & (MIIM_STRING | MIIM_TYPE) != 0 {
            let buf = *(p.add(56) as *const *const u16);
            if !buf.is_null() {
                let cch = *(p.add(64) as *const u32) as usize;
                if cch > 0 {
                    let sl = core::slice::from_raw_parts(buf, cch.min(1024));
                    let end = sl.iter().position(|&c| c == 0).unwrap_or(sl.len());
                    text = String::from_utf16_lossy(&sl[..end]);
                } else {
                    let mut n = 0usize;
                    while n < 1024 && *buf.add(n) != 0 { n += 1; }
                    text = String::from_utf16_lossy(core::slice::from_raw_parts(buf, n));
                }
            }
        }
        MenuItem { id, text, flags: 0, submenu: sub, state, ftype, data }
    };
    let v = g.menu_items.entry(menu).or_default();
    let pos = if bypos != 0 { (item as usize).min(v.len()) } else {
        // Insert before the item with this command id (or append).
        v.iter().position(|m| m.id == item).unwrap_or(v.len())
    };
    v.insert(pos, it);
    1
}
extern "win64" fn u32_enable_menu_item(menu: u64, id: u32, enable: u32) -> u32 {
    let mut g = k().lock().unwrap();
    let Some(items) = g.menu_items.get_mut(&menu) else { return 0xffff_ffff; };
    let mut prev = 0xffff_ffffu32;
    for m in items.iter_mut() {
        if m.id == id {
            prev = m.state;
            // MF_ENABLED=0, MF_GRAYED=1, MF_DISABLED=2
            m.state = (m.state & !0x3) | (enable & 0x3);
        }
    }
    prev
}
extern "win64" fn u32_check_menu_item(menu: u64, id: u32, check: u32) -> u32 {
    let mut g = k().lock().unwrap();
    let Some(items) = g.menu_items.get_mut(&menu) else { return 0xffff_ffff; };
    let mut prev = 0xffff_ffffu32;
    for m in items.iter_mut() {
        if m.id == id {
            prev = m.state;
            // MF_CHECKED=8, MF_UNCHECKED=0, MF_BYCOMMAND=0
            m.state = (m.state & !0x8) | (check & 0x8);
        }
    }
    prev
}
extern "win64" fn u32_check_menu_radio_item(menu: u64, first: u32, last: u32, check: u32, _flags: u32) -> i32 {
    let mut g = k().lock().unwrap();
    if let Some(items) = g.menu_items.get_mut(&menu) {
        for m in items.iter_mut() {
            if m.id >= first && m.id <= last { m.state &= !0x8; }
            if m.id == check { m.state |= 0x8; }
        }
    }
    1
}
extern "win64" fn u32_remove_menu(menu: u64, item: u32, flags: u32) -> i32 {
    let mut g = k().lock().unwrap();
    let Some(items) = g.menu_items.get_mut(&menu) else { return 0; };
    let bypos = flags & 0x400 != 0;
    if bypos { if (item as usize) < items.len() { items.remove(item as usize); } }
    else if let Some(i) = items.iter().position(|m| m.id == item) { items.remove(i); }
    1
}
extern "win64" fn u32_delete_menu(menu: u64, item: u32, flags: u32) -> i32 { u32_remove_menu(menu, item, flags) }
extern "win64" fn u32_draw_menu_bar(_hwnd: HWND) -> i32 { 1 }
/// Build the popup item list from the stored MenuItem list.
fn popup_items_for(menu: u64) -> Vec<PopupItem> {
    let g = k().lock().unwrap();
    let items = g.menu_items.get(&menu).cloned().unwrap_or_default();
    items.into_iter().map(|m| PopupItem {
        id: m.id,
        text: m.text,
        enabled: m.state & 0x3 == 0 && m.flags & 0x3 == 0,
        checked: m.state & 0x8 != 0 || m.flags & 0x8 != 0,
        sep: m.flags & 0x800 != 0,
        submenu: m.submenu,
    }).collect()
}
/// Drive the popup modal loop: consume synthetic input events (clicks and
/// keys) until an item is chosen or the popup is dismissed.
fn popup_modal_loop(p: &mut PopupMenu, flags: u32) -> u32 {
    // The popup runs its own modal loop, like a dialog: the owner's message
    // loop is blocked until TrackPopupMenu returns.
    {
        let mut g = k().lock().unwrap();
        g.popup = Some(p.clone());
        g.popup_done = false;
        g.popup_result = 0;
        g.composite();   // paint the popup before the owner is notified
    }
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() {
        eprintln!("[gui] TrackPopupMenu menu={:#x} owner={:#x} at ({},{}) {}x{} items={}", p.menu, p.owner, p.x, p.y, p.w, p.h, p.items.len());
    }
    // Let the owner initialise the popup (WM_INITMENUPOPUP).
    if p.owner != 0 { send_message_inner(p.owner, 0x0117 /* WM_INITMENUPOPUP */, p.menu, 0); }
    let mut result: u32 = 0;
    loop {
        let (ev, done) = {
            let mut g = k().lock().unwrap();
            if g.popup_done { (None, true) }
            else if g.quit { (None, true) }
            else if g.input_pos < g.input_script.len() {
                let e = g.input_script[g.input_pos].clone();
                g.input_pos += 1;
                (Some(e), false)
            } else { (None, false) }
        };
        if done { break; }
        let Some(ev) = ev else {
            // Nothing left to script: dismiss the popup (cancel) so the app
            // does not hang.
            break;
        };
        if let Some(rest) = ev.strip_prefix("click:") {
            let mut it = rest.split(',');
            let x: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let y: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let inside = x >= p.x && x < p.x + p.w && y >= p.y && y < p.y + p.h;
            if !inside { break; } // click outside cancels
            let row = y - (p.y + 3);
            let idx = (row / 22) as usize;
            if let Some(item) = p.items.get(idx) {
                if item.sep { continue; }
                if !item.enabled { continue; }
                if item.submenu != 0 {
                    // Open the submenu in place of the current one.
                    let sub = item.submenu;
                    let mut subs = popup_items_for(sub);
                    let sx = p.x + p.w;
                    let sy = p.y + 3 + (idx as i32) * 22;
                    let h = popup_height(&subs);
                    let w = popup_width(&subs);
                    let mut sp = PopupMenu { menu: sub, owner: p.owner, x: sx, y: sy, w, h, sel: None, items: subs.drain(..).collect() };
                    // chain: store parent to return to? simplify: treat as new popup
                    p.x = sp.x; p.y = sp.y; p.w = sp.w; p.h = sp.h; p.menu = sp.menu; p.items = sp.items;
                    { let mut g = k().lock().unwrap(); g.popup = Some(p.clone()); g.composite(); }
                    continue;
                }
                result = item.id;
                break;
            }
            continue;
        } else if let Some(rest) = ev.strip_prefix("key:") {
            let vk: u32 = rest.trim().parse().unwrap_or(0);
            if vk == 0x1b { break; } // VK_ESCAPE
            if vk == 0x0d { // VK_RETURN: pick the highlighted item
                if let Some(i) = p.sel {
                    if let Some(item) = p.items.get(i) {
                        if item.enabled && !item.sep { result = item.id; break; }
                    }
                }
                continue;
            }
            if vk == 0x28 || vk == 0x26 { // VK_DOWN / VK_UP
                let n = p.items.len();
                if n == 0 { continue; }
                let mut i = p.sel.unwrap_or(if vk == 0x28 { usize::MAX } else { 0 });
                for _ in 0..n {
                    i = if vk == 0x28 { (i + 1) % n } else { (i + n - 1) % n };
                    if let Some(it) = p.items.get(i) { if !it.sep && it.enabled { break; } }
                }
                p.sel = Some(i % n);
                { let mut g = k().lock().unwrap(); g.popup = Some(p.clone()); g.composite(); }
                continue;
            }
            continue;
        } else if ev == "timer" {
            let mut g = k().lock().unwrap();
            g.tick += 1;
            continue;
        }
    }
    // Dismiss the popup, show the selected item briefly? (not needed) and
    // notify: with TPM_RETURNCMD (0x100) the id is returned to the caller;
    // otherwise WM_COMMAND is posted to the owner.
    {
        let mut g = k().lock().unwrap();
        g.popup = None;
        g.popup_done = true;
        g.popup_result = result;
        if result != 0 && p.owner != 0 && flags & 0x0100 == 0 {
            g.post(p.owner, 0x0111 /* WM_COMMAND */, result as u64, 0);
        }
        if result == 0 && p.owner != 0 && flags & 0x0100 == 0 {
            // cancelled: nothing to notify (Windows sends nothing).
        }
        g.composite();
        g.tick += 1;
    }
    if p.owner != 0 { send_message_inner(p.owner, 0x0118 /* WM_UNINITMENUPOPUP */, p.menu, 0); }
    result
}
fn popup_height(items: &[PopupItem]) -> i32 {
    6 + items.iter().map(|it| if it.sep { 16 } else { 22 }).sum::<i32>()
}
fn popup_width(items: &[PopupItem]) -> i32 {
    let mut w = 80;
    for it in items {
        let (tw, _) = crate::font::measure(&it.text, 16);
        w = w.max(26 + tw + 30 + 8);
    }
    w.min(400)
}
extern "win64" fn u32_track_popup_menu(menu: u64, flags: u32, x: i32, y: i32, _reserved: i32, hwnd: HWND, _rc: *const c_void) -> i32 {
    if menu == 0 { return 0; }
    let items = popup_items_for(menu);
    if items.is_empty() { return 0; }
    let (w, h) = (popup_width(&items), popup_height(&items));
    // Clamp the popup inside the screen.
    let x = x.min(SCREEN_W - w - 2).max(0);
    let y = y.min(SCREEN_H - h - 2).max(0);
    let mut p = PopupMenu { menu, owner: hwnd as u64, x, y, w, h, sel: None, items };
    popup_modal_loop(&mut p, flags) as i32
}
extern "win64" fn u32_get_parent(hwnd: HWND) -> HWND {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.parent as HWND).unwrap_or(core::ptr::null_mut())
}
extern "win64" fn u32_set_parent(hwnd: HWND, parent: HWND) -> HWND {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] SetParent hwnd={:p} parent={:p}", hwnd, parent); }
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    let old = g.windows.get(&h).map(|w| w.parent).unwrap_or(0);
    if let Some(w) = g.windows.get_mut(&h) { w.parent = parent as u64; }
    if old != 0 { if let Some(p) = g.windows.get_mut(&old) { p.children.retain(|x| *x != h); } }
    if !parent.is_null() { if let Some(p) = g.windows.get_mut(&(parent as u64)) { p.children.push(h); } }
    old as HWND
}
extern "win64" fn u32_screen_to_client(hwnd: HWND, pt: *mut i32) -> i32 {
    if pt.is_null() { return 0; }
    let g = k().lock().unwrap();
    if let Some(w) = g.windows.get(&(hwnd as u64)) {
        unsafe { *pt -= w.client.0; *pt.add(1) -= w.client.1; }
    }
    1
}
extern "win64" fn u32_client_to_screen(hwnd: HWND, pt: *mut i32) -> i32 {
    if pt.is_null() { return 0; }
    let g = k().lock().unwrap();
    if let Some(w) = g.windows.get(&(hwnd as u64)) {
        unsafe { *pt += w.client.0; *pt.add(1) += w.client.1; }
    }
    1
}
fn prop_key(p: *const u16) -> Option<String> {
    if p.is_null() { return None; }
    let a = p as usize;
    if a < 0x10000 { return Some(format!("#{}", a)); } // atom
    let s = win64_wstr(p);
    if s.is_empty() { None } else { Some(s) }
}
extern "win64" fn u32_set_prop_w(hwnd: HWND, name: *const u16, data: u64) -> i32 {
    let Some(key) = prop_key(name) else { return 0; };
    let mut g = k().lock().unwrap();
    if g.windows.contains_key(&(hwnd as u64)) {
        g.props.entry(hwnd as u64).or_default().insert(key, data);
        1
    } else { 0 }
}
extern "win64" fn u32_get_prop_w(hwnd: HWND, name: *const u16) -> u64 {
    let Some(key) = prop_key(name) else { return 0; };
    let g = k().lock().unwrap();
    g.props.get(&(hwnd as u64)).and_then(|m| m.get(&key)).copied().unwrap_or(0)
}
extern "win64" fn u32_remove_prop_w(hwnd: HWND, name: *const u16) -> u64 {
    let Some(key) = prop_key(name) else { return 0; };
    let mut g = k().lock().unwrap();
    g.props.get_mut(&(hwnd as u64)).and_then(|m| m.remove(&key)).unwrap_or(0)
}
extern "win64" fn u32_set_prop_a(hwnd: HWND, name: *const u8, data: u64) -> i32 {
    if name.is_null() { return 0; }
    let key = format!("{}", win64_cstr(name));
    let mut g = k().lock().unwrap();
    if g.windows.contains_key(&(hwnd as u64)) {
        g.props.entry(hwnd as u64).or_default().insert(key, data);
        1
    } else { 0 }
}
extern "win64" fn u32_get_prop_a(hwnd: HWND, name: *const u8) -> u64 {
    if name.is_null() { return 0; }
    let key = win64_cstr(name);
    let g = k().lock().unwrap();
    g.props.get(&(hwnd as u64)).and_then(|m| m.get(&key)).copied().unwrap_or(0)
}
extern "win64" fn u32_remove_prop_a(hwnd: HWND, name: *const u8) -> u64 {
    if name.is_null() { return 0; }
    let key = win64_cstr(name);
    let mut g = k().lock().unwrap();
    g.props.get_mut(&(hwnd as u64)).and_then(|m| m.remove(&key)).unwrap_or(0)
}

// SetWindowPos batching (BeginDeferWindowPos/DeferWindowPos/EndDeferWindowPos):
// applied immediately in order, the batch handle is just a counter.
extern "win64" fn u32_begin_defer_window_pos(_n: i32) -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x9000);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}
extern "win64" fn u32_defer_window_pos(_hdwp: u64, hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> u64 {
    u32_set_window_pos(hwnd, after, x, y, cx, cy, flags);
    // Return the same hdwp value the caller passed in (handle is opaque).
    _hdwp
}
extern "win64" fn u32_end_defer_window_pos(_hdwp: u64) -> i32 { 1 }

extern "win64" fn u32_set_window_long_ptr_w(hwnd: HWND, index: i32, val: i64) -> i64 {
    let mut g = k().lock().unwrap();
    let Some(w) = g.windows.get_mut(&(hwnd as u64)) else { return 0; };
    match index {
        -21 => { let old = w.userdata as i64; w.userdata = val as u64; old }   // GWLP_USERDATA
        -4 => { let old = w.proc as i64; w.proc = val as u64; old }            // GWLP_WNDPROC
        -6 => { let old = w.instance as i64; w.instance = val as u64; old }    // GWLP_HINSTANCE
        -8 => { let old = w.owner as i64; w.owner = val as u64; old }          // GWLP_HWNDPARENT (owner)
        -12 => { let old = w.id as i64; w.id = val as u32; old }               // GWLP_ID
        -16 => { let old = w.style as i64; w.style = val as u32; old }         // GWL_STYLE
        -20 => { let old = w.exstyle as i64; w.exstyle = val as u32; old }     // GWL_EXSTYLE
        _ if index >= 0 => {
            // cbWndExtra area: 8-byte slots (Scintilla stores a pointer at 0).
            if w.extra != 0 && (index as usize) + 8 <= 0x10000 {
                unsafe {
                    let slot = (w.extra as *mut u8).add(index as usize);
                    let old = core::ptr::read_unaligned(slot as *const i64);
                    core::ptr::write_unaligned(slot as *mut i64, val);
                    old
                }
            } else { 0 }
        }
        _ => 0,
    }
}
extern "win64" fn u32_get_window_long_ptr_w(hwnd: HWND, index: i32) -> i64 {
    let g = k().lock().unwrap();
    let Some(w) = g.windows.get(&(hwnd as u64)) else { return 0; };
    match index {
        -21 => w.userdata as i64,
        -4 => w.proc as i64,
        -6 => w.instance as i64,
        -8 => w.owner as i64,
        -12 => w.id as i64,
        -16 => w.style as i64,
        -20 => w.exstyle as i64,
        _ if index >= 0 => {
            if w.extra != 0 && (index as usize) + 8 <= 0x10000 {
                unsafe { core::ptr::read_unaligned((w.extra as *const u8).add(index as usize) as *const i64) }
            } else { 0 }
        }
        _ => 0,
    }
}
extern "win64" fn u32_set_window_long_w(hwnd: HWND, index: i32, val: i32) -> i32 { u32_set_window_long_ptr_w(hwnd, index, val as i64) as i32 }
extern "win64" fn u32_get_window_long_w(hwnd: HWND, index: i32) -> i32 { u32_get_window_long_ptr_w(hwnd, index) as i32 }
extern "win64" fn u32_get_window_text_length_w(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.title.encode_utf16().count() as i32).unwrap_or(0)
}
extern "win64" fn u32_get_dialog_base_units() -> u32 {
    // MAKELONG(horizontal base unit, vertical base unit) = (8, 16).
    (8u32 & 0xffff) | (16u32 << 16)
}
extern "win64" fn u32_map_dialog_rect(_hwnd: HWND, rc: *mut i32) -> i32 {
    if rc.is_null() { return 0; }
    unsafe { *rc *= 2; *rc.add(1) *= 2; *rc.add(2) *= 2; *rc.add(3) *= 2; }
    1
}
extern "win64" fn u32_is_window_enabled(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| (w.enabled && !w.modal_disabled) as i32).unwrap_or(0)
}
extern "win64" fn u32_is_window(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.contains_key(&(hwnd as u64)) as i32
}
extern "win64" fn u32_get_cursor_pos(pt: *mut i32) -> i32 {
    if pt.is_null() { return 0; }
    let cur = k().lock().unwrap().cursor;
    unsafe { *pt = cur.0; *pt.add(1) = cur.1; }
    1
}
extern "win64" fn u32_set_cursor_pos(x: i32, y: i32) -> i32 {
    k().lock().unwrap().cursor = (x, y);
    1
}
extern "win64" fn u32_destroy_icon(_h: u64) -> i32 { 1 }
extern "win64" fn u32_monitor_from_window(hwnd: HWND, _flags: u32) -> u64 {
    let _ = hwnd;
    // Return a fake monitor handle (the primary monitor id).
    0x1001
}
/// MONITORINFO (x64): cbSize@0, rcMonitor@4 (16), rcWork@20 (16), dwFlags@36.
extern "win64" fn u32_get_monitor_info_a(_hmon: u64, mi: *mut u8) -> i32 {
    if mi.is_null() { return 0; }
    let (ml, mt, mr, mb) = k().lock().unwrap().monitors.first().copied().unwrap_or((0, 0, SCREEN_W, SCREEN_H));
    unsafe {
        *(mi.add(4) as *mut i32) = ml; *(mi.add(8) as *mut i32) = mt;
        *(mi.add(12) as *mut i32) = mr; *(mi.add(16) as *mut i32) = mb;
        *(mi.add(20) as *mut i32) = ml; *(mi.add(24) as *mut i32) = mt;
        *(mi.add(28) as *mut i32) = mr; *(mi.add(32) as *mut i32) = mb - 40; // leave taskbar space
        *(mi.add(36) as *mut u32) = 1; // MONITORINFOF_PRIMARY
    }
    1
}
extern "win64" fn u32_enum_display_monitors(_hdc: HDC, _rc: *const i32, proc: u64, param: i64) -> i32 {
    if proc != 0 {
        let f: extern "win64" fn(u64, u64, *const i32, i64) -> i32 = unsafe { core::mem::transmute(proc) };
        let rc = [0i32, 0, SCREEN_W, SCREEN_H];
        let r = f(0x1001, 0, rc.as_ptr(), param);
        if r == 0 { return 0; }
    }
    1
}
extern "win64" fn u32_map_virtual_key_w(code: u32, map_type: u32) -> u32 {
    match map_type {
        0 | 1 => code & 0xff,          // MAPVK_VK_TO_VSC / VSC_TO_VK
        2 => code,                      // MAPVK_VK_TO_CHAR
        _ => 0,
    }
}
extern "win64" fn u32_window_from_point(pt: i64) -> HWND {
    let x = (pt & 0xffff) as i32; let y = ((pt >> 16) & 0xffff) as i32;
    let g = k().lock().unwrap();
    for h in g.order.iter().rev() {
        if let Some(w) = g.windows.get(h) {
            if w.visible && x >= w.rect.0 && x < w.rect.2 && y >= w.rect.1 && y < w.rect.3 { return *h as HWND; }
        }
    }
    core::ptr::null_mut()
}
extern "win64" fn u32_child_window_from_point_ex(hwnd: HWND, pt: i64, _flags: u32) -> HWND {
    let x = (pt & 0xffff) as i32; let y = ((pt >> 16) & 0xffff) as i32;
    let g = k().lock().unwrap();
    if let Some(w) = g.windows.get(&(hwnd as u64)) {
        for c in w.children.iter().rev() {
            if let Some(cw) = g.windows.get(c) {
                if x >= cw.client.0 && x < cw.client.2 && y >= cw.client.1 && y < cw.client.3 { return *c as HWND; }
            }
        }
    }
    core::ptr::null_mut()
}
extern "win64" fn u32_register_clipboard_format_w(name: *const u16) -> u32 {
    let n = win64_wstr(name).to_ascii_lowercase();
    let mut g = k().lock().unwrap();
    if let Some(&id) = g.clipboard_names.get(&n) { return id; }
    let id = g.next_clipboard_fmt; g.next_clipboard_fmt += 1;
    g.clipboard_names.insert(n, id);
    id
}
extern "win64" fn u32_open_clipboard(hwnd: HWND) -> i32 {
    let mut g = k().lock().unwrap();
    // Single-threaded model: OpenClipboard fails only when another window
    // already owns it (and it is not the same owner).
    if g.clipboard_owner != 0 && g.clipboard_owner != hwnd as u64 { return 0; }
    g.clipboard_owner = hwnd as u64;
    g.clipboard_open = true;
    1
}
extern "win64" fn u32_empty_clipboard() -> i32 {
    let mut g = k().lock().unwrap();
    if !g.clipboard_open { return 0; }
    g.clipboard.clear(); g.clipboard_formats.clear();
    let owner = g.clipboard_owner;
    drop(g);
        if owner != 0 { let _ = send_message_inner(owner, 0x0307 /* WM_DESTROYCLIPBOARD */, 0, 0); }
    1
}
extern "win64" fn u32_close_clipboard() -> i32 {
    let mut g = k().lock().unwrap();
    g.clipboard_open = false;
    1
}
extern "win64" fn u32_get_clipboard_owner() -> HWND { k().lock().unwrap().clipboard_owner as HWND }
extern "win64" fn u32_get_open_clipboard_window() -> HWND {
    let g = k().lock().unwrap();
    if g.clipboard_open { g.clipboard_owner as HWND } else { core::ptr::null_mut() }
}
extern "win64" fn u32_get_clipboard_data(fmt: u32) -> u64 {
    let g = k().lock().unwrap();
    if fmt == 13 && !g.clipboard.is_empty() { // CF_UNICODETEXT
        let mut w: Vec<u16> = g.clipboard.encode_utf16().collect();
        w.push(0);
        let p = w.as_ptr() as u64;
        core::mem::forget(w);
        return p;
    }
    if fmt == 1 && !g.clipboard.is_empty() { // CF_TEXT: ANSI (Latin-1/ASCII) copy
        let mut b: Vec<u8> = g.clipboard.chars().map(|c| if (c as u32) < 0x80 { c as u8 } else { b'?' }).collect();
        b.push(0);
        let p = b.as_ptr() as u64;
        core::mem::forget(b);
        return p;
    }
    g.clipboard_formats.get(&fmt).map(|v| v.as_ptr() as u64).unwrap_or(0)
}
extern "win64" fn u32_set_clipboard_data(fmt: u32, mem: u64) -> u64 {
    if mem == 0 { return 0; }
    if fmt == 13 {
        // CF_UNICODETEXT: pointer to NUL-terminated UTF-16.  Like Windows, the
        // clipboard then holds only CF_UNICODETEXT (not an implicit CF_TEXT).
        let p = mem as *const u16;
        let mut n = 0usize;
        unsafe { while n < 65536 && *p.add(n) != 0 { n += 1; } }
        let s = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) });
        let mut g = k().lock().unwrap();
        g.clipboard = s;
        g.clipboard_has_text = false;
        g.clipboard_formats.insert(13, Vec::new());
    } else if fmt == 1 {
        // CF_TEXT: ANSI NUL-terminated string.
        let p = mem as *const u8;
        let mut n = 0usize;
        unsafe { while n < 65536 && *p.add(n) != 0 { n += 1; } }
        let bytes = unsafe { core::slice::from_raw_parts(p, n) };
        let mut g = k().lock().unwrap();
        g.clipboard = String::from_utf8_lossy(bytes).into_owned();
        g.clipboard_has_text = true;
        g.clipboard_formats.insert(1, Vec::new());
    } else {
        // Generic handle: treat as HGLOBAL pointer to bytes; copy up to 4 KiB.
        let p = mem as *const u8;
        let bytes = unsafe { core::slice::from_raw_parts(p, 64).to_vec() };
        k().lock().unwrap().clipboard_formats.insert(fmt, bytes);
    }
    mem
}
extern "win64" fn u32_open_clipboard2(_hwnd: HWND) -> i32 { 1 }
extern "win64" fn u32_is_clipboard_format_available(fmt: u32) -> i32 {
    let g = k().lock().unwrap();
    if fmt == 13 || fmt == 1 { return g.clipboard_formats.contains_key(&fmt) as i32; }
    g.clipboard_formats.contains_key(&fmt) as i32
}
extern "win64" fn u32_count_clipboard_formats() -> i32 {
    let g = k().lock().unwrap();
    g.clipboard_formats.len() as i32
}
extern "win64" fn u32_enum_clipboard_formats(fmt: u32) -> u32 {
    let g = k().lock().unwrap();
    let mut list: Vec<u32> = g.clipboard_formats.keys().cloned().collect();
    list.sort();
    list.dedup();
    for f in list { if f > fmt { return f; } }
    0
}
extern "win64" fn u32_get_clipboard_format_name(fmt: u32, buf: *mut u16, max: i32) -> i32 {
    let g = k().lock().unwrap();
    let name = g.clipboard_names.iter().find(|(_, &id)| id == fmt).map(|(n, _)| n.clone());
    let Some(name) = name else { return 0; };
    if buf.is_null() || max <= 0 { return 0; }
    let w: Vec<u16> = name.encode_utf16().collect();
    let c = w.len().min(max as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, c); *buf.add(c) = 0; }
    c as i32
}
extern "win64" fn u32_empty_clipboard2() -> i32 {
    let mut g = k().lock().unwrap(); g.clipboard.clear(); g.clipboard_formats.clear(); 1
}

// ---- comctl32: image lists, toolbar, status bar, property sheet ------------
extern "win64" fn comctl_image_list_create(cx: i32, cy: i32, flags: u32, _init: i32, _grow: i32) -> u64 {
    let mut g = k().lock().unwrap();
    let h = g.next_image_list; g.next_image_list += 1;
    g.image_lists.insert(h, ImageList { w: cx.max(1), h: cy.max(1), count: 0, flags, icons: Vec::new() });
    h
}
extern "win64" fn comctl_image_list_destroy(himl: u64) -> i32 {
    k().lock().unwrap().image_lists.remove(&himl); 1
}
extern "win64" fn comctl_image_list_add_masked(himl: u64, _hbm: u64, _mask: u32) -> i32 {
    let mut g = k().lock().unwrap();
    if let Some(il) = g.image_lists.get_mut(&himl) { let idx = il.count as i32; il.count += 1; il.icons.push(0); idx } else { -1 }
}
extern "win64" fn comctl_image_list_replace_icon(himl: u64, index: i32, hicon: u64) -> i32 {
    let mut g = k().lock().unwrap();
    let Some(il) = g.image_lists.get_mut(&himl) else { return -1; };
    if index < 0 { let i = il.count as i32; il.count += 1; il.icons.push(hicon); i }
    else { let i = index as usize; if i >= il.icons.len() { il.icons.resize(i + 1, 0); il.count = il.count.max(i + 1); } il.icons[i] = hicon; index }
}
extern "win64" fn comctl_image_list_get_image_count(himl: u64) -> i32 {
    k().lock().unwrap().image_lists.get(&himl).map(|il| il.count as i32).unwrap_or(0)
}
extern "win64" fn comctl_create_status_window_w(style: u32, text: *const u16, parent: HWND, id: i64) -> HWND {
    let title = win64_wstr(text);
    create_window_common(0, "msctls_statusbar32", "msctls_statusbar32".into(), &title, style | 0x4000_0000, 0, 0, 300, 22, parent as u64, id as u64, core::ptr::null_mut(), true)
}
/// CreateToolbarEx(hwnd, ws, wID, nBitmaps, hBMInst, wBMID, lpButtons, iNumButtons,
/// dxButton, dyButton, dxBitmap, dyBitmap, uStructSize) -> HWND
extern "win64" fn comctl_create_toolbar_ex(hwnd: u64, ws: u32, wid: u32, _n: u32, _inst: u64, _bmid: u64, btns: *const u8, num: i32, _dxb: i32, _dyb: i32, _dxbm: i32, _dybm: i32, _sz: u32) -> HWND {
    let style = ws | 0x4000_0000 | 0x1000_0000;
    let h = create_window_common(0, "toolbarwindow32", "toolbarwindow32".into(), "", style, 0, 0, 400, 28, hwnd, wid as u64, core::ptr::null_mut(), true);
    if !btns.is_null() && num > 0 { tb_add_buttons_w(h, num, btns); }
    h
}
/// PropertySheetW(lpps): PROPSHEETHEADERW x64:
/// dwSize@0, dwFlags@4, hwndParent@8, hInstance@16, hIcon@24, pszCaption@32,
/// nPages@40, (union) nStartPage@44 / ppsp@48, pfnCallback@56, hbmWatermark@64,
/// hplWatermark@72, hbmHeader@80.
/// Each PROPSHEETPAGEW: dwSize@0, dwFlags@4, hInstance@8, union@16 (pszTemplate),
/// pszTitle@24, pfnDlgProc@32, lParam@40, pfnCallback@48, pszHeaderTitle@56, ...
extern "win64" fn comctl_property_sheet_w(psh: *mut u8) -> i32 {
    if psh.is_null() { return -1; }
    let p = psh;
    unsafe {
        let n_pages = *(p.add(40) as *const u32) as usize;
        let ppsp = *(p.add(48) as *const *const *mut u8);
        // PSWIZB_BACK etc. are flags; 0 means modal.
        for i in 0..n_pages.min(32) {
            let page = ppsp.add(i).read();
            if page.is_null() { continue; }
            let dlg_proc = *(page.add(32) as *const u64);
            let lparam = *(page.add(40) as *const i64);
            if dlg_proc != 0 {
                let f: extern "win64" fn(u64, u32, u64, i64) -> i64 = core::mem::transmute(dlg_proc);
                f(0, 0x0110 /* WM_INITDIALOG */, 0, lparam);
                // Immediately confirm each page (headless: no user input).
                f(0, 0x0111 /* WM_COMMAND */, 1 /* IDOK */, 0);
            }
        }
    }
    1 // IDOK
}
extern "win64" fn u32_set_windows_hook_ex_w(_id: i32, _proc: u64, _inst: u64, _thread: u32) -> u64 { 0x6000 }
extern "win64" fn u32_unhook_windows_hook_ex(_hook: u64) -> i32 { 1 }
/// FindWindowW(class, title): case-insensitive match over top-level windows
/// (and their children) in z-order (topmost first); NULL matches anything.
extern "win64" fn u32_find_window_w(cls: *const u16, title: *const u16) -> HWND {
    let c = if cls.is_null() { None } else { Some(win64_wstr(cls).to_ascii_lowercase()) };
    let t = if title.is_null() { None } else { Some(win64_wstr(title)) };
    let g = k().lock().unwrap();
    let mut cands: Vec<u64> = g.order.iter().rev().copied().collect();
    for h in g.order.iter().rev() { if let Some(w) = g.windows.get(h) { cands.extend(w.children.iter().copied()); } }
    for h in cands {
        let Some(w) = g.windows.get(&h) else { continue; };
        if let Some(cc) = &c { if &w.class != cc && w.class != cc.trim_start_matches('#') { continue; } }
        if let Some(tt) = &t { if &w.title != tt { continue; } }
        return h as HWND;
    }
    core::ptr::null_mut()
}
extern "win64" fn u32_find_window_a(cls: *const u8, title: *const u8) -> HWND {
    let c: Vec<u16> = if cls.is_null() { Vec::new() } else { win64_cstr(cls).encode_utf16().chain(Some(0)).collect() };
    let t: Vec<u16> = if title.is_null() { Vec::new() } else { win64_cstr(title).encode_utf16().chain(Some(0)).collect() };
    u32_find_window_w(if cls.is_null() { core::ptr::null() } else { c.as_ptr() }, if title.is_null() { core::ptr::null() } else { t.as_ptr() })
}
/// GetTopWindow(hwnd): first child of hwnd (or the top window of the desktop).
extern "win64" fn u32_get_top_window(hwnd: HWND) -> HWND {
    let g = k().lock().unwrap();
    let h = hwnd as u64;
    if h == 0 || h == 0x100 { return g.order.first().copied().unwrap_or(0) as HWND; }
    g.windows.get(&h).and_then(|w| w.children.first().copied()).unwrap_or(0) as HWND
}
/// GetWindow(hwnd, cmd): GW_HWNDFIRST=0, GW_HWNDLAST=1, GW_HWNDNEXT=2,
/// GW_HWNDPREV=3, GW_OWNER=4, GW_CHILD=5, GW_ENABLEDPOPUP=6.
extern "win64" fn u32_get_window(hwnd: HWND, cmd: u32) -> HWND {
    let g = k().lock().unwrap();
    let h = hwnd as u64;
    let Some(w) = g.windows.get(&h) else { return core::ptr::null_mut(); };
    let r = match cmd {
        0 => { if w.parent != 0 { g.windows.get(&w.parent).and_then(|p| p.children.first().copied()) } else { g.order.first().copied() } }
        1 => { if w.parent != 0 { g.windows.get(&w.parent).and_then(|p| p.children.last().copied()) } else { g.order.last().copied() } }
        2 => { // next in z-order (lower)
            if w.parent != 0 {
                g.windows.get(&w.parent).and_then(|p| { let i = p.children.iter().position(|x| *x == h)?; p.children.get(i + 1).copied() })
            } else { let i = g.order.iter().position(|x| *x == h); i.and_then(|i| g.order.get(i + 1).copied()) }
        }
        3 => { // previous in z-order (higher)
            if w.parent != 0 {
                g.windows.get(&w.parent).and_then(|p| { let i = p.children.iter().position(|x| *x == h)?; if i == 0 { None } else { p.children.get(i - 1).copied() } })
            } else { let i = g.order.iter().position(|x| *x == h); i.and_then(|i| if i == 0 { None } else { g.order.get(i - 1).copied() }) }
        }
        4 => if w.owner != 0 { Some(w.owner) } else { None },
        5 => w.children.first().copied(),
        6 => if w.owner != 0 { Some(w.owner) } else { None },
        _ => None,
    };
    r.unwrap_or(0) as HWND
}
extern "win64" fn u32_get_ancestor(hwnd: HWND, flags: u32) -> HWND {
    let g = k().lock().unwrap();
    let mut cur = hwnd as u64;
    if cur == 0 { return core::ptr::null_mut(); }
    match flags {
        1 /* GA_PARENT */ => g.windows.get(&cur).map(|w| w.parent as HWND).unwrap_or(core::ptr::null_mut()),
        2 /* GA_ROOT */ | 3 /* GA_ROOTOWNER */ => {
            let mut d = 0;
            while d < 64 { let Some(w) = g.windows.get(&cur) else { break; }; if w.parent == 0 { break; } cur = w.parent; d += 1; }
            cur as HWND
        }
        _ => core::ptr::null_mut(),
    }
}
extern "win64" fn u32_is_child(parent: HWND, hwnd: HWND) -> i32 {
    let g = k().lock().unwrap();
    let mut cur = hwnd as u64;
    let mut d = 0;
    while d < 64 { let Some(w) = g.windows.get(&cur) else { return 0; }; if w.parent == parent as u64 { return 1; } if w.parent == 0 { break; } cur = w.parent; d += 1; }
    0
}
extern "win64" fn u32_char_prev_ex_a(_cp: u32, _flags: u32, start: *const u8, cur: *const u8) -> *const u8 {
    if cur.is_null() || start.is_null() { return start; }
    let (c, s) = (cur as usize, start as usize);
    if c <= s { return start; }
    // step back one byte; for DBCS lead bytes we would step back two, ASCII here
    let mut p = unsafe { cur.sub(1) };
    if p < start { p = start; }
    p
}
extern "win64" fn u32_char_next_ex_a(_cp: u32, _flags: u32, cur: *const u8) -> *const u8 {
    if cur.is_null() { return cur; }
    unsafe { if *cur == 0 { cur } else { cur.add(1) } }
}
extern "win64" fn u32_char_prev_a(start: *const u8, cur: *const u8) -> *const u8 { u32_char_prev_ex_a(0, 0, start, cur) }
extern "win64" fn u32_char_next_a(cur: *const u8) -> *const u8 { u32_char_next_ex_a(0, 0, cur) }
/// user32!CharUpperW/CharLowerW: a value whose high word is 0 is a single
/// character (returned as the result), otherwise a NUL-terminated string
/// modified in place.
extern "win64" fn u32_char_upper_w(p: *mut u16) -> *mut u16 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { let c = v as u16; return (if (97..=122).contains(&c) { c - 32 } else { c }) as usize as *mut u16; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); if c >= 97 && c <= 122 { *p.add(i) = c - 32; } i += 1; } }
    p
}
extern "win64" fn u32_char_lower_w(p: *mut u16) -> *mut u16 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { let c = v as u16; return (if (65..=90).contains(&c) { c + 32 } else { c }) as usize as *mut u16; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); if c >= 65 && c <= 90 { *p.add(i) = c + 32; } i += 1; } }
    p
}
extern "win64" fn u32_char_upper_a(p: *mut u8) -> *mut u8 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { let c = v as u8; return (if c.is_ascii_lowercase() { c - 32 } else { c }) as usize as *mut u8; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); if c.is_ascii_lowercase() { *p.add(i) = c - 32; } i += 1; } }
    p
}
extern "win64" fn u32_char_lower_a(p: *mut u8) -> *mut u8 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { let c = v as u8; return (if c.is_ascii_uppercase() { c + 32 } else { c }) as usize as *mut u8; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); if c.is_ascii_uppercase() { *p.add(i) = c + 32; } i += 1; } }
    p
}
extern "win64" fn u32_char_lower_buff_w(p: *mut u16, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { let c = *p.add(i); if (65..=90).contains(&c) { *p.add(i) = c + 32; } } } }
    cch
}
extern "win64" fn u32_char_upper_buff_w(p: *mut u16, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { let c = *p.add(i); if (97..=122).contains(&c) { *p.add(i) = c - 32; } } } }
    cch
}
extern "win64" fn u32_char_lower_buff_a(p: *mut u8, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { let c = *p.add(i); if c.is_ascii_uppercase() { *p.add(i) = c + 32; } } } }
    cch
}
extern "win64" fn u32_char_upper_buff_a(p: *mut u8, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { let c = *p.add(i); if c.is_ascii_lowercase() { *p.add(i) = c - 32; } } } }
    cch
}
extern "win64" fn u32_create_accelerator_table_w(acc: *const u8, count: i32) -> u64 {
    // ACCEL x64: fVirt(u8)@0, pad, key(u16)@2, cmd(u16)@4 -> 6 bytes each.
    if acc.is_null() || count <= 0 { return 0; }
    let mut v = Vec::new();
    for i in 0..count as usize {
        let base = unsafe { acc.add(i * 6) };
        let fvirt = unsafe { *base } as u32;
        let key = unsafe { *(base.add(2) as *const u16) } as u32;
        let cmd = unsafe { *(base.add(4) as *const u16) } as u32;
        v.push((key, cmd, fvirt));
    }
    let mut g = k().lock().unwrap();
    let h = g.accel.len() as u64 + 0x9001;
    g.accel.insert(h, v);
    h
}
extern "win64" fn u32_destroy_accelerator_table(accel: u64) -> i32 { k().lock().unwrap().accel.remove(&accel); 1 }
extern "win64" fn u32_translate_accelerator_w(hwnd: HWND, accel: u64, msg: *mut c_void) -> i32 {
    if msg.is_null() { return 0; }
    // MSG x64 layout: hwnd@0, message@8, wParam@16, lParam@24, time@32, pt@40.
    let m = unsafe { *(msg as *const u64).add(1) as u32 };
    let wparam = unsafe { *(msg as *const u64).add(2) };
    if m != 0x0100 && m != 0x0104 { return 0; }
    let vk = wparam as u32 & 0xff;
    let modifiers = wparam as u32 >> 16;
    let have_ctrl = modifiers & 0x0004 != 0 || { let g = k().lock().unwrap(); g.key_state[0x11] & 0x01 != 0 };
    let have_alt = modifiers & 0x0001 != 0 || { let g = k().lock().unwrap(); g.key_state[0x12] & 0x01 != 0 };
    let have_shift = modifiers & 0x0002 != 0 || { let g = k().lock().unwrap(); g.key_state[0x10] & 0x01 != 0 };
    let entry = {
        let g = k().lock().unwrap();
        g.accel.get(&accel).and_then(|v| v.iter().find(|(a, _, f)| {
            let f = *f;
            let want_alt = f & 0x10 != 0; let want_ctrl = f & 0x08 != 0; let want_shift = f & 0x04 != 0;
            (*a == vk) && (want_alt == have_alt) && (want_ctrl == have_ctrl) && (want_shift == have_shift)
        }).copied())
    };
    let Some((_vk, cmd, _flags)) = entry else { return 0 };
    let target = if hwnd.is_null() { k().lock().unwrap().focus } else { hwnd as u64 };
    if target != 0 { send_message_inner(target, 0x0111 /* WM_COMMAND */, (cmd as u64) | (1u64 << 16), 0); }
    1
}
extern "win64" fn u32_enum_windows(_proc: u64, _param: i64) -> i32 { 1 }
extern "win64" fn u32_show_cursor(_show: i32) -> i32 { 1 }
extern "win64" fn u32_set_cursor(_c: u64) -> u64 { 0 }
extern "win64" fn u32_load_image_w(inst: u64, name: *const u16, typ: u32, cx: i32, cy: i32, flags: u32) -> u64 {
    crate::rsrc::crt_load_image_w(inst, name, typ, cx, cy, flags)
}
extern "win64" fn u32_load_image_a(inst: u64, name: *const u8, typ: u32, cx: i32, cy: i32, flags: u32) -> u64 {
    crate::rsrc::crt_load_image_a(inst, name, typ, cx, cy, flags)
}
extern "win64" fn u32_draw_text_w(_dc: HDC, _text: *const u16, _len: i32, _rc: *mut i32, _flags: u32) -> i32 { 0 }
extern "win64" fn u32_get_dlg_item_text_a(_dlg: HWND, _id: i64, _buf: *mut u8, _max: i32) -> i32 { 0 }
extern "win64" fn u32_post_thread_message(_tid: u32, _msg: u32, _w: u64, _l: i64) -> i32 { 1 }
extern "win64" fn u32_send_message_timeout_w(_hwnd: HWND, _msg: u32, _w: u64, _l: i64, _flags: u32, _timeout: u32, result: *mut usize) -> i64 {
    if !result.is_null() { unsafe { *result = 0; } }
    0
}
extern "win64" fn u32_is_iconic(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| if w.visible { 0 } else { 1 }).unwrap_or(0)
}
/// MsgWaitForMultipleObjects(dwCount, pHandles, fWaitAll, dwMilliseconds, dwWakeMask):
/// wait on sync handles; if the queue has a message, return WAIT_OBJECT_0 + count.
extern "win64" fn u32_msg_wait_for_multiple_objects(count: u32, handles: *const c_void, wait_all: i32, ms: u32, _wake_mask: u32) -> u32 {
    let deadline = if ms == 0xffff_ffff { None } else { Some(windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(ms as u64)) };
    loop {
        {
            let g = k().lock().unwrap();
            if !g.queue.is_empty() { return 0x40 + count; } // WAIT_OBJECT_0 + count (message)
        }
        // Simple poll: check Win32 sync objects through the kernel32 wait helper
        // is not possible from this crate (dependency direction), so use a
        // zero-timeout wait only when no handles were given.
        if count == 0 { return 0x102; }
        let r = WAIT_FN.get().and_then(|m| *m.lock().unwrap()).map(|f| f(count, handles as *const HWND, wait_all, 0)).unwrap_or(0x102);
        if r != 0x102 { return r; }
        if let Some(d) = deadline { if windulator_sys::time::Instant::now() >= d { return 0x102; } }
        windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(2));
    }
}

/// Dump the current window tree (class, rect, id, visibility) to stderr when
/// `WINDULATOR_WINDOWS_DUMP` is set.  Used by GUI E2E gates to assert the real
/// application created its control hierarchy.
/// Entry point for comdlg32 (gdi.rs): run the modal file browser.
pub(crate) fn filedlg_entry(owner: u64, save: bool, initial_dir: Option<&str>, default_name: &str) -> (bool, String) {
    filedlg::run_file_dialog(owner, save, initial_dir, default_name)
}

/// P6.2: copy of a window's client DC pixels (0x00RRGGBB) + (w,h).
pub fn window_dc_pixels(hwnd: u64) -> Option<(Vec<u32>, (i32, i32))> {
    let g = k().lock().unwrap();
    let w = g.windows.get(&hwnd)?;
    let dc_h = w.dc?;
    let dc = g.dcs.get(&dc_h)?;
    Some((dc.px.clone(), (dc.w, dc.h)))
}
/// P6.2: window size and client origin (screen coords) for the software WSI.
pub fn window_client_geometry(hwnd: u64) -> Option<(i32, i32, i32, i32)> {
    let g = k().lock().unwrap();
    let w = g.windows.get(&hwnd)?;
    Some((w.client.0, w.client.1, w.client.2 - w.client.0, w.client.3 - w.client.1))
}
/// P6.2: copy an RGBA8 image into the window's backing DC and composite.
/// `px` is w*h u32 pixels (0x00RRGGBB); scaled to the client area if sizes
/// differ.
pub fn present_image_to_window(hwnd: u64, w: i32, h: i32, px: &[u32]) {
    if w <= 0 || h <= 0 || px.len() < (w * h) as usize { return; }
    let mut g = k().lock().unwrap();
    let dc_h = g.windows.get(&hwnd).and_then(|win| win.dc);
    if let Some(dc_h) = dc_h {
        if let Some(dc) = g.dcs.get_mut(&dc_h) {
            for y in 0..dc.h {
                let sy = (y as u64 * h as u64 / dc.h.max(1) as u64) as i32;
                for x in 0..dc.w {
                    let sx = (x as u64 * w as u64 / dc.w.max(1) as u64) as i32;
                    let o = ((sy.min(h - 1) * w + sx.min(w - 1)) as usize) as usize;
                    dc.px[(y * dc.w + x) as usize] = px[o] & 0x00ff_ffff;
                }
            }
        }
    }
    g.composite();
}
pub fn dump_windows() {
    if std::env::var_os("WINDULATOR_WINDOWS_DUMP").is_none() { return; }
    eprintln!("[window] dump-begin");
    let g = k().lock().unwrap();
    if let Some(p) = &g.popup {
        eprintln!("[popup] menu={:#x} owner={:#x} rect=({},{},{},{}) sel={:?} items={:?}", p.menu, p.owner, p.x, p.y, p.w, p.h, p.sel, p.items.iter().map(|i| i.text.clone()).collect::<Vec<_>>());
    }
    let mut hs: Vec<(u64, &Window)> = g.windows.iter().map(|(h, w)| (*h, w)).collect();
    hs.sort_by_key(|(h, _)| *h);
    for (h, w) in hs {
        let ctl = controls::control_summary(h, &w.class);
        eprintln!("[window] hwnd={:#x} cls={:?} title={:?} parent={:#x} id={:#x} rect=({},{},{},{}) visible={}",
            h, w.class, w.title, w.parent, w.id, w.rect.0, w.rect.1, w.rect.2, w.rect.3, w.visible);
        if !ctl.is_empty() { eprintln!("[window]   ctl hwnd={:#x} {}", h, ctl); }
    }
}

// ---- exposed symbol table --------------------------------------------------

fn t(entries: Vec<(&'static str, usize)>) -> HashMap<String, u64> {
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}

// ---- P1-a scrollbars ----------------------------------------------------------
/// Normalize a scrollbar position: 0..=(max - page + 1) like Windows
/// (nMax is the last reachable position when nPage == 0; with a page, the
/// maximum nPos is nMax - nPage + 1).
fn scroll_clamp(st: &mut [i32; 5]) {
    let max_pos = (st[1] - st[3] + 1).max(st[0]);
    if st[2] < st[0] { st[2] = st[0]; }
    if st[2] > max_pos { st[2] = max_pos; }
    if st[1] < st[0] { st[1] = st[0]; }
}
extern "win64" fn u32_set_scroll_info(hwnd: HWND, bar: i32, si: *const u8, _redraw: i32) -> i32 {
    if si.is_null() { return 0; }
    let cb = unsafe { *(si as *const u32) };
    if cb < 28 { return 0; }
    let mask = unsafe { *((si as *const u32).add(1)) };
    let mut g = k().lock().unwrap();
    let w = match g.windows.get_mut(&(hwnd as u64)) { Some(w) => w, None => return 0 };
    let mut apply = |st: &mut [i32; 5]| {
        if mask & 0x1 != 0 { st[0] = unsafe { *((si as *const i32).add(2)) }; }
        if mask & 0x2 != 0 { st[1] = unsafe { *((si as *const i32).add(3)) }; }
        if mask & 0x2 != 0 { st[3] = unsafe { *((si as *const u32).add(4)) } as i32; }
        if mask & 0x4 != 0 { st[2] = unsafe { *((si as *const i32).add(5)) }; }
        scroll_clamp(st);
    };
    match bar { 0 => apply(&mut w.scroll[0]), 1 => apply(&mut w.scroll[1]), 2 => { apply(&mut w.scroll[1]); apply(&mut w.scroll[0]); }, _ => {} }
    let pos = if bar == 0 { w.scroll[0][2] } else { w.scroll[1][2] };
    w.dirty = true;
    pos
}
extern "win64" fn u32_get_scroll_info(hwnd: HWND, bar: i32, si: *mut u8) -> i32 {
    if si.is_null() { return 0; }
    let cb = unsafe { *(si as *const u32) };
    if cb < 28 { return 0; }
    let mask = unsafe { *((si as *const u32).add(1)) };
    let g = k().lock().unwrap();
    let w = match g.windows.get(&(hwnd as u64)) { Some(w) => w, None => return 0 };
    let st = w.scroll[if bar == 0 { 0 } else { 1 }];
    if mask & 0x1 != 0 { unsafe { *((si as *mut i32).add(2)) = st[0]; } }
    if mask & 0x2 != 0 { unsafe { *((si as *mut i32).add(3)) = st[1]; } }
    if mask & 0x2 != 0 { unsafe { *((si as *mut u32).add(4)) = st[3] as u32; } }
    if mask & 0x4 != 0 { unsafe { *((si as *mut i32).add(5)) = st[2]; } }
    if mask & 0x10 != 0 { unsafe { *((si as *mut i32).add(6)) = st[2]; } }
    1
}
extern "win64" fn u32_set_scroll_pos(hwnd: HWND, bar: i32, pos: i32, _redraw: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let w = match g.windows.get_mut(&(hwnd as u64)) { Some(w) => w, None => return 0 };
    let old = w.scroll[if bar == 0 { 0 } else { 1 }][2];
    w.scroll[if bar == 0 { 0 } else { 1 }][2] = pos;
    scroll_clamp(&mut w.scroll[if bar == 0 { 0 } else { 1 }]);
    let n = w.scroll[if bar == 0 { 0 } else { 1 }][2];
    w.dirty = true;
    let _ = old; n
}
extern "win64" fn u32_get_scroll_pos(hwnd: HWND, bar: i32) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.scroll[if bar == 0 { 0 } else { 1 }][2]).unwrap_or(0)
}
extern "win64" fn u32_set_scroll_range(hwnd: HWND, bar: i32, min: i32, max: i32, _redraw: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let w = match g.windows.get_mut(&(hwnd as u64)) { Some(w) => w, None => return 0 };
    let st = &mut w.scroll[if bar == 0 { 0 } else { 1 }];
    st[0] = min; st[1] = max; scroll_clamp(st); w.dirty = true; 1
}
extern "win64" fn u32_get_scroll_range(hwnd: HWND, bar: i32, min: *mut i32, max: *mut i32) -> i32 {
    let g = k().lock().unwrap();
    let w = match g.windows.get(&(hwnd as u64)) { Some(w) => w, None => return 0 };
    let st = w.scroll[if bar == 0 { 0 } else { 1 }];
    if !min.is_null() { unsafe { *min = st[0]; } }
    if !max.is_null() { unsafe { *max = st[1]; } }
    1
}
extern "win64" fn u32_show_scroll_bar(hwnd: HWND, bar: i32, show: i32) -> i32 {
    let mut g = k().lock().unwrap();
    if let Some(w) = g.windows.get_mut(&(hwnd as u64)) {
        if bar == 0 || bar == 3 { w.scroll[0][4] = show; }
        if bar == 1 || bar == 3 { w.scroll[1][4] = show; }
        w.dirty = true;
    }
    1
}
extern "win64" fn u32_enable_scroll_bar(hwnd: HWND, bar: i32, flags: u32) -> i32 {
    let mut g = k().lock().unwrap();
    if let Some(w) = g.windows.get_mut(&(hwnd as u64)) {
        // SB_CTL-style flags: 0 = disable both arrows, 1 = enable both.
        let on = (flags & 0x3) == 0x1;
        if bar == 0 || bar == 3 { w.scroll[0][4] = if on { 1 } else { 0 }; }
        if bar == 1 || bar == 3 { w.scroll[1][4] = if on { 1 } else { 0 }; }
        w.dirty = true;
    }
    1
}
extern "win64" fn u32_scroll_window_5(hwnd: HWND, dx: i32, dy: i32, clip: *const i32, flags: u32) -> i32 { u32_scroll_window(hwnd, dx, dy, clip, core::ptr::null(), flags, core::ptr::null_mut(), core::ptr::null_mut()) }
/// Scroll the window's backing DC contents by (dx, dy) (ScrollWindow/Ex).
extern "win64" fn u32_scroll_window(hwnd: HWND, dx: i32, dy: i32, _clip: *const i32, _clip2: *const i32, flags: u32, _a7: *mut i32, _a8: *mut i32) -> i32 {
    let mut g = k().lock().unwrap();
    let dc_h = match g.windows.get(&(hwnd as u64)).and_then(|w| w.dc) { Some(d) => d, None => return 0 };
    let (w_, h_) = match g.dcs.get(&dc_h) { Some(d) => (d.w, d.h), None => return 0 };
    if let Some(dc) = g.dcs.get_mut(&dc_h) {
        let src = dc.px.clone();
        let bg = dc.bk_color & 0x00ff_ffff;
        for y in 0..h_ {
            for x in 0..w_ {
                let sx = x - dx; let sy = y - dy;
                let v = if sx >= 0 && sx < w_ && sy >= 0 && sy < h_ { src[(sy * w_ + sx) as usize] } else { bg };
                dc.px[(y * w_ + x) as usize] = v;
            }
        }
    }
    if flags & 0x4 == 0 { g.composite(); }
    1
}

// ---- P3: small user32 surfaces WPF's HwndTarget/Application touch ---------------
extern "win64" fn u32_get_message_time() -> u32 { k().lock().unwrap().tick as u32 }
extern "win64" fn u32_get_window_thread_process_id(hwnd: HWND, pid: *mut u32) -> u32 {
    let h = hwnd as u64;
    let (thread, process) = {
        let g = k().lock().unwrap();
        if g.windows.contains_key(&h) { (windulator_sys::thread_id(), windulator_sys::process_id()) } else { (0, 0) }
    };
    if !pid.is_null() { unsafe { *pid = process; } }
    thread
}
extern "win64" fn u32_set_process_dpi_aware() -> i32 { 1 }

// ---- P4: layered windows (WS_EX_LAYERED) ---------------------------------------
/// SetLayeredWindowAttributes(hwnd, colorKey, alpha, flags):
/// LWA_COLORKEY=1, LWA_ALPHA=2.
extern "win64" fn u32_set_layered_window_attributes(hwnd: HWND, colorkey: u32, alpha: u8, flags: u32) -> i32 {
    let mut g = k().lock().unwrap();
    let Some(w) = g.windows.get_mut(&(hwnd as u64)) else { return 0; };
    if w.exstyle & 0x0008_0000 == 0 { return 0; }
    if flags & 1 != 0 { w.layered_colorkey = Some(colorkey & 0x00ff_ffff); } else { w.layered_colorkey = None; }
    if flags & 2 != 0 { w.layered_alpha = alpha; } else { w.layered_alpha = 255; }
    1
}
extern "win64" fn u32_get_layered_window_attributes(hwnd: HWND, colorkey: *mut u32, alpha: *mut u8, flags: *mut u32) -> i32 {
    let g = k().lock().unwrap();
    let Some(w) = g.windows.get(&(hwnd as u64)) else { return 0; };
    if w.exstyle & 0x0008_0000 == 0 { return 0; }
    if !colorkey.is_null() { unsafe { *colorkey = w.layered_colorkey.unwrap_or(0); } }
    if !alpha.is_null() { unsafe { *alpha = w.layered_alpha; } }
    if !flags.is_null() {
        let mut f = 0u32;
        if w.layered_colorkey.is_some() { f |= 1; }
        if w.layered_alpha != 255 { f |= 2; }
        unsafe { *flags = f; }
    }
    1
}
/// UpdateLayeredWindow(hwnd, hdcDst, pptDst, psize, hdcSrc, pptSrc, crKey, pblend, dwFlags):
/// copies the source DC (premultiplied BGRA pixels are read from the source
/// DC's 32bpp DIB if it has one, otherwise the DC surface + alpha from pblend).
extern "win64" fn u32_update_layered_window(
    hwnd: HWND, _hdc_dst: HDC, ppt_dst: *const i32, psize: *const i32,
    hdc_src: HDC, ppt_src: *const i32, cr_key: u32, pblend: *const u8, flags: u32,
) -> i32 {
    let (x, y) = if ppt_dst.is_null() {
        let g = k().lock().unwrap();
        g.windows.get(&(hwnd as u64)).map(|w| (w.rect.0, w.rect.1)).unwrap_or((0, 0))
    } else { unsafe { (*ppt_dst, *ppt_dst.add(1)) } };
    let (sw, sh) = if psize.is_null() { (0, 0) } else { unsafe { (*psize, *psize.add(1)) } };
    let (sx, sy) = if ppt_src.is_null() { (0, 0) } else { unsafe { (*ppt_src, *ppt_src.add(1)) } };
    let mut g = k().lock().unwrap();
    if !g.windows.contains_key(&(hwnd as u64)) { return 0; }
    // Source pixels: prefer the 32bpp DIB selected into the source DC (this
    // carries real per-pixel alpha from the caller's BGRA buffer), else the
    // DC surface with constant alpha from pblend.
    let mut pixels: Vec<u32> = Vec::new();
    let (w, h) = (sw.max(1), sh.max(1));
    let src_dc = g.dcs.get(&(hdc_src as u64)).map(|d| (d.w, d.h, d.px.clone(), d.sel_bitmap));
    if let Some((dw, dh, dpx, sel)) = src_dc {
        let bmp_raw = if sel != 0 { g.bitmaps.get(&sel).and_then(|bm| bm.dib.map(|r| (r, bm.w, bm.h, bm.top_down))) } else { None };
        if let Some((raw, bw, bh, td)) = bmp_raw {
            // 32bpp BGRA (DIB): keep alpha byte (premultiplied).
            for yy in 0..h.min(bh) {
                let syy = sy + yy;
                if syy < 0 || syy >= bh { continue; }
                let ry = if td { syy } else { bh - 1 - syy };
                for xx in 0..w.min(bw) {
                    let sxx = sx + xx;
                    if sxx < 0 || sxx >= bw { continue; }
                    let c = unsafe { *(raw as *const u32).add((ry * bw + sxx) as usize) };
                    let b = c & 0xff; let gg = (c >> 8) & 0xff; let r = (c >> 16) & 0xff; let a = (c >> 24) & 0xff;
                    pixels.push((a << 24) | (r << 16) | (gg << 8) | b);
                }
            }
        } else {
            let const_a = if pblend.is_null() { 255u32 } else { unsafe { *pblend.add(8) as u32 } };
            for yy in 0..h.min(dh) {
                for xx in 0..w.min(dw) {
                    let c = dpx[((sy + yy).max(0) as usize * dw as usize) + (sx + xx).max(0) as usize];
                    pixels.push((const_a << 24) | (c & 0x00ff_ffff));
                }
            }
        }
    }
    if let Some(w0) = g.windows.get_mut(&(hwnd as u64)) {
        w0.layered_pixels = Some((w, h, pixels));
        w0.layered_pos = (x, y);
        w0.rect = (x, y, x + w, y + h);
        w0.client = (x, y, x + w, y + h);
        if flags & 1 != 0 { w0.layered_colorkey = Some(cr_key & 0x00ff_ffff); }
    }
    drop(g);
    k().lock().unwrap().composite();
    1
}

pub fn user32_table() -> HashMap<String, u64> {
    let mut m: HashMap<String, u64> = t(dialog::dialog_exports());
    m.extend(t(vec![
        ("MapWindowPoints", u32_map_window_points as usize),
        ("GetUserObjectInformationW", u32_get_user_object_information_w as usize),
        ("GetUserObjectInformationA", u32_get_user_object_information_w as usize),
        ("AdjustWindowRectEx", u32_adjust_window_rect_ex as usize),
        ("AdjustWindowRect", u32_adjust_window_rect as usize),
        ("AreDpiAwarenessContextsEqual", u32_dpi_ctx_equal as usize),
        ("GetThreadDpiHostingBehavior", u32_dpi_hosting_get as usize),
        ("SetThreadDpiHostingBehavior", u32_dpi_hosting_set as usize),
        ("GetProcessWindowStation", u32_get_process_window_station as usize),
        ("CreateIconFromResourceEx", u32_create_icon_from_resource_ex as usize),
        ("RegisterClassExW", u32_register_class_w as usize),
        ("RegisterClassExA", u32_register_class_ex_a as usize),
        ("RegisterClassA", u32_register_class_a as usize),
        ("UnregisterClassA", u32_unregister_class_a as usize),
        ("RegisterClassW", u32_register_class_w_old as usize),
        ("UnregisterClassW", u32_unregister_class_w as usize),
        ("CreateWindowExW", u32_create_window_ex_w as usize),
        ("CreateWindowExA", u32_create_window_ex_a as usize),
        ("DestroyWindow", u32_destroy_window as usize),
        ("ShowWindow", u32_show_window as usize),
        ("UpdateWindow", u32_update_window as usize),
        ("DefWindowProcW", u32_def_window_proc_w as usize),
        ("DefWindowProcA", u32_def_window_proc_a as usize),
        ("SendMessageW", u32_send_message_w as usize),
        ("SendMessageA", u32_send_message_a as usize),
        ("PostMessageW", u32_post_message_w as usize),
        ("PostMessageA", u32_post_message_a as usize),
        ("PostQuitMessage", u32_post_quit_message as usize),
        ("GetMessageW", u32_get_message_w as usize),
        ("GetMessageA", u32_get_message_w as usize),
        ("PeekMessageW", u32_peek_message_w as usize),
        ("PeekMessageA", u32_peek_message_w as usize),
        ("TranslateMessage", u32_translate_message as usize),
        ("DispatchMessageW", u32_dispatch_message_w as usize),
        ("DispatchMessageA", u32_dispatch_message_w as usize),
        ("BeginPaint", u32_begin_paint as usize),
        ("EndPaint", u32_end_paint as usize),
        ("GetDC", u32_get_dc as usize),
        ("ReleaseDC", u32_release_dc as usize),
        ("GetClientRect", u32_get_client_rect as usize),
        ("GetWindowRect", u32_get_window_rect as usize),
        ("SetWindowTextW", u32_set_window_text_w as usize),
        ("SetWindowTextA", u32_set_window_text_a as usize),
        ("GetWindowTextW", u32_get_window_text_w as usize),
        ("GetClassNameW", u32_get_class_name_w as usize),
        ("GetClassNameA", u32_get_class_name_a as usize),
        ("EnumChildWindows", u32_enum_child_windows as usize),
        ("SetWindowPos", u32_set_window_pos as usize),
        ("SetPropW", u32_set_prop_w as usize),
        ("GetPropW", u32_get_prop_w as usize),
        ("RemovePropW", u32_remove_prop_w as usize),
        ("SetPropA", u32_set_prop_a as usize),
        ("GetPropA", u32_get_prop_a as usize),
        ("RemovePropA", u32_remove_prop_a as usize),
        ("BeginDeferWindowPos", u32_begin_defer_window_pos as usize),
        ("DeferWindowPos", u32_defer_window_pos as usize),
        ("EndDeferWindowPos", u32_end_defer_window_pos as usize),
        ("MoveWindow", u32_move_window as usize),
        ("IsWindowVisible", u32_is_window_visible as usize),
        ("EnableWindow", u32_enable_window as usize),
        ("InvalidateRect", u32_invalidate_rect as usize),
        ("GetDesktopWindow", u32_get_desktop_window as usize),
        ("GetShellWindow", u32_get_shell_window as usize),
        ("GetForegroundWindow", u32_get_foreground_window as usize),
        ("SetFocus", u32_set_focus as usize),
        ("SetActiveWindow", u32_set_active_window as usize),
        ("GetActiveWindow", u32_get_active_window as usize),
        ("GetFocus", u32_get_focus as usize),
        ("SetCapture", u32_set_capture as usize),
        ("ReleaseCapture", u32_release_capture as usize),
        ("SetScrollInfo", u32_set_scroll_info as usize),
        ("GetScrollInfo", u32_get_scroll_info as usize),
        ("SetScrollPos", u32_set_scroll_pos as usize),
        ("GetScrollPos", u32_get_scroll_pos as usize),
        ("SetScrollRange", u32_set_scroll_range as usize),
        ("GetScrollRange", u32_get_scroll_range as usize),
        ("ShowScrollBar", u32_show_scroll_bar as usize),
        ("EnableScrollBar", u32_enable_scroll_bar as usize),
        ("ScrollWindowEx", u32_scroll_window as usize),
        ("ScrollWindow", u32_scroll_window_5 as usize),
        ("SetTimer", u32_set_timer as usize),
        ("KillTimer", u32_kill_timer as usize),
        ("RegisterWindowMessageW", u32_register_window_message_w as usize),
        ("MessageBoxW", u32_message_box_w as usize),
        ("MessageBoxA", u32_message_box_a as usize),
        ("GetSystemMetrics", u32_get_system_metrics as usize),
        ("LoadIconW", u32_load_icon_w as usize),
        ("LoadIconA", u32_load_icon_a as usize),
        ("LoadCursorW", u32_load_cursor_w as usize),
        ("LoadCursorA", u32_load_cursor_a as usize),
        ("LoadBitmapW", u32_load_bitmap_w as usize),
        ("LoadBitmapA", u32_load_bitmap_a as usize),
        ("LoadMenuW", u32_load_menu_w as usize),
        ("LoadMenuA", u32_load_menu_a as usize),
        ("LoadStringW", u32_load_string_w as usize),
        ("LoadStringA", u32_load_string_a as usize),
        ("LoadImageA", u32_load_image_a as usize),
        ("CreateFontIndirectW", u32_create_font_indirect_w as usize),
        ("CreateFontW", u32_create_font_w as usize),
        ("GetDlgItemTextA", u32_dlg_get_item_text_a as usize),
        ("SendDlgItemMessageW", u32_send_dlg_item_message_w as usize),
        ("IsDlgButtonChecked", u32_is_dlg_button_checked as usize),
        ("CheckDlgButton", u32_check_dlg_button as usize),
        ("SetDlgItemTextW", u32_set_dlg_item_text_w as usize),
        ("GetDlgItemTextW", u32_get_dlg_item_text_w as usize),
        ("OpenClipboard", u32_open_clipboard as usize),
        ("EmptyClipboard", u32_empty_clipboard as usize),
        ("CloseClipboard", u32_close_clipboard as usize),
        ("GetClipboardData", u32_get_clipboard_data as usize),
        ("SetClipboardData", u32_set_clipboard_data as usize),
        ("IsClipboardFormatAvailable", u32_is_clipboard_format_available as usize),
        ("CountClipboardFormats", u32_count_clipboard_formats as usize),
        ("EnumClipboardFormats", u32_enum_clipboard_formats as usize),
        ("GetClipboardFormatNameW", u32_get_clipboard_format_name as usize),
        ("GetClipboardOwner", u32_get_clipboard_owner as usize),
        ("CreateMenu", u32_create_menu as usize),
        ("CreatePopupMenu", u32_create_popup_menu as usize),
        ("AppendMenuW", u32_append_menu_w as usize),
        ("AppendMenuA", u32_append_menu_a as usize),
        ("DestroyMenu", u32_destroy_menu as usize),
        ("SetMenu", u32_set_menu as usize),
        ("GetMenu", u32_get_menu as usize),
        ("TrackPopupMenu", u32_track_popup_menu as usize),
        ("SetWindowsHookExW", u32_set_windows_hook_ex_w as usize),
        ("UnhookWindowsHookEx", u32_unhook_windows_hook_ex as usize),
        ("FindWindowW", u32_find_window_w as usize),
        ("FindWindowExW", crate::u32_find_window_ex_w as usize),
        ("RegisterPowerSettingNotification", crate::k32_register_power_setting_notification as usize),
        ("RegisterSuspendResumeNotification", crate::k32_register_suspend_resume_notification as usize),
        ("UnregisterPowerSettingNotification", crate::k32_unregister_power_setting_notification as usize),
        ("UnregisterSuspendResumeNotification", crate::k32_unregister_suspend_resume_notification as usize),
        ("FindWindowA", u32_find_window_a as usize),
        ("GetTopWindow", u32_get_top_window as usize),
        ("GetWindow", u32_get_window as usize),
        ("GetAncestor", u32_get_ancestor as usize),
        ("IsChild", u32_is_child as usize),
        ("EnumWindows", u32_enum_windows as usize),
        ("ShowCursor", u32_show_cursor as usize),
        ("SetCursor", u32_set_cursor as usize),
        ("LoadImageW", u32_load_image_w as usize),
        ("DrawTextW", u32_draw_text_w as usize),
        ("PostThreadMessageW", u32_post_thread_message as usize),
        ("CharUpperW", u32_char_upper_w as usize),
        ("CharLowerW", u32_char_lower_w as usize),
        ("CharUpperA", u32_char_upper_a as usize),
        ("CharLowerA", u32_char_lower_a as usize),
        ("CharLowerBuffW", u32_char_lower_buff_w as usize),
        ("CharUpperBuffW", u32_char_upper_buff_w as usize),
        ("CharLowerBuffA", u32_char_lower_buff_a as usize),
        ("CharUpperBuffA", u32_char_upper_buff_a as usize),
        ("CharPrevExA", u32_char_prev_ex_a as usize),
        ("CharNextExA", u32_char_next_ex_a as usize),
        ("CharPrevA", u32_char_prev_a as usize),
        ("CharNextA", u32_char_next_a as usize),
        ("TranslateAcceleratorW", u32_translate_accelerator_w as usize),
        ("TranslateAcceleratorA", u32_translate_accelerator_w as usize),
        ("CreateAcceleratorTableW", u32_create_accelerator_table_w as usize),
        ("CreateAcceleratorTableA", u32_create_accelerator_table_w as usize),
        ("DestroyAcceleratorTable", u32_destroy_accelerator_table as usize),
        ("SendMessageTimeoutW", u32_send_message_timeout_w as usize),
        // GDI functions that mingw's user32 import library also exports.
        ("FillRect", gdi_fill_rect as usize),
        ("FrameRect", gdi_fill_rect as usize),
        ("GetDIBits", gdi_get_dib_bits as usize),
        ("GetPixel", gdi_get_pixel as usize),
        ("SetDIBits", gdi_get_dib_bits as usize),
        ("GetWindowDC", u32_get_dc as usize),
        ("IsIconic", u32_is_iconic as usize),
        ("MsgWaitForMultipleObjects", u32_msg_wait_for_multiple_objects as usize),
        ("MsgWaitForMultipleObjectsEx", u32_msg_wait_for_multiple_objects as usize),
        ("GetParent", u32_get_parent as usize),
        ("SetParent", u32_set_parent as usize),
        ("ScreenToClient", u32_screen_to_client as usize),
        ("ClientToScreen", u32_client_to_screen as usize),
        ("SetWindowLongPtrW", u32_set_window_long_ptr_w as usize),
        ("SetLayeredWindowAttributes", u32_set_layered_window_attributes as usize),
        ("GetLayeredWindowAttributes", u32_get_layered_window_attributes as usize),
        ("UpdateLayeredWindow", u32_update_layered_window as usize),
        ("SetWindowLongPtrA", u32_set_window_long_ptr_w as usize),
        ("GetWindowLongPtrW", u32_get_window_long_ptr_w as usize),
        ("SetProcessDPIAware", u32_set_process_dpi_aware as usize),
        ("GetWindowThreadProcessId", u32_get_window_thread_process_id as usize),
        ("GetMessageTime", u32_get_message_time as usize),
        ("GetWindowLongPtrA", u32_get_window_long_ptr_w as usize),
        ("SetWindowLongW", u32_set_window_long_w as usize),
        ("SetWindowLongA", u32_set_window_long_w as usize),
        ("GetWindowLongW", u32_get_window_long_w as usize),
        ("GetWindowLongA", u32_get_window_long_w as usize),
        ("GetWindowTextLengthW", u32_get_window_text_length_w as usize),
        ("GetWindowTextLengthA", u32_get_window_text_length_w as usize),
        ("GetDialogBaseUnits", u32_get_dialog_base_units as usize),
        ("MapDialogRect", u32_map_dialog_rect as usize),
        ("IsWindowEnabled", u32_is_window_enabled as usize),
        ("IsWindow", u32_is_window as usize),
        ("GetCursorPos", u32_get_cursor_pos as usize),
        ("SetCursorPos", u32_set_cursor_pos as usize),
        ("DestroyIcon", u32_destroy_icon as usize),
        ("GetMonitorInfoA", u32_get_monitor_info_a as usize),
        ("GetMonitorInfoW", u32_get_monitor_info_a as usize),
        ("MapVirtualKeyW", u32_map_virtual_key_w as usize),
        ("MapVirtualKeyA", u32_map_virtual_key_w as usize),
        ("WindowFromPoint", u32_window_from_point as usize),
        ("ChildWindowFromPointEx", u32_child_window_from_point_ex as usize),
        ("RegisterClipboardFormatW", u32_register_clipboard_format_w as usize),
        ("RegisterClipboardFormatA", u32_register_clipboard_format_w as usize),
        ("GetMenuItemCount", u32_get_menu_item_count as usize),
        ("GetMenuItemInfoW", u32_get_menu_item_info_w as usize),
        ("GetMenuItemInfoA", u32_get_menu_item_info_w as usize),
        ("SetMenuItemInfoW", u32_set_menu_item_info_w as usize),
        ("SetMenuItemInfoA", u32_set_menu_item_info_w as usize),
        ("InsertMenuItemW", u32_insert_menu_item_w as usize),
        ("InsertMenuItemA", u32_insert_menu_item_w as usize),
        ("InsertMenuW", u32_insert_menu_w as usize),
        ("InsertMenuA", u32_insert_menu_a as usize),
        ("AppendMenuItemW", u32_append_menu_item_w as usize),
        ("EnableMenuItem", u32_enable_menu_item as usize),
        ("CheckMenuItem", u32_check_menu_item as usize),
        ("CheckMenuRadioItem", u32_check_menu_radio_item as usize),
        ("RemoveMenu", u32_remove_menu as usize),
        ("DeleteMenu", u32_delete_menu as usize),
        ("DrawMenuBar", u32_draw_menu_bar as usize),
        ("GetSystemMenu", u32_get_system_menu as usize),
        ("GetSubMenu", u32_get_sub_menu as usize),
        ("TrackPopupMenuEx", u32_track_popup_menu_ex as usize),
        ("CallWindowProcW", u32_call_window_proc_w as usize),
        ("CallWindowProcA", u32_call_window_proc_a as usize),
        ("GetClassInfoW", u32_get_class_info_w as usize),
        ("GetClassInfoA", u32_get_class_info_w as usize),
        ("GetCapture", u32_get_capture as usize),
        ("GetKeyState", u32_get_key_state as usize),
        ("GetAsyncKeyState", u32_get_async_key_state as usize),
        ("GetKeyboardState", u32_get_keyboard_state as usize),
        ("SetKeyboardState", u32_set_keyboard_state as usize),
        ("IsZoomed", u32_is_zoomed as usize),
        ("LoadAcceleratorsW", u32_load_accelerators_w as usize),
        ("SendDlgItemMessageW", u32_send_dlg_item_message_w as usize),
        ("SendDlgItemMessageA", u32_send_dlg_item_message_a as usize),
        ("CheckDlgButton", u32_check_dlg_button as usize),
        ("IsDlgButtonChecked", u32_is_dlg_button_checked as usize),
        ("CheckRadioButton", u32_check_radio_button as usize),
        ("GetWindowPlacement", u32_get_window_placement as usize),
        ("SetWindowPlacement", u32_set_window_placement as usize),
    ]));
    m
}

pub fn user32_extra_aliases() -> Vec<(&'static str, usize)> {
    vec![]
}

// ---- P3.1 GDI+ (gdiplus.dll) flat API over the software surface ---------------
pub(crate) mod gdiplus;
pub fn gdiplus_table() -> HashMap<String, u64> { gdiplus::table() }
pub fn dwm_table() -> HashMap<String, u64> { theme::dwm_table() }
pub fn dpi_exports() -> Vec<(&'static str, usize)> { dpi::dpi_exports() }
pub fn d3d11_exports() -> Vec<(&'static str, usize)> { d3d::d3d11_table() }
pub fn d3d9_exports() -> Vec<(&'static str, usize)> { d3d9::d3d9_table() }
pub fn dcomp_exports() -> Vec<(&'static str, usize)> { dcomp::dcomp_table() }
pub fn ipc_exports() -> Vec<(&'static str, usize)> { ipc::ipc_exports() }
pub fn rpc_exports() -> Vec<(&'static str, usize)> { let mut v = ipc::rpc_exports(); v.extend(ndr::ndr_exports()); v }
/// Connect to a named pipe (bare name after \\.\pipe\); returns a host fd.
pub fn pipe_connect(bare: &str) -> Option<i32> { ipc::pipe_connect(bare) }
pub fn register_pipe_client(h: u64, bare: &str) { ipc::register_pipe_client(h, bare) }
pub fn pipe_server_pid(h: u64) -> Option<u32> { ipc::pipe_server_pid(h) }
pub fn pipe_server_pid_for_handle(h: u64) -> Option<u32> { ipc::pipe_server_pid_for_handle(h) }
pub fn pipe_client_pid(h: u64) -> Option<u32> { ipc::pipe_client_pid(h) }
pub fn pipe_is_listener(h: u64) -> bool { ipc::pipe_is_listener(h) }
pub fn pipe_listener_name(h: u64) -> Option<String> { ipc::pipe_listener_name(h) }
pub fn pipe_socket_path(bare: &str) -> String { ipc::pipe_socket_path(bare) }
pub fn dxgi_exports() -> Vec<(&'static str, usize)> { d3d::dxgi_table() }
pub fn input_exports() -> Vec<(&'static str, usize)> { input::input_exports() }
pub(crate) use input::imm_get_composition_string_w as input_imm_get_composition_string_w;
pub fn shcore_dpi_exports() -> Vec<(&'static str, usize)> { dpi::shcore_dpi_exports() }
pub fn dpi_of_window(hwnd: u64) -> u32 { dpi::dpi_of_window(hwnd) }
pub fn uxtheme_table() -> HashMap<String, u64> { theme::uxtheme_table() }
pub fn comctl_task_table() -> Vec<(&'static str, usize)> { theme::comctl_task_table() }
pub fn gdi32_table() -> HashMap<String, u64> {
    t(vec![
        ("GetDeviceCaps", gdi_get_device_caps as usize),
        ("CreateDCW", gdi_create_dc_w as usize),
        ("CreateDCA", gdi_create_dc_w as usize),
        ("GetObjectType", gdi_get_object_type as usize),
        ("GetPaletteEntries", gdi_get_palette_entries as usize),
        ("CreateCompatibleDC", gdi_create_compatible_dc as usize),
        ("CreateCompatibleBitmap", gdi_create_compatible_bitmap as usize),
        ("CreateSolidBrush", gdi_create_solid_brush as usize),
        ("CreatePen", gdi_create_pen as usize),
        ("CreateFontW", gdi_create_font_w as usize),
        ("CreateFontIndirectW", gdi_create_font_indirect_w as usize),
        ("ExtTextOutW", gdi_ext_text_out_w as usize),
        ("SetTextAlign", gdi_set_text_align as usize),
        ("GetObjectW", gdi_get_object_w as usize),
        ("GetTextMetricsW", gdi_get_text_metrics_w as usize),
        ("GetTextExtentExPointW", gdi_get_text_extent_ex_point_w as usize),
        ("CreateRectRgn", gdi_create_rect_rgn as usize),
        ("SaveDC", gdi_save_dc as usize),
        ("RestoreDC", gdi_restore_dc as usize),
        ("SelectObject", gdi_select_object as usize),
        ("DeleteObject", gdi_delete_object as usize),
        ("DeleteDC", gdi_delete_dc as usize),
        ("Rectangle", gdi_rectangle as usize),
        ("FillRect", gdi_fill_rect as usize),
        ("Ellipse", gdi_ellipse as usize),
        ("Polygon", gdi_polygon as usize),
        ("TextOutW", gdi_text_out_w as usize),
        ("SetTextColor", gdi_set_text_color as usize),
        ("GetTextColor", gdi_get_text_color as usize),
        ("GetBkColor", gdi_get_bk_color as usize),
        ("SetBkColor", gdi_set_bk_color as usize),
        ("SetBkMode", gdi_set_bk_mode as usize),
        ("BitBlt", gdi_bit_blt as usize),
        ("StretchBlt", gdi_stretch_blt as usize),
        ("GetTextExtentPoint32W", gdi_get_text_extent_point_32_w as usize),
        ("DrawTextW", gdi_draw_text_w as usize),
        ("CreateDIBSection", gdi_create_dib_section as usize),
        ("GetStockObject", gdi_get_stock_object as usize),
        ("CreateBitmap", gdi_create_bitmap as usize),
        ("MoveToEx", gdi_move_to_ex as usize),
        ("LineTo", gdi_line_to as usize),
        ("GetDC", u32_get_dc as usize),
        ("ReleaseDC", u32_release_dc as usize),
        ("GetSysColor", gdi_get_sys_color as usize),
        ("GetPixel", gdi_get_pixel as usize),
        ("GdiFlush", gdi_flush as usize),
        ("GetDIBits", gdi_get_dib_bits as usize),
        ("SetDIBits", gdi_get_dib_bits as usize),
        // P1: GDI completeness
        ("CreatePenIndirect", gdi_create_pen_indirect as usize),
        ("CreateFontIndirectExW", gdi_create_font_indirect_ex_w as usize),
        ("CreateFontIndirectA", gdi_create_font_indirect_a as usize),
        ("CreateFontA", gdi_create_font_a as usize),
        ("Polyline", gdi_polyline as usize),
        ("PolyPolyline", gdi_poly_polyline as usize),
        ("AlphaBlend", gdi_alpha_blend as usize),
        ("GdiAlphaBlend", gdi_alpha_blend as usize),
        ("TransparentBlt", gdi_transparent_blt as usize),
        ("GdiTransparentBlt", gdi_transparent_blt as usize),
        ("GradientFill", gdi_gradient_fill as usize),
        ("GdiGradientFill", gdi_gradient_fill as usize),
        ("GetTextFaceW", gdi_get_text_face_w as usize),
        ("GetTextFaceA", gdi_get_text_face_a as usize),
        ("EnumFontFamiliesExW", gdi_enum_font_families_ex_w as usize),
        ("EnumFontFamiliesExA", gdi_enum_font_families_ex_a as usize),
        ("EnumFontFamiliesW", gdi_enum_font_families_w as usize),
        ("EnumFontFamiliesA", gdi_enum_font_families_a as usize),
        ("GetGlyphOutlineW", gdi_get_glyph_outline_w as usize),
    ])
}

pub fn comctl32_table() -> HashMap<String, u64> {
    let mut m = t(vec![
        ("InitCommonControlsEx", comctl_init_common_controls_ex as usize),
        ("InitCommonControls", comctl_init_common_controls as usize),
        ("ImageList_Create", comctl_image_list_create as usize),
        ("ImageList_Destroy", comctl_image_list_destroy as usize),
        ("ImageList_AddMasked", comctl_image_list_add_masked as usize),
        ("ImageList_ReplaceIcon", comctl_image_list_replace_icon as usize),
        ("ImageList_GetImageCount", comctl_image_list_get_image_count as usize),
        ("CreateStatusWindowW", comctl_create_status_window_w as usize),
        ("CreateStatusWindowA", comctl_create_status_window_w as usize),
        ("CreateToolbarEx", comctl_create_toolbar_ex as usize),
        ("PropertySheetW", comctl_property_sheet_w as usize),
        ("PropertySheetA", comctl_property_sheet_w as usize),
        ("#17", comctl_init_common_controls_ex as usize),
        ("ListView_GetItemCount", lv_get_item_count as usize),
        ("ListView_SetItemCount", lv_set_item_count as usize),
        ("ListView_InsertItem", lv_insert_item_a as usize),
        ("ListView_InsertItemA", lv_insert_item_a as usize),
        ("ListView_InsertItemW", lv_insert_item_w as usize),
        ("ListView_SetItemText", lv_set_item_text_a as usize),
        ("ListView_SetItemTextA", lv_set_item_text_a as usize),
        ("ListView_SetItemTextW", lv_set_item_text_w as usize),
        ("ListView_GetItemText", lv_get_item_text_a as usize),
        ("ListView_GetItemTextA", lv_get_item_text_a as usize),
        ("ListView_GetItemTextW", lv_get_item_text_w as usize),
        ("ListView_DeleteItem", lv_delete_item as usize),
        ("ListView_DeleteAllItems", lv_delete_all_items as usize),
        ("ListView_GetSelectedCount", lv_get_selected_count as usize),
        ("ListView_GetSelectedItem", lv_get_selected_item as usize),
        ("ListView_SetItemState", lv_set_item_state as usize),
        ("ListView_GetItemState", lv_get_item_state as usize),
        ("ListView_InsertColumn", lv_insert_column as usize),
        ("ListView_InsertColumnA", lv_insert_column as usize),
        ("ListView_InsertColumnW", lv_insert_column_w as usize),
        ("ListView_EnsureVisible", lv_ensure_visible as usize),
        ("TreeView_InsertItem", tv_insert_item_w as usize),
        ("TreeView_InsertItemA", tv_insert_item_a as usize),
        ("TreeView_InsertItemW", tv_insert_item_w as usize),
        ("TreeView_GetItem", tv_get_item_w as usize),
        ("TreeView_DeleteItem", tv_delete_item as usize),
        ("TreeView_DeleteAllItems", tv_delete_all_items as usize),
        ("TreeView_GetCount", tv_get_count as usize),
        ("TreeView_Expand", tv_expand as usize),
        ("TreeView_SelectItem", tv_select_item as usize),
        ("TreeView_GetSelection", tv_get_selection as usize),
        ("TreeView_GetNextItem", tv_get_next_item as usize),
        ("Toolbar_AddButtons", tb_add_buttons_w as usize),
        ("Toolbar_SetState", tb_set_state as usize),
        ("Toolbar_GetState", tb_get_state as usize),
        ("StatusBar_SetText", sb_set_text_a as usize),
        ("StatusBar_SetTextA", sb_set_text_a as usize),
        ("StatusBar_SetTextW", sb_set_text_w as usize),
        ("StatusBar_SetParts", sb_set_parts as usize),
        ("Progress_SetRange", progress_set_range as usize),
        ("Progress_SetPos", progress_set_pos as usize),
        ("TabCtrl_InsertItem", tab_insert_item_w as usize),
        ("TabCtrl_GetItemCount", tab_get_item_count as usize),
        ("TabCtrl_GetCurSel", tab_get_cur_sel as usize),
        ("TabCtrl_SetCurSel", tab_set_cur_sel as usize),
        ("TabCtrl_SetCurFocus", tab_set_cur_focus as usize),
    ]);
    for (n, f) in comctl_task_table() { m.insert(n.to_string(), f as u64); }
    m
}
pub fn comdlg32_table() -> HashMap<String, u64> {
    t(vec![
        ("GetOpenFileNameW", comdlg_get_open_file_name_w as usize),
        ("GetSaveFileNameW", comdlg_get_save_file_name_w as usize),
        ("CommDlgExtendedError", comdlg_commdlg_extended_error as usize),
    ])
}


pub(crate) use gdi::gdi_create_bitmap_pub;
