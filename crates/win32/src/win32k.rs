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

struct Class { name: String, proc: u64 }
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
}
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
}

struct K {
    classes: HashMap<String, Class>,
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
    frame_path: Option<String>,
    menu_items: HashMap<u64, Vec<(u32, String)>>,
    next_menu: u64,
    clipboard: String,
    input_script: Vec<String>,
    input_pos: usize,
    last_error: u32,
    mouse_down: bool,
    bitmaps: HashMap<u64, Bitmap>,
    dialog_result: i64,
    dialog_done: bool,
}
struct Bitmap { w: i32, h: i32, px: Vec<u32>, dib: Option<usize>, top_down: bool }

static KERNEL: OnceLock<Mutex<K>> = OnceLock::new();
fn k() -> &'static Mutex<K> { KERNEL.get_or_init(|| Mutex::new(K::new())) }

impl K {
    fn new() -> K {
        let mut kl = K {
            classes: HashMap::new(), windows: HashMap::new(), order: Vec::new(),
            next_hwnd: 0x10000, queue: VecDeque::new(), quit: false, quit_code: 0,
            gdi: HashMap::new(), dcs: HashMap::new(), next_obj: 0x2000, next_dc: 0x3000,
            cursor: (0, 0), focus: 0, capture: 0, timers: Vec::new(), next_timer: 1, tick: 0,
            frame: vec![0x000000u32; (SCREEN_W * SCREEN_H) as usize], frame_dirty: false,
            frame_path: std::env::var("WINDULATOR_FRAMEBUFFER").ok(),
            menu_items: HashMap::new(), next_menu: 0x5000, clipboard: String::new(),
            input_script: Vec::new(), input_pos: 0, last_error: 0, mouse_down: false,
            bitmaps: HashMap::new(), dialog_result: 0, dialog_done: false,
        };
        // default system classes
        for name in ["button", "edit", "static", "listbox", "combobox", "scrollbar"] {
            kl.classes.insert(name.into(), Class { name: name.into(), proc: 0 });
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
        self.dcs.insert(hdc, Dc { w, h, px: vec![0x00c0c0c0; (w.max(1) * h.max(1)) as usize], sel_brush: b, sel_pen: p, sel_font: f, text_color: 0x000000, bk_color: 0x00ffffff, bk_mode: 1, window, cursor_x: 0, cursor_y: 0, sel_bitmap: 0 });
        hdc
    }
    fn default_pen_brush(&mut self) -> (u64, u64, u64) {
        let b = self.new_obj(GdiObj { kind: 1, color: 0x00ffffff, width: 1, face: String::new() });
        let p = self.new_obj(GdiObj { kind: 2, color: 0x000000, width: 1, face: String::new() });
        let f = self.new_obj(GdiObj { kind: 3, color: 0, width: 0, face: "system".into() });
        (b, p, f)
    }
    fn class_proc(&self, class: &str) -> u64 {
        self.classes.get(&class.to_ascii_lowercase()).map(|c| c.proc).unwrap_or(0)
    }
    fn screen_to_window(&self, hwnd: u64) -> Option<(i32, i32)> {
        let w = self.windows.get(&hwnd)?;
        Some((w.client.0, w.client.1))
    }
    fn composite(&mut self) {
        // Draw all visible top-level windows (and their children) into frame.
        let order = self.order.clone();
        for hwnd in order {
            self.composite_window(hwnd, 0, 0);
        }
        self.frame_dirty = true;
        if let Some(path) = self.frame_path.clone() {
            let _ = self.flush_ppm(&path);
        }
    }
    fn composite_window(&mut self, hwnd: u64, ox: i32, oy: i32) {
        let (visible, rect, dc_h, children, is_child, cls, title) = match self.windows.get(&hwnd) {
            Some(w) => (w.visible, w.rect, w.dc, w.children.clone(), w.parent != 0, w.class.clone(), w.title.clone()),
            None => return,
        };
        if !visible && !is_child { return; }
        if let Some(dc_h) = dc_h {
            if is_child {
                if let Some(dc) = self.dcs.get_mut(&dc_h) {
                    let bg = match cls.as_str() { "button" => 0x00d4d0c8, "edit" => 0x00ffffff, "static" => 0x00d4d0c8, _ => 0x00ffffff };
                    for p in dc.px.iter_mut() { *p = bg; }
                    if (cls == "button" || cls == "static") && !title.is_empty() {
                        let (w, h) = (dc.w, dc.h);
                        let tx = (w - (title.chars().count() as i32 * 8)) / 2;
                        draw_text(dc, tx.max(4), (h - 8) / 2, &title, 0x000000, None, 1);
                        if cls == "button" { rect_outline(dc, 0, 0, w, h, 0x000000, 1); }
                    }
                }
            }
        }
        if let Some(dc_h) = dc_h {
            let (cx, cy) = (rect.0 + ox, rect.1 + oy);
            let (w, h, px) = match self.dcs.get(&dc_h) { Some(d) => (d.w, d.h, d.px.clone()), None => (0, 0, vec![]) };
            for y in 0..h {
                let sy = cy + y;
                if sy < 0 || sy >= SCREEN_H { continue; }
                for x in 0..w {
                    let sx = cx + x;
                    if sx < 0 || sx >= SCREEN_W { continue; }
                    self.frame[(sy * SCREEN_W + sx) as usize] = px[(y * w + x) as usize];
                }
            }
        }
        for c in children { self.composite_window(c, ox, oy); }
    }
    fn flush_ppm(&self, path: &str) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(path)?;
        write!(f, "P6\n{} {}\n255\n", SCREEN_W, SCREEN_H)?;
        let mut buf = Vec::with_capacity((SCREEN_W * SCREEN_H * 3) as usize);
        for &p in &self.frame {
            buf.push(((p >> 16) & 0xff) as u8);
            buf.push(((p >> 8) & 0xff) as u8);
            buf.push((p & 0xff) as u8);
        }
        f.write_all(&buf)
    }
    fn post(&mut self, hwnd: u64, msg: u32, wparam: u64, lparam: i64) {
        self.queue.push_back(MsgEvent { hwnd, msg, wparam, lparam, time: self.tick, pt: self.cursor });
    }
    fn find_window(&self, hwnd: u64) -> Option<&Window> { self.windows.get(&hwnd) }
}

// ---- drawing primitives ----------------------------------------------------

fn colref(c: u32) -> u32 { ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff) }
fn plot(dc: &mut Dc, x: i32, y: i32, color: u32) {
    if x < 0 || y < 0 || x >= dc.w || y >= dc.h { return; }
    dc.px[(y * dc.w + x) as usize] = color & 0x00ff_ffff;
}
fn fill_rect(dc: &mut Dc, x0: i32, y0: i32, x1: i32, y1: i32, color: u32) {
    let (xa, xb) = (x0.min(x1), x0.max(x1));
    let (ya, yb) = (y0.min(y1), y0.max(y1));
    for y in ya..yb {
        if y < 0 || y >= dc.h { continue; }
        for x in xa..xb {
            if x < 0 || x >= dc.w { continue; }
            dc.px[(y * dc.w + x) as usize] = color & 0x00ff_ffff;
        }
    }
}
fn rect_outline(dc: &mut Dc, x0: i32, y0: i32, x1: i32, y1: i32, color: u32, w: i32) {
    let w = w.max(1);
    for t in 0..w {
        fill_rect(dc, x0 + t, y0 + t, x1 - t, y0 + t + 1, color);
        fill_rect(dc, x0 + t, y1 - t - 1, x1 - t, y1 - t, color);
        fill_rect(dc, x0 + t, y0 + t, x0 + t + 1, y1 - t, color);
        fill_rect(dc, x1 - t - 1, y0 + t, x1 - t, y1 - t, color);
    }
}
fn line(dc: &mut Dc, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: u32) {
    let dx = (x1 - x0).abs(); let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 }; let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        plot(dc, x0, y0, color);
        if x0 == x1 && y0 == y1 { break; }
        let e2 = 2 * err;
        if e2 >= dy { err += dy; x0 += sx; }
        if e2 <= dx { err += dx; y0 += sy; }
    }
}

