//! P3.3 Theming (uxtheme.dll), DWM (dwmapi.dll) and TaskDialog (comctl32).
//!
//! UxTheme paints themed control backgrounds/text into the target HDC (real
//! pixels, not no-ops), keeps a real theme-handle table, and reports
//! IsThemeActive/IsAppThemed true.  DWM stores per-window attributes (dark
//! title bar, corner preference, caption/border color, backdrop, cloaked,
//! extended frame) and the software compositor honours them for top-level
//! windows (dark/colored title bar, rounded corners).  TaskDialog and
//! TaskDialogIndirect show a real modal window in the composited frame with
//! instruction/content text, push buttons, verification checkbox and
//! scripted click/key dismissal returning the chosen button id.

use super::*;
use std::sync::Mutex;

// ---- DWM ------------------------------------------------------------------------
#[derive(Clone, Default)]
pub(crate) struct DwmState { pub dark: bool, pub corner: u32, pub border_color: u32, pub caption_color: u32, pub backdrop: u32, pub cloaked: bool, pub extended_frame: bool }
static DWM: std::sync::OnceLock<Mutex<HashMap<u64, DwmState>>> = std::sync::OnceLock::new();
fn dwm_map() -> &'static Mutex<HashMap<u64, DwmState>> { DWM.get_or_init(|| Mutex::new(HashMap::new())) }
static DWM_COMPOSITION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

const DWMWA_CLOAKED: u32 = 14;
const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
const DWMWA_USE_IMMERSIVE_DARK_MODE_OLD: u32 = 19;
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWA_CAPTION_COLOR: u32 = 35;
const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;

extern "win64" fn dwm_set_window_attribute(hwnd: HWND, attr: u32, pv: *const c_void, cb: u32) -> i32 {
    if pv.is_null() { return 0x8007_0057u32 as i32; }
    {
        let mut m = dwm_map().lock().unwrap();
        let st = m.entry(hwnd as u64).or_default();
        match attr {
            DWMWA_USE_IMMERSIVE_DARK_MODE | DWMWA_USE_IMMERSIVE_DARK_MODE_OLD => st.dark = unsafe { *(pv as *const u32) } != 0,
            DWMWA_WINDOW_CORNER_PREFERENCE => st.corner = unsafe { *(pv as *const u32) },
            DWMWA_BORDER_COLOR => st.border_color = unsafe { *(pv as *const u32) },
            DWMWA_CAPTION_COLOR => st.caption_color = unsafe { *(pv as *const u32) },
            DWMWA_SYSTEMBACKDROP_TYPE => st.backdrop = unsafe { *(pv as *const u32) },
            _ => { let _ = cb; return 0x8007_0057u32 as i32; }
        }
    }
    k().lock().unwrap().composite();
    0
}
extern "win64" fn dwm_get_window_attribute(hwnd: HWND, attr: u32, pv: *mut c_void, cb: u32) -> i32 {
    if pv.is_null() { return 0x8007_0057u32 as i32; }
    let st = dwm_map().lock().unwrap().get(&(hwnd as u64)).cloned().unwrap_or_default();
    match attr {
        DWMWA_USE_IMMERSIVE_DARK_MODE | DWMWA_USE_IMMERSIVE_DARK_MODE_OLD => unsafe { *(pv as *mut u32) = st.dark as u32; }
        DWMWA_WINDOW_CORNER_PREFERENCE => unsafe { *(pv as *mut u32) = st.corner; }
        DWMWA_BORDER_COLOR => unsafe { *(pv as *mut u32) = st.border_color; }
        DWMWA_CAPTION_COLOR => unsafe { *(pv as *mut u32) = st.caption_color; }
        DWMWA_SYSTEMBACKDROP_TYPE => unsafe { *(pv as *mut u32) = st.backdrop; }
        DWMWA_CLOAKED => unsafe { *(pv as *mut u32) = st.cloaked as u32; }
        DWMWA_EXTENDED_FRAME_BOUNDS => {
            if (cb as usize) < 16 { return 0x8007_0057u32 as i32; }
            let r = k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.rect).unwrap_or((0, 0, 0, 0));
            unsafe { for (i, v) in [r.0, r.1, r.2, r.3].iter().enumerate() { *(pv as *mut i32).add(i) = *v; } }
        }
        _ => return 0x8007_0057u32 as i32,
    }
    0
}
extern "win64" fn dwm_extend_frame_into_client_area(hwnd: HWND, margins: *const i32) -> i32 {
    let ext = if margins.is_null() { false } else { unsafe { *margins.add(2) != 0 || *margins.add(3) != 0 } };
    dwm_map().lock().unwrap().entry(hwnd as u64).or_default().extended_frame = ext;
    0
}
extern "win64" fn dwm_enable_blur_behind_window(hwnd: HWND, data: *const u8) -> i32 {
    if !data.is_null() {
        // DWM_BLURBEHIND { dwFlags, fEnable, hRgnBlur, fTransitionOnMaximized }
        let flags = unsafe { *(data as *const u32) };
        let enable = unsafe { *((data as *const u32).add(1)) };
        let mut m = dwm_map().lock().unwrap();
        let st = m.entry(hwnd as u64).or_default();
        if flags & 1 != 0 && enable != 0 { st.backdrop = 1; } else if flags & 1 != 0 { st.backdrop = 0; }
    }
    k().lock().unwrap().composite();
    0
}
extern "win64" fn dwm_is_composition_enabled(enabled: *mut i32) -> i32 {
    if !enabled.is_null() { unsafe { *enabled = DWM_COMPOSITION.load(std::sync::atomic::Ordering::SeqCst) as i32; } }
    0
}
extern "win64" fn dwm_enable_composition(enable: u32) -> i32 { DWM_COMPOSITION.store(enable != 0, std::sync::atomic::Ordering::SeqCst); 0 }
extern "win64" fn dwm_flush() -> i32 { 0 }
extern "win64" fn dwm_noop2(_a: *mut u32, _b: *mut u32) -> i32 { 0 }
extern "win64" fn dwm_noop3(_a: u64, _b: u64, _c: u32) -> i32 { 0 }
extern "win64" fn dwm_noop5(_a: u64, _b: u32, _c: u64, _d: i64, _e: *mut u64) -> i32 { 0 }
extern "win64" fn ux_sysfont(_theme: u64, _prop: i32, font: *mut u8) -> i32 { if !font.is_null() { unsafe { core::ptr::write_bytes(font, 0, 92); *(font as *mut i32) = -12; } } 0 }
extern "win64" fn dwm_noop() -> i32 { 0 }
extern "win64" fn dwm_noop_u32(_a: u32) -> i32 { 0 }
extern "win64" fn dwm_noop_hwnd(_h: HWND, _a: u32) -> i32 { 0 }

