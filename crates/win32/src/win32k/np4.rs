//! Small real implementations that modern GUI apps (Notepad4, ...) import
//! before they can create their main window: wide string helpers, wsprintfW,
//! system colours/metrics, theme probes, and the private-profile INI reader.
//! Previously these fell through to auto-stubs, which returned 0 and crashed
//! the apps on the first string copy.

use super::*;

extern "win64" fn k32_lstrcpy_w(dst: *mut u16, src: *const u16) -> *mut u16 {
    if dst.is_null() { return dst; }
    if src.is_null() { unsafe { *dst = 0; } return dst; }
    let mut i = 0usize;
    loop {
        let c = unsafe { *src.add(i) };
        unsafe { *dst.add(i) = c; }
        if c == 0 { break; }
        i += 1;
        if i > 0x7fff_ffff { break; }
    }
    dst
}
extern "win64" fn k32_lstrcpyn_w(dst: *mut u16, src: *const u16, n: i32) -> *mut u16 {
    if dst.is_null() || n <= 0 { return dst; }
    let max = n as usize;
    let mut i = 0usize;
    if !src.is_null() {
        while i + 1 < max {
            let c = unsafe { *src.add(i) };
            unsafe { *dst.add(i) = c; }
            if c == 0 { return dst; }
            i += 1;
        }
    }
    unsafe { *dst.add(i) = 0; }
    dst
}
extern "win64" fn k32_lstrcat_w(dst: *mut u16, src: *const u16) -> *mut u16 {
    if dst.is_null() || src.is_null() { return dst; }
    let mut n = 0usize;
    while unsafe { *dst.add(n) } != 0 { n += 1; }
    k32_lstrcpy_w(unsafe { dst.add(n) }, src);
    dst
}
extern "win64" fn k32_lstrcmp_w(a: *const u16, b: *const u16) -> i32 {
    let mut i = 0usize;
    loop {
        let ca = if a.is_null() { 0 } else { unsafe { *a.add(i) } };
        let cb = if b.is_null() { 0 } else { unsafe { *b.add(i) } };
        if ca != cb { return if ca < cb { -1 } else { 1 }; }
        if ca == 0 { return 0; }
        i += 1;
    }
}
extern "win64" fn k32_lstrcmpi_w(a: *const u16, b: *const u16) -> i32 {
    let mut i = 0usize;
    loop {
        let ca = if a.is_null() { 0 } else { unsafe { *a.add(i) } };
        let cb = if b.is_null() { 0 } else { unsafe { *b.add(i) } };
        let la = if (ca as u32) < 128 { (ca as u32) | 32 } else { ca as u32 };
        let lb = if (cb as u32) < 128 { (cb as u32) | 32 } else { cb as u32 };
        if la != lb { return if la < lb { -1 } else { 1 }; }
        if ca == 0 { return 0; }
        i += 1;
    }
}
extern "win64" fn k32_lstrlen_a(s: *const u8) -> i32 {
    if s.is_null() { return 0; }
    let mut n = 0i32;
    unsafe { while *s.add(n as usize) != 0 { n += 1; } }
    n
}
extern "win64" fn k32_lstrcpy_a(dst: *mut u8, src: *const u8) -> *mut u8 {
    if dst.is_null() { return dst; }
    if src.is_null() { unsafe { *dst = 0; } return dst; }
    let mut i = 0usize;
    loop {
        let c = unsafe { *src.add(i) };
        unsafe { *dst.add(i) = c; }
        if c == 0 { break; }
        i += 1;
    }
    dst
}

#[repr(C)]
struct VaList { gp: [u64; 4], idx: usize, overflow: *const u64 }

fn next_arg(va: &mut VaList) -> u64 {
    if va.idx < 4 {
        let v = va.gp[va.idx]; va.idx += 1; v
    } else {
        let v = unsafe { *va.overflow.add(va.idx - 4) };
        va.idx += 1;
        v
    }
}

