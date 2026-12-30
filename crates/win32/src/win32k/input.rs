//! P3.6 input completeness: TrackMouseEvent (WM_MOUSELEAVE/WM_MOUSEHOVER),
//! WM_SETCURSOR, hotkeys (RegisterHotKey -> WM_HOTKEY), foreground window
//! (SetForegroundWindow/AllowSetForegroundWindow/GetForegroundWindow),
//! WM_ACTIVATE/WM_ACTIVATEAPP on activation changes, scripted IME composition
//! (`ime:<text>` -> WM_IME_STARTCOMPOSITION/COMPOSITION/ENDCOMPOSITION +
//! ImmGetCompositionStringW), Alt+F4 / WM_SYSCOMMAND, keyboard layout helpers
//! (GetKeyboardLayout/MapVirtualKeyW/VkKeyScanW/GetKeyNameTextW).

use super::*;
use std::sync::Mutex;

// ---- TrackMouseEvent ---------------------------------------------------------
#[derive(Clone, Default)]
pub(crate) struct TrackMouse { pub hwnd: u64, pub leave: bool, pub hover: bool, pub hover_ms: u32, pub last_inside: bool }
static TRACK: std::sync::OnceLock<Mutex<Vec<TrackMouse>>> = std::sync::OnceLock::new();
fn track() -> &'static Mutex<Vec<TrackMouse>> { TRACK.get_or_init(|| Mutex::new(Vec::new())) }
pub(crate) fn track_event(hwnd: u64, flags: u32, hover_ms: u32) -> i32 {
    let mut t = track().lock().unwrap();
    if flags & 0x2 /* TME_LEAVE */ != 0 && flags & 0x1 == 0 && flags & 0x10 == 0 && flags & 0x100 == 0 {
        // TME_CANCEL (0x10) cancels tracking.
    }
    if flags & 0x10 != 0 { t.retain(|e| e.hwnd != hwnd); return 1; }
    if let Some(e) = t.iter_mut().find(|e| e.hwnd == hwnd) {
        if flags & 0x1 != 0 { e.hover = true; e.hover_ms = hover_ms.max(1); }
        if flags & 0x2 != 0 { e.leave = true; }
        e.last_inside = true;
    } else {
        t.push(TrackMouse { hwnd, leave: flags & 0x2 != 0 || flags == 0, hover: flags & 0x1 != 0, hover_ms: hover_ms.max(1), last_inside: true });
    }
    1
}
/// Called from scripted mousemove: when the pointer leaves the tracked window
/// (or its rect), post WM_MOUSELEAVE (0x02A3); when it has been inside for
/// hover_ms post WM_MOUSEHOVER (0x02A1).  Returns true if handled.
pub(crate) fn track_mouse_move(g: &mut K, x: i32, y: i32) {
    let mut t = track().lock().unwrap();
    let mut posts: Vec<(u64, u32)> = Vec::new();
    for e in t.iter_mut() {
        let rect = g.windows.get(&e.hwnd).map(|w| w.rect).unwrap_or((0, 0, 0, 0));
        let inside = x >= rect.0 && x < rect.2 && y >= rect.1 && y < rect.3;
        if e.leave && e.last_inside && !inside { posts.push((e.hwnd, 0x02A3)); }
        if e.hover && inside && e.last_inside && e.hover_ms <= 10 { posts.push((e.hwnd, 0x02A1)); }
        e.last_inside = inside;
    }
    let cursor = g.cursor; let t0 = g.tick;
    for (h, msg) in posts {
        let lparam = ((y as i64 & 0xffff) << 16) | (x as i64 & 0xffff);
        g.queue.push_back(MsgEvent { hwnd: h, msg, wparam: 0, lparam, time: t0, pt: cursor });
    }
}