// ---- compositor hook -------------------------------------------------------------
/// Paint a top-level window's frame according to DWM attributes: dark or
/// caption-colored title bar, border color, and rounded-corner bevel (DWMWCP
/// ROUND=2 / ROUNDSMALL=3).  Returns true when DWM styling was applied (the
/// caller then skips its classic frame).
pub(crate) fn paint_window_chrome(frame: &mut Vec<u32>, hwnd: u64, rect: RECT, title: &str) -> bool {
    let st = match dwm_map().lock().unwrap().get(&hwnd) { Some(s) => s.clone(), None => return false };
    let (x0, y0, x1, y1) = rect;
    if x1 <= x0 || y1 <= y0 { return false; }
    let mut dc = Dc { w: SCREEN_W, h: SCREEN_H, px: core::mem::take(frame),
        sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0x000000, bk_color: 0x00ffffff,
        bk_mode: 1, window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() };
    let bar_h = 24;
    let caption = if st.caption_color != 0 { st.caption_color & 0x00ff_ffff } else if st.dark { 0x00202020 } else { 0x00309ce6 };
    let fg = if st.dark { 0x00ffffff } else { 0x00000000 };
    let border = if st.border_color != 0 { st.border_color & 0x00ff_ffff } else if st.dark { 0x00404040 } else { 0x00c0c0c0 };
    fill_rect(&mut dc, x0, y0, x1, y0 + bar_h, caption);
    if !title.is_empty() { draw_text(&mut dc, x0 + 8, y0 + 5, title, fg, None, 1); }
    rect_outline(&mut dc, x0, y0, x1 - 1, y1 - 1, border, 1);
    if st.corner == 2 || st.corner == 3 {
        let n = if st.corner == 2 { 8 } else { 4 };
        for d in 0..n {
            for i in 0..(n - d) {
                if x0 + i < SCREEN_W && y0 + d < SCREEN_H { dc.px[((y0 + d) * SCREEN_W + x0 + i) as usize] = 0; }
                if x1 - 1 - i >= 0 && y0 + d < SCREEN_H { dc.px[((y0 + d) * SCREEN_W + x1 - 1 - i) as usize] = 0; }
                if y1 - 1 - d >= 0 { dc.px[((y1 - 1 - d) * SCREEN_W + x0 + i) as usize] = 0; if x1 - 1 - i >= 0 { dc.px[((y1 - 1 - d) * SCREEN_W + x1 - 1 - i) as usize] = 0; } }
            }
        }
    }
    *frame = dc.px;
    true
}