/// wsprintfW: Win64 varargs.  A small assembly trampoline captures the
/// register home area (rcx..r9) and the caller's stack arguments, then calls
/// the Rust formatter.
core::arch::global_asm!(r#"
.globl windulator_wsprintf_w
.type windulator_wsprintf_w,@function
windulator_wsprintf_w:
    sub rsp, 56
    mov [rsp+32], r8
    mov [rsp+40], r9
    lea r9, [rsp+96]
    lea r8, [rsp+32]
    call windulator_wsprintf_impl
    add rsp, 56
    ret
"#);

extern "C" { fn windulator_wsprintf_w(buf: *mut u16, fmt: *const u16) -> i32; }

/// gp[0]=r8, gp[1]=r9 (the first two args buf/fmt were consumed by the
/// trampoline); stack points at the 5th argument and beyond.
#[no_mangle]
pub extern "win64" fn windulator_wsprintf_impl(buf: *mut u16, fmt: *const u16, gp: *const u64, stack: *const u64) -> i32 {
    if buf.is_null() || fmt.is_null() { return 0; }
    let mut va = VaList { gp: [0, 0, unsafe { *gp }, unsafe { *gp.add(1) }], idx: 2, overflow: stack };
    let f = win64_wstr(fmt);
    let out = format_wsprintf(&f, &mut va);
    let w: Vec<u16> = out.encode_utf16().chain(Some(0)).collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); }
    (w.len() - 1) as i32
}

fn format_wsprintf(fmt: &str, va: &mut VaList) -> String {
    let mut out = String::new();
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] != '%' { out.push(chars[i]); i += 1; continue; }
        i += 1;
        if i >= chars.len() { break; }
        if chars[i] == '%' { out.push('%'); i += 1; continue; }
        let mut zero = false; let mut left = false; let mut width = 0usize;
        while i < chars.len() && (chars[i] == '-' || chars[i] == '0' || chars[i] == ' ' || chars[i] == '#' || chars[i] == '+') {
            match chars[i] { '-' => left = true, '0' => zero = true, _ => {} }
            i += 1;
        }
        while i < chars.len() && chars[i].is_ascii_digit() {
            width = width * 10 + (chars[i] as usize - '0' as usize); i += 1;
        }
        // precision / length modifiers: skip
        while i < chars.len() && (chars[i] == '.' || chars[i] == 'l' || chars[i] == 'h' || chars[i] == 'I' || chars[i].is_ascii_digit()) { i += 1; }
        if i >= chars.len() { break; }
        let spec = chars[i]; i += 1;
        let mut s = match spec {
            's' => { let p = next_arg(va) as *const u16; win64_wstr(p) }
            'S' | 'c' | 'C' => {
                let v = next_arg(va);
                if spec == 'c' || spec == 'C' { ((v as u32 & 0xffff) as u8 as char).to_string() }
                else { win64_wstr(v as *const u16) }
            }
            'd' | 'i' => { let v = next_arg(va) as i32; v.to_string() }
            'u' => { let v = next_arg(va) as u32; v.to_string() }
            'x' => { let v = next_arg(va) as u32; format!("{:x}", v) }
            'X' => { let v = next_arg(va) as u32; format!("{:X}", v) }
            'p' => { let v = next_arg(va); format!("{:016X}", v) }
            _ => { let v = next_arg(va); format!("{}", v) }
        };
        if s.len() < width {
            let pad = width - s.len();
            if left { for _ in 0..pad { s.push(' '); } }
            else if zero { let mut p = String::new(); for _ in 0..pad { p.push('0'); } s = format!("{}{}", p, s); }
            else { let mut p = String::new(); for _ in 0..pad { p.push(' '); } s = format!("{}{}", p, s); }
        }
        out.push_str(&s);
    }
    out
}

// ---- private profile / path helpers ----------------------------------------