/// Built-in 8x8 bitmap font for ASCII 0x20..0x7e (GLCD-style subset rendered
/// as codepoint-indexed glyph rows).
fn glyph(c: char) -> [u8; 8] {
    match c {
        ' ' => [0,0,0,0,0,0,0,0],
        '!' => [0x18,0x3c,0x3c,0x18,0x18,0x00,0x18,0x00],
        '0'..='9' => {
            let pats: [[u8; 8]; 10] = [
                [0x3c,0x66,0x6e,0x76,0x66,0x66,0x3c,0], [0x18,0x38,0x18,0x18,0x18,0x18,0x7e,0],
                [0x3c,0x66,0x06,0x1c,0x30,0x60,0x7e,0], [0x3c,0x66,0x06,0x1c,0x06,0x66,0x3c,0],
                [0x0c,0x1c,0x3c,0x6c,0x7e,0x0c,0x0c,0], [0x7e,0x60,0x7c,0x06,0x06,0x66,0x3c,0],
                [0x3c,0x66,0x60,0x7c,0x66,0x66,0x3c,0], [0x7e,0x66,0x0c,0x18,0x18,0x18,0x18,0],
                [0x3c,0x66,0x66,0x3c,0x66,0x66,0x3c,0], [0x3c,0x66,0x66,0x3e,0x06,0x66,0x3c,0],
            ];
            pats[(c as u8 - b'0') as usize]
        }
        'A'..='Z' | 'a'..='z' => {
            let up = c.to_ascii_uppercase();
            let pats: [[u8; 8]; 26] = [
                [0x18,0x3c,0x66,0x66,0x7e,0x66,0x66,0], [0x7c,0x66,0x66,0x7c,0x66,0x66,0x7c,0],
                [0x3c,0x66,0x60,0x60,0x60,0x66,0x3c,0], [0x78,0x6c,0x66,0x66,0x66,0x6c,0x78,0],
                [0x7e,0x60,0x60,0x78,0x60,0x60,0x7e,0], [0x7e,0x60,0x60,0x78,0x60,0x60,0x60,0],
                [0x3c,0x66,0x60,0x6e,0x66,0x66,0x3e,0], [0x66,0x66,0x66,0x7e,0x66,0x66,0x66,0],
                [0x3c,0x18,0x18,0x18,0x18,0x18,0x3c,0], [0x1e,0x0c,0x0c,0x0c,0x0c,0x6c,0x38,0],
                [0x66,0x6c,0x78,0x70,0x78,0x6c,0x66,0], [0x60,0x60,0x60,0x60,0x60,0x60,0x7e,0],
                [0x63,0x77,0x7f,0x6b,0x63,0x63,0x63,0], [0x66,0x76,0x7e,0x7e,0x6e,0x66,0x66,0],
                [0x3c,0x66,0x66,0x66,0x66,0x66,0x3c,0], [0x7c,0x66,0x66,0x7c,0x60,0x60,0x60,0],
                [0x3c,0x66,0x66,0x66,0x6a,0x6c,0x36,0], [0x7c,0x66,0x66,0x7c,0x6c,0x66,0x66,0],
                [0x3c,0x66,0x60,0x3c,0x06,0x66,0x3c,0], [0x7e,0x18,0x18,0x18,0x18,0x18,0x18,0],
                [0x66,0x66,0x66,0x66,0x66,0x66,0x3c,0], [0x66,0x66,0x66,0x66,0x66,0x3c,0x18,0],
                [0x63,0x63,0x63,0x6b,0x7f,0x77,0x63,0], [0x66,0x66,0x3c,0x18,0x3c,0x66,0x66,0],
                [0x66,0x66,0x66,0x3c,0x18,0x18,0x18,0], [0x7e,0x06,0x0c,0x18,0x30,0x60,0x7e,0],
            ];
            pats[(up as u8 - b'A') as usize]
        }
        '.' => [0,0,0,0,0,0,0x18,0x18],
        ',' => [0,0,0,0,0,0x18,0x18,0x30],
        ':' => [0,0x18,0x18,0,0x18,0x18,0,0],
        '-' => [0,0,0,0x7e,0,0,0,0],
        '_' => [0,0,0,0,0,0,0,0x7e],
        '/' => [0x06,0x0c,0x18,0x30,0x60,0xc0,0,0],
        '\\' => [0x60,0x30,0x18,0x0c,0x06,0x03,0,0],
        '(' => [0x0c,0x18,0x30,0x30,0x30,0x18,0x0c,0],
        ')' => [0x30,0x18,0x0c,0x0c,0x0c,0x18,0x30,0],
        '[' => [0x3c,0x30,0x30,0x30,0x30,0x30,0x3c,0],
        ']' => [0x3c,0x0c,0x0c,0x0c,0x0c,0x0c,0x3c,0],
        '=' => [0,0,0x7e,0,0x7e,0,0,0],
        '+' => [0,0x18,0x18,0x7e,0x18,0x18,0,0],
        '*' => [0,0x66,0x3c,0xff,0x3c,0x66,0,0],
        '?' => [0x3c,0x66,0x06,0x0c,0x18,0,0x18,0],
        '#' => [0x66,0xff,0x66,0x66,0xff,0x66,0,0],
        '%' => [0x63,0x66,0x0c,0x18,0x30,0x66,0x63,0],
        _ => [0x7e,0x42,0x42,0x42,0x42,0x42,0x7e,0],
    }
}
/// Text drawing: use the TrueType rasterizer when a system font is available
/// (DejaVu/Liberation via `crate::font`), otherwise the built-in 8x8 font.
fn draw_text(dc: &mut Dc, x: i32, y: i32, text: &str, color: u32, bg: Option<u32>, scale: i32) {
    if crate::font::font().is_some() && scale <= 1 {
        if let Some(bgc) = bg {
            let (tw, _th) = crate::font::measure(text, 16);
            fill_rect(dc, x, y, x + tw.max(1), y + 19, bgc);
        }
        let mut line_y = y;
        for line in text.split('\n') {
            // Collect glyph pixels first to avoid borrowing `dc` twice.
            let mut ops: Vec<(i32, i32, u32)> = Vec::new();
            let _ = crate::font::draw(line, x, line_y, 16, color, None,
                |px, py, c| ops.push((px, py, c)), |_a, _b, _c, _d, _col| {});
            for (px, py, c) in ops {
                if px >= 0 && py >= 0 && px < dc.w && py < dc.h {
                    dc.px[(py * dc.w + px) as usize] = c & 0x00ff_ffff;
                }
            }
            line_y += 19;
        }
        return;
    }
    let s = scale.max(1);
    let mut cx = x;
    for ch in text.chars() {
        if ch == '\n' { continue; }
        let g = glyph(ch);
        if let Some(bg) = bg { fill_rect(dc, cx, y, cx + 8 * s, y + 8 * s, bg); }
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8 {
                if bits & (0x80 >> col) != 0 {
                    fill_rect(dc, cx + col * s, y + row as i32 * s, cx + (col + 1) * s, y + (row as i32 + 1) * s, color);
                }
            }
        }
        cx += 8 * s;
    }
}

// ---- Win32 sanitized user32 exports ---------------------------------------