// ---- hotkeys -----------------------------------------------------------------
#[derive(Clone)]
pub(crate) struct HotKey { pub hwnd: u64, pub id: i32, pub mods: u32, pub vk: u32 }
static HOTKEYS: std::sync::OnceLock<Mutex<Vec<HotKey>>> = std::sync::OnceLock::new();
fn hotkeys() -> &'static Mutex<Vec<HotKey>> { HOTKEYS.get_or_init(|| Mutex::new(Vec::new())) }
extern "win64" fn u_register_hot_key(hwnd: HWND, id: i32, mods: u32, vk: u32) -> i32 {
    if vk == 0 { return 0; }
    let mut h = hotkeys().lock().unwrap();
    if h.iter().any(|k| k.id == id && k.hwnd == hwnd as u64) { return 0; }
    h.push(HotKey { hwnd: hwnd as u64, id, mods, vk });
    1
}
extern "win64" fn u_unregister_hot_key(hwnd: HWND, id: i32) -> i32 {
    let mut h = hotkeys().lock().unwrap();
    let n = h.len();
    h.retain(|k| !(k.id == id && (hwnd.is_null() || k.hwnd == hwnd as u64)));
    (h.len() != n) as i32
}
/// Called from key injection: if a hotkey matches (modifiers MOD_CONTROL=2,
/// MOD_SHIFT=4, MOD_ALT=1, MOD_WIN=8), post WM_HOTKEY (0x0312) to its window
/// instead of WM_KEYDOWN.
pub(crate) fn try_hotkey(g: &mut K, vk: u32) -> bool {
    let mut mods: u32 = 0;
    if g.key_async[0x11] & 0x80 != 0 { mods |= 2; }
    if g.key_async[0x10] & 0x80 != 0 { mods |= 4; }
    if g.key_async[0x12] & 0x80 != 0 { mods |= 1; }
    let hit = hotkeys().lock().unwrap().iter().find(|k| k.vk == vk && (k.mods & !8) == (mods & !8)).cloned();
    let Some(k) = hit else { return false; };
    let t = g.tick; let cur = g.cursor;
    g.queue.push_back(MsgEvent { hwnd: k.hwnd, msg: 0x0312, wparam: k.id as u64, lparam: ((mods as i64) << 16) | vk as i64, time: t, pt: cur });
    true
}

// ---- foreground / activation ---------------------------------------------------
static FOREGROUND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
extern "win64" fn u_get_foreground_window() -> HWND {
    let fg = FOREGROUND.load(std::sync::atomic::Ordering::SeqCst);
    if fg != 0 { return fg as HWND; }
    // Fall back to the active window, else the topmost visible top-level window.
    let g = k().lock().unwrap();
    if g.active != 0 { return g.active as HWND; }
    g.order.last().map(|h| *h as HWND).unwrap_or(core::ptr::null_mut())
}
/// Public helpers used by the window manager (ShowWindow/SetWindowPos).
pub(crate) fn foreground_set(hwnd: u64) -> i32 { u_set_foreground_window(hwnd as HWND) }
pub(crate) fn foreground_get() -> u64 { FOREGROUND.load(std::sync::atomic::Ordering::SeqCst) }
pub(crate) fn set_foreground_raw(hwnd: u64) { FOREGROUND.store(hwnd, std::sync::atomic::Ordering::SeqCst); }
extern "win64" fn u_set_foreground_window(hwnd: HWND) -> i32 {
    let old = FOREGROUND.swap(hwnd as u64, std::sync::atomic::Ordering::SeqCst);
    if old != hwnd as u64 {
        let mut g = k().lock().unwrap();
        let t = g.tick; let cur = g.cursor;
        if old != 0 { g.queue.push_back(MsgEvent { hwnd: old, msg: 0x0006 /* WM_ACTIVATE */, wparam: 0, lparam: hwnd as i64, time: t, pt: cur }); g.queue.push_back(MsgEvent { hwnd: old, msg: 0x001C /* WM_ACTIVATEAPP */, wparam: 0, lparam: 0, time: t, pt: cur }); }
        if hwnd as u64 != 0 { g.queue.push_back(MsgEvent { hwnd: hwnd as u64, msg: 0x0006 /* WM_ACTIVATE */, wparam: 1, lparam: old as i64, time: t, pt: cur }); g.queue.push_back(MsgEvent { hwnd: hwnd as u64, msg: 0x001C /* WM_ACTIVATEAPP */, wparam: 1, lparam: 0, time: t, pt: cur }); }
        g.active = hwnd as u64;
    }
    1
}
extern "win64" fn u_allow_set_foreground_window(_pid: u32) -> i32 { 1 }
extern "win64" fn u_lock_set_foreground_window(_f: u32) {}
extern "win64" fn u_bring_window_to_top(_hwnd: HWND) -> i32 { 1 }

