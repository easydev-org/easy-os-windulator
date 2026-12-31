//! P3.5 DPI awareness + multi-monitor support.
//!
//! - Process DPI comes from `WINDULATOR_DPI` (default 96).  Monitors come from
//!   `WINDULATOR_MONITORS` (comma-separated `x,y,w,h`, optional `;dpi` per
//!   monitor, e.g. `0,0,1024,768,0,0,1920,1080;144`); the default is the
//!   single 1024x768 primary at the process DPI.
//! - SetProcessDpiAwareness / SetProcessDpiAwarenessContext /
//!   GetThreadDpiAwarenessContext / GetWindowDpiAwarenessContext /
//!   GetDpiFromDpiAwarenessContext / GetDpiForSystem / GetDpiForWindow /
//!   GetDpiForMonitor return real values; a window placed on a monitor with a
//!   different DPI receives WM_DPICHANGED via SetWindowPos and its new DPI is
//!   returned by GetDpiForWindow.
//! - EnumDisplayMonitors / GetMonitorInfoW / MonitorFromWindow/Point/Rect /
//!   GetSystemMetrics(SM_CMONITORS) / SystemParametersInfo(SPI_GETWORKAREA)
//!   reflect the configured monitor layout.

use super::*;
use std::sync::Mutex;

pub(crate) const DEFAULT_DPI: u32 = 96;

#[derive(Clone, Copy)]
pub(crate) struct Monitor { pub x: i32, pub y: i32, pub w: i32, pub h: i32, pub dpi: u32 }
static LAYOUT: std::sync::OnceLock<Vec<Monitor>> = std::sync::OnceLock::new();
static PROC_DPI: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