fn win64_wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    unsafe { while *p.add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}
fn win64_cstr(p: *const u8) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    unsafe { while *p.add(n) != 0 { n += 1; } }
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
    g.classes.insert(name, Class { name: win64_wstr(wc.lpszClassName), proc: wc.lpfnWndProc });
    1
}
extern "win64" fn u32_register_class_w_old(cls: *const u8) -> u16 {
    // WNDCLASSW: style(4), lpfnWndProc@8, ... lpszClassName @ 0x48 on x64
    if cls.is_null() { return 0; }
    let proc = unsafe { *(cls.add(8) as *const u64) };
    let name_p = unsafe { *(cls.add(0x48) as *const *const u16) };
    let name = win64_wstr(name_p).to_ascii_lowercase();
    if name.is_empty() { return 0; }
    k().lock().unwrap().classes.insert(name, Class { name: win64_wstr(name_p), proc });
    1
}
extern "win64" fn u32_unregister_class_w(cls: *const u16, _hinst: u64) -> i32 {
    let name = win64_wstr(cls).to_ascii_lowercase();
    k().lock().unwrap().classes.remove(&name); 1
}

extern "win64" fn u32_create_window_ex_w(
    exstyle: u32, class: *const u16, title: *const u16, style: u32,
    x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: u64, _inst: u64, param: *mut c_void,
) -> HWND {
    let cls = win64_wstr(class);
    let cls_l = cls.to_ascii_lowercase();
    let title = win64_wstr(title);
    create_window_common(exstyle, &cls, cls_l, &title, style, x, y, w, h, parent as u64, menu, param, true)
}
extern "win64" fn u32_create_window_ex_a(
    exstyle: u32, class: *const u8, title: *const u8, style: u32,
    x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: u64, _inst: u64, param: *mut c_void,
) -> HWND {
    let cls = win64_cstr(class);
    let cls_l = cls.to_ascii_lowercase();
    let title = win64_cstr(title);
    create_window_common(exstyle, &cls, cls_l, &title, style, x, y, w, h, parent as u64, menu, param, false)
}

fn create_window_common(
    _exstyle: u32, cls_raw: &str, cls_l: String, title: &str, style: u32,
    x: i32, y: i32, w: i32, h: i32, parent: u64, menu: u64, _param: *mut c_void, wide: bool,
) -> HWND {
    let mut g = k().lock().unwrap();
    let proc = g.class_proc(&cls_l);
    let hwnd = g.next_hwnd; g.next_hwnd += 0x10;
    // Child coordinates are relative to the parent's client area.
    let (ax, ay) = if parent != 0 {
        let p = g.windows.get(&parent).map(|w| (w.client.0, w.client.1)).unwrap_or((0, 0));
        (p.0 + x, p.1 + y)
    } else { (x, y) };
    let (cw, ch) = if cls_l == "button" || cls_l == "edit" || cls_l == "static" {
        (w.max(1), h.max(1))
    } else { (w.max(1), h.max(1)) };
    let (b, p, f) = g.default_pen_brush();
    let dc = g.new_dc(cw, ch, hwnd);
    if let Some(d) = g.dcs.get_mut(&dc) { d.sel_brush = b; d.sel_pen = p; d.sel_font = f; d.bk_color = 0x00ffffff; }
    let win = Window {
        hwnd, class: cls_l.clone(), title: title.to_string(),
        rect: (ax, ay, ax + cw, ay + ch), client: (ax, ay, ax + cw, ay + ch),
        parent, visible: style & 0x1000_0000 != 0, /* WS_VISIBLE */
        style, proc, id: (menu as u32) & 0xffff, menu,
        dc: Some(dc), children: Vec::new(), destroyed: false,
    };
    g.windows.insert(hwnd, win);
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
        send_message_inner(hwnd, 0x0001, 0, 0);
    }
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
        g.windows.remove(&h);
        g.order.retain(|x| *x != h);
        for w in g.windows.values_mut() { w.children.retain(|x| *x != h); }
        if g.focus == h { g.focus = 0; }
    }
    send_message_inner(h, 0x0002, 0, 0); // WM_DESTROY
    drop(k().lock());
    1
}
extern "win64" fn u32_show_window(hwnd: HWND, cmd: i32) -> i32 {
    let show = cmd != 0; // SW_HIDE=0
    {
        let mut g = k().lock().unwrap();
        if let Some(w) = g.windows.get_mut(&(hwnd as u64)) { w.visible = show; }
        else { return 0; }
        g.composite();
    }
    send_message_inner(hwnd as u64, 0x0005, show as u64, 0); // WM_SIZE minimal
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
        0x0084 => 1, // WM_NCHITTEST -> HTCLIENT
        _ => 0,
    }
}