/// P4: DWM backdrop tint for a window.  DWMWA_SYSTEMBACKDROP_TYPE:
/// 2 = Mica (0xF3F3F3), 3/4 = Acrylic/Tabbed (0xE6E6E6); DwmEnableBlurBehindWindow
/// (backdrop=1) uses 0xE0E0E0.  Returns None when no backdrop is set.
/// In the compositor, pixels equal to the window's default background (white)
/// show the backdrop tint, simulating Mica/acrylic transparency.
pub(crate) fn window_backdrop_tint(hwnd: u64) -> Option<u32> {
    let st = dwm_map().lock().unwrap().get(&hwnd).cloned()?;
    match st.backdrop {
        2 => Some(0x00f3f3f3),
        3 | 4 => Some(0x00e6e6e6),
        1 => Some(0x00e0e0e0),
        _ => None,
    }
}
pub(crate) fn dwm_title_color(hwnd: u64) -> Option<(bool, u32)> {
    dwm_map().lock().unwrap().get(&hwnd).map(|s| (s.dark, if s.caption_color != 0 { s.caption_color & 0x00ff_ffff } else if s.dark { 0x00202020 } else { 0x00309ce6 }))
}

// ---- UxTheme --------------------------------------------------------------------
#[derive(Clone)]
pub(crate) struct ThemeHandle { pub class: String, pub hwnd: u64 }
static THEMES: std::sync::OnceLock<Mutex<HashMap<u64, ThemeHandle>>> = std::sync::OnceLock::new();
fn themes() -> &'static Mutex<HashMap<u64, ThemeHandle>> { THEMES.get_or_init(|| Mutex::new(HashMap::new())) }
static NEXT_THEME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x7000_0000);
static THEME_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static WINDOW_THEME_DISABLED: std::sync::OnceLock<Mutex<HashMap<u64, bool>>> = std::sync::OnceLock::new();
fn wt_disabled() -> &'static Mutex<HashMap<u64, bool>> { WINDOW_THEME_DISABLED.get_or_init(|| Mutex::new(HashMap::new())) }

extern "win64" fn ux_is_app_themed() -> i32 { THEME_ACTIVE.load(std::sync::atomic::Ordering::SeqCst) as i32 }
extern "win64" fn ux_is_theme_active() -> i32 { THEME_ACTIVE.load(std::sync::atomic::Ordering::SeqCst) as i32 }
extern "win64" fn ux_is_theme_service_active() -> i32 { 1 }
extern "win64" fn ux_is_dark_mode_allowed_for_app() -> i32 { 1 }
extern "win64" fn ux_open_theme_data(hwnd: HWND, class: *const u16) -> u64 {
    let cls = unsafe { win64_wstr(class) };
    if cls.is_empty() { return 0; }
    let id = NEXT_THEME.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    themes().lock().unwrap().insert(id, ThemeHandle { class: cls, hwnd: hwnd as u64 });
    id
}
extern "win64" fn ux_open_theme_data_for_dpi(hwnd: HWND, class: *const u16, _dpi: u32) -> u64 { ux_open_theme_data(hwnd, class) }
extern "win64" fn ux_close_theme_data(h: u64) -> i32 { themes().lock().unwrap().remove(&h); 1 }

fn theme_class(theme: u64) -> String { themes().lock().unwrap().get(&theme).map(|t| t.class.to_ascii_lowercase()).unwrap_or_default() }