// ---- cursor / WM_SETCURSOR -----------------------------------------------------
static CURSOR_HANDLE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x7f00);
static SETCURSORS: std::sync::OnceLock<Mutex<Vec<(u64, u64)>>> = std::sync::OnceLock::new();
extern "win64" fn u_load_cursor_w(_inst: u64, name: *const u16) -> u64 {
    // IDC_ARROW=32512, IDC_IBEAM=32513, IDC_WAIT=32514, IDC_CROSS=32515, IDC_HAND=32649
    let id = name as u64;
    if id == 0 { return 0x7f00; }
    if id <= 0xffff { return 0x7f00 + (id & 0xff); }
    0x7f00
}
extern "win64" fn u_load_cursor_a(inst: u64, name: *const u8) -> u64 { let _ = name; u_load_cursor_w(inst, core::ptr::null()) }
extern "win64" fn u_set_cursor(h: u64) -> u64 { CURSOR_HANDLE.swap(if h == 0 { 0x7f00 } else { h }, std::sync::atomic::Ordering::SeqCst) as u64 }
extern "win64" fn u_get_cursor() -> u64 { CURSOR_HANDLE.load(std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn u_show_cursor(_b: i32) -> i32 { 1 }
extern "win64" fn u_set_cursor_pos(x: i32, y: i32) -> i32 { k().lock().unwrap().cursor = (x, y); 1 }
extern "win64" fn u_clip_cursor(_rc: *const i32) -> i32 { 1 }
extern "win64" fn u_get_clip_cursor(rc: *mut i32) -> i32 { if !rc.is_null() { unsafe { for i in 0..4 { *rc.add(i) = if i < 2 { 0 } else if i == 2 { SCREEN_W } else { SCREEN_H }; } } } 1 }
extern "win64" fn u_get_double_click_time() -> u32 { 500 }
extern "win64" fn u_get_caret_blink_time2() -> u32 { 530 }
/// Scripted clicks/moves over a window: send WM_SETCURSOR (0x0020) to the
/// window (hit-test HTCLIENT=1) before the mouse message so apps can SetCursor.
pub(crate) fn send_set_cursor(g: &mut K, hwnd: u64, x: i32, y: i32) {
    if hwnd == 0 { return; }
    let t = g.tick;
    g.queue.push_back(MsgEvent { hwnd, msg: 0x0020, wparam: hwnd, lparam: ((1i64) & 0xffff) | ((((y as i64 & 0xffff) << 16) | (x as i64 & 0xffff))) << 16, time: t, pt: (x, y) });
}

// ---- IME composition -------------------------------------------------------------
static IME_TEXT: std::sync::OnceLock<Mutex<String>> = std::sync::OnceLock::new();
fn ime_text() -> &'static Mutex<String> { IME_TEXT.get_or_init(|| Mutex::new(String::new())) }
pub(crate) fn ime_current() -> String { ime_text().lock().unwrap().clone() }
/// `ime:<text>` script event: compose text and deliver WM_IME_STARTCOMPOSITION
/// (0x010D), WM_IME_COMPOSITION (0x010F, lParam GCS_COMPSTR|GCS_RESULTSTR=0x800),
/// WM_IME_ENDCOMPOSITION (0x010E) to the focused window.
pub(crate) fn script_ime(g: &mut K, text: &str) {
    *ime_text().lock().unwrap() = text.to_string();
    let target = if g.focus != 0 { g.focus } else { g.active };
    let t = g.tick; let cur = g.cursor;
    if target != 0 {
        g.queue.push_back(MsgEvent { hwnd: target, msg: 0x010D, wparam: 0, lparam: 0, time: t, pt: cur });
        g.queue.push_back(MsgEvent { hwnd: target, msg: 0x010F, wparam: 0, lparam: 0x0800, time: t + 1, pt: cur });
        g.queue.push_back(MsgEvent { hwnd: target, msg: 0x010E, wparam: 0, lparam: 0, time: t + 2, pt: cur });
    }
}
/// ImmGetCompositionStringW(himc, index, buf, len): GCS_COMPSTR=8 / GCS_RESULTSTR=0x800
/// return the current composition text (UTF-16 bytes); other indexes 0.
pub(crate) extern "win64" fn imm_get_composition_string_w(_himc: *mut c_void, index: u32, buf: *mut u8, len: u32) -> i32 {
    let s = ime_current();
    let w: Vec<u16> = if index == 8 || index == 0x800 { s.encode_utf16().collect() } else { Vec::new() };
    let bytes = w.len() * 2;
    if !buf.is_null() && len > 0 { let n = bytes.min(len as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, buf, n); } }
    bytes as i32
}

// ---- keyboard layout helpers -------------------------------------------------------
static KLID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x0409_0409);
extern "win64" fn u_get_keyboard_layout(_tid: u32) -> u64 { KLID.load(std::sync::atomic::Ordering::SeqCst) }
/// GetKeyboardLayoutNameW(pszKLID): KLID string "00000409" (NUL-terminated).
extern "win64" fn u_get_keyboard_layout_name_w(buf: *mut u16) -> i32 {
    if buf.is_null() { return 0; }
    let s: Vec<u16> = "00000409".encode_utf16().chain(Some(0)).collect();
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len()); }
    1
}
extern "win64" fn u_get_keyboard_layout_name_a(buf: *mut u8) -> i32 {
    if buf.is_null() { return 0; }
    let s = b"00000409\0";
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len()); }
    1
}
extern "win64" fn u_load_keyboard_layout(_kl: u64, _flags: u32) -> u64 { KLID.swap(_kl, std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn u_activate_keyboard_layout(_kl: u64, _flags: u32) -> u64 { KLID.swap(_kl, std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn u_get_keyboard_layout_list(_n: i32, list: *mut u64) -> i32 { if !list.is_null() { unsafe { *list = 0x0409_0409; } } 1 }
extern "win64" fn u_map_virtual_key_w(code: u32, map_type: u32) -> u32 {
    match map_type {
        0 | 1 => match code { 0x0D => 0x1c, 0x20 => 0x39, 0x09 => 0x0f, 0x1B => 0x01, 0x08 => 0x0e, 0x10 => 0x2a, 0x11 => 0x1d, 0x12 => 0x38, _ => code & 0xff },
        2 | 3 => { // VK -> char (unshifted)
            if (0x30..=0x39).contains(&code) || (0x41..=0x5A).contains(&code) { code } else { 0 }
        }
        _ => code,
    }
}
/// VkKeyScanW(ch): low byte = VK, high byte = shift state (0 for plain keys).
extern "win64" fn u_vk_key_scan_w(ch: u16) -> i16 {
    let c = ch as u32;
    if c >= 'a' as u32 && c <= 'z' as u32 { return (c - 32) as i16; }
    if c >= 'A' as u32 && c <= 'Z' as u32 { return (c as i16) | ((1 << 8) as i16) } // shift
    if c == ' ' as u32 { return 0x20; }
    if (c as u8 as char).is_ascii_digit() { return c as i16; }
    let map = b"1234567890-=[]\\;',./`";
    let shifted = b"!@#$%^&*()_+{}|:\"<>?~";
    if let Some(p) = map.iter().position(|&b| b as u32 == c) { return 0x30 + 0x0c + p as i16 - 0 + 0; }
    if let Some(p) = shifted.iter().position(|&b| b as u32 == c) { return (0x30 + p as i16) | ((1 << 8) as i16); }
    -1
}
extern "win64" fn u_get_key_name_text_w(lparam: i32, buf: *mut u16, n: i32) -> i32 {
    if buf.is_null() || n <= 0 { return 0; }
    let sc = ((lparam >> 16) & 0xff) as u8 as char;
    let s: Vec<u16> = format!("{}", sc.to_ascii_uppercase()).encode_utf16().chain(Some(0)).collect();
    let m = s.len().min(n as usize);
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, m); }
    s.len() as i32 - 1
}
extern "win64" fn u_to_unicode_ex(_vk: u32, _sc: u32, _state: *const u8, buf: *mut u16, n: i32, _flags: u32, _layout: u64) -> i32 {
    if buf.is_null() || n <= 0 { return 0; }
    // unknown key: no translation
    0
}

// ---- PostThreadMessage / GetMessage for thread-targeted messages ---------------
/// Thread id of the UI thread that owns the message queue (the thread that
/// first calls GetCurrentThreadId in the GUI context; GetCurrentThreadId is
/// the host gettid, so we compare against the caller's id).
static UI_TID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(crate) fn note_ui_thread() { let me = unsafe { windulator_sys::libc::gettid() as u32 }; UI_TID.store(me, std::sync::atomic::Ordering::SeqCst); }
pub(crate) fn ui_tid() -> u32 { let t = UI_TID.load(std::sync::atomic::Ordering::SeqCst); if t != 0 { t } else { unsafe { windulator_sys::libc::gettid() as u32 } } }
/// PostThreadMessageW(tid, msg, w, l): queue a message with hwnd == 0 for the
/// UI thread (only the UI thread's queue exists in this model; posting to the
/// current thread id always succeeds, other ids fail with ERROR_INVALID_THREAD_ID).
extern "win64" fn u_post_thread_message(tid: u32, msg: u32, w: u64, l: i64) -> i32 {
    let me = unsafe { windulator_sys::libc::gettid() as u32 };
    if tid != me && tid != ui_tid() { crate::set_last_error_win(1444); return 0; }
    let mut g = k().lock().unwrap();
    let t = g.tick; let cur = g.cursor;
    g.queue.push_back(MsgEvent { hwnd: 0, msg, wparam: w, lparam: l, time: t, pt: cur });
    1
}
/// WM_UNICHAR (0x0109) + script `unichar:<codepoint>`: deliver a UTF-16
/// character as WM_UNICHAR (return 1) to the focused window, or WM_CHAR for
/// characters outside the BMP (surrogates).
pub(crate) fn script_unichar(g: &mut K, cp: u32) {
    let target = if g.focus != 0 { g.focus } else { g.active };
    let t = g.tick; let cur = g.cursor;
    if cp <= 0xffff {
        g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0109 /* WM_UNICHAR */, wparam: cp as u64, lparam: 1, time: t, pt: cur });
    } else {
        let v = cp - 0x10000;
        let hi = 0xD800 + (v >> 10); let lo = 0xDC00 + (v & 0x3ff);
        g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0102, wparam: hi as u64, lparam: 1, time: t, pt: cur });
        g.queue.push_back(MsgEvent { hwnd: target, msg: 0x0102, wparam: lo as u64, lparam: 1, time: t, pt: cur });
    }
}
/// Menu mnemonic: when Alt is held and a key is pressed, look up a top-level
/// menu item whose text has `&X` matching the key; post WM_COMMAND(id) and
/// WM_MENUCHAR so the app can act.  Returns true if handled.
pub(crate) fn try_menu_mnemonic(g: &mut K, vk: u32) -> bool {
    if g.key_async[0x12] & 0x80 == 0 { return false; }
    let ch = match vk { 0x30..=0x39 => vk as u8, 0x41..=0x5A => (vk as u8) + 32, _ => return false };
    let hwnd = g.active; if hwnd == 0 { return false; }
    let (t, cur) = (g.tick, g.cursor);
    let menu = g.windows.get(&hwnd).map(|w| w.menu).unwrap_or(0);
    if menu == 0 { return false; }
    // NOTE: called with the win32k lock held (pump_next) — look up directly in
    // g.menu_items instead of re-locking via menu_mnemonic_lookup.
    let want = (ch as char).to_ascii_lowercase();
    let mut cmd: Option<u64> = None;
    if let Some(items) = g.menu_items.get(&menu) {
        for it in items.iter() {
            let b = it.text.as_bytes();
            for k in 0..b.len().saturating_sub(1) {
                if b[k] == b'&' && b[k + 1] != b'&' {
                    if (b[k + 1] as char).to_ascii_lowercase() == want { cmd = Some(it.id as u64); }
                    break;
                }
            }
            if cmd.is_some() { break; }
        }
    }
    let Some(cmd) = cmd else { return false; };
    g.queue.push_back(MsgEvent { hwnd, msg: 0x0111 /* WM_COMMAND */, wparam: cmd & 0xffff, lparam: 0, time: t, pt: cur });
    true
}