fn read_ini(path: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(t) = std::fs::read_to_string(path) {
        for line in t.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with(';') || l.starts_with('#') || l.starts_with('[') { continue; }
            if let Some(eq) = l.find('=') {
                out.push((l[..eq].trim().to_string(), l[eq + 1..].trim().to_string()));
            }
        }
    }
    out
}
extern "win64" fn k32_get_private_profile_section_w(app: *const u16, buf: *mut u16, size: u32, file: *const u16) -> u32 {
    if buf.is_null() || size == 0 { return 0; }
    let path = win64_wstr(file);
    let sec = win64_wstr(app);
    let mut data = String::new();
    if let Ok(t) = std::fs::read_to_string(&path) {
        let mut in_sec = false;
        for line in t.lines() {
            let l = line.trim();
            if l.starts_with('[') && l.ends_with(']') {
                in_sec = l[1..l.len() - 1].eq_ignore_ascii_case(&sec);
                continue;
            }
            if in_sec && !l.is_empty() && !l.starts_with(';') {
                data.push_str(l); data.push('\0');
            }
        }
    }
    data.push('\0');
    let w: Vec<u16> = data.encode_utf16().collect();
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}
extern "win64" fn k32_get_private_profile_string_w(app: *const u16, key: *const u16, def: *const u16, buf: *mut u16, size: u32, file: *const u16) -> u32 {
    if buf.is_null() || size == 0 { return 0; }
    let path = win64_wstr(file);
    let sec = win64_wstr(app);
    let key_s = win64_wstr(key);
    let mut found: Option<String> = None;
    if let Ok(t) = std::fs::read_to_string(&path) {
        let mut in_sec = false;
        for line in t.lines() {
            let l = line.trim();
            if l.starts_with('[') && l.ends_with(']') { in_sec = l[1..l.len() - 1].eq_ignore_ascii_case(&sec); continue; }
            if in_sec {
                if let Some(eq) = l.find('=') {
                    if l[..eq].trim().eq_ignore_ascii_case(&key_s) { found = Some(l[eq + 1..].trim().to_string()); }
                }
            }
        }
    }
    let s = found.unwrap_or_else(|| win64_wstr(def));
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    n as u32
}

/// shlwapi Str* string helpers: StrChrW, StrStrW, StrTrimW.
extern "win64" fn shlw_str_chr_w(s: *const u16, c: u16) -> *mut u16 {
    if s.is_null() { return core::ptr::null_mut(); }
    let mut i = 0usize;
    loop {
        let ch = unsafe { *s.add(i) };
        if ch == c { return unsafe { s.add(i) as *mut u16 }; }
        if ch == 0 { return core::ptr::null_mut(); }
        i += 1;
    }
}
extern "win64" fn shlw_str_str_w(hay: *const u16, needle: *const u16) -> *mut u16 {
    if hay.is_null() || needle.is_null() { return core::ptr::null_mut(); }
    let h = win64_wstr(hay); let n = win64_wstr(needle);
    if n.is_empty() { return hay as *mut u16; }
    if let Some(pos) = h.find(&n) {
        let off = h[..pos].encode_utf16().count();
        return unsafe { hay.add(off) as *mut u16 };
    }
    core::ptr::null_mut()
}
extern "win64" fn shlw_str_trim_w(s: *mut u16) -> *mut u16 {
    if s.is_null() { return s; }
    let t = win64_wstr(s);
    let trimmed = t.trim();
    let w: Vec<u16> = trimmed.encode_utf16().chain(Some(0)).collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), s, w.len()); }
    s
}

/// uxtheme probes: report the classic (non-themed) look.
extern "win64" fn uxtheme_is_app_themed() -> i32 { 0 }
extern "win64" fn uxtheme_is_theme_active() -> i32 { 0 }
extern "win64" fn uxtheme_is_theme_service_active() -> i32 { 0 }
extern "win64" fn uxtheme_is_dark_mode_allowed_for_app() -> i32 { 0 }
extern "win64" fn uxtheme_open_theme_data(_hwnd: HWND) -> u64 { 0 }
extern "win64" fn uxtheme_close_theme_data(_h: u64) -> i32 { 1 }

/// gdi32 / user32 misc probes Notepad4 needs at startup.
extern "win64" fn gdi_translate_charset_info(_cs: *mut u8, _def: u32, _out: *mut u8) -> i32 { 1 }
extern "win64" fn gdi_enum_font_families_ex_w(_dc: HDC, _lf: *mut u8, _proc: u64, _l: i64, _f: u32) -> i32 { 1 }
extern "win64" fn u32_get_dpi_for_system() -> u32 { 96 }
extern "win64" fn u32_get_dpi_for_window(_hwnd: HWND) -> u32 { 96 }
extern "win64" fn u32_get_caret_blink_time() -> u32 { 530 }