/// DrawThemeBackground(theme, hdc, part, state, rect*, clip*): paints a
/// modern Win10/11-style control background into the DC.
extern "win64" fn ux_draw_theme_background(theme: u64, hdc: HDC, part: i32, state: i32, rc: *const i32, _clip: *const i32) -> i32 {
    if hdc.is_null() || rc.is_null() { return 0x8007_0057u32 as i32; }
    let r = unsafe { core::slice::from_raw_parts(rc, 4) };
    let (l, t, r2, b) = (r[0], r[1], r[2], r[3]);
    if r2 <= l || b <= t { return 0; }
    let c = theme_class(theme);
    let mut g = k().lock().unwrap();
    let Some(dc) = g.dcs.get_mut(&(hdc as u64)) else { return 0x8000_4001u32 as i32; };
    let is_btn = c.contains("button");
    let is_edit = part == 62 || c.contains("edit");
    let is_cb = c.contains("combobox");
    let is_prog = c.contains("progress");
    let is_tab = c.contains("tab");
    let is_sb = c.contains("scrollbar");
    let is_hdr = c.contains("header") || c.contains("listview");
    if is_btn || is_cb {
        let fill = match state { 1 => 0x003399ff, 2 => 0x00dbeafc, 3 => 0x00cce8ff, 4 => 0x00a6c8e8, _ => 0x00f5f5f5 };
        fill_rect(dc, l, t, r2, b, fill);
        rect_outline(dc, l, t, r2 - 1, b - 1, if state == 1 { 0x00205a99 } else { 0x00adadad }, 1);
    } else if is_edit {
        fill_rect(dc, l, t, r2, b, 0x00ffffff);
        rect_outline(dc, l, t, r2 - 1, b - 1, 0x007a7a7a, 1);
    } else if is_prog {
        fill_rect(dc, l, t, r2, b, 0x00e6e6e6);
        rect_outline(dc, l, t, r2 - 1, b - 1, 0x00bcbcbc, 1);
        let mid = (t + b) / 2;
        fill_rect(dc, l + 1, t + 1, r2 - 1, mid, 0x0006b025);
        fill_rect(dc, l + 1, mid, r2 - 1, b - 1, 0x0000a020);
    } else if is_tab {
        fill_rect(dc, l, t, r2, b, if state == 1 { 0x00ffffff } else { 0x00f0f0f0 });
        rect_outline(dc, l, t, r2 - 1, b - 1, 0x00adadad, 1);
    } else if is_sb {
        fill_rect(dc, l, t, r2, b, if state == 1 { 0x00c0c0c0 } else { 0x00e0e0e0 });
    } else if is_hdr {
        fill_rect(dc, l, t, r2, b, 0x00f8f8f8);
        rect_outline(dc, l, t, r2 - 1, b - 1, 0x00d0d0d0, 1);
    } else {
        fill_rect(dc, l, t, r2, b, 0x00f0f0f0);
        rect_outline(dc, l, t, r2 - 1, b - 1, 0x00adadad, 1);
    }
    super::gdi::flush_dc_bitmap(&mut g, hdc as u64);
    0
}
extern "win64" fn ux_draw_theme_parent_background(_theme: u64, hdc: HDC, rc: *const i32) -> i32 {
    if hdc.is_null() || rc.is_null() { return 0x8007_0057u32 as i32; }
    let r = unsafe { core::slice::from_raw_parts(rc, 4) };
    let mut g = k().lock().unwrap();
    if let Some(dc) = g.dcs.get_mut(&(hdc as u64)) { fill_rect(dc, r[0], r[1], r[2], r[3], 0x00f0f0f0); }
    0
}
extern "win64" fn ux_draw_theme_text(_theme: u64, hdc: HDC, _part: i32, _state: i32, text: *const u16, _len: i32, _flags: u32, rc: *const i32, _extra: *mut c_void) -> i32 {
    if hdc.is_null() || text.is_null() || rc.is_null() { return 0x8007_0057u32 as i32; }
    let s = unsafe { win64_wstr(text) };
    let r = unsafe { core::slice::from_raw_parts(rc, 4) };
    let mut g = k().lock().unwrap();
    if let Some(dc) = g.dcs.get_mut(&(hdc as u64)) {
        let (tw, _) = crate::font::measure(&s, 16);
        let x = r[0] + (r[2] - r[0] - tw) / 2; let y = r[1] + (r[3] - r[1] - 16) / 2;
        draw_text(dc, x.max(r[0] + 2), y.max(r[1] + 1), &s, 0x000000, None, 1);
    }
    0
}
extern "win64" fn ux_draw_theme_edge(theme: u64, hdc: HDC, part: i32, state: i32, rc: *const i32, _edges: u32, _flags: u32, _content: *mut i32) -> i32 {
    ux_draw_theme_background(theme, hdc, part, state, rc, core::ptr::null())
}
extern "win64" fn ux_get_theme_color(_theme: u64, _part: i32, state: i32, prop: i32, color: *mut u32) -> i32 {
    if color.is_null() { return 0x8007_0057u32 as i32; }
    let c = match prop {
        0x0000_0E01 => 0x00000000,                                        // TMT_TEXTCOLOR
        0x0000_0E02 => if state == 1 { 0x003399ff } else { 0x00f5f5f5 }, // TMT_FILLCOLOR
        0x0000_0E03 | 0x0000_0E04 => 0x00adadad,                        // TMT_BORDERCOLOR
        0x0000_0E12 => 0x00ffffff,                                       // TMT_EDGEHIGHLIGHTCOLOR
        _ => 0x00f0f0f0,
    };
    unsafe { *color = c; }
    0
}
extern "win64" fn ux_get_theme_sys_color(_theme: u64, prop: i32) -> u32 {
    match prop { 0x0000_0E01 => 0x00000000, 0x0000_0E02 => 0x00f0f0f0, _ => 0x00ffffff }
}
extern "win64" fn ux_get_theme_font(_theme: u64, _hdc: HDC, _part: i32, _state: i32, _prop: i32, font: *mut u8) -> i32 {
    if !font.is_null() { unsafe { core::ptr::write_bytes(font, 0, 92); *(font as *mut i32) = -12; } }
    0
}
extern "win64" fn ux_get_theme_part_size(_theme: u64, _hdc: HDC, _part: i32, _state: i32, rc: *const i32, _tsize: i32, size: *mut i32) -> i32 {
    if size.is_null() { return 0x8007_0057u32 as i32; }
    let (sw, sh) = if rc.is_null() { (0, 32) } else { let r = unsafe { core::slice::from_raw_parts(rc, 4) }; (r[2] - r[0], if r[3] > r[1] { r[3] - r[1] } else { 32 }) };
    unsafe { *size = sw; *size.add(1) = sh; *size.add(2) = sw; *size.add(3) = sh; }
    0
}
extern "win64" fn ux_set_window_theme(hwnd: HWND, app: *const u16, idlist: *const u16) -> i32 {
    let disable = !app.is_null() && unsafe { win64_wstr(app) } == "Explorer" && idlist.is_null();
    wt_disabled().lock().unwrap().insert(hwnd as u64, disable);
    0
}
extern "win64" fn ux_begin_buffered_paint(hdc: HDC, rc: *const i32, _bp: *const c_void, _paint: *const c_void, pb: *mut *mut c_void) -> i32 {
    if pb.is_null() { return 0x8007_0057u32 as i32; }
    let (w, h) = if rc.is_null() { (64, 64) } else { let r = unsafe { core::slice::from_raw_parts(rc, 4) }; ((r[2] - r[0]).max(1), (r[3] - r[1]).max(1)) };
    let d = k().lock().unwrap().new_dc(w, h, 0);
    let state = Box::into_raw(Box::new((d as u64, hdc as u64))) as *mut c_void;
    unsafe { *pb = state; }
    0
}
extern "win64" fn ux_end_buffered_paint(pb: *mut c_void, _update: i32) -> i32 {
    if pb.is_null() { return 0; }
    let (src, dst) = unsafe { *Box::from_raw(pb as *mut (u64, u64)) };
    let mut g = k().lock().unwrap();
    let (w, h) = match g.dcs.get(&src) { Some(d) => (d.w, d.h), None => return 0 };
    let px = g.dcs.get(&src).map(|d| d.px.clone()).unwrap_or_default();
    if let Some(dd) = g.dcs.get_mut(&dst) {
        for y in 0..h.min(dd.h) { for x in 0..w.min(dd.w) { dd.px[(y * dd.w + x) as usize] = px[(y * w + x) as usize]; } }
    }
    0
}
extern "win64" fn ux_buffered_paint_init() -> i32 { 0 }
extern "win64" fn ux_buffered_paint_uninit() -> i32 { 0 }
extern "win64" fn ux_get_buffered_paint(hdc: HDC) -> *mut c_void { hdc }