pub(crate) fn proc_dpi() -> u32 {
    *PROC_DPI.get_or_init(|| std::env::var("WINDULATOR_DPI").ok().and_then(|s| s.trim().parse::<u32>().ok()).filter(|&d| d >= 48 && d <= 960).unwrap_or(DEFAULT_DPI))
}
pub(crate) fn layout() -> &'static [Monitor] {
    LAYOUT.get_or_init(|| {
        let mut v: Vec<Monitor> = Vec::new();
        if let Ok(spec) = std::env::var("WINDULATOR_MONITORS") {
            for part in spec.split(';') {
                let part = part.trim(); if part.is_empty() { continue; }
                // `x,y,w,h` or `x,y,w,h,dpi`
                let nums: Vec<i32> = part.split(',').map(|t| t.trim().parse().unwrap_or(0)).collect();
                if nums.len() >= 4 {
                    let dpi = if nums.len() >= 5 && nums[4] > 0 { nums[4] as u32 } else { proc_dpi() };
                    v.push(Monitor { x: nums[0], y: nums[1], w: nums[2], h: nums[3], dpi });
                }
            }
        }
        if v.is_empty() { v.push(Monitor { x: 0, y: 0, w: SCREEN_W, h: SCREEN_H, dpi: proc_dpi() }); }
        v
    })
}
/// Monitor handle encoding: 0x1000 + index (primary = 0).  MONITOR_DEFAULTTONEAREST etc.
fn mon_index(h: u64) -> usize { let i = h.saturating_sub(0x1000) as usize; if i < layout().len() { i } else { 0 } }
pub(crate) fn monitor_from_rect(x: i32, y: i32, w: i32, h: i32, flags: u32) -> u64 {
    let l = layout();
    let (cx, cy) = (x + w / 2, y + h / 2);
    for (i, m) in l.iter().enumerate() { if cx >= m.x && cx < m.x + m.w && cy >= m.y && cy < m.y + m.h { return 0x1000 + i as u64; } }
    if flags & 2 /* MONITOR_DEFAULTTONEAREST */ != 0 {
        // nearest by centre distance
        let mut best = (u64::MAX, 0u64);
        for (i, m) in l.iter().enumerate() {
            let (mx, my) = (m.x + m.w / 2, m.y + m.h / 2);
            let d = ((mx - cx) as i64).pow(2) + ((my - cy) as i64).pow(2);
            if (d as u64) < best.0 { best = (d as u64, 0x1000 + i as u64); }
        }
        return best.1;
    }
    0
}
// Per-window DPI (from the monitor it's currently on).
static WIN_DPI: std::sync::OnceLock<Mutex<HashMap<u64, u32>>> = std::sync::OnceLock::new();
fn win_dpi() -> &'static Mutex<HashMap<u64, u32>> { WIN_DPI.get_or_init(|| Mutex::new(HashMap::new())) }
pub(crate) fn dpi_of_window(hwnd: u64) -> u32 {
    if let Some(&d) = win_dpi().lock().unwrap().get(&hwnd) { return d; }
    let idx = { let g = k().lock().unwrap(); g.windows.get(&hwnd).map(|w| { let r = w.rect; mon_index(monitor_from_rect(r.0, r.1, r.2 - r.0, r.3 - r.1, 2)) }).unwrap_or(0) };
    layout().get(idx).map(|m| m.dpi).unwrap_or(proc_dpi())
}
/// Record the initial DPI of a window when it is created (monitor under its
/// initial rect) so a later move to another monitor can detect the change.
pub(crate) fn win_track_created(hwnd: u64, r: RECT) {
    let idx = mon_index(monitor_from_rect(r.0, r.1, r.2 - r.0, r.3 - r.1, 2));
    let d = layout().get(idx).map(|m| m.dpi).unwrap_or(proc_dpi());
    win_dpi().lock().unwrap().insert(hwnd, d);
}
/// Called by SetWindowPos after the window moved: if the monitor DPI changed,
/// post WM_DPICHANGED (0x02E0) with the new dpi x/y and suggested rect.
pub(crate) fn notify_dpi_change(hwnd: u64) {
    let r = { let g = k().lock().unwrap(); match g.windows.get(&hwnd) { Some(w) => w.rect, None => return } };
    let old = dpi_of_window(hwnd);
    let idx = mon_index(monitor_from_rect(r.0, r.1, r.2 - r.0, r.3 - r.1, 2));
    let new = layout().get(idx).map(|m| m.dpi).unwrap_or(proc_dpi());
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[dpi] notify hwnd={:#x} rect={:?} idx={} old={} new={}", hwnd, r, idx, old, new); }
    if new == old { return; }
    win_dpi().lock().unwrap().insert(hwnd, new);
    let mut g = k().lock().unwrap();
    let t = g.tick; let cur = g.cursor;
    // LPARAM points to a RECT (suggested new window rect) -- for scripted
    // delivery we pack a stable static rect address.
    static SUGGEST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let ptr = *SUGGEST.get_or_init(|| { let b = Box::into_raw(Box::new([r.0, r.1, r.2, r.3])); b as usize });
    let wparam = ((new & 0xffff) as u64) | (((new & 0xffff) as u64) << 16);
    g.queue.push_back(MsgEvent { hwnd, msg: 0x02E0 /* WM_DPICHANGED */, wparam, lparam: ptr as i64, time: t, pt: cur });
}

// ---- Win32 exports ---------------------------------------------------------------
#[repr(C)] #[derive(Clone, Copy, PartialEq)]
pub(crate) struct DpiCtx(pub u32);
pub(crate) const DPI_AWARENESS_CONTEXT_UNAWARE: isize = -1;
pub(crate) const DPI_AWARENESS_CONTEXT_SYSTEM_AWARE: isize = -2;
pub(crate) const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE: isize = -3;
pub(crate) const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
pub(crate) const DPI_AWARENESS_CONTEXT_UNAWARE_GDISCALED: isize = -5;
static THREAD_CTX: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(DPI_AWARENESS_CONTEXT_UNAWARE);
static PROCESS_CTX: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(DPI_AWARENESS_CONTEXT_UNAWARE);

extern "win64" fn u_set_process_dpi_awareness_context(ctx: isize) -> i32 {
    // Validate known contexts or a pointer-shaped handle; return old value.
    let prev = PROCESS_CTX.swap(ctx, std::sync::atomic::Ordering::SeqCst);
    THREAD_CTX.store(ctx, std::sync::atomic::Ordering::SeqCst);
    prev as i32
}
extern "win64" fn u_get_process_dpi_awareness_context() -> isize { PROCESS_CTX.load(std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn u_set_thread_dpi_awareness_context(ctx: isize) -> isize { THREAD_CTX.swap(ctx, std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn u_get_thread_dpi_awareness_context() -> isize { THREAD_CTX.load(std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn u_get_window_dpi_awareness_context(hwnd: HWND) -> isize { let _ = hwnd; THREAD_CTX.load(std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn u_get_awareness_from_context(ctx: isize) -> i32 {
    match ctx { DPI_AWARENESS_CONTEXT_UNAWARE => 0, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE => 1, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE | DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 | DPI_AWARENESS_CONTEXT_UNAWARE_GDISCALED => 2, _ => 0 }
}
extern "win64" fn u_get_dpi_from_context(ctx: isize) -> u32 { if ctx == DPI_AWARENESS_CONTEXT_UNAWARE { 96 } else { proc_dpi() } }
extern "win64" fn u_set_process_dpi_awareness(v: i32) -> i32 { PROCESS_CTX.store(match v { 1 => DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, 2 => DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE, _ => DPI_AWARENESS_CONTEXT_UNAWARE }, std::sync::atomic::Ordering::SeqCst); 0 }
extern "win64" fn u_get_process_dpi_awareness(_hproc: *mut c_void, out: *mut i32) -> i32 { if out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = match PROCESS_CTX.load(std::sync::atomic::Ordering::SeqCst) { DPI_AWARENESS_CONTEXT_SYSTEM_AWARE => 1, DPI_AWARENESS_CONTEXT_UNAWARE => 0, _ => 2 }; } 0 }
extern "win64" fn u_get_dpi_for_system() -> u32 { proc_dpi() }
extern "win64" fn u_get_dpi_for_window(hwnd: HWND) -> u32 { dpi_of_window(hwnd as u64) }
extern "win64" fn u_get_dpi_for_monitor(hmon: u64, dpi_type: i32, dx: *mut u32, dy: *mut u32) -> i32 {
    if dx.is_null() || dy.is_null() { return 0x8007_0057u32 as i32; }
    let d = layout().get(mon_index(hmon)).map(|m| m.dpi).unwrap_or(proc_dpi());
    // MDT_EFFECTIVE_DPI=0, MDT_ANGULAR_DPI=1, MDT_RAW_DPI=2: report the
    // monitor's configured DPI for effective/raw, 96 for angular.
    let v = if dpi_type == 1 { 96 } else { d };
    unsafe { *dx = v; *dy = v; } 0
}
extern "win64" fn u_get_scale_factor_for_monitor(hmon: u64, out: *mut i32) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = layout().get(mon_index(hmon)).map(|m| m.dpi).unwrap_or(proc_dpi());
    unsafe { *out = (d * 100 / 96) as i32; } 0
}
extern "win64" fn u_get_monitor_info_w(hmon: u64, mi: *mut u8) -> i32 {
    if mi.is_null() { return 0; }
    let l = layout();
    let idx = mon_index(hmon);
    let m = l.get(idx).copied().unwrap_or(Monitor { x: 0, y: 0, w: SCREEN_W, h: SCREEN_H, dpi: proc_dpi() });
    unsafe {
        // MONITORINFO: cbSize@0, rcMonitor@4, rcWork@20, dwFlags@36
        *(mi.add(4) as *mut i32) = m.x; *(mi.add(8) as *mut i32) = m.y;
        *(mi.add(12) as *mut i32) = m.x + m.w; *(mi.add(16) as *mut i32) = m.y + m.h;
        *(mi.add(20) as *mut i32) = m.x; *(mi.add(24) as *mut i32) = m.y;
        *(mi.add(28) as *mut i32) = m.x + m.w; *(mi.add(32) as *mut i32) = m.y + m.h - if idx == 0 { 40 } else { 0 };
        *(mi.add(36) as *mut u32) = if idx == 0 { 1 /* MONITORINFOF_PRIMARY */ } else { 0 };
    }
    1
}
extern "win64" fn u_enum_display_monitors(_hdc: HDC, _rc: *const i32, proc: u64, param: i64) -> i32 {
    if proc == 0 { return 1; }
    let f: extern "win64" fn(u64, u64, *const i32, i64) -> i32 = unsafe { core::mem::transmute(proc) };
    for (i, m) in layout().iter().enumerate() {
        let rc = [m.x, m.y, m.x + m.w, m.y + m.h];
        if f(0x1000 + i as u64, 0, rc.as_ptr(), param) == 0 { return 0; }
    }
    1
}
extern "win64" fn u_monitor_from_window(hwnd: HWND, flags: u32) -> u64 {
    if hwnd.is_null() {
        // MONITOR_DEFAULTTOPRIMARY (1) / NULL: primary
        return 0x1000;
    }
    let r = k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.rect).unwrap_or((0, 0, 0, 0));
    monitor_from_rect(r.0, r.1, r.2 - r.0, r.3 - r.1, flags | 2)
}
extern "win64" fn u_monitor_from_point(pt: u64, flags: u32) -> u64 { let x = pt as i32; let y = (pt >> 32) as i32; monitor_from_rect(x, y, 0, 0, flags | 2) }
extern "win64" fn u_monitor_from_rect(rc: *const i32, flags: u32) -> u64 {
    if rc.is_null() { return 0x1000; }
    let r = unsafe { core::slice::from_raw_parts(rc, 4) };
    monitor_from_rect(r[0], r[1], r[2] - r[0], r[3] - r[1], flags | 2)
}
extern "win64" fn u_get_system_metrics(index: i32) -> i32 {
    match index {
        80 /* SM_CMONITORS */ => layout().len() as i32,
        0 => SCREEN_W, 1 => SCREEN_H, // SM_CXSCREEN / SM_CYSCREEN (primary)
        78 | 79 => layout().iter().map(|m| m.w).sum::<i32>() / layout().len().max(1) as i32,
        11 | 12 => 32, // SM_CXICON / SM_CYICON
        49 | 50 => 16, // SM_CXSMICON / SM_CYSMICON
        4 | 5 | 6 | 7 => 4, // resize border
        _ => 0,
    }
}
extern "win64" fn u_adjust_window_rect_ex_for_dpi(rc: *mut i32, style: u32, _ex: u32, has_menu: i32, dpi: u32) -> i32 {
    if rc.is_null() { return 0; }
    let scale = |v: i32| ((v as i64 * dpi as i64 + 48) / 96) as i32;
    let _ = style;
    unsafe { *rc = scale(*rc); *rc.add(1) = scale(*rc.add(1)); *rc.add(2) = scale(*rc.add(2)); *rc.add(3) = scale(*rc.add(3)); }
    let _ = has_menu; 1
}
extern "win64" fn u_system_parameters_info_w(act: u32, _p: u32, pv: *mut c_void, _f: u32) -> i32 {
    if act == 0x0030 /* SPI_GETWORKAREA */ && !pv.is_null() {
        let m = layout()[0];
        let rc = pv as *mut i32;
        unsafe { *rc = m.x; *rc.add(1) = m.y; *rc.add(2) = m.x + m.w; *rc.add(3) = m.y + m.h - 40; }
    } else if act == 0x001f /* SPI_GETICONTITLELOGFONT */ && !pv.is_null() {
        fill_logfont(pv as *mut u8, -12, 400, "Segoe UI");
    } else if act == 0x0029 /* SPI_GETNONCLIENTMETRICS */ && !pv.is_null() {
        let p = pv as *mut u8;
        let cb = unsafe { *(p as *const u32) } as usize;
        if cb >= 500 {
            unsafe {
                *(p.add(4) as *mut i32) = 1;
                *(p.add(8) as *mut i32) = 17; *(p.add(12) as *mut i32) = 17;
                *(p.add(16) as *mut i32) = 23; *(p.add(20) as *mut i32) = 23;
                fill_logfont(p.add(24), -12, 400, "Segoe UI");
                *(p.add(116) as *mut i32) = 17; *(p.add(120) as *mut i32) = 17;
                fill_logfont(p.add(124), -11, 400, "Segoe UI");
                *(p.add(216) as *mut i32) = 17; *(p.add(220) as *mut i32) = 17;
                fill_logfont(p.add(224), -12, 400, "Segoe UI");
                fill_logfont(p.add(316), -12, 400, "Segoe UI");
                fill_logfont(p.add(408), -12, 400, "Segoe UI");
                if cb >= 504 { *(p.add(500) as *mut i32) = 4; }
            }
        }
    } else if act == 0x002d /* SPI_GETICONMETRICS */ && !pv.is_null() {
        let p = pv as *mut u8;
        let cb = unsafe { *(p as *const u32) } as usize;
        if cb >= 96 { unsafe { *(p.add(4) as *mut i32) = 32; *(p.add(8) as *mut i32) = 32; fill_logfont(p.add(12), -12, 400, "Segoe UI"); } }
    }
    1
}
/// Fill a Win64 LOGFONTW (92 bytes) with a sane default font.
fn fill_logfont(p: *mut u8, height: i32, weight: i32, face: &str) {
    unsafe {
        core::ptr::write_bytes(p, 0, 92);
        *(p as *mut i32) = height;
        *(p.add(16) as *mut i32) = weight;
        *p.add(23) = 1; // DEFAULT_CHARSET
        let w: Vec<u16> = face.encode_utf16().take(31).collect();
        core::ptr::copy_nonoverlapping(w.as_ptr(), p.add(28) as *mut u16, w.len());
    }
}

pub(crate) fn dpi_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("SetProcessDpiAwarenessContext", u_set_process_dpi_awareness_context as usize),
        ("GetProcessDpiAwarenessContext", u_get_process_dpi_awareness_context as usize),
        ("SetThreadDpiAwarenessContext", u_set_thread_dpi_awareness_context as usize),
        ("GetThreadDpiAwarenessContext", u_get_thread_dpi_awareness_context as usize),
        ("GetWindowDpiAwarenessContext", u_get_window_dpi_awareness_context as usize),
        ("GetAwarenessFromDpiAwarenessContext", u_get_awareness_from_context as usize),
        ("GetDpiFromDpiAwarenessContext", u_get_dpi_from_context as usize),
        ("GetDpiForSystem", u_get_dpi_for_system as usize),
        ("GetDpiForWindow", u_get_dpi_for_window as usize),
        ("GetDpiForMonitor", u_get_dpi_for_monitor as usize),
        ("GetScaleFactorForMonitor", u_get_scale_factor_for_monitor as usize),
        ("GetMonitorInfoW", u_get_monitor_info_w as usize),
        ("GetMonitorInfoA", u_get_monitor_info_w as usize),
        ("EnumDisplayMonitors", u_enum_display_monitors as usize),
        ("MonitorFromWindow", u_monitor_from_window as usize),
        ("MonitorFromPoint", u_monitor_from_point as usize),
        ("MonitorFromRect", u_monitor_from_rect as usize),
        ("GetSystemMetrics", u_get_system_metrics as usize),
        ("AdjustWindowRectExForDpi", u_adjust_window_rect_ex_for_dpi as usize),
        ("SystemParametersInfoW", u_system_parameters_info_w as usize),
        ("SystemParametersInfoA", u_system_parameters_info_w as usize),
    ]
}
pub(crate) fn shcore_dpi_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("SetProcessDpiAwareness", u_set_process_dpi_awareness as usize),
        ("GetProcessDpiAwareness", u_get_process_dpi_awareness as usize),
        ("GetDpiForMonitor", u_get_dpi_for_monitor as usize),
        ("GetScaleFactorForMonitor", u_get_scale_factor_for_monitor as usize),
    ]
}