// ---- misc kernel32 / user32 / shlwapi helpers Notepad4 calls at startup ----

extern "win64" fn k32_mul_div(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 { return -1; }
    let r = (a as i64 * b as i64 + if c as i64 >= 0 { (c as i64) / 2 } else { -((c as i64) / 2) }) / c as i64;
    r as i32
}
extern "win64" fn k32_get_system_default_locale_name(buf: *mut u16, size: i32) -> i32 {
    if buf.is_null() || size <= 0 { return 0; }
    let s: Vec<u16> = "en-US".encode_utf16().collect();
    let n = s.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), buf, n); *buf.add(n) = 0; }
    (n + 1) as i32
}
extern "win64" fn k32_get_private_profile_int_w(app: *const u16, key: *const u16, def: i32, file: *const u16) -> u32 {
    let mut buf = [0u16; 64];
    let n = k32_get_private_profile_string_w(app, key, core::ptr::null(), buf.as_mut_ptr(), 64, file);
    if n == 0 { return def as u32; }
    let s = String::from_utf16_lossy(&buf[..n as usize]);
    s.trim().parse::<i32>().map(|v| v as u32).unwrap_or(def as u32)
}
extern "win64" fn u32_is_clipboard_format_available(fmt: u32) -> i32 {
    let g = k().lock().unwrap();
    if g.clipboard_formats.contains_key(&fmt) { 1 } else { 0 }
}
extern "win64" fn u32_get_system_metrics_for_dpi(idx: i32, _dpi: u32) -> i32 {
    match idx { 0 => 1024, 1 => 768, 4 => 23, 5 => 23, 32 => 1, 33 => 1, _ => 0 }
}
extern "win64" fn u32_copy_image(_h: u64, _typ: u32, _cx: i32, _cy: i32, _flags: u32) -> u64 { 0 }
extern "win64" fn u32_get_update_rgn(hwnd: HWND, rgn: u64, _erase: i32) -> i32 {
    // No pending update region: report SIMPLEREGION/error-ish 0 after clearing.
    let _ = (hwnd, rgn);
    0
}
extern "win64" fn shlw_str_format_byte_size_w(size: i64, buf: *mut u16, _chars: u32) -> *mut u16 {
    if buf.is_null() { return buf; }
    let s = if size >= 1 << 30 { format!("{:.1} GB", size as f64 / (1u64 << 30) as f64) }
            else if size >= 1 << 20 { format!("{:.1} MB", size as f64 / (1u64 << 20) as f64) }
            else if size >= 1 << 10 { format!("{:.1} KB", size as f64 / 1024.0) }
            else { format!("{size} bytes") };
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()); }
    buf
}
extern "win64" fn shell_set_app_user_model_id(_id: *const u16) -> i32 { 0 }

// ---- path helpers (Notepad4 file open path) --------------------------------

extern "win64" fn shlw_path_is_unc_w(path: *const u16) -> i32 {
    let s = win64_wstr(path);
    if s.starts_with("\\\\") || s.starts_with("//") { 1 } else { 0 }
}
extern "win64" fn shlw_path_get_drive_number_w(path: *const u16) -> i32 {
    let s = win64_wstr(path);
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        (b[0].to_ascii_uppercase() - b'A') as i32
    } else { -1 }
}
extern "win64" fn shlw_path_is_root_w(path: *const u16) -> i32 {
    let s = win64_wstr(path);
    let b = s.as_bytes();
    let root = (b.len() == 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
        || (b.len() == 1 && (b[0] == b'\\' || b[0] == b'/'))
        || s == "\\";
    if root { 1 } else { 0 }
}
extern "win64" fn k32_get_long_path_name_w(short: *const u16, long: *mut u16, size: u32) -> u32 {
    let s = win64_wstr(short);
    if long.is_null() || size == 0 { return (s.encode_utf16().count() + 1) as u32; }
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), long, n); *long.add(n) = 0; }
    n as u32
}
extern "win64" fn shell_add_to_recent_docs(_flags: u32, _data: *const c_void) {}