// ---- TaskDialog ------------------------------------------------------------------
#[derive(Clone)]
pub(crate) struct TaskDialogState {
    pub owner: u64, pub x: i32, pub y: i32, pub w: i32, pub h: i32,
    pub title: String, pub main: String, pub content: String,
    pub buttons: Vec<(i32, String)>, pub verify: String, pub verified: bool,
}
#[derive(Clone, Default)]
pub(crate) struct TaskCfg { pub flags: u32, pub main: String, pub content: String, pub title: String, pub verify: String, pub buttons: Vec<(i32, String)>, pub default_id: i32, pub verify_checked: bool }

fn read_td_config(cfg: *const u8) -> TaskCfg {
    // TASKDIALOGCONFIG is packed (pshpack1): cbSize@0, hwndParent@4,
    // hInstance@12, dwFlags@20, dwCommonButtons@24, pszWindowTitle@28,
    // pszMainIcon@36, pszMainInstruction@44, pszContent@52, cButtons@60,
    // pButtons@64, nDefaultButton@72, pszVerificationText@92.
    // TASKDIALOG_BUTTON is 12 bytes: nButtonID@0, pszButtonText@4.
    let mut c = TaskCfg::default();
    if cfg.is_null() { return c; }
    unsafe {
        let u32at = |o: usize| -> u32 { *(cfg.add(o) as *const u32) };
        let ptrat = |o: usize| -> *const u16 { *(cfg.add(o) as *const *const u16) };
        c.flags = u32at(20);
        let safe = |p: *const u16| -> String {
            if p.is_null() || (p as usize) < 0x10000 { return String::new(); }
            win64_wstr(p)
        };
        c.title = safe(ptrat(28));
        c.main = safe(ptrat(44));
        c.content = safe(ptrat(52));
        c.verify = safe(ptrat(92));
        c.default_id = *(cfg.add(72) as *const i32);
        let n = (u32at(60) as usize).min(16);
        let pb = *(cfg.add(64) as *const *const u8);
        if !pb.is_null() && (pb as usize) > 0x10000 {
            for i in 0..n {
                let b = pb.add(i * 12);
                let id = *(b as *const i32);
                let pt = *(b.add(4) as *const *const u16);
                c.buttons.push((id, safe(pt)));
            }
        }
    }
    c
}
fn td_add_common(c: &mut TaskCfg) {
    let f = c.flags;
    if f & 0x0001 != 0 { c.buttons.push((1, "OK".into())); }
    if f & 0x0002 != 0 { c.buttons.push((2, "Cancel".into())); }
    if f & 0x0004 != 0 { c.buttons.push((4, "Retry".into())); }
    if f & 0x0008 != 0 { c.buttons.push((8, "Yes".into())); }
    if f & 0x0010 != 0 { c.buttons.push((16, "No".into())); }
    if f & 0x0020 != 0 { c.buttons.push((128, "Close".into())); }
    if c.buttons.is_empty() { c.buttons.push((1, "OK".into())); }
}
fn taskdialog_run(owner: u64, cfg: TaskCfg, x: i32, y: i32) -> (i32, bool) {
    let w = 380i32; let h = 190 + (if cfg.content.is_empty() { 0 } else { 20 }) + (if cfg.verify.is_empty() { 0 } else { 20 });
    let (x, y) = if x != 0 || y != 0 { (x, y) } else { ((SCREEN_W - w) / 2, (SCREEN_H - h) / 2) };
    let (x, y) = (x.max(0), y.max(0));
    let state = TaskDialogState { owner, x, y, w, h, title: cfg.title.clone(), main: cfg.main.clone(), content: cfg.content.clone(), buttons: cfg.buttons.clone(), verify: cfg.verify.clone(), verified: cfg.verify_checked };
    {
        let mut g = k().lock().unwrap();
        g.taskdlg = Some(state.clone());
        g.composite();
    }
    let nbtn = cfg.buttons.len() as i32;
    let bw = 80; let bh = 24; let gap = 8;
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[td] x={x} y={y} w={w} h={h} verify={:?} nbtn={} buttons={:?}", cfg.verify, nbtn, cfg.buttons); }
    let total = nbtn * bw + (nbtn - 1).max(0) * gap;
    let bx0 = x + w - total - 16; let by = y + h - bh - 12;
    let mut result = if cfg.default_id != 0 { cfg.default_id } else { cfg.buttons.first().map(|b| b.0).unwrap_or(1) };
    let mut verified = cfg.verify_checked;
    loop {
        let ev = { let mut g = k().lock().unwrap(); if g.quit { g.taskdlg = None; return (result, verified); } if g.input_pos >= g.input_script.len() { g.taskdlg = None; g.composite(); return (result, verified); } let e = g.input_script[g.input_pos].clone(); g.input_pos += 1; if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[td] ev={:?} pos={} len={}", e, g.input_pos, g.input_script.len()); } e };
        if let Some(rest) = ev.strip_prefix("click:") {
            let mut it = rest.split(',');
            let cx: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let cy: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            for (i, (id, _)) in cfg.buttons.iter().enumerate() {
                let bx = bx0 + i as i32 * (bw + gap);
                if cx >= bx && cx < bx + bw && cy >= by && cy < by + bh { result = *id; }
            }
            if !cfg.verify.is_empty() { let vx = x + 16; let vy = y + h - bh - 16; if cx >= vx && cx < vx + 24 && cy >= vy - 4 && cy < vy + 20 { verified = !verified; } }
            // A second click selects the button (modal loop waits for key/esc
            // or script end, matching real dialogs that stay open until closed);
            // Enter/Escape or script exhaustion closes.
        } else if let Some(rest) = ev.strip_prefix("key:") {
            let vk: u32 = rest.trim().parse().unwrap_or(0);
            if vk == 0x0d { break; }
            if vk == 0x1b { result = 2; break; }
        }
    }
    { let mut g = k().lock().unwrap(); g.taskdlg = None; g.composite(); }
    (result, verified)
}
extern "win64" fn comctl_task_dialog(hwnd: HWND, _inst: u64, title: *const u16, _main_icon: u64, page: *const u16, buttons: u32, defbtn: i32, out: *mut i32) -> i32 {
    let mut c = TaskCfg::default();
    c.title = if title.is_null() { String::new() } else { unsafe { win64_wstr(title) } };
    c.content = if page.is_null() { String::new() } else { unsafe { win64_wstr(page) } };
    c.flags = buttons; td_add_common(&mut c);
    c.default_id = defbtn;
    if c.buttons.is_empty() { c.buttons.push((1, "OK".into())); }
    let (r, _) = taskdialog_run(hwnd as u64, c, 0, 0);
    if !out.is_null() { unsafe { *out = r; } }
    0
}
extern "win64" fn comctl_task_dialog_indirect(cfg: *const u8, pbtn: *mut i32, _prb: *mut i32, pverify: *mut i32) -> i32 {
    let mut c = read_td_config(cfg);
    if c.buttons.is_empty() { c.flags |= 0x0001; }
    td_add_common(&mut c);
    let (r, v) = taskdialog_run(0, c, 0, 0);
    if !pbtn.is_null() { unsafe { *pbtn = r; } }
    if !pverify.is_null() { unsafe { *pverify = v as i32; } }
    0
}

// ---- P4: DWM thumbnails (DwmRegisterThumbnail / DwmUpdateThumbnailProperties) ----
#[derive(Clone)]
pub(crate) struct Thumb {
    pub dest: u64, pub src: u64,
    pub dest_rect: (i32, i32, i32, i32),
    pub src_rect: Option<(i32, i32, i32, i32)>,
    pub opacity: u8,
    pub visible: bool,
    pub client_only: bool,
}
static THUMBS: std::sync::OnceLock<Mutex<HashMap<u64, Thumb>>> = std::sync::OnceLock::new();
fn thumbs() -> &'static Mutex<HashMap<u64, Thumb>> { THUMBS.get_or_init(|| Mutex::new(HashMap::new())) }
static NEXT_THUMB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x7001);