pub(crate) fn input_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("TrackMouseEvent", u_track_mouse_event_stub as usize),
        ("RegisterHotKey", u_register_hot_key as usize),
        ("UnregisterHotKey", u_unregister_hot_key as usize),
        ("GetForegroundWindow", u_get_foreground_window as usize),
        ("SetForegroundWindow", u_set_foreground_window as usize),
        ("AllowSetForegroundWindow", u_allow_set_foreground_window as usize),
        ("LockSetForegroundWindow", u_lock_set_foreground_window as usize),
        ("BringWindowToTop", u_bring_window_to_top as usize),
        ("LoadCursorW", u_load_cursor_w as usize),
        ("LoadCursorA", u_load_cursor_a as usize),
        ("SetCursor", u_set_cursor as usize),
        ("GetCursor", u_get_cursor as usize),
        ("ShowCursor", u_show_cursor as usize),
        ("SetCursorPos", u_set_cursor_pos as usize),
        ("ClipCursor", u_clip_cursor as usize),
        ("GetClipCursor", u_get_clip_cursor as usize),
        ("GetDoubleClickTime", u_get_double_click_time as usize),
        ("GetCaretBlinkTime", u_get_caret_blink_time2 as usize),
        ("GetKeyboardLayout", u_get_keyboard_layout as usize),
        ("GetKeyboardLayoutNameW", u_get_keyboard_layout_name_w as usize),
        ("GetKeyboardLayoutNameA", u_get_keyboard_layout_name_a as usize),
        ("LoadKeyboardLayoutW", u_load_keyboard_layout as usize),
        ("ActivateKeyboardLayout", u_activate_keyboard_layout as usize),
        ("GetKeyboardLayoutList", u_get_keyboard_layout_list as usize),
        ("MapVirtualKeyW", u_map_virtual_key_w as usize),
        ("MapVirtualKeyA", u_map_virtual_key_w as usize),
        ("VkKeyScanW", u_vk_key_scan_w as usize),
        ("VkKeyScanA", u_vk_key_scan_w as usize),
        ("GetKeyNameTextW", u_get_key_name_text_w as usize),
        ("ToUnicodeEx", u_to_unicode_ex as usize),
        ("ImmGetCompositionStringW", imm_get_composition_string_w as usize),
        ("ImmGetCompositionStringA", imm_get_composition_string_w as usize),
        ("PostThreadMessageW", u_post_thread_message as usize),
        ("PostThreadMessageA", u_post_thread_message as usize),
    ]
}
/// TRACKMOUSEEVENT { cbSize@0, dwFlags@4, hwndTrack@8, dwHoverTime@16 }.
extern "win64" fn u_track_mouse_event_stub(tme: *const u8) -> i32 {
    if tme.is_null() { return 0; }
    unsafe {
        let flags = *(tme.add(4) as *const u32);
        let hwnd = *(tme.add(8) as *const u64);
        let hover = *(tme.add(16) as *const u32);
        track_event(hwnd, flags, hover)
    }
}

pub(crate) use imm_get_composition_string_w as input_imm_get_composition_string_w;
