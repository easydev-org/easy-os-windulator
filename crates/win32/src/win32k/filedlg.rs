//! Real file-open / file-save dialog state machine (`GetOpenFileNameW` /
//! `GetSaveFileNameW`).
//!
//! The dialog is an in-process modal surface owned by the window manager: it
//! lists the current directory (folders first, sorted), supports navigation
//! by clicking a folder, selecting files, typing a filename, Enter = OK and
//! Escape = Cancel.  It is driven by the same `WINDULATOR_INPUT` script as
//! every other win32k modal surface, so apps run deterministic headless.
//!
//! The dialog only talks to the host through `windulator_desktop::host_path`
//! and `windulator_sys::fs_*`.

use super::*;
use windulator_sys as sys;

#[derive(Clone)]
pub(crate) struct FileDlgRow { pub name: String, pub dir: bool, pub size: u64 }

#[derive(Clone)]
pub(crate) struct FileDlgState {
    pub save: bool,
    pub owner: u64,
    pub x: i32, pub y: i32, pub w: i32, pub h: i32,
    pub dir: String,           // windows path (C:\Users\user\Documents)
    pub rows: Vec<FileDlgRow>,
    pub sel: Option<usize>,
    pub filename: String,
    pub ok: bool, pub cancel: bool,
    pub done: bool,
}

const TITLE_H: i32 = 26;
const ENTRY_H: i32 = 20;