/// DWM_THUMBNAIL_PROPERTIES { dwFlags, rcDestination, rcSource, opacity, fVisible,
/// fSourceClientAreaOnly } (48 bytes with alignment padding).
fn read_thumb_props(props: *const u8, t: &mut Thumb) {
    if props.is_null() { return; }
    let flags = unsafe { *(props as *const u32) };
    if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() {
        let b = unsafe { core::slice::from_raw_parts(props, 48) };
        eprintln!("[dwm] thumb props flags={:#x} bytes={:02x?}", flags, b);
    }
    let rc = |off: usize| -> (i32, i32, i32, i32) {
        unsafe { (*(props.add(off) as *const i32), *(props.add(off + 4) as *const i32), *(props.add(off + 8) as *const i32), *(props.add(off + 12) as *const i32)) }
    };
    if flags & 0x1 != 0 { t.dest_rect = rc(4); }
    if flags & 0x2 != 0 { t.src_rect = Some(rc(20)); }
    if flags & 0x4 != 0 { t.opacity = unsafe { *props.add(36) }; }
    // ABI observed from mingw-built callers: opacity @36 (BYTE), fVisible @37,
    // fSourceClientAreaOnly @41 (WINBOOL each, unaligned).
    if flags & 0x8 != 0 { t.visible = unsafe { *(props.add(37) as *const i32) } != 0; }
    if flags & 0x10 != 0 { t.client_only = unsafe { *(props.add(41) as *const i32) } != 0; }
}
extern "win64" fn dwm_register_thumbnail(dest: HWND, src: HWND, out: *mut u64) -> i32 {
    if out.is_null() || dest.is_null() || src.is_null() { return 0x8007_0057u32 as i32; }
    let h = NEXT_THUMB.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    thumbs().lock().unwrap().insert(h, Thumb { dest: dest as u64, src: src as u64, dest_rect: (0, 0, 100, 100), src_rect: None, opacity: 255, visible: false, client_only: true });
    unsafe { *out = h; }
    0
}
extern "win64" fn dwm_update_thumbnail_properties(h: u64, props: *const u8) -> i32 {
    let mut g = thumbs().lock().unwrap();
    let Some(t) = g.get_mut(&h) else { return 0x8007_0057u32 as i32; };
    read_thumb_props(props, t);
    drop(g);
    k().lock().unwrap().composite();
    0
}
extern "win64" fn dwm_unregister_thumbnail(h: u64) -> i32 {
    thumbs().lock().unwrap().remove(&h);
    k().lock().unwrap().composite();
    0
}
/// Thumbnails targeting `dest`, for the compositor.
pub(crate) fn thumbnails_for(dest: u64) -> Vec<Thumb> {
    let g = thumbs().lock().unwrap();
    if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() {
        eprintln!("[dwm] thumbs_for dest={:#x} all={:?}", dest, g.iter().map(|(k, t)| (*k, t.dest, t.src, t.visible, t.dest_rect, t.opacity)).collect::<Vec<_>>());
    }
    g.values().filter(|t| t.dest == dest && t.visible).cloned().collect()
}