/// Direct2D / DirectWrite / D3D11 / DXGI: report failure (E_FAIL) instead of
/// leaving an auto-stub's S_OK + null factory behind.  Scintilla (Notepad4)
/// checks SUCCEEDED(hr) and then dereferences the factory pointer, so a
/// "successful" null factory crashes; E_FAIL makes it fall back to GDI.
extern "win64" fn d2d1_create_factory(_ft: u32, _riid: *const u8, _opts: *const u8, factory: *mut *mut u8) -> i32 {
    if !factory.is_null() { unsafe { *factory = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}
extern "win64" fn dwrite_create_factory(_ft: u32, _iid: *const u8, factory: *mut *mut u8) -> i32 {
    if !factory.is_null() { unsafe { *factory = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}
extern "win64" fn d3d11_create_device(_adapter: *mut u8, _driver: u32, _sw: *mut u8, _flags: u32,
    _levels: *const u32, _num_levels: u32, _sdk: u32, device: *mut *mut u8, _ctx: *mut *mut u8, _flevel: *mut u32) -> i32 {
    if !device.is_null() { unsafe { *device = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}
extern "win64" fn dxgi_create_factory1(_riid: *const u8, factory: *mut *mut u8) -> i32 {
    if !factory.is_null() { unsafe { *factory = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}

// ---- comctl32 / shell32 ordinal imports (Notepad4, Explorer-style apps) ----

/// Window subclass chain: (hwnd, subclass proc, ref data) stored in a list.
static SUBCLASSES: std::sync::Mutex<Vec<(u64, u64, u64)>> = std::sync::Mutex::new(Vec::new());

extern "win64" fn comctl_set_window_subclass(hwnd: HWND, proc: u64, id: u64, data: u64) -> i32 {
    let h = hwnd as u64;
    let mut g = SUBCLASSES.lock().unwrap();
    g.retain(|x| !(x.0 == h && x.2 == id));
    g.push((h, proc, id));
    // Remember the previous window proc as the subclass's "original" in data slot.
    let _ = data;
    1
}
extern "win64" fn comctl_get_window_subclass(hwnd: HWND, out_proc: *mut u64, id: u64, out_data: *mut u64) -> i32 {
    let h = hwnd as u64;
    let g = SUBCLASSES.lock().unwrap();
    if let Some((_, proc, _)) = g.iter().find(|x| x.0 == h && x.2 == id) {
        if !out_proc.is_null() { unsafe { *out_proc = *proc; } }
        if !out_data.is_null() { unsafe { *out_data = 0; } }
        return 1;
    }
    0
}
extern "win64" fn comctl_remove_window_subclass(hwnd: HWND, proc: u64, id: u64) -> i32 {
    let h = hwnd as u64;
    let mut g = SUBCLASSES.lock().unwrap();
    let n = g.len();
    g.retain(|x| !(x.0 == h && x.1 == proc && x.2 == id));
    if g.len() != n { 1 } else { 0 }
}
extern "win64" fn comctl_def_subclass_proc(hwnd: HWND, msg: u32, wparam: u64, lparam: i64) -> i64 {
    // Fall through to the window's own proc (or DefWindowProc).
    let proc = k().lock().unwrap().windows.get(&(hwnd as u64)).map(|w| w.proc).unwrap_or(0);
    if proc != 0 { call_wndproc(proc, hwnd as u64, msg, wparam, lparam) }
    else { def_window_proc_inner(hwnd as u64, msg, wparam, lparam) }
}
extern "win64" fn comctl_load_icon_metric(inst: u64, name: *const u16, _type: i32, out: *mut u64) -> i32 {
    let h = crate::rsrc::crt_load_icon_w(inst, name);
    let h = if h != 0 { h } else { name as u64 };
    if !out.is_null() { unsafe { *out = h; } }
    if h != 0 { 0 } else { 0x8000_4005u32 as i32 }
}
extern "win64" fn comctl_load_icon_scale_down(inst: u64, name: *const u16, _cx: i32, _cy: i32, out: *mut u64) -> i32 {
    comctl_load_icon_metric(inst, name, 1, out)
}
extern "win64" fn comctl_create_mapped_bitmap(inst: u64, id: i32, _flags: u32, _cmap: *const u8, _n: i32) -> u64 {
    crate::rsrc::crt_load_bitmap_w(inst, id as u64 as *const u16)
}

/// shell32 ordinal 190: ILCreateFromPathW -> a synthetic PIDL (we return a
/// heap copy of the path as an "item id list"; ILFree frees it).
extern "win64" fn shell_il_create_from_path_w(path: *const u16) -> *mut u8 {
    let s = win64_wstr(path);
    let bytes = s.as_bytes();
    let p = unsafe { libc_malloc(bytes.len() + 1) };
    if p.is_null() { return core::ptr::null_mut(); }
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()); *p.add(bytes.len()) = 0; }
    p
}
extern "win64" fn shell_il_free(pidl: *mut u8) { if !pidl.is_null() { unsafe { libc_free(pidl); } } }
/// shell32 ordinal 180: SHGetNewLinkInfoW - minimal: report success for a
/// path and return the target itself as the link name.
extern "win64" fn shell_sh_get_new_link_info_w(psz_folder: *const u16, psz_path: *const u16, psz_name: *mut u16, _must_exist: *mut i32, _flags: u32) -> i32 {
    let folder = win64_wstr(psz_folder);
    let path = win64_wstr(psz_path);
    let name = if !folder.is_empty() {
        let f = folder.trim_end_matches(['\\', '/']);
        let base = path.rsplit(['\\', '/']).next().unwrap_or(&path);
        format!("{f}\\{base}.lnk")
    } else { path };
    if !psz_name.is_null() {
        let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), psz_name, w.len()); }
    }
    1
}
extern "win64" fn libc_malloc(n: usize) -> *mut u8 { extern "C" { fn malloc(n: usize) -> *mut u8; } unsafe { malloc(n) } }
extern "win64" fn libc_free(p: *mut u8) { extern "C" { fn free(p: *mut u8); } unsafe { free(p) } }

pub fn compat_exports() -> Vec<(&'static str, &'static str, usize)> {
    vec![
        // (dll, name, addr) is built below; tuple order kept simple: (dll, name, addr)
        ("kernel32.dll", "lstrcpyW", k32_lstrcpy_w as usize),
        ("kernel32.dll", "lstrcpynW", k32_lstrcpyn_w as usize),
        ("kernel32.dll", "lstrcatW", k32_lstrcat_w as usize),
        ("kernel32.dll", "lstrcmpW", k32_lstrcmp_w as usize),
        ("kernel32.dll", "lstrcmpiW", k32_lstrcmpi_w as usize),
        ("kernel32.dll", "lstrlenA", k32_lstrlen_a as usize),
        ("kernel32.dll", "lstrcpyA", k32_lstrcpy_a as usize),
        ("kernel32.dll", "GetPrivateProfileSectionW", k32_get_private_profile_section_w as usize),
        ("kernel32.dll", "GetPrivateProfileStringW", k32_get_private_profile_string_w as usize),
        ("user32.dll", "wsprintfW", windulator_wsprintf_w as usize),
        ("user32.dll", "GetDpiForSystem", u32_get_dpi_for_system as usize),
        ("user32.dll", "GetDpiForWindow", u32_get_dpi_for_window as usize),
        ("user32.dll", "GetCaretBlinkTime", u32_get_caret_blink_time as usize),
        ("user32.dll", "GetSysColor", gdi_get_sys_color as usize),
        ("shlwapi.dll", "StrChrW", shlw_str_chr_w as usize),
        ("shlwapi.dll", "StrStrW", shlw_str_str_w as usize),
        ("shlwapi.dll", "StrTrimW", shlw_str_trim_w as usize),
        ("gdi32.dll", "TranslateCharsetInfo", gdi_translate_charset_info as usize),
        ("gdi32.dll", "EnumFontFamiliesExW", gdi_enum_font_families_ex_w as usize),
        ("uxtheme.dll", "IsAppThemed", uxtheme_is_app_themed as usize),
        ("uxtheme.dll", "IsThemeActive", uxtheme_is_theme_active as usize),
        ("uxtheme.dll", "IsThemeServiceActive", uxtheme_is_theme_service_active as usize),
        ("uxtheme.dll", "IsDarkModeAllowedForApp", uxtheme_is_dark_mode_allowed_for_app as usize),
        ("uxtheme.dll", "OpenThemeData", uxtheme_open_theme_data as usize),
        ("uxtheme.dll", "CloseThemeData", uxtheme_close_theme_data as usize),
        ("d2d1.dll", "D2D1CreateFactory", d2d1_create_factory as usize),
        ("dwrite.dll", "DWriteCreateFactory", dwrite_create_factory as usize),
        ("d3d11.dll", "D3D11CreateDevice", d3d11_create_device as usize),
        ("dxgi.dll", "CreateDXGIFactory1", dxgi_create_factory1 as usize),
        ("comctl32.dll", "SetWindowSubclass", comctl_set_window_subclass as usize),
        ("comctl32.dll", "#410", comctl_set_window_subclass as usize),
        ("comctl32.dll", "GetWindowSubclass", comctl_get_window_subclass as usize),
        ("comctl32.dll", "#411", comctl_get_window_subclass as usize),
        ("comctl32.dll", "RemoveWindowSubclass", comctl_remove_window_subclass as usize),
        ("comctl32.dll", "#412", comctl_remove_window_subclass as usize),
        ("comctl32.dll", "DefSubclassProc", comctl_def_subclass_proc as usize),
        ("comctl32.dll", "#413", comctl_def_subclass_proc as usize),
        ("comctl32.dll", "LoadIconMetric", comctl_load_icon_metric as usize),
        ("comctl32.dll", "#380", comctl_load_icon_metric as usize),
        ("comctl32.dll", "LoadIconWithScaleDown", comctl_load_icon_scale_down as usize),
        ("comctl32.dll", "#381", comctl_load_icon_scale_down as usize),
        ("comctl32.dll", "CreateMappedBitmap", comctl_create_mapped_bitmap as usize),
        ("comctl32.dll", "#8", comctl_create_mapped_bitmap as usize),
        ("shell32.dll", "ILCreateFromPathW", shell_il_create_from_path_w as usize),
        ("shell32.dll", "#190", shell_il_create_from_path_w as usize),
        ("shell32.dll", "ILFree", shell_il_free as usize),
        ("shell32.dll", "SHGetNewLinkInfoW", shell_sh_get_new_link_info_w as usize),
        ("shell32.dll", "#180", shell_sh_get_new_link_info_w as usize),
        ("kernel32.dll", "MulDiv", k32_mul_div as usize),
        ("kernel32.dll", "GetSystemDefaultLocaleName", k32_get_system_default_locale_name as usize),
        ("kernel32.dll", "GetPrivateProfileIntW", k32_get_private_profile_int_w as usize),
        ("user32.dll", "IsClipboardFormatAvailable", u32_is_clipboard_format_available as usize),
        ("user32.dll", "GetSystemMetricsForDpi", u32_get_system_metrics_for_dpi as usize),
        ("user32.dll", "CopyImage", u32_copy_image as usize),
        ("user32.dll", "GetUpdateRgn", u32_get_update_rgn as usize),
        ("shlwapi.dll", "StrFormatByteSizeW", shlw_str_format_byte_size_w as usize),
        ("shell32.dll", "SetCurrentProcessExplicitAppUserModelID", shell_set_app_user_model_id as usize),
        ("shlwapi.dll", "PathIsUNCW", shlw_path_is_unc_w as usize),
        ("shlwapi.dll", "PathGetDriveNumberW", shlw_path_get_drive_number_w as usize),
        ("shlwapi.dll", "PathIsRootW", shlw_path_is_root_w as usize),
        ("kernel32.dll", "GetLongPathNameW", k32_get_long_path_name_w as usize),
        ("shell32.dll", "SHAddToRecentDocs", shell_add_to_recent_docs as usize),
    ]
}