fn read_dir_rows(win_dir: &str) -> (Vec<FileDlgRow>, String) {
    let host = windulator_desktop::host_path(win_dir);
    let mut rows = Vec::new();
    if let Some(rd) = sys::fs_read_dir(&host) {
        for (name, is_dir, size) in rd {
            if name == "." || name == ".." { continue; }
            rows.push(FileDlgRow { name, dir: is_dir, size });
        }
        rows.sort_by(|a, b| b.dir.cmp(&a.dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    }
    (rows, host)
}

/// Normalize a directory path to the canonical Windows form, creating it if
/// needed so the dialog always opens somewhere sensible.
fn default_dir() -> String {
    // Prefer the Windows-style profile folder C:\Users\user\Documents when it
    // exists under the virtual drive (WINDULATOR_ROOT); otherwise fall back to
    // the host known folder.
    let win = "C:\\Users\\user\\Documents";
    let host = windulator_desktop::host_path(win);
    if sys::stat(&host).map(|m| m.is_dir()).unwrap_or(false) { return win.to_string(); }
    let dir = windulator_desktop::known_folder("documents");
    let _ = sys::fs_create_dir_all(&dir.to_string_lossy());
    dir.to_string_lossy().replace('/', "\\")
}

fn normalize_dir(s: &str) -> String {
    let t = s.replace('/', "\\");
    let t = t.trim_end_matches('\\');
    if t.is_empty() { "C:".into() } else if t.len() == 2 && t.as_bytes()[1] == b':' { t.to_string() } else { t.to_string() }
}
fn join_win(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}
fn parent_win(dir: &str) -> String {
    let d = dir.trim_end_matches('\\');
    match d.rfind('\\') {
        Some(i) if i > 2 => d[..i].to_string(),
        Some(_) => if d.len() >= 2 { d[..2].to_string() } else { "C:".to_string() },
        None => "C:\\".into(),
    }
}

pub(crate) fn start_file_dialog(owner: u64, save: bool, initial_dir: Option<&str>, default_name: &str) -> FileDlgState {
    let dir = initial_dir.map(normalize_dir).unwrap_or_else(default_dir);
    let (rows, _) = read_dir_rows(&dir);
    let w = 420; let h = 300;
    let (ox, oy) = if owner != 0 {
        let g = k().lock().unwrap();
        g.windows.get(&owner).map(|pw| ((pw.client.0 + pw.client.2) / 2 - w / 2, (pw.client.1 + pw.client.3) / 2 - h / 2)).unwrap_or(((SCREEN_W - w) / 2, (SCREEN_H - h) / 2))
    } else { ((SCREEN_W - w) / 2, (SCREEN_H - h) / 2) };
    let (x, y) = (ox.max(0), oy.max(0));
    FileDlgState {
        save, owner, x, y, w, h, dir, rows,
        sel: None, filename: default_name.to_string(),
        ok: false, cancel: false, done: false,
    }
}

pub(crate) fn draw_file_dialog(g: &mut K, d: &FileDlgState) {
    let mut dc = Dc { w: SCREEN_W, h: SCREEN_H, px: core::mem::take(&mut g.frame),
        sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0x000000, bk_color: 0x00ffffff,
        bk_mode: 1, window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() };
    fill_rect(&mut dc, d.x, d.y, d.x + d.w, d.y + d.h, 0x00f0f0f0);
    rect_outline(&mut dc, d.x, d.y, d.x + d.w - 1, d.y + d.h - 1, 0x00808080, 1);
    fill_rect(&mut dc, d.x + 1, d.y + 1, d.x + d.w - 1, d.y + TITLE_H, 0x00309ce6);
    draw_text(&mut dc, d.x + 8, d.y + 5, if d.save { "Save As" } else { "Open" }, 0x00ffffff, None, 1);
    // current directory
    draw_text(&mut dc, d.x + 10, d.y + TITLE_H + 6, &d.dir, 0x000000, None, 1);
    // entries
    let list_y = d.y + TITLE_H + 28;
    let list_h = d.h - TITLE_H - 28 - 64;
    let n = d.rows.len().min(((list_h) / ENTRY_H).max(1) as usize);
    for i in 0..n {
        let r = &d.rows[i];
        let y = list_y + (i as i32) * ENTRY_H;
        if d.sel == Some(i) { fill_rect(&mut dc, d.x + 6, y, d.x + d.w - 6, y + ENTRY_H, 0x003399ff); }
        let color = if d.sel == Some(i) { 0x00ffffff } else { 0x000000 };
        let label = if r.dir { format!("[{}]", r.name) } else { r.name.clone() };
        draw_text(&mut dc, d.x + 12, y + 3, &label, color, None, 1);
    }
    // filename edit
    let fy = d.y + d.h - 56;
    fill_rect(&mut dc, d.x + 10, fy, d.x + d.w - 10, fy + 22, 0x00ffffff);
    rect_outline(&mut dc, d.x + 10, fy, d.x + d.w - 10, fy + 22, 0x00808080, 1);
    draw_text(&mut dc, d.x + 14, fy + 4, &d.filename, 0x000000, None, 1);
    // buttons
    let (bx_ok, bx_cancel) = (d.x + d.w - 172, d.x + d.w - 88);
    let by = d.y + d.h - 28;
    for (bx, label) in [(bx_ok, "OK"), (bx_cancel, "Cancel")] {
        fill_rect(&mut dc, bx, by, bx + 78, by + 22, 0x00e1e1e1);
        rect_outline(&mut dc, bx, by, bx + 77, by + 21, 0x00808080, 1);
        let (tw, _) = crate::font::measure(label, 16);
        draw_text(&mut dc, bx + (78 - tw) / 2, by + 3, label, 0x000000, None, 1);
    }
    g.frame = dc.px;
    if let Ok(path) = std::env::var("WINDULATOR_POPUP_DUMP") {
        let mut buf: Vec<u8> = Vec::with_capacity(g.frame.len() * 3 + 16);
        buf.extend_from_slice(format!("P6\n{} {} 255\n", SCREEN_W, SCREEN_H).as_bytes());
        for &p in &g.frame { buf.push(((p >> 16) & 0xff) as u8); buf.push(((p >> 8) & 0xff) as u8); buf.push((p & 0xff) as u8); }
        let _ = sys::fs_write(&path, &buf);
    }
}

/// Geometry helpers shared by the loop (kept in one place).
fn list_geom(d: &FileDlgState) -> (i32, i32, i32) { (d.x + 6, d.y + TITLE_H + 28, d.w - 12) }
fn ok_btn(d: &FileDlgState) -> (i32, i32, i32, i32) { (d.x + d.w - 172, d.y + d.h - 28, 78, 22) }
fn cancel_btn(d: &FileDlgState) -> (i32, i32, i32, i32) { (d.x + d.w - 88, d.y + d.h - 28, 78, 22) }

pub(crate) fn run_file_dialog(owner: u64, save: bool, initial_dir: Option<&str>, default_name: &str) -> (bool, String) {
    let mut d = start_file_dialog(owner, save, initial_dir, default_name);
    {
        let mut g = k().lock().unwrap();
        g.filedlg = Some(d.clone());
        draw_file_dialog(&mut g, &d);
        if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() {
            eprintln!("[gui] FileDialog {} dir={:?} at ({},{}) {}x{} rows={}", if save { "save" } else { "open" }, d.dir, d.x, d.y, d.w, d.h, d.rows.len());
        }
    }
    loop {
        let ev = {
            let mut g = k().lock().unwrap();
            if g.quit { g.filedlg = None; return (false, String::new()); }
            if g.input_pos >= g.input_script.len() {
                // No scripted input left: behave like Cancel so headless apps
                // never hang (the old placeholder picked a file; now we could
                // also accept the typed filename; Cancel is the safe choice).
                g.filedlg = None;
                return (false, String::new());
            }
            let e = g.input_script[g.input_pos].clone();
            g.input_pos += 1;
            e
        };
        if let Some(rest) = ev.strip_prefix("click:") {
            let mut it = rest.split(',');
            let cx: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let cy: i32 = it.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let (ox, oy, ow, oh) = ok_btn(&d);
            if cx >= ox && cx < ox + ow && cy >= oy && cy < oy + oh {
                if d.sel.map(|i| d.rows[i].dir).unwrap_or(false) {
                    let name = d.rows[d.sel.unwrap()].name.clone();
                    d.dir = join_win(&d.dir, &name);
                    d.rows = read_dir_rows(&d.dir).0;
                    d.sel = None;
                } else {
                    if let Some(i) = d.sel { d.filename = d.rows[i].name.clone(); }
                    d.ok = true; d.done = true;
                    let _ = &d.filename;
                    let mut g = k().lock().unwrap(); g.filedlg = None; g.composite();
                    return (true, join_win(&d.dir, &d.filename));
                }
            } else if { let (qx, qy, qw, qh) = cancel_btn(&d); cx >= qx && cx < qx + qw && cy >= qy && cy < qy + qh } {
                let mut g = k().lock().unwrap(); g.filedlg = None; g.composite();
                return (false, String::new());
            } else {
                let (lx, ly, lw) = list_geom(&d);
                if cx >= lx && cx < lx + lw && cy >= ly {
                    let idx = ((cy - ly) / ENTRY_H) as usize;
                    if idx < d.rows.len() {
                        // A click selects the row; clicking the same row again
                        // (second click of a double-click) enters the directory.
                        let prev = d.sel;
                        d.sel = Some(idx);
                        if prev == Some(idx) && d.rows[idx].dir {
                            let name = d.rows[idx].name.clone();
                            d.dir = join_win(&d.dir, &name);
                            d.rows = read_dir_rows(&d.dir).0;
                            d.sel = None;
                        }
                    }
                }
            }
            let mut g = k().lock().unwrap();
            g.filedlg = Some(d.clone());
            draw_file_dialog(&mut g, &d);
            continue;
        } else if let Some(rest) = ev.strip_prefix("char:") {
            let c: u64 = rest.trim().parse().unwrap_or(0);
            if c >= 0x20 && c < 0x7f { d.filename.push(c as u8 as char); }
            let mut g = k().lock().unwrap(); g.filedlg = Some(d.clone()); draw_file_dialog(&mut g, &d);
            continue;
        } else if let Some(rest) = ev.strip_prefix("key:") {
            let vk: u32 = rest.trim().parse().unwrap_or(0);
            if vk == 0x0d { // Enter = OK
                if let Some(i) = d.sel { if !d.rows[i].dir { d.filename = d.rows[i].name.clone(); } }
                if d.filename.is_empty() && d.sel.map(|i| d.rows[i].dir).unwrap_or(false) {
                    let name = d.rows[d.sel.unwrap()].name.clone();
                    d.dir = join_win(&d.dir, &name);
                    d.rows = read_dir_rows(&d.dir).0; d.sel = None;
                    let mut g = k().lock().unwrap(); g.filedlg = Some(d.clone()); draw_file_dialog(&mut g, &d);
                    continue;
                }
                let full = join_win(&d.dir, &d.filename);
                let mut g = k().lock().unwrap(); g.filedlg = None; g.composite();
                return (true, full);
            } else if vk == 0x1b { // Esc = Cancel
                let mut g = k().lock().unwrap(); g.filedlg = None; g.composite();
                return (false, String::new());
            } else if vk == 0x08 { // Backspace
                d.filename.pop();
                let mut g = k().lock().unwrap(); g.filedlg = Some(d.clone()); draw_file_dialog(&mut g, &d);
                continue;
            }
            continue;
        } else {
            continue;
        }
    }
}