pub(crate) fn dwm_table() -> HashMap<String, u64> {
    let mut m: HashMap<String, u64> = HashMap::new();
    let mut add = |n: &str, f: usize| { m.insert(n.to_string(), f as u64); };
    add("DwmSetWindowAttribute", dwm_set_window_attribute as usize);
    add("DwmGetWindowAttribute", dwm_get_window_attribute as usize);
    add("DwmExtendFrameIntoClientArea", dwm_extend_frame_into_client_area as usize);
    add("DwmEnableBlurBehindWindow", dwm_enable_blur_behind_window as usize);
    add("DwmIsCompositionEnabled", dwm_is_composition_enabled as usize);
    add("DwmEnableComposition", dwm_enable_composition as usize);
    add("DwmFlush", dwm_flush as usize);
    add("DwmDefWindowProc", dwm_noop5 as usize);
    add("DwmEnableMMCSS", dwm_noop_u32 as usize);
    add("DwmGetColorizationColor", dwm_noop2 as usize);
    add("DwmSetIconicThumbnail", dwm_noop3 as usize);
    add("DwmSetWindowIconicThumbnail", dwm_noop3 as usize);
    add("DwmRegisterThumbnail", dwm_register_thumbnail as usize);
    add("DwmUpdateThumbnailProperties", dwm_update_thumbnail_properties as usize);
    add("DwmUnregisterThumbnail", dwm_unregister_thumbnail as usize);
    m
}
extern "win64" fn ux_get_current_theme_name(_theme: *mut u16, _theme_len: u32, _color: *mut u16, _color_len: u32, _size: *mut u16, _size_len: u32) -> i32 { 0x80004005u32 as i32 }