fn send_message_inner(hwnd: u64, msg: u32, wparam: u64, lparam: i64) -> i64 {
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

fn pump_next(remove: bool) -> Option<WinMsg> {
    let mut g = k().lock().unwrap();
    g.tick += 1;
    // Fire due timers (default 16ms tick).
    let now = g.tick;
    let due: Vec<(u64, u64, u32, u64)> = g.timers.iter().filter(|t| t.2 > 0 && now.wrapping_sub(t.3) >= 1).cloned().collect();
    for (hwnd, id, elapse, _) in due {
        g.timers.retain(|t| !(t.0 == hwnd && t.1 == id));
        g.timers.push((hwnd, id, elapse, now));
        let ev = MsgEvent { hwnd, msg: 0x0113, wparam: id as u64, lparam: 0, time: now, pt: g.cursor };
        g.queue.push_back(ev);
    }
    // Synthetic input script.
    if !g.quit && g.input_pos < g.input_script.len() {
        let ev = g.input_script[g.input_pos].clone();
        g.input_pos += 1;
        let focus = if g.focus != 0 { g.focus } else { g.order.first().copied().unwrap_or(0) };
        if let Some(rest) = ev.strip_prefix("key:") {
            let vk: u32 = rest.trim().parse().unwrap_or(0);
            let cur = g.cursor; let t = g.tick;
            g.queue.push_back(MsgEvent { hwnd: focus, msg: 0x0100, wparam: vk as u64, lparam: 1, time: t, pt: cur });
            if vk >= 0x20 && vk < 0x7f {
                g.queue.push_back(MsgEvent { hwnd: focus, msg: 0x0102, wparam: vk as u64, lparam: 1, time: t + 1, pt: cur });
            }
        } else if let Some(rest) = ev.strip_prefix("char:") {
            let c: u64 = rest.trim().parse().unwrap_or(0);
            let cur = g.cursor; let t = g.tick;
            g.queue.push_back(MsgEvent { hwnd: focus, msg: 0x0102, wparam: c, lparam: 1, time: t, pt: cur });
        } else if let Some(rest) = ev.strip_prefix("click:") {
            let mut it = rest.split(',');
            let x: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let y: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            g.cursor = (x, y);
            // find the deepest visible window containing the point
            let mut target = 0u64;
            for h in g.order.clone() {
                if let Some(w) = g.windows.get(&h) {
                    if w.visible && x >= w.client.0 && x < w.client.2 && y >= w.client.1 && y < w.client.3 {
                        target = h;
                        for c in w.children.clone() {
                            if let Some(cw) = g.windows.get(&c) {
                                if cw.visible && x >= cw.client.0 && x < cw.client.2 && y >= cw.client.1 && y < cw.client.3 { target = c; }
                            }
                        }
                    }
                }
            }
            let lparam = ((y as i64 & 0xffff) << 16) | (x as i64 & 0xffff);
            let t = g.tick;
            g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0201, wparam: 1, lparam, time: t, pt: (x, y) });
            g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0202, wparam: 0, lparam, time: t + 1, pt: (x, y) });
            // If the target is a button, send WM_COMMAND to the parent.
            if let Some(w) = g.windows.get(&target) {
                if w.class == "button" {
                    let (id, parent) = (w.id, w.parent);
                    let notify = ((0x0000u64) << 16) | id as u64;
                    g.queue.push_back(MsgEvent { hwnd: parent, msg: 0x0111, wparam: notify, lparam: target as i64, time: t + 2, pt: (x, y) });
                }
            }
        } else if ev == "timer" {
            g.timers.push((focus, 1, 16, now));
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
    if msg.is_null() { return 0; }
    loop {
        if let Some(m) = pump_next(true) {
            unsafe { *msg = m; }
            if m.message == 0x0012 { return 0; }
            return 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        // No pending messages and no quit: stop waiting for headless tests once
        // the queue is drained (matches PeekMessage-only apps and avoids hangs).
        let g = k().lock().unwrap();
        if g.queue.is_empty() && g.input_pos >= g.input_script.len() && !g.quit {
            // Keep blocking only when there is a visible window; otherwise stop.
            if g.order.is_empty() { return 0; }
        }
    }
}
extern "win64" fn u32_peek_message_w(msg: *mut WinMsg, _hwnd: HWND, _min: u32, _max: u32, remove: u32) -> i32 {
    if msg.is_null() { return 0; }
    match pump_next(remove != 0) {
        Some(m) => { unsafe { *msg = m; } 1 }
        None => 0,
    }
}
extern "win64" fn u32_translate_message(_msg: *const WinMsg) -> i32 { 1 }
extern "win64" fn u32_dispatch_message_w(msg: *const WinMsg) -> i64 {
    if msg.is_null() { return 0; }
    let m = unsafe { *msg };
    let proc = k().lock().unwrap().windows.get(&m.hwnd).map(|w| w.proc).unwrap_or(0);
    call_wndproc(proc, m.hwnd, m.message, m.wParam, m.lParam)
}
extern "win64" fn u32_begin_paint(hwnd: HWND, ps: *mut u8) -> HDC {
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    let dc = g.windows.get(&h).and_then(|w| w.dc).unwrap_or(0);
    if !ps.is_null() {
        unsafe {
            *(ps as *mut u64) = dc as u64;
            *((ps as *mut u64).add(1)) = 0;
            *(ps.add(16) as *mut u32) = 0;
        }
    }
    dc as HDC
}
extern "win64" fn u32_end_paint(hwnd: HWND, _ps: *mut u8) -> i32 {
    let mut g = k().lock().unwrap();
    let h = hwnd as u64;
    let _ = h;
    g.composite();
    1
}
extern "win64" fn u32_get_dc(hwnd: HWND) -> HDC {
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
    if let Some(w) = g.windows.get_mut(&(hwnd as u64)) {
        if flags & 0x0002 != 0 { // SWP_NOMOVE
        } else { let dx = x - w.rect.0; let dy = y - w.rect.1; w.rect.0 = x; w.rect.1 = y; w.rect.2 += dx; w.rect.3 += dy; w.client.0 += dx; w.client.1 += dy; w.client.2 += dx; w.client.3 += dy; }
        if flags & 0x0001 == 0 { // !SWP_NOSIZE
            let dw = cx - (w.rect.2 - w.rect.0); let dh = cy - (w.rect.3 - w.rect.1);
            w.rect.2 += dw; w.rect.3 += dh; w.client.2 += dw; w.client.3 += dh;
        }
    }
    g.composite();
    1
}
extern "win64" fn u32_move_window(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32 {
    let r = u32_set_window_pos(hwnd, core::ptr::null_mut(), x, y, w, h, if repaint != 0 { 0 } else { 0x0004 });
    let _ = r; 1
}
extern "win64" fn u32_is_window_visible(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.visible as i32).unwrap_or(0)
}
extern "win64" fn u32_enable_window(_hwnd: HWND, _enable: i32) -> i32 { 1 }
extern "win64" fn u32_invalidate_rect(hwnd: HWND, _rc: *const c_void, _erase: i32) -> i32 {
    let _ = hwnd; 1
}
extern "win64" fn u32_get_desktop_window() -> HWND { 0x100 as HWND }
extern "win64" fn u32_get_foreground_window() -> HWND {
    let g = k().lock().unwrap();
    g.order.last().map(|h| *h as HWND).unwrap_or(core::ptr::null_mut())
}
extern "win64" fn u32_set_focus(hwnd: HWND) -> HWND {
    let mut g = k().lock().unwrap(); let old = g.focus; g.focus = hwnd as u64; old as HWND
}
extern "win64" fn u32_get_focus() -> HWND { k().lock().unwrap().focus as HWND }
extern "win64" fn u32_set_capture(hwnd: HWND) -> HWND { let mut g = k().lock().unwrap(); let old = g.capture; g.capture = hwnd as u64; old as HWND }
extern "win64" fn u32_release_capture() -> i32 { k().lock().unwrap().capture = 0; 1 }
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
extern "win64" fn u32_register_window_message_w(_name: *const u16) -> u32 { 0xC000 }
extern "win64" fn u32_message_box_w(_hwnd: HWND, text: *const u16, cap: *const u16, _typ: u32) -> i32 {
    eprintln!("{}: {}", win64_wstr(cap), win64_wstr(text));
    1
}
extern "win64" fn u32_message_box_a(_hwnd: HWND, text: *const u8, cap: *const u8, _typ: u32) -> i32 {
    eprintln!("{}: {}", win64_cstr(cap), win64_cstr(text));
    1
}
extern "win64" fn u32_message_box_w2(_text: *const u16, _cap: *const u16, _typ: u32) -> i32 { 1 }
extern "win64" fn u32_get_system_metrics(idx: i32) -> i32 {
    match idx { 0 => 1920, 1 => 1080, 4 => 23, 5 => 23, 32 => 1, 33 => 1, _ => 0 }
}
extern "win64" fn u32_system_parameters_info_w(_act: u32, _p: u32, _pv: *mut c_void, _f: u32) -> i32 { 1 }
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
extern "win64" fn u32_dialog_box_param_w(inst: u64, tmpl: *const u16, parent: HWND, proc: u64, param: i64) -> i64 {
    // Minimal modal dialog: call the dialog proc with WM_INITDIALOG and WM_COMMAND IDOK/IDCANCEL.
    let _ = tmpl;
    if proc != 0 {
        let f: extern "win64" fn(u64, u32, u64, i64) -> i64 = unsafe { core::mem::transmute(proc) };
        f(parent as u64, 0x0110 /* WM_INITDIALOG */, 0, param);
        return f(parent as u64, 0x0111 /* WM_COMMAND */, 1 /* IDOK */, 0);
    }
    let _ = inst; 1
}
extern "win64" fn u32_end_dialog(_dlg: HWND, _result: i64) -> i32 { 1 }
extern "win64" fn u32_get_dlg_item(_dlg: HWND, id: i64) -> HWND {
    let g = k().lock().unwrap();
    for w in g.windows.values() { if w.parent != 0 && w.id == (id as u32 & 0xffff) { return w.hwnd as HWND; } }
    core::ptr::null_mut()
}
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
extern "win64" fn u32_open_clipboard(_hwnd: HWND) -> i32 { 1 }
extern "win64" fn u32_empty_clipboard() -> i32 { k().lock().unwrap().clipboard.clear(); 1 }
extern "win64" fn u32_close_clipboard() -> i32 { 1 }
extern "win64" fn u32_get_clipboard_data(_fmt: u32) -> u64 { 0 }
extern "win64" fn u32_set_clipboard_data(_fmt: u32, _mem: u64) -> u64 { 0 }
extern "win64" fn u32_open_clipboard2(_hwnd: HWND) -> i32 { 1 }
extern "win64" fn u32_create_menu() -> u64 { let mut g = k().lock().unwrap(); let h = g.next_menu; g.next_menu += 1; g.menu_items.insert(h, Vec::new()); h }
extern "win64" fn u32_create_popup_menu() -> u64 { u32_create_menu() }
extern "win64" fn u32_append_menu_w(menu: u64, flags: u32, id: u64, item: *const u16) -> i32 {
    let s = win64_wstr(item);
    let mut g = k().lock().unwrap();
    g.menu_items.entry(menu).or_default().push((id as u32, s));
    let _ = flags; 1
}
extern "win64" fn u32_append_menu_a(menu: u64, flags: u32, id: u64, item: *const u8) -> i32 {
    let s = win64_cstr(item);
    let mut g = k().lock().unwrap();
    g.menu_items.entry(menu).or_default().push((id as u32, s));
    let _ = flags; 1
}
extern "win64" fn u32_destroy_menu(_menu: u64) -> i32 { 1 }
extern "win64" fn u32_set_menu(hwnd: HWND, menu: u64) -> i32 { if let Some(w) = k().lock().unwrap().windows.get_mut(&(hwnd as u64)) { w.menu = menu; } 1 }
extern "win64" fn u32_get_menu(hwnd: HWND) -> u64 { k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.menu).unwrap_or(0) }
extern "win64" fn u32_track_popup_menu(_menu: u64, _flags: u32, _x: i32, _y: i32, _hwnd: HWND, _rc: *const c_void) -> i32 { 0 }
extern "win64" fn u32_set_windows_hook_ex_w(_id: i32, _proc: u64, _inst: u64, _thread: u32) -> u64 { 0x6000 }
extern "win64" fn u32_unhook_windows_hook_ex(_hook: u64) -> i32 { 1 }
extern "win64" fn u32_find_window_w(_cls: *const u16, _title: *const u16) -> HWND { core::ptr::null_mut() }
extern "win64" fn u32_find_window_a(_cls: *const u8, _title: *const u8) -> HWND { core::ptr::null_mut() }
extern "win64" fn u32_char_upper_w(p: *mut u16) -> *mut u16 {
    if p.is_null() { return p; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); if c >= 97 && c <= 122 { *p.add(i) = c - 32; } i += 1; } }
    p
}
extern "win64" fn u32_char_lower_w(p: *mut u16) -> *mut u16 {
    if p.is_null() { return p; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); if c >= 65 && c <= 90 { *p.add(i) = c + 32; } i += 1; } }
    p
}
extern "win64" fn u32_translate_accelerator_w(_hwnd: HWND, _accel: u64, _msg: *mut c_void) -> i32 { 0 }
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
extern "win64" fn u32_send_message_timeout_w(_hwnd: HWND, _msg: u32, _w: u64, _l: i64, _flags: u32, _timeout: u32) -> i64 { 0 }
extern "win64" fn u32_is_iconic(hwnd: HWND) -> i32 {
    k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| if w.visible { 0 } else { 1 }).unwrap_or(0)
}
/// MsgWaitForMultipleObjects(dwCount, pHandles, fWaitAll, dwMilliseconds, dwWakeMask):
/// wait on sync handles; if the queue has a message, return WAIT_OBJECT_0 + count.
extern "win64" fn u32_msg_wait_for_multiple_objects(count: u32, handles: *const c_void, wait_all: i32, ms: u32, _wake_mask: u32) -> u32 {
    let deadline = if ms == 0xffff_ffff { None } else { Some(std::time::Instant::now() + std::time::Duration::from_millis(ms as u64)) };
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
        if let Some(d) = deadline { if std::time::Instant::now() >= d { return 0x102; } }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

// ---- GDI32 ----------------------------------------------------------------

extern "win64" fn gdi_create_compatible_dc(_dc: HDC) -> HDC {
    let mut g = k().lock().unwrap();
    let (w, h) = g.dcs.get(&0).map(|_| (SCREEN_W, SCREEN_H)).unwrap_or((SCREEN_W, SCREEN_H));
    let d = g.new_dc(w, h, 0);
    d as HDC
}
extern "win64" fn gdi_create_compatible_bitmap(dc: HDC, w: i32, h: i32) -> u64 {
    let _ = dc;
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{}x{}", w, h) });
    let (w, h) = (w.max(1), h.max(1));
    g.bitmaps.insert(hb, Bitmap { w, h, px: vec![0xffffff; (w * h) as usize], dib: None, top_down: true });
    hb
}
extern "win64" fn gdi_create_solid_brush(color: u32) -> u64 {
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 1, color: colref(color), width: 0, face: String::new() })
}
extern "win64" fn gdi_create_pen(_style: i32, width: i32, color: u32) -> u64 {
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 2, color: colref(color), width: width.max(1), face: String::new() })
}
extern "win64" fn gdi_create_font_w(_h: i32, _w: i32, _e: i32, _o: i32, _weight: i32, _i: u32, _u: u32, _s: u32, _cs: u32, _op: u32, _cp: u32, _q: u32, _p: u32, face: *const u16) -> u64 {
    let f = win64_wstr(face);
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 3, color: 0, width: 0, face: f })
}
fn flush_dc_bitmap(g: &mut K, dcid: u64) {
    let (prev, snap) = match g.dcs.get(&dcid) {
        Some(d) => (d.sel_bitmap, (d.w, d.h, d.px.clone())),
        None => return,
    };
    if prev == 0 { return; }
    let (dw, dh, dpx) = snap;
    if let Some(bm) = g.bitmaps.get_mut(&prev) {
        let w = dw.min(bm.w); let h = dh.min(bm.h);
        for y in 0..h { for x in 0..w {
            let c = dpx[(y * dw + x) as usize];
            bm.px[(y * bm.w + x) as usize] = c;
            if let Some(raw) = bm.dib {
                let ry = if bm.top_down { y } else { bm.h - 1 - y };
                let o = ((ry * bm.w + x) * 4) as usize;
                unsafe {
                    let p = raw as *mut u8;
                    *p.add(o) = (c & 0xff) as u8;
                    *p.add(o + 1) = ((c >> 8) & 0xff) as u8;
                    *p.add(o + 2) = ((c >> 16) & 0xff) as u8;
                    *p.add(o + 3) = 0xff;
                }
            }
        } }
    }
}
extern "win64" fn gdi_select_object(dc: HDC, obj: u64) -> u64 {
    let mut g = k().lock().unwrap();
    let dcid = dc as u64;
    if !g.dcs.contains_key(&dcid) { return 0; }
    let kind = g.gdi.get(&obj).map(|o| o.kind).unwrap_or(0);
    match kind {
        1 => { let d = g.dcs.get_mut(&dcid).unwrap(); let o = d.sel_brush; d.sel_brush = obj; o }
        2 => { let d = g.dcs.get_mut(&dcid).unwrap(); let o = d.sel_pen; d.sel_pen = obj; o }
        3 => { let d = g.dcs.get_mut(&dcid).unwrap(); let o = d.sel_font; d.sel_font = obj; o }
        4 => {
            let prev = g.dcs.get(&dcid).unwrap().sel_bitmap;
            flush_dc_bitmap(&mut g, dcid);
            // For DIB sections, refresh from the caller-writable pixel buffer.
            if let Some(bm) = g.bitmaps.get(&obj) {
                if let Some(raw) = bm.dib {
                    let (w, h, td) = (bm.w, bm.h, bm.top_down);
                    let p = raw as *const u8;
                    let mut px = vec![0u32; (w * h) as usize];
                    for i in 0..(w * h) as usize {
                        unsafe {
                            let b = *p.add(i * 4) as u32; let gg = *p.add(i * 4 + 1) as u32; let r = *p.add(i * 4 + 2) as u32;
                            let x = i as i32 % w;
                            let y = i as i32 / w;
                            let dy = if td { y } else { h - 1 - y };
                            px[(dy * w + x) as usize] = (r << 16) | (gg << 8) | b;
                        }
                    }
                    g.bitmaps.get_mut(&obj).unwrap().px = px;
                }
            }
            let new_px = match g.bitmaps.get(&obj) {
                Some(b) => (b.w, b.h, b.px.clone()),
                None => { let d = g.dcs.get(&dcid).unwrap(); (d.w, d.h, vec![0xffffff; (d.w * d.h) as usize]) }
            };
            let d = g.dcs.get_mut(&dcid).unwrap();
            for y in 0..new_px.1.min(d.h) { for x in 0..new_px.0.min(d.w) {
                d.px[(y * d.w + x) as usize] = new_px.2[(y * new_px.0 + x) as usize];
            } }
            d.sel_bitmap = if kind == 4 { obj } else { 0 };
            prev
        }
        _ => {
            // Selecting a non-bitmap object (or NULL) deselects the bitmap.
            let prev = g.dcs.get(&dcid).unwrap().sel_bitmap;
            flush_dc_bitmap(&mut g, dcid);
            g.dcs.get_mut(&dcid).unwrap().sel_bitmap = 0;
            prev
        }
    }
}
extern "win64" fn gdi_delete_object(obj: u64) -> i32 { k().lock().unwrap().gdi.remove(&obj); 1 }
extern "win64" fn gdi_delete_dc(dc: HDC) -> i32 { k().lock().unwrap().dcs.remove(&(dc as u64)); 1 }
extern "win64" fn gdi_rectangle(dc: HDC, l: i32, t: i32, r: i32, b: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let (brush, pen) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.sel_brush, d.sel_pen), None => return 0 };
    let (bcol, pcol, pw) = (g.gdi.get(&brush).map(|o| o.color).unwrap_or(0xffffff), g.gdi.get(&pen).map(|o| o.color).unwrap_or(0), g.gdi.get(&pen).map(|o| o.width).unwrap_or(1));
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        fill_rect(d, l + 1, t + 1, r, b, bcol);
        rect_outline(d, l, t, r, b, pcol, pw);
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
extern "win64" fn gdi_fill_rect(dc: HDC, rc: *const i32, brush: u64) -> i32 {
    if rc.is_null() { return 0; }
    let (l, t, r, b) = unsafe { (*rc, *rc.add(1), *rc.add(2), *rc.add(3)) };
    let mut g = k().lock().unwrap();
    let col = g.gdi.get(&brush).map(|o| o.color).unwrap_or(0xffffff);
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { fill_rect(d, l, t, r, b, col); }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
extern "win64" fn gdi_text_out_w(dc: HDC, x: i32, y: i32, text: *const u16, len: i32) -> i32 {
    let s = if len >= 0 && !text.is_null() {
        String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, len as usize) })
    } else { win64_wstr(text) };
    let mut g = k().lock().unwrap();
    let (tc, bk, bkm) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.text_color, d.bk_color, d.bk_mode), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        draw_text(d, x, y, &s, tc, if bkm == 2 { Some(bk) } else { None }, 1);
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
extern "win64" fn gdi_set_text_color(dc: HDC, color: u32) -> u32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.text_color; d.text_color = colref(color); o } else { 0 }
}
extern "win64" fn gdi_set_bk_color(dc: HDC, color: u32) -> u32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.bk_color; d.bk_color = colref(color); o } else { 0 }
}
extern "win64" fn gdi_set_bk_mode(dc: HDC, mode: i32) -> i32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.bk_mode; d.bk_mode = mode; o } else { 0 }
}
extern "win64" fn gdi_bit_blt(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, rop: u32) -> i32 {
    let mut g = k().lock().unwrap();
    if rop == 0x00ff_0062 { // WHITENESS
        if let Some(d) = g.dcs.get_mut(&(dst as u64)) { fill_rect(d, x, y, x + w, y + h, 0xffffff); }
        flush_dc_bitmap(&mut g, dst as u64);
        return 1;
    }
    if rop == 0x0000_0042 { // BLACKNESS
        if let Some(d) = g.dcs.get_mut(&(dst as u64)) { fill_rect(d, x, y, x + w, y + h, 0x000000); }
        flush_dc_bitmap(&mut g, dst as u64);
        return 1;
    }
    let src_px = match g.dcs.get(&(src as u64)) { Some(d) => (d.w, d.h, d.px.clone()), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dst as u64)) {
        for yy in 0..h {
            for xx in 0..w {
                let (sxx, syy) = (sx + xx, sy + yy);
                if sxx < 0 || syy < 0 || sxx >= src_px.0 || syy >= src_px.1 { continue; }
                let c = src_px.2[(syy * src_px.0 + sxx) as usize];
                if rop == 0x0066_0046 { // SRCINVERT (XOR)
                    let dx = x + xx; let dy = y + yy;
                    if dx >= 0 && dy >= 0 && dx < d.w && dy < d.h {
                        let old = d.px[(dy * d.w + dx) as usize];
                        d.px[(dy * d.w + dx) as usize] = (old ^ c) & 0x00ff_ffff;
                    }
                } else {
                    plot(d, x + xx, y + yy, c);
                }
            }
        }
    }
    flush_dc_bitmap(&mut g, dst as u64);
    1
}
extern "win64" fn gdi_stretch_blt(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, sw: i32, sh: i32, _rop: u32, _mode: u32) -> i32 {
    let mut g = k().lock().unwrap();
    let sp = match g.dcs.get(&(src as u64)) { Some(d) => (d.w, d.h, d.px.clone()), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dst as u64)) {
        for yy in 0..h {
            for xx in 0..w {
                let sx2 = sx + xx * sw / w.max(1);
                let sy2 = sy + yy * sh / h.max(1);
                if sx2 < 0 || sy2 < 0 || sx2 >= sp.0 || sy2 >= sp.1 { continue; }
                plot(d, x + xx, y + yy, sp.2[(sy2 * sp.0 + sx2) as usize]);
            }
        }
    }
    flush_dc_bitmap(&mut g, dst as u64);
    1
}
extern "win64" fn gdi_get_text_extent_point_32_w(_dc: HDC, text: *const u16, len: i32, size: *mut i32) -> i32 {
    if size.is_null() { return 0; }
    let s = if len >= 0 && !text.is_null() {
        String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, len as usize) })
    } else { win64_wstr(text) };
    if crate::font::font().is_some() {
        let (w, h) = crate::font::measure(&s, 16);
        unsafe { *size = w; *size.add(1) = h; }
    } else {
        unsafe { *size = s.chars().count() as i32 * 8; *size.add(1) = 12; }
    }
    1
}
extern "win64" fn gdi_draw_text_w(dc: HDC, text: *const u16, len: i32, rc: *mut i32, _flags: u32) -> i32 {
    if rc.is_null() { return 0; }
    let (l, t) = unsafe { (*rc, *rc.add(1)) };
    gdi_text_out_w(dc, l + 2, t + 2, text, len)
}
extern "win64" fn gdi_create_dib_section(_dc: HDC, bmih: *const c_void, _usage: u32, bits: *mut *mut c_void, _h: u64, _off: *mut u32) -> u64 {
    if bmih.is_null() { return 0; }
    let p = bmih as *const u8;
    let w = unsafe { *(p.add(4) as *const i32) };
    let h = unsafe { *(p.add(8) as *const i32) }.abs();
    let bpp = unsafe { *(p.add(14) as *const u16) } as i32;
    let (w, h) = (w.max(1), h.max(1));
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{}x{}", w, h) });
    let bi_height = unsafe { *(p.add(8) as *const i32) };
    let top_down = bi_height < 0;
    let bytes = if bpp == 32 { (w * h * 4) as usize } else if bpp == 24 { ((w * 3 + 3) & !3) as usize * h as usize } else { ((w * bpp + 31) / 32 * 4) as usize * h as usize };
    let buf = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(bytes.max(4), 4).unwrap()) };
    let mut px = vec![0u32; (w * h) as usize];
    if bpp == 32 {
        let src = unsafe { core::slice::from_raw_parts(buf as *const u32, (w * h) as usize) };
        for i in 0..(w * h) as usize {
            let c = src[i];
            let rgb = ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff);
            let y = if top_down { i as i32 / w } else { h - 1 - i as i32 / w };
            px[(y * w + i as i32 % w) as usize] = rgb;
        }
    }
    g.bitmaps.insert(hb, Bitmap { w, h, px, dib: Some(buf as usize), top_down });
    if !bits.is_null() { unsafe { *bits = buf as *mut c_void; } }
    hb
}
/// GetDIBits(hdc, hbm, start, lines, bits, bmi, usage): copy bitmap pixels out.
extern "win64" fn gdi_get_dib_bits(_dc: HDC, hbm: u64, start: u32, lines: u32, bits: *mut c_void, bmi: *mut u8, _usage: u32) -> i32 {
    let g = k().lock().unwrap();
    let Some(bm) = g.bitmaps.get(&hbm) else { return 0; };
    let (w, h) = (bm.w, bm.h);
    // If this is a DIB section, copy from the caller-visible pixel buffer.
    if let Some(raw) = bm.dib {
        let (bw, bh) = (bm.w, bm.h);
        if bmi.is_null() || bits.is_null() { return bh; }
        let bi_height = unsafe { *(bmi.add(8) as *const i32) };
        let bi_bpp = unsafe { *(bmi.add(14) as *const u16) } as i32;
        let n = if lines == 0 { bh } else { lines.min(bh as u32) as i32 };
        let top_down = bi_height < 0;
        let out = bits as *mut u8;
        for row in 0..n {
            let y = if top_down { start as i32 + row } else { bh - 1 - (start as i32 + row) };
            if y < 0 || y >= bh { continue; }
            let ry = if bm.top_down { y } else { bh - 1 - y };
            for x in 0..bw {
                let c = unsafe { *(raw as *const u32).add((ry * bw + x) as usize) };
                let (r, gr, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
                if bi_bpp == 32 {
                    let o = ((row * bw + x) * 4) as usize;
                    unsafe { *out.add(o) = b as u8; *out.add(o + 1) = gr as u8; *out.add(o + 2) = r as u8; *out.add(o + 3) = 0xff; }
                } else if bi_bpp == 24 {
                    let stride = ((bw * 3 + 3) & !3) as usize;
                    let o = row as usize * stride + x as usize * 3;
                    unsafe { *out.add(o) = b as u8; *out.add(o + 1) = gr as u8; *out.add(o + 2) = r as u8; }
                }
            }
        }
        return n;
    }
    if bmi.is_null() || bits.is_null() { return h; }
    let bi_height = unsafe { *(bmi.add(8) as *const i32) };
    let bi_bpp = unsafe { *(bmi.add(14) as *const u16) } as i32;
    let n = if lines == 0 { h } else { lines.min(h as u32) as i32 };
    let top_down = bi_height < 0;
    let bits = bits as *mut u8;
    for row in 0..n {
        let y = if top_down { start as i32 + row } else { h - 1 - (start as i32 + row) };
        if y < 0 || y >= h { continue; }
        for x in 0..w {
            let c = bm.px[(y * w + x) as usize];
            let (r, gr, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
            if bi_bpp == 32 {
                let o = ((row * w + x) * 4) as usize;
                unsafe { *bits.add(o) = b as u8; *bits.add(o + 1) = gr as u8; *bits.add(o + 2) = r as u8; *bits.add(o + 3) = 0; }
            } else if bi_bpp == 24 {
                let stride = ((w * 3 + 3) & !3) as usize;
                let o = row as usize * stride + x as usize * 3;
                unsafe { *bits.add(o) = b as u8; *bits.add(o + 1) = gr as u8; *bits.add(o + 2) = r as u8; }
            }
        }
    }
    n
}
extern "win64" fn gdi_rectangle2(_dc: HDC, _l: i32, _t: i32, _r: i32, _b: i32) -> i32 { 1 }
extern "win64" fn gdi_get_stock_object(obj: i32) -> u64 { let mut g = k().lock().unwrap(); g.new_obj(GdiObj { kind: if obj == 0 { 1 } else { 2 }, color: 0xffffff, width: 1, face: String::new() }) }
extern "win64" fn gdi_create_bitmap(w: i32, h: i32, _planes: u32, _bpp: u32, bits: *const c_void) -> u64 {
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{w}x{h}") });
    let (w, h) = (w.max(1), h.max(1));
    let mut px = vec![0u32; (w * h) as usize];
    if !bits.is_null() {
        let src = unsafe { core::slice::from_raw_parts(bits as *const u32, (w * h) as usize) };
        for (i, &c) in src.iter().enumerate() { px[i] = c & 0x00ff_ffff; }
    }
    g.bitmaps.insert(hb, Bitmap { w, h, px, dib: None, top_down: true });
    hb
}
extern "win64" fn gdi_move_to_ex(dc: HDC, x: i32, y: i32) -> u32 { let mut g = k().lock().unwrap(); if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.cursor_x; d.cursor_x = x; d.cursor_y = y; o as u32 } else { 0 } }
extern "win64" fn gdi_line_to(dc: HDC, x: i32, y: i32) -> i32 { let mut g = k().lock().unwrap(); let (cx, cy, pen) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.cursor_x, d.cursor_y, d.sel_pen), None => return 0 }; let col = g.gdi.get(&pen).map(|o| o.color).unwrap_or(0); if let Some(d) = g.dcs.get_mut(&(dc as u64)) { line(d, cx, cy, x, y, col); d.cursor_x = x; d.cursor_y = y; } flush_dc_bitmap(&mut g, dc as u64); 1 }
extern "win64" fn gdi_ellipse(dc: HDC, l: i32, t: i32, r: i32, b: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let (bcol, pen) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.sel_brush, d.sel_pen), None => return 0 };
    let bcol = g.gdi.get(&bcol).map(|o| o.color).unwrap_or(0xffffff);
    let pcol = g.gdi.get(&pen).map(|o| o.color).unwrap_or(0);
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { fill_ellipse(d, l, t, r, b, bcol, pcol); }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
fn fill_ellipse(dc: &mut Dc, l: i32, t: i32, r: i32, b: i32, bcol: u32, pcol: u32) {
    let (cx, cy) = ((l + r) as f64 / 2.0, (t + b) as f64 / 2.0);
    let (rx, ry) = ((r - l).abs() as f64 / 2.0, (b - t).abs() as f64 / 2.0);
    if rx < 1.0 || ry < 1.0 { return; }
    for y in t..b {
        for x in l..r {
            let nx = (x as f64 - cx) / rx; let ny = (y as f64 - cy) / ry;
            let dd = nx * nx + ny * ny;
            if dd <= 1.0 {
                let edge = dd > 0.85;
                plot(dc, x, y, if edge { pcol } else { bcol });
            }
        }
    }
}
extern "win64" fn gdi_polygon(dc: HDC, pts: *const i32, n: i32) -> i32 {
    if pts.is_null() || n < 3 { return 0; }
    let mut g = k().lock().unwrap();
    let pen = g.dcs.get(&(dc as u64)).map(|d| d.sel_pen).unwrap_or(0);
    let col = g.gdi.get(&pen).map(|o| o.color).unwrap_or(0);
    let v: Vec<(i32, i32)> = (0..n as usize).map(|i| unsafe { (*pts.add(i * 2), *pts.add(i * 2 + 1)) }).collect();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        for i in 0..v.len() { let j = (i + 1) % v.len(); line(d, v[i].0, v[i].1, v[j].0, v[j].1, col); }
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
extern "win64" fn gdi_get_dc_org(_dc: HDC, pt: *mut i32) -> i32 { if !pt.is_null() { unsafe { *pt = 0; *pt.add(1) = 0; } } 1 }
extern "win64" fn gdi_set_bk_mode2(dc: HDC, m: i32) -> i32 { gdi_set_bk_mode(dc, m) }
extern "win64" fn gdi_get_sys_color(idx: i32) -> u32 {
    match idx { 0 => 0x000000, 1 => 0x800000, 2 => 0x008000, 3 => 0x808000, 4 => 0x000080, 5 => 0x800080, 6 => 0x008080, 7 => 0xc0c0c0, 8 => 0x808080, 15 => 0xffffff, _ => 0xd4d0c8 }
}

// ---- COMCTL32 / COMDLG32 stubs --------------------------------------------

extern "win64" fn comctl_init_common_controls_ex(_icc: *const c_void) -> i32 { 1 }
/// OPENFILENAMEW (x64): ... lpstrFile@48, nMaxFile@56, lpstrFileTitle@64,
/// nMaxFileTitle@72.  A real file dialog is replaced by the sandbox's first
/// regular file under C:\\Users\\user\\Documents (or a .txt in the cwd).
fn comdlg_fill(ofn: *mut u8, save: bool) -> i32 {
    if ofn.is_null() { return 0; }
    let file_ptr = unsafe { *(ofn.add(48) as *const *mut u16) };
    let max = unsafe { *(ofn.add(56) as *const u32) } as usize;
    if file_ptr.is_null() || max == 0 { return 0; }
    let dir = windulator_desktop::host_path("C:/Users/user/Documents");
    let mut chosen: Option<String> = None;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut names: Vec<String> = rd.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        chosen = names.into_iter().next();
    }
    if chosen.is_none() {
        if let Ok(rd) = std::fs::read_dir(".") {
            let mut names: Vec<String> = rd.flatten().filter(|e| e.path().is_file() && e.path().extension().map(|x| x == "txt").unwrap_or(false)).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            chosen = names.into_iter().next();
        }
    }
    let name = chosen.unwrap_or_else(|| if save { "untitled.txt".into() } else { String::new() });
    if name.is_empty() { return 0; }
    let path = format!("C:\\Users\\user\\Documents\\{name}");
    let w: Vec<u16> = path.encode_utf16().collect();
    let c = w.len().min(max.saturating_sub(1));
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), file_ptr, c); *file_ptr.add(c) = 0; }
    let title_ptr = unsafe { *(ofn.add(64) as *const *mut u16) };
    let title_max = unsafe { *(ofn.add(72) as *const u32) } as usize;
    if !title_ptr.is_null() && title_max > 0 {
        let tw: Vec<u16> = name.encode_utf16().collect();
        let tc = tw.len().min(title_max - 1);
        unsafe { core::ptr::copy_nonoverlapping(tw.as_ptr(), title_ptr, tc); *title_ptr.add(tc) = 0; }
    }
    1
}
extern "win64" fn comdlg_get_open_file_name_w(ofn: *mut u8) -> i32 { comdlg_fill(ofn, false) }
extern "win64" fn comdlg_get_save_file_name_w(ofn: *mut u8) -> i32 { comdlg_fill(ofn, true) }
extern "win64" fn comdlg_commdlg_extended_error(_ofn: *mut u8) -> u32 { 0 }