pub(crate) fn uxtheme_table() -> HashMap<String, u64> {
    let mut m: HashMap<String, u64> = HashMap::new();
    let mut add = |n: &str, f: usize| { m.insert(n.to_string(), f as u64); };
    add("GetCurrentThemeName", ux_get_current_theme_name as usize);
    add("IsAppThemed", ux_is_app_themed as usize);
    add("IsThemeActive", ux_is_theme_active as usize);
    add("IsThemeServiceActive", ux_is_theme_service_active as usize);
    add("IsDarkModeAllowedForApp", ux_is_dark_mode_allowed_for_app as usize);
    add("OpenThemeData", ux_open_theme_data as usize);
    add("OpenThemeDataForDpi", ux_open_theme_data_for_dpi as usize);
    add("CloseThemeData", ux_close_theme_data as usize);
    add("DrawThemeBackground", ux_draw_theme_background as usize);
    add("DrawThemeBackgroundEx", ux_draw_theme_background as usize);
    add("DrawThemeParentBackground", ux_draw_theme_parent_background as usize);
    add("DrawThemeText", ux_draw_theme_text as usize);
    add("DrawThemeTextEx", ux_draw_theme_text as usize);
    add("DrawThemeEdge", ux_draw_theme_edge as usize);
    add("GetThemeColor", ux_get_theme_color as usize);
    add("GetThemeSysColor", ux_get_theme_sys_color as usize);
    add("GetThemeFont", ux_get_theme_font as usize);
    add("GetThemeSysFont", ux_sysfont as usize);
    add("GetThemePartSize", ux_get_theme_part_size as usize);
    add("SetWindowTheme", ux_set_window_theme as usize);
    add("BeginBufferedPaint", ux_begin_buffered_paint as usize);
    add("EndBufferedPaint", ux_end_buffered_paint as usize);
    add("BufferedPaintInit", ux_buffered_paint_init as usize);
    add("BufferedPaintUnInit", ux_buffered_paint_uninit as usize);
    add("GetBufferedPaintDC", ux_get_buffered_paint as usize);
    add("BufferedPaintSetAlpha", dwm_noop3 as usize);
    add("BufferedPaintClear", dwm_noop2 as usize);
    m
}
pub(crate) fn comctl_task_table() -> Vec<(&'static str, usize)> {
    vec![("TaskDialog", comctl_task_dialog as usize), ("TaskDialogIndirect", comctl_task_dialog_indirect as usize)]
}