// ---- exposed symbol table --------------------------------------------------

fn t(entries: Vec<(&'static str, usize)>) -> HashMap<String, u64> {
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}

pub fn user32_table() -> HashMap<String, u64> {
    t(vec![
        ("RegisterClassExW", u32_register_class_w as usize),
        ("RegisterClassExA", u32_register_class_w as usize),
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
        ("SetWindowPos", u32_set_window_pos as usize),
        ("MoveWindow", u32_move_window as usize),
        ("IsWindowVisible", u32_is_window_visible as usize),
        ("EnableWindow", u32_enable_window as usize),
        ("InvalidateRect", u32_invalidate_rect as usize),
        ("GetDesktopWindow", u32_get_desktop_window as usize),
        ("GetForegroundWindow", u32_get_foreground_window as usize),
        ("SetFocus", u32_set_focus as usize),
        ("GetFocus", u32_get_focus as usize),
        ("SetCapture", u32_set_capture as usize),
        ("ReleaseCapture", u32_release_capture as usize),
        ("SetTimer", u32_set_timer as usize),
        ("KillTimer", u32_kill_timer as usize),
        ("RegisterWindowMessageW", u32_register_window_message_w as usize),
        ("MessageBoxW", u32_message_box_w as usize),
        ("MessageBoxA", u32_message_box_a as usize),
        ("GetSystemMetrics", u32_get_system_metrics as usize),
        ("SystemParametersInfoW", u32_system_parameters_info_w as usize),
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
        ("DialogBoxParamW", u32_dialog_box_param_w as usize),
        ("EndDialog", u32_end_dialog as usize),
        ("GetDlgItem", u32_get_dlg_item as usize),
        ("SetDlgItemTextW", u32_set_dlg_item_text_w as usize),
        ("GetDlgItemTextW", u32_get_dlg_item_text_w as usize),
        ("OpenClipboard", u32_open_clipboard as usize),
        ("EmptyClipboard", u32_empty_clipboard as usize),
        ("CloseClipboard", u32_close_clipboard as usize),
        ("GetClipboardData", u32_get_clipboard_data as usize),
        ("SetClipboardData", u32_set_clipboard_data as usize),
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
        ("FindWindowA", u32_find_window_a as usize),
        ("EnumWindows", u32_enum_windows as usize),
        ("ShowCursor", u32_show_cursor as usize),
        ("SetCursor", u32_set_cursor as usize),
        ("LoadImageW", u32_load_image_w as usize),
        ("DrawTextW", u32_draw_text_w as usize),
        ("PostThreadMessageW", u32_post_thread_message as usize),
        ("CharUpperW", u32_char_upper_w as usize),
        ("CharLowerW", u32_char_lower_w as usize),
        ("TranslateAcceleratorW", u32_translate_accelerator_w as usize),
        ("TranslateAcceleratorA", u32_translate_accelerator_w as usize),
        ("SendMessageTimeoutW", u32_send_message_timeout_w as usize),
        // GDI functions that mingw's user32 import library also exports.
        ("FillRect", gdi_fill_rect as usize),
        ("FrameRect", gdi_fill_rect as usize),
        ("GetDIBits", gdi_get_dib_bits as usize),
        ("SetDIBits", gdi_get_dib_bits as usize),
        ("GetWindowDC", u32_get_dc as usize),
        ("IsIconic", u32_is_iconic as usize),
        ("MsgWaitForMultipleObjects", u32_msg_wait_for_multiple_objects as usize),
    ])
}

pub fn user32_extra_aliases() -> Vec<(&'static str, usize)> {
    vec![]
}

pub fn gdi32_table() -> HashMap<String, u64> {
    t(vec![
        ("CreateCompatibleDC", gdi_create_compatible_dc as usize),
        ("CreateCompatibleBitmap", gdi_create_compatible_bitmap as usize),
        ("CreateSolidBrush", gdi_create_solid_brush as usize),
        ("CreatePen", gdi_create_pen as usize),
        ("CreateFontW", gdi_create_font_w as usize),
        ("SelectObject", gdi_select_object as usize),
        ("DeleteObject", gdi_delete_object as usize),
        ("DeleteDC", gdi_delete_dc as usize),
        ("Rectangle", gdi_rectangle as usize),
        ("FillRect", gdi_fill_rect as usize),
        ("Ellipse", gdi_ellipse as usize),
        ("Polygon", gdi_polygon as usize),
        ("TextOutW", gdi_text_out_w as usize),
        ("SetTextColor", gdi_set_text_color as usize),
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
        ("GetDIBits", gdi_get_dib_bits as usize),
        ("SetDIBits", gdi_get_dib_bits as usize),
    ])
}

pub fn comctl32_table() -> HashMap<String, u64> {
    t(vec![("InitCommonControlsEx", comctl_init_common_controls_ex as usize)])
}
pub fn comdlg32_table() -> HashMap<String, u64> {
    t(vec![
        ("GetOpenFileNameW", comdlg_get_open_file_name_w as usize),
        ("GetSaveFileNameW", comdlg_get_save_file_name_w as usize),
        ("CommDlgExtendedError", comdlg_commdlg_extended_error as usize),
    ])
}
