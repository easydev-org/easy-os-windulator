//! Real shell32 / shlwapi / version.dll surface.
//!
//! * `shlwapi` path helpers (`PathCombineW`, `PathFileExistsW`,
//!   `PathRemoveFileSpecW`, `PathFindFileNameW`, `PathStripPathW`,
//!   `PathIsRelative*`, `PathAddBackslash*`, `PathRemoveBackslash*`,
//!   `PathFindExtensionW`, `PathRenameExtensionW`, `PathCanonicalizeW`,
//!   `PathAppendW`, `PathIsDirectoryW`, `CharLower*`, `CharUpper*`,
//!   `StrStrIW`, `StrCmpIW`, ...).
//! * `shell32` (`SHGetFolderPathW`, `SHGetKnownFolderPath`, `ShellExecuteW`,
//!   `ShellExecuteExW`, `SHFileOperationW`, `SHCreateDirectoryExW`,
//!   `SHGetSpecialFolderPathW`, `IsUserAnAdmin`, `CommandLineToArgvW`).
//! * `version.dll` (`GetFileVersionInfoSizeW`, `GetFileVersionInfoW`,
//!   `VerQueryValueW`, `GetFileVersionInfoSizeA`, `GetFileVersionInfoA`):
//!   reads the `VS_VERSION_INFO` resource (`RT_VERSION` = 16) from the
//!   PE file on disk.

use core::ffi::c_void;
use std::collections::HashMap;

type HANDLE = *mut c_void;

unsafe fn wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    while *p.add(n) != 0 { n += 1; }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
}
unsafe fn cstr(p: *const u8) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    while *p.add(n) != 0 { n += 1; }
    String::from_utf8_lossy(core::slice::from_raw_parts(p, n)).into_owned()
}
fn write_wstr(dst: *mut u16, s: &str) {
    if dst.is_null() { return; }
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len()); *dst.add(w.len()) = 0; }
}
fn write_cstr(dst: *mut u8, s: &str) {
    if dst.is_null() { return; }
    let b = s.as_bytes();
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), dst, b.len()); *dst.add(b.len()) = 0; }
}

/// Windows path -> host path (drive-relative, backslash normalized), matching
/// the rest of windulator's file layer (C:\x -> /x under the host root).
fn win_to_host(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        s = s[2..].to_string();
        if s.is_empty() { s = "/".into(); }
        if !s.starts_with('/') { s.insert(0, '/'); }
    }
    s
}
fn host_exists(p: &str) -> bool {
    let h = win_to_host(p);
    if std::path::Path::new(&h).exists() { return true; }
    // Also try under the desktop root (C:\... -> <root>/C:/...).
    let alt = windulator_desktop::host_path(p);
    std::path::Path::new(&alt).exists()
}
fn host_isdir(p: &str) -> bool {
    let h = win_to_host(p);
    if std::path::Path::new(&h).is_dir() { return true; }
    std::path::Path::new(&windulator_desktop::host_path(p)).is_dir()
}

// ---- shlwapi path helpers ---------------------------------------------------

fn is_sep(c: char) -> bool { c == '\\' || c == '/' }
fn strip_trailing_sep(s: &str) -> &str {
    let t = s.trim_end_matches(['\\', '/']);
    if t.is_empty() { s } else { t }
}
/// Combine two Windows path fragments the way PathCombineW does: if `b` is
/// absolute, return `b`; otherwise join with a single separator.
fn path_combine(a: &str, b: &str) -> String {
    if b.starts_with('\\') || b.starts_with('/') || (b.len() >= 2 && b.as_bytes()[1] == b':') {
        return b.to_string();
    }
    if a.is_empty() { return b.to_string(); }
    let a = strip_trailing_sep(a);
    format!("{a}\\{b}")
}
fn path_remove_file_spec(p: &str) -> String {
    let s = strip_trailing_sep(p);
    match s.rfind(['\\', '/']) {
        Some(0) => s[..1].to_string(),
        Some(i) => {
            // Keep drive root "C:" without trailing slash.
            let t = s[..i].to_string();
            if t.len() == 2 && t.as_bytes()[1] == b':' { t } else { t }
        }
        None => String::new(),
    }
}
fn path_find_file_name(p: &str) -> String {
    let s = strip_trailing_sep(p);
    match s.rfind(['\\', '/']) { Some(i) => s[i + 1..].to_string(), None => s.to_string() }
}
fn path_find_extension(p: &str) -> String {
    let f = path_find_file_name(p);
    match f.rfind('.') { Some(i) => f[i..].to_string(), None => String::new() }
}
fn path_rename_extension(p: &str, ext: &str) -> String {
    let base = match p.rfind(['\\', '/']) { Some(i) => &p[..=i], None => "" };
    let file = &p[base.len()..];
    let stem = match file.rfind('.') { Some(i) => &file[..i], None => file };
    let ext = ext.trim_start_matches('.');
    if ext.is_empty() { format!("{base}{stem}") } else { format!("{base}{stem}.{ext}") }
}
fn path_add_backslash(p: &str) -> String {
    if p.is_empty() || p.ends_with('\\') || p.ends_with('/') { p.to_string() } else { format!("{p}\\") }
}
fn path_remove_backslash(p: &str) -> String {
    if p.len() > 1 && (p.ends_with('\\') || p.ends_with('/')) { p[..p.len() - 1].to_string() } else { p.to_string() }
}
fn path_canonicalize(p: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let drive = if p.len() >= 2 && p.as_bytes()[1] == b':' { Some(p[..2].to_string()) } else { None };
    let rest = if drive.is_some() { &p[2..] } else { p };
    let absolute = rest.starts_with('\\') || rest.starts_with('/');
    for part in rest.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => { if !out.is_empty() && out.last().map(|x| x != "..").unwrap_or(false) { out.pop(); } else if !absolute { out.push("..".into()); } }
            x => out.push(x.to_string()),
        }
    }
    let mut s = String::new();
    if let Some(d) = drive { s.push_str(&d); }
    if absolute { s.push('\\'); }
    s.push_str(&out.join("\\"));
    s
}
fn path_is_relative(p: &str) -> bool {
    if p.is_empty() { return true; }
    let b = p.as_bytes();
    if b[0] == b'\\' || b[0] == b'/' { return false; }
    if b.len() >= 2 && b[1] == b':' { return false; }
    true
}

pub extern "win64" fn shlw_path_combine_w(out: *mut u16, a: *const u16, b: *const u16) -> *mut u16 {
    if out.is_null() { return core::ptr::null_mut(); }
    let (sa, sb) = unsafe { (wstr(a), wstr(b)) };
    let r = path_combine(&sa, &sb);
    write_wstr(out, &r);
    out
}
pub extern "win64" fn shlw_path_combine_a(out: *mut u8, a: *const u8, b: *const u8) -> *mut u8 {
    if out.is_null() { return core::ptr::null_mut(); }
    let (sa, sb) = unsafe { (cstr(a), cstr(b)) };
    let r = path_combine(&sa, &sb);
    write_cstr(out, &r);
    out
}
pub extern "win64" fn shlw_path_file_exists_w(p: *const u16) -> i32 {
    let s = unsafe { wstr(p) };
    if s.is_empty() { return 0; }
    if host_exists(&s) { 1 } else { 0 }
}
pub extern "win64" fn shlw_path_file_exists_a(p: *const u8) -> i32 {
    let s = unsafe { cstr(p) };
    if s.is_empty() { return 0; }
    if host_exists(&s) { 1 } else { 0 }
}
pub extern "win64" fn shlw_path_is_directory_w(p: *const u16) -> i32 {
    let s = unsafe { wstr(p) };
    if host_isdir(&s) { 1 } else { 0 }
}
pub extern "win64" fn shlw_path_remove_file_spec_w(p: *mut u16) -> i32 {
    if p.is_null() { return 0; }
    let s = unsafe { wstr(p) };
    let r = path_remove_file_spec(&s);
    write_wstr(p, &r);
    if r.is_empty() { 0 } else { 1 }
}
pub extern "win64" fn shlw_path_remove_file_spec_a(p: *mut u8) -> i32 {
    if p.is_null() { return 0; }
    let s = unsafe { cstr(p) };
    let r = path_remove_file_spec(&s);
    write_cstr(p, &r);
    if r.is_empty() { 0 } else { 1 }
}
pub extern "win64" fn shlw_path_find_file_name_w(p: *const u16) -> *mut u16 {
    if p.is_null() { return core::ptr::null_mut(); }
    let s = unsafe { wstr(p) };
    let off = s.rfind(['\\', '/']).map(|i| i + 1).unwrap_or(0);
    unsafe { (p as *mut u16).add(off) }
}
pub extern "win64" fn shlw_path_find_extension_w(p: *const u16) -> *mut u16 {
    if p.is_null() { return core::ptr::null_mut(); }
    let s = unsafe { wstr(p) };
    match s.rfind('.') { Some(i) => unsafe { (p as *mut u16).add(i) }, None => core::ptr::null_mut() }
}
pub extern "win64" fn shlw_path_rename_extension_w(p: *mut u16, ext: *const u16) -> i32 {
    if p.is_null() { return 0; }
    let s = unsafe { wstr(p) };
    let e = unsafe { wstr(ext) };
    let r = path_rename_extension(&s, &e);
    write_wstr(p, &r);
    1
}
pub extern "win64" fn shlw_path_add_backslash_w(p: *mut u16) -> *mut u16 {
    if p.is_null() { return p; }
    let s = unsafe { wstr(p) };
    let r = path_add_backslash(&s);
    write_wstr(p, &r);
    p
}
pub extern "win64" fn shlw_path_remove_backslash_w(p: *mut u16) -> i32 {
    if p.is_null() { return 0; }
    let s = unsafe { wstr(p) };
    let r = path_remove_backslash(&s);
    write_wstr(p, &r);
    if r.len() < s.len() { 1 } else { 0 }
}
pub extern "win64" fn shlw_path_canonicalize_w(dst: *mut u16, src: *const u16) -> i32 {
    if src.is_null() || dst.is_null() { return 0; }
    let s = unsafe { wstr(src) };
    let r = path_canonicalize(&s);
    write_wstr(dst, &r);
    1
}
pub extern "win64" fn shlw_path_append_w(p: *mut u16, more: *const u16) -> i32 {
    if p.is_null() || more.is_null() { return 0; }
    let s = unsafe { wstr(p) };
    let m = unsafe { wstr(more) };
    let r = path_combine(&s, &m);
    write_wstr(p, &r);
    1
}
pub extern "win64" fn shlw_path_is_relative_a(p: *const u8) -> i32 {
    let s = unsafe { cstr(p) };
    if path_is_relative(&s) { 1 } else { 0 }
}
pub extern "win64" fn shlw_path_is_relative_w(p: *const u16) -> i32 {
    let s = unsafe { wstr(p) };
    if path_is_relative(&s) { 1 } else { 0 }
}
pub extern "win64" fn shlw_path_is_relative_w2(p: *const u16, _p2: *mut u16) -> i32 { shlw_path_is_relative_w(p) }
/// Windows CharLowerW/CharUpperW semantics: when the HIGH word of the argument
/// is zero the value is a single character, not a string pointer (the result is
/// returned as the pointer value); otherwise it is a NUL-terminated string
/// modified in place and returned.
fn lower_w_char(c: u16) -> u16 { if (65..=90).contains(&c) { c + 32 } else { c } }
fn upper_w_char(c: u16) -> u16 { if (97..=122).contains(&c) { c - 32 } else { c } }
pub extern "win64" fn shlw_char_lower_w(p: *mut u16) -> *mut u16 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { return lower_w_char(v as u16) as usize as *mut u16; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); let n = lower_w_char(c); if n != c { *p.add(i) = n; } i += 1; } }
    p
}
pub extern "win64" fn shlw_char_lower_a(p: *mut u8) -> *mut u8 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { let c = v as u8; let n = if c.is_ascii_uppercase() { c + 32 } else { c }; return n as usize as *mut u8; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); let n = if c.is_ascii_uppercase() { c + 32 } else { c }; if n != c { *p.add(i) = n; } i += 1; } }
    p
}
pub extern "win64" fn shlw_char_upper_w(p: *mut u16) -> *mut u16 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { return upper_w_char(v as u16) as usize as *mut u16; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); let n = upper_w_char(c); if n != c { *p.add(i) = n; } i += 1; } }
    p
}
pub extern "win64" fn shlw_char_upper_a(p: *mut u8) -> *mut u8 {
    let v = p as usize as u64;
    if v == 0 { return p; }
    if (v >> 16) == 0 { let c = v as u8; let n = if c.is_ascii_lowercase() { c - 32 } else { c }; return n as usize as *mut u8; }
    unsafe { let mut i = 0usize; while *p.add(i) != 0 { let c = *p.add(i); let n = if c.is_ascii_lowercase() { c - 32 } else { c }; if n != c { *p.add(i) = n; } i += 1; } }
    p
}
/// CharLowerBuffW/CharUpperBuffW(p, cch): in-place conversion of exactly `cch`
/// UTF-16 code units.
pub extern "win64" fn shlw_char_lower_buff_w(p: *mut u16, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { *p.add(i) = lower_w_char(*p.add(i)); } } }
    cch
}
pub extern "win64" fn shlw_char_upper_buff_w(p: *mut u16, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { *p.add(i) = upper_w_char(*p.add(i)); } } }
    cch
}
pub extern "win64" fn shlw_char_lower_buff_a(p: *mut u8, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { let c = *p.add(i); if c.is_ascii_uppercase() { *p.add(i) = c + 32; } } } }
    cch
}
pub extern "win64" fn shlw_char_upper_buff_a(p: *mut u8, cch: u32) -> u32 {
    if !p.is_null() { unsafe { for i in 0..cch as usize { let c = *p.add(i); if c.is_ascii_lowercase() { *p.add(i) = c - 32; } } } }
    cch
}
pub extern "win64" fn shlw_strstr_i_w(hay: *const u16, needle: *const u16) -> *mut u16 {
    if hay.is_null() || needle.is_null() { return core::ptr::null_mut(); }
    let h = unsafe { wstr(hay) }.to_lowercase();
    let n = unsafe { wstr(needle) }.to_lowercase();
    if n.is_empty() { return hay as *mut u16; }
    match h.find(&n) {
        Some(byte_idx) => {
            // Convert byte offset back to UTF-16 index.
            let idx = h[..byte_idx].chars().count();
            unsafe { (hay as *mut u16).add(idx) }
        }
        None => core::ptr::null_mut(),
    }
}
pub extern "win64" fn shlw_str_cmp_i_w(a: *const u16, b: *const u16) -> i32 {
    let (sa, sb) = unsafe { (wstr(a), wstr(b)) };
    let (la, lb) = (sa.to_lowercase(), sb.to_lowercase());
    match la.cmp(&lb) { std::cmp::Ordering::Less => -1, std::cmp::Ordering::Equal => 0, std::cmp::Ordering::Greater => 1 }
}
pub extern "win64" fn shlw_str_cmp_n_i_w(a: *const u16, b: *const u16, n: usize) -> i32 {
    let (sa, sb) = unsafe { (wstr(a), wstr(b)) };
    let (la, lb): (Vec<char>, Vec<char>) = (sa.to_lowercase().chars().take(n).collect(), sb.to_lowercase().chars().take(n).collect());
    match la.cmp(&lb) { std::cmp::Ordering::Less => -1, std::cmp::Ordering::Equal => 0, std::cmp::Ordering::Greater => 1 }
}
pub extern "win64" fn shlw_path_strip_to_root_w(p: *mut u16) -> i32 {
    if p.is_null() { return 0; }
    let s = unsafe { wstr(p) };
    let root = if s.len() >= 2 && s.as_bytes()[1] == b':' {
        if s.len() >= 3 && (s.as_bytes()[2] == b'\\' || s.as_bytes()[2] == b'/') { s[..3].to_string() } else { s[..2].to_string() }
    } else if s.starts_with('\\') { "\\".to_string() } else { String::new() };
    write_wstr(p, &root);
    if root.is_empty() { 0 } else { 1 }
}
pub extern "win64" fn shlw_path_strip_path_w(p: *mut u16) {
    if p.is_null() { return; }
    let s = unsafe { wstr(p) };
    let f = path_find_file_name(&s);
    write_wstr(p, &f);
}

// ---- shell32 ---------------------------------------------------------------

#[repr(C)]
struct ShellExecuteInfoW {
    cbSize: u32, fMask: u32, hwnd: u64, lpVerb: *mut u16, lpFile: *mut u16, lpParameters: *mut u16,
    lpDirectory: *mut u16, nShow: i32, _pad: u32, hInstApp: u64, lpIDList: *mut c_void,
    lpClass: *mut u16, hkeyClass: u64, dwHotKey: u32, _pad2: u32, hIcon: u64, hProcess: u64,
}

/// Launch a resolved executable using the current windulator runner
/// (`$WINDULATOR_RT` or `windulator-rt` on PATH).
fn launch_exec(exe: &str, args: &str, dir: Option<&str>) -> Option<windulator_sys::process::Child> {
    let rt = std::env::var("WINDULATOR_RT").unwrap_or_else(|_| "windulator-rt".into());
    let mut cmd = windulator_sys::process::Command::new(&rt);
    cmd.arg(exe);
    for a in args.split_whitespace() { cmd.arg(a); }
    if let Some(d) = dir { if !d.is_empty() { cmd.current_dir(d); } }
    cmd.spawn().ok()
}

fn shell_execute_common(file: &str, params: &str, dir: &str, verb: &str) -> (usize, i32) {
    if file.is_empty() { return (0, 2 /* ERROR_FILE_NOT_FOUND */); }
    let lower = file.to_ascii_lowercase();
    // URLs: hand to the host xdg-open if present, else report success.
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        let _ = windulator_sys::process::Command::new("xdg-open").arg(file).spawn();
        return (42, 0);
    }
    // Resolve .lnk / .wapp / plain executables through the desktop shell layer.
    let host = windulator_desktop::host_path(file);
    let resolved = windulator_desktop::resolve_exec(&host, params)
        .or_else(|| windulator_desktop::resolve_exec(file, params));
    if let Some((exe, args)) = resolved {
        let exe_s = exe.to_string_lossy().into_owned();
        if let Ok(st) = windulator_sys::fs::metadata(&exe) {
            if st.is_file() {
                if verb.eq_ignore_ascii_case("open") || verb.is_empty() {
                    // Only spawn real PE images (MZ) or scripts; documents are
                    // handled via their association below.
                    let mut is_pe = false;
                    if let Ok(mut f) = windulator_sys::fs::File::open(&exe) {
                        use std::io::Read;
                        let mut mz = [0u8; 2];
                        if f.read_exact(&mut mz).is_ok() && &mz == b"MZ" { is_pe = true; }
                    }
                    if is_pe {
                        let child = launch_exec(&exe_s, &args, if dir.is_empty() { None } else { Some(dir) });
                        let pid = child.map(|c| c.id() as usize).unwrap_or(0);
                        return (pid, 0);
                    }
                    // Non-PE file: look up association and open with the
                    // associated handler (reported as success for documents).
                    if let Some(assoc) = windulator_desktop::association_for(&exe_s) {
                        let _ = assoc;
                        return (42, 0);
                    }
                    return (42, 0);
                }
                // "runas" and other verbs: launch as-is.
                let child = launch_exec(&exe_s, &args, if dir.is_empty() { None } else { Some(dir) });
                let pid = child.map(|c| c.id() as usize).unwrap_or(0);
                return (pid, 0);
            }
        }
    }
    // Try resolving in the PATH / WINDULATOR_LIBPATH.
    let mut dirs: Vec<String> = Vec::new();
    if let Ok(lp) = std::env::var("WINDULATOR_LIBPATH") { dirs.extend(lp.split(':').filter(|s| !s.is_empty()).map(|s| s.to_string())); }
    if let Ok(p) = std::env::var("PATH") { dirs.extend(p.split(':').filter(|s| !s.is_empty()).map(|s| s.to_string())); }
    for d in dirs {
        let c = format!("{d}/{file}");
        if std::path::Path::new(&c).is_file() {
            let child = launch_exec(&c, params, if dir.is_empty() { None } else { Some(dir) });
            let pid = child.map(|c| c.id() as usize).unwrap_or(0);
            return (pid, 0);
        }
    }
    (0, 2)
}

pub extern "win64" fn shell_execute_ex(info: *mut u8) -> i32 {
    if info.is_null() { return 0; }
    let se = unsafe { &mut *(info as *mut ShellExecuteInfoW) };
    let file = unsafe { wstr(se.lpFile) };
    let params = if se.lpParameters.is_null() { String::new() } else { unsafe { wstr(se.lpParameters) } };
    let dir = if se.lpDirectory.is_null() { String::new() } else { unsafe { wstr(se.lpDirectory) } };
    let verb = if se.lpVerb.is_null() { String::new() } else { unsafe { wstr(se.lpVerb) } };
    let (pid, err) = shell_execute_common(&file, &params, &dir, &verb);
    if err == 0 {
        // SEE_MASK_NOCLOSEPROCESS (0x40): return the process handle.
        if se.fMask & 0x40 != 0 { se.hProcess = (0x50000 + pid as u64) as u64; }
        se.hInstApp = 42;
        1
    } else {
        se.hInstApp = err as u64;
        0
    }
}
pub extern "win64" fn shell_execute_w(hwnd: u64, verb: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> usize {
    let _ = (hwnd, show);
    let f = unsafe { wstr(file) };
    let p = unsafe { wstr(params) };
    let d = unsafe { wstr(dir) };
    let v = unsafe { wstr(verb) };
    let (_, err) = shell_execute_common(&f, &p, &d, &v);
    if err == 0 { 42 } else { err as usize }
}
pub extern "win64" fn shell_execute_a(hwnd: u64, verb: *const u8, file: *const u8, params: *const u8, dir: *const u8, show: i32) -> usize {
    let _ = (hwnd, show);
    let f = unsafe { cstr(file) };
    let p = unsafe { cstr(params) };
    let d = unsafe { cstr(dir) };
    let v = unsafe { cstr(verb) };
    let (_, err) = shell_execute_common(&f, &p, &d, &v);
    if err == 0 { 42 } else { err as usize }
}

fn csidl_to_known(csidl: i32) -> &'static str {
    match csidl & 0xff {
        0x00 => "desktop",    // CSIDL_DESKTOP
        0x02 => "programs",   // CSIDL_PROGRAMS
        0x05 => "documents",  // CSIDL_PERSONAL / MYDOCUMENTS
        0x0d => "profile",    // CSIDL_MYDOCUMENTS alias
        0x10 => "desktop",    // CSIDL_DESKTOPDIRECTORY
        0x1a => "appdata",    // CSIDL_APPDATA
        0x1c => "localappdata", // CSIDL_LOCAL_APPDATA
        0x24 => "profile",    // CSIDL_PROFILE
        0x27 => "profile",    // CSIDL_PROGRAM_FILES
        0x28 => "profile",    // CSIDL_MYVIDEO
        _ => "profile",
    }
}
/// P6.1: present known folders as clean Windows paths (C:\Users\user\AppData\Local
/// etc.) rather than a host path under $HOME; .NET's Environment.GetFolderPath
/// and NuGet restore expect Windows-style paths on Windows.
fn windows_dir_for_known(name: &str, host: &std::path::Path) -> String {
    let _ = host;
    match name {
        "profile" => "C:\\Users\\user".to_string(),
        "appdata" => "C:\\Users\\user\\AppData\\Roaming".to_string(),
        "localappdata" => "C:\\Users\\user\\AppData\\Local".to_string(),
        "commonappdata" => "C:\\ProgramData".to_string(),
        "documents" => "C:\\Users\\user\\Documents".to_string(),
        "desktop" => "C:\\Users\\user\\Desktop".to_string(),
        "downloads" => "C:\\Users\\user\\Downloads".to_string(),
        "pictures" => "C:\\Users\\user\\Pictures".to_string(),
        "music" => "C:\\Users\\user\\Music".to_string(),
        "videos" => "C:\\Users\\user\\Videos".to_string(),
        "programs" => "C:\\Users\\user\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs".to_string(),
        "programfilesx86" => "C:\\Program Files (x86)".to_string(),
        "programfiles" => "C:\\Program Files".to_string(),
        "system" => "C:\\Windows\\System32".to_string(),
        "windows" => "C:\\Windows".to_string(),
        _ => "C:\\Users\\user".to_string(),
    }
}
fn known_dir_windows_path(name: &str) -> String {
    let dir = windulator_desktop::known_folder(name);
    let _ = windulator_sys::fs::create_dir_all(&dir);
    windows_dir_for_known(name, &dir)
}
pub extern "win64" fn shell_shgetfolderpath_w(_h: usize, csidl: i32, _tok: usize, _flags: u32, path: *mut u16) -> i32 {
    if path.is_null() { return 0x8007_0057u32 as i32; }
    let p = known_dir_windows_path(csidl_to_known(csidl));
    write_wstr(path, &p);
    0
}
pub extern "win64" fn shell_shgetspecialfolderpath_w(_h: usize, path: *mut u16, csidl: i32, _create: i32) -> i32 {
    if path.is_null() { return 0; }
    let p = known_dir_windows_path(csidl_to_known(csidl));
    write_wstr(path, &p);
    1
}
/// KNOWNFOLDERID -> our short known-folder name (documents/desktop/profile/...).
fn known_folder_name(id: *const u8) -> &'static str {
    if id.is_null() { return "profile"; }
    let b = unsafe { core::slice::from_raw_parts(id, 16) };
    let d0 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    // KNOWNFOLDERID first dword matches (little-endian).
    if d0 == 0xfdd3_9ad0 { "documents" }
    else if d0 == 0xb4bf_cc3a { "desktop" }
    else if d0 == 0x374d_e290 { "downloads" }
    else if d0 == 0x33e2_8168 { "profile" }
    else if d0 == 0x5e6c_858f { "profile" }
    else if d0 == 0x4bd8_d5cd { "pictures" }
    else if d0 == 0x4bd8_d5ce { "music" }
    else if d0 == 0x189d_0e4a { "videos" }
    else if d0 == 0x0762_d1e4 { "programs" }
    // P6.1: app data / program folders (used by .NET Environment.GetFolderPath
    // and NuGet restore).  Data1 is little-endian in the GUID bytes.
    else if d0 == 0xf1b3_2785 { "localappdata" }     // FOLDERID_LocalAppData  {F1B32785-...}
    else if d0 == 0x3eb6_85db { "appdata" }          // FOLDERID_RoamingAppData {3EB685DB-...}
    else if d0 == 0x62ab_5d82 { "commonappdata" }    // FOLDERID_ProgramData {62AB5D82-...}
    else if d0 == 0x7c5a_40ef { "programfilesx86" }  // FOLDERID_ProgramFilesX86 {7C5A40EF-...}
    else if d0 == 0x905e_63b6 { "programfiles" }     // FOLDERID_ProgramFiles {905E63B6-...}
    else if d0 == 0x1ac1_4e77 { "system" }           // FOLDERID_System {1AC14E77-...}
    else if d0 == 0xf38b_f404 { "windows" }          // FOLDERID_Windows {F38BF404-...}
    else { "profile" }
}
/// SHGetKnownFolderIDList(rfid, flags, hToken, ppidl): PIDL = UTF-16 path.
pub extern "win64" fn shell_shgetknownfolderidlist(id: *const u8, _flags: u32, _tok: usize, pidl: *mut *mut c_void) -> i32 {
    if pidl.is_null() { return 0x8007_0057u32 as i32; }
    let name = known_folder_name(id);
    let dir = windulator_desktop::known_folder(name);
    let _ = windulator_sys::fs::create_dir_all(&dir);
    let s = dir.to_string_lossy().replace('/', "\\");
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let p = unsafe { crate::seh_bridge::crt_malloc(w.len() * 2) } as *mut u16;
    if p.is_null() { return 0x8007_000Eu32 as i32; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); *pidl = p as *mut c_void; }
    0
}
pub extern "win64" fn shell_shgetknownfolderpath(id: *const u8, _flags: u32, _tok: usize, path: *mut *mut u16) -> i32 {
    if path.is_null() { return 0x8007_0057u32 as i32; }
    let name = known_folder_name(id);
    let dir = windulator_desktop::known_folder(name);
    let _ = windulator_sys::fs::create_dir_all(&dir);
    let s = windows_dir_for_known(name, &dir);
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    let p = unsafe { crate::seh_bridge::crt_malloc(w.len() * 2) } as *mut u16;
    if p.is_null() { return 0x8007_000Eu32 as i32; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); *path = p; }
    0
}
pub extern "win64" fn shell_shcreatedirectory_ex_w(_h: usize, path: *const u16, _sa: *mut c_void) -> i32 {
    let s = unsafe { wstr(path) };
    let host = windulator_desktop::host_path(&s);
    match windulator_sys::fs::create_dir_all(&host) { Ok(_) => 0, Err(e) => e.raw_os_error().unwrap_or(2) }
}
/// SHFileOperationW (FO_COPY/FO_MOVE/FO_DELETE/FO_RENAME) over the host fs.
#[repr(C)]
struct ShFileOpStructW {
    hwnd: u64, wFunc: u32, _pad: u32, pFrom: *const u16, pTo: *const u16,
    fFlags: u16, _pad2: u16, fAnyOperationsAborted: i32, _pad3: u32,
    hNameMappings: u64, lpszProgressTitle: *const u16,
}
fn split_multi_w(p: *const u16) -> Vec<String> {
    let mut out = Vec::new();
    if p.is_null() { return out; }
    unsafe {
        let mut i = 0usize;
        loop {
            let start = p.add(i);
            if *start == 0 { break; }
            let mut n = 0usize;
            while *start.add(n) != 0 { n += 1; }
            out.push(String::from_utf16_lossy(core::slice::from_raw_parts(start, n)));
            i += n + 1;
        }
    }
    out
}
pub extern "win64" fn shell_shfileoperation_w(op: *mut u8) -> i32 {
    if op.is_null() { return 0x57; }
    let o = unsafe { &mut *(op as *mut ShFileOpStructW) };
    let from = split_multi_w(o.pFrom);
    let to = split_multi_w(o.pTo);
    let res = match o.wFunc {
        1 => { // FO_MOVE
            let mut ok = true;
            for (i, src) in from.iter().enumerate() {
                let Some(dst) = to.get(i).or_else(|| to.first()) else { ok = false; break; };
                let hs = windulator_desktop::host_path(src);
                let hd = windulator_desktop::host_path(dst);
                let dst_final = if std::path::Path::new(&hd).is_dir() {
                    let name = std::path::Path::new(&hs).file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    std::path::Path::new(&hd).join(name).to_string_lossy().into_owned()
                } else { hd };
                if let Some(p) = std::path::Path::new(&dst_final).parent() { let _ = windulator_sys::fs::create_dir_all(p); }
                if windulator_sys::fs::rename(&hs, &dst_final).is_err() { ok = false; }
            }
            if ok { 0 } else { 0x4c }
        }
        2 => { // FO_COPY
            let mut ok = true;
            for (i, src) in from.iter().enumerate() {
                let Some(dst) = to.get(i).or_else(|| to.first()) else { ok = false; break; };
                let hs = windulator_desktop::host_path(src);
                let hd = windulator_desktop::host_path(dst);
                let dst_final = if std::path::Path::new(&hd).is_dir() {
                    let name = std::path::Path::new(&hs).file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    std::path::Path::new(&hd).join(name).to_string_lossy().into_owned()
                } else { hd };
                if let Some(p) = std::path::Path::new(&dst_final).parent() { let _ = windulator_sys::fs::create_dir_all(p); }
                if windulator_sys::fs::copy(&hs, &dst_final).is_err() { ok = false; }
            }
            if ok { 0 } else { 0x4c }
        }
        3 => { // FO_DELETE
            let mut ok = true;
            for src in &from {
                let hs = windulator_desktop::host_path(src);
                let p = std::path::Path::new(&hs);
                let r = if p.is_dir() { windulator_sys::fs::remove_dir_all(p) } else { windulator_sys::fs::remove_file(p) };
                if r.is_err() { ok = false; }
            }
            if ok { 0 } else { 0x4c }
        }
        4 => { // FO_RENAME
            if let (Some(src), Some(dst)) = (from.first(), to.first()) {
                let hs = windulator_desktop::host_path(src);
                let hd = windulator_desktop::host_path(dst);
                if windulator_sys::fs::rename(&hs, &hd).is_ok() { 0 } else { 0x4c }
            } else { 0x57 }
        }
        _ => 0x57,
    };
    o.fAnyOperationsAborted = 0;
    res
}
/// IsOS(dwOS): returns TRUE if the running OS matches the requested version.
/// Windows 11 is >= every documented OS_* constant, so any known value returns
/// TRUE; unknown values return FALSE (as on Windows).
pub extern "win64" fn shlw_is_os(os: u32) -> i32 {
    // Documented OS_* values from shlwapi.h (0..0x64 range and version packs).
    let known = matches!(os,
        0 /* OS_WINDOWS */ | 1 | 2 | 3 |
        0x0000_0100 /* OS_WIN2000ORGREATER */ | 0x0000_0101 | 0x0000_0102 |
        0x0000_0103 /* OS_WIN2000PRO */ | 0x0000_0104 | 0x0000_0105 |
        0x0000_0200 | 0x0000_0300 | 0x0000_0400 /* OS_VISTAORGREATER */ |
        0x0000_0500 | 0x0000_0501 | 0x0000_0502 /* OS_WIN7ORGREATER */ |
        0x0000_0600 | 0x0000_0601 | 0x0000_0602 /* OS_WIN8ORGREATER */ |
        0x0000_0700 | 0x0000_0800 | 0x0000_0900 | 0x0000_0A00) || (os & 0xFFFF_0000 == 0 && os <= 0x0A00);
    known as i32
}
pub extern "win64" fn shell_is_user_an_admin() -> i32 { 1 }
pub extern "win64" fn shell_command_line_to_argv_w(cmd: *const u16, argc: *mut i32) -> *mut *mut u16 {
    let s = unsafe { wstr(cmd) };
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut has = false;
    for c in s.chars() {
        if c == '"' { in_q = !in_q; has = true; }
        else if c.is_whitespace() && !in_q { if has { out.push(core::mem::take(&mut cur)); has = false; } }
        else { cur.push(c); has = true; }
    }
    if has { out.push(cur); }
    let mut ptrs: Vec<*mut u16> = Vec::new();
    for a in &out {
        let w: Vec<u16> = a.encode_utf16().chain(Some(0)).collect();
        let p = w.as_ptr() as *mut u16;
        core::mem::forget(w);
        ptrs.push(p);
    }
    if !argc.is_null() { unsafe { *argc = ptrs.len() as i32; } }
    // CommandLineToArgvW returns memory that the caller releases with LocalFree:
    // put the pointer array and the strings in a single LocalAlloc block
    // (the 16-byte heap header precedes the returned pointer, so LocalFree of
    // an interior/separate malloc pointer would corrupt the heap).
    let total: usize = (ptrs.len() + 1) * 8 + out.iter().map(|a| (a.encode_utf16().count() + 1) * 2).sum::<usize>();
    let base = unsafe { crate::local_alloc_bridge(total) } as *mut u8;
    if base.is_null() { return core::ptr::null_mut(); }
    unsafe {
        let arr = base as *mut *mut u16;
        let mut off = (ptrs.len() + 1) * 8;
        for (i, a) in out.iter().enumerate() {
            let w: Vec<u16> = a.encode_utf16().chain(Some(0)).collect();
            let dst = base.add(off) as *mut u16;
            core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
            *arr.add(i) = dst;
            off += w.len() * 2;
        }
        *arr.add(out.len()) = core::ptr::null_mut();
    }
    base as *mut *mut u16
}

// ---- version.dll: read VS_VERSION_INFO resource from PE on disk ------------

struct VersionInfo { data: Vec<u8> }

static VERSIONS: std::sync::OnceLock<std::sync::Mutex<HashMap<usize, VersionInfo>>> = std::sync::OnceLock::new();
static VNEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x6000_0000);
fn versions() -> &'static std::sync::Mutex<HashMap<usize, VersionInfo>> {
    VERSIONS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

/// Read the RT_VERSION resource (id 1) from a PE file.  Returns the resource
/// bytes (VS_VERSION_INFO block).
fn read_version_resource(path: &str) -> Option<Vec<u8>> {
    let data = windulator_sys::fs::read(path).ok()?;
    if data.len() < 0x40 || &data[0..2] != b"MZ" { return None; }
    let pe = u32::from_le_bytes(data[0x3c..0x40].try_into().ok()?) as usize;
    if pe + 24 > data.len() || &data[pe..pe + 4] != b"PE\0\0" { return None; }
    let coff = pe + 4;
    let nsec = u16::from_le_bytes(data[coff + 2..coff + 4].try_into().ok()?) as usize;
    let optsz = u16::from_le_bytes(data[coff + 16..coff + 18].try_into().ok()?) as usize;
    let opt = coff + 20;
    let secs = opt + optsz;
    let mut sec_info = Vec::new();
    for i in 0..nsec {
        let o = secs + i * 40;
        if o + 40 > data.len() { break; }
        let vsz = u32::from_le_bytes(data[o + 8..o + 12].try_into().ok()?);
        let va = u32::from_le_bytes(data[o + 12..o + 16].try_into().ok()?);
        let raw = u32::from_le_bytes(data[o + 16..o + 20].try_into().ok()?);
        let ptr = u32::from_le_bytes(data[o + 20..o + 24].try_into().ok()?);
        sec_info.push((va, vsz.max(raw), ptr));
    }
    let r2o = |rva: u32| -> Option<usize> {
        for &(va, sz, ptr) in &sec_info {
            if rva >= va && rva < va + sz { return Some((ptr + (rva - va)) as usize); }
        }
        if rva < 0x1000 { Some(rva as usize) } else { None }
    };
    let num_dirs = u32::from_le_bytes(data[opt + 108..opt + 112].try_into().ok()?);
    if num_dirs <= 2 { return None; }
    let rsrc_rva = u32::from_le_bytes(data[opt + 112 + 16..opt + 112 + 20].try_into().ok()?);
    if rsrc_rva == 0 { return None; }
    let root = r2o(rsrc_rva)?;
    let rd16 = |o: usize| -> u16 { u16::from_le_bytes([data[o], data[o + 1]]) };
    let rd32 = |o: usize| -> u32 { u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) };
    // Walk: type 16 (RT_VERSION) -> name 1 -> first language -> data entry.
    let entries = |dir: usize| -> Vec<(u32, u32)> {
        let n = (rd16(dir + 12) as usize) + (rd16(dir + 14) as usize);
        (0..n).map(|i| (rd32(dir + 16 + i * 8), rd32(dir + 20 + i * 8))).collect()
    };
    let t = entries(root).into_iter().find(|(n, _)| *n == 16)?.1;
    if t & 0x8000_0000 == 0 { return None; }
    let dir2 = root + (t & 0x7fff_ffff) as usize;
    let n2 = entries(dir2).into_iter().find(|(n, _)| *n == 1).or_else(|| entries(dir2).into_iter().next())?.1;
    if n2 & 0x8000_0000 == 0 { return None; }
    let dir3 = root + (n2 & 0x7fff_ffff) as usize;
    let d = entries(dir3).into_iter().next()?.1;
    let de = root + (d & 0x7fff_ffff) as usize;
    let data_rva = rd32(de);
    let size = rd32(de + 4) as usize;
    let off = r2o(data_rva)?;
    if off + size > data.len() { return None; }
    Some(data[off..off + size].to_vec())
}

/// Synthetic VS_VERSION_INFO for the built-in system DLLs (kernelbase.dll,
/// ntdll.dll, ...): they are not real files on the host, but Chromium's
/// base::win::GetVersion reads their file version resource (and treats a
/// missing resource as fatal).
fn synthetic_version_resource(path: &str) -> Option<Vec<u8>> {
    let base = path.replace('\\', "/");
    let base = base.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let known = matches!(base.as_str(),
        "kernelbase.dll" | "kernel32.dll" | "ntdll.dll" | "user32.dll" | "gdi32.dll"
        | "shell32.dll" | "shlwapi.dll" | "ole32.dll" | "advapi32.dll" | "msvcrt.dll"
        | "ucrtbase.dll" | "version.dll" | "winmm.dll" | "oleaut32.dll" | "rpcrt4.dll"
        | "imm32.dll" | "uxtheme.dll" | "dwmapi.dll" | "comctl32.dll" | "comdlg32.dll");
    if !known { return None; }
    let build = 22631u16;
    let mut val = Vec::with_capacity(52);
    val.extend_from_slice(&0xFEEF04BDu32.to_le_bytes());
    val.extend_from_slice(&0x0001_0000u32.to_le_bytes());            // dwStrucVersion 1.0
    val.extend_from_slice(&((10u32 << 16) | 0).to_le_bytes());       // dwFileVersionMS 10.0
    val.extend_from_slice(&(((build as u32) << 16) | 0).to_le_bytes()); // dwFileVersionLS 22631.0
    val.extend_from_slice(&((10u32 << 16) | 0).to_le_bytes());       // dwProductVersionMS
    val.extend_from_slice(&(((build as u32) << 16) | 0).to_le_bytes()); // dwProductVersionLS
    val.extend_from_slice(&0x3Fu32.to_le_bytes());                   // dwFileFlagsMask
    val.extend_from_slice(&0u32.to_le_bytes());                      // dwFileFlags
    val.extend_from_slice(&0x40004u32.to_le_bytes());                // dwFileOS VOS_NT_WINDOWS32
    val.extend_from_slice(&2u32.to_le_bytes());                      // dwFileType VFT_DLL
    val.extend_from_slice(&0u32.to_le_bytes());                      // dwFileSubtype
    val.extend_from_slice(&0u32.to_le_bytes());                      // dwFileDateMS
    val.extend_from_slice(&0u32.to_le_bytes());                      // dwFileDateLS
    fn str_block(key: &str, value: &str) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&0u16.to_le_bytes());
        let vlen = value.encode_utf16().count() as u16 + 1;
        v.extend_from_slice(&vlen.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        for u in key.encode_utf16() { v.extend_from_slice(&u.to_le_bytes()); }
        v.extend_from_slice(&0u16.to_le_bytes());
        while v.len() % 4 != 0 { v.push(0); }
        for u in value.encode_utf16() { v.extend_from_slice(&u.to_le_bytes()); }
        v.extend_from_slice(&0u16.to_le_bytes());
        let len = v.len() as u16;
        v[0..2].copy_from_slice(&len.to_le_bytes());
        v
    }
    fn container(key: &str, children: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        for u in key.encode_utf16() { v.extend_from_slice(&u.to_le_bytes()); }
        v.extend_from_slice(&0u16.to_le_bytes());
        while v.len() % 4 != 0 { v.push(0); }
        v.extend_from_slice(children);
        let len = v.len() as u16;
        v[0..2].copy_from_slice(&len.to_le_bytes());
        v
    }
    let ver_str = format!("10.0.{build}.0");
    let mut table_children = Vec::new();
    table_children.extend(str_block("CompanyName", "Microsoft Corporation"));
    table_children.extend(str_block("FileDescription", base.as_str()));
    table_children.extend(str_block("FileVersion", &ver_str));
    table_children.extend(str_block("InternalName", base.split('.').next().unwrap_or("")));
    table_children.extend(str_block("OriginalFilename", base.as_str()));
    table_children.extend(str_block("ProductName", "Microsoft Windows Operating System"));
    table_children.extend(str_block("ProductVersion", &ver_str));
    let table = container("040904B0", &table_children);
    let sfi = container("StringFileInfo", &table);
    let mut trans = Vec::new();
    trans.extend_from_slice(&0u16.to_le_bytes());
    trans.extend_from_slice(&4u16.to_le_bytes());
    trans.extend_from_slice(&0u16.to_le_bytes());
    for u in "Translation".encode_utf16() { trans.extend_from_slice(&u.to_le_bytes()); }
    trans.extend_from_slice(&0u16.to_le_bytes());
    while trans.len() % 4 != 0 { trans.push(0); }
    trans.extend_from_slice(&0x0409u16.to_le_bytes());
    trans.extend_from_slice(&0x04B0u16.to_le_bytes());
    let tlen = trans.len() as u16;
    trans[0..2].copy_from_slice(&tlen.to_le_bytes());
    let vfi = container("VarFileInfo", &trans);
    let mut root = Vec::new();
    root.extend_from_slice(&0u16.to_le_bytes());
    root.extend_from_slice(&52u16.to_le_bytes());
    root.extend_from_slice(&0u16.to_le_bytes());
    for u in "VS_VERSION_INFO".encode_utf16() { root.extend_from_slice(&u.to_le_bytes()); }
    root.extend_from_slice(&0u16.to_le_bytes());
    while root.len() % 4 != 0 { root.push(0); }
    root.extend_from_slice(&val);
    root.extend_from_slice(&sfi);
    root.extend_from_slice(&vfi);
    let rlen = root.len() as u16;
    root[0..2].copy_from_slice(&rlen.to_le_bytes());
    Some(root)
}

fn file_version_size(path: &str) -> u32 {
    match read_version_resource(path) {
        Some(v) => v.len() as u32,
        None => 0,
    }
}
pub extern "win64" fn version_get_size_w(file: *const u16, handle: *mut u32) -> u32 {
    // Real Windows allows lpdwHandle == NULL (GetFileVersionInfoSizeW(path, NULL)).
    if file.is_null() { return 0; }
    let p = unsafe { wstr(file) };
    let host = windulator_desktop::host_path(&p);
    let path = if std::path::Path::new(&host).is_file() { host } else { win_to_host(&p) };
    let mut sz = file_version_size(&path);
    if sz == 0 { if let Some(v) = synthetic_version_resource(&p) { sz = v.len() as u32; } }
    if !handle.is_null() { unsafe { *handle = 0; } }
    sz
}
pub extern "win64" fn version_get_size_a(file: *const u8, handle: *mut u32) -> u32 {
    if file.is_null() { return 0; }
    let p = unsafe { cstr(file) };
    let host = windulator_desktop::host_path(&p);
    let path = if std::path::Path::new(&host).is_file() { host } else { win_to_host(&p) };
    let mut sz = file_version_size(&path);
    if sz == 0 { if let Some(v) = synthetic_version_resource(&p) { sz = v.len() as u32; } }
    if !handle.is_null() { unsafe { *handle = 0; } }
    sz
}
pub extern "win64" fn version_get_info_w(file: *const u16, _handle: u32, size: u32, data: *mut c_void) -> i32 {
    if data.is_null() || size == 0 { return 0; }
    let p = unsafe { wstr(file) };
    let host = windulator_desktop::host_path(&p);
    let path = if std::path::Path::new(&host).is_file() { host } else { win_to_host(&p) };
    let Some(res) = read_version_resource(&path).or_else(|| synthetic_version_resource(&p)) else { return 0; };
    let n = res.len().min(size as usize);
    unsafe { core::ptr::copy_nonoverlapping(res.as_ptr(), data as *mut u8, n); }
    // VerQueryValueW receives the buffer filled by GetFileVersionInfoW; key the
    // parsed resource off that buffer pointer.
    versions().lock().unwrap().insert(data as usize, VersionInfo { data: res });
    1
}
pub extern "win64" fn version_get_info_a(file: *const u8, _handle: u32, size: u32, data: *mut c_void) -> i32 {
    if data.is_null() || size == 0 { return 0; }
    let p = unsafe { cstr(file) };
    let host = windulator_desktop::host_path(&p);
    let path = if std::path::Path::new(&host).is_file() { host } else { win_to_host(&p) };
    let Some(res) = read_version_resource(&path).or_else(|| synthetic_version_resource(&p)) else { return 0; };
    let n = res.len().min(size as usize);
    unsafe { core::ptr::copy_nonoverlapping(res.as_ptr(), data as *mut u8, n); }
    versions().lock().unwrap().insert(data as usize, VersionInfo { data: res });
    1
}
/// VerQueryValueW(pBlock, lpSubBlock, lplpBuffer, puLen): supports the root
/// block (`\`) and the `\StringFileInfo\<lang>\<key>` translation lookups.
pub extern "win64" fn version_query_value_w(block: *const c_void, sub: *const u16, buf: *mut *mut c_void, len: *mut u32) -> i32 {
    if block.is_null() || buf.is_null() || len.is_null() { return 0; }
    let key = unsafe { wstr(sub) };
    let g = versions().lock().unwrap();
    let Some(vi) = g.get(&(block as usize)) else {
        // Fall back: parse the buffer directly as VS_VERSION_INFO.
        return query_raw(block as *const u8, &key, buf, len);
    };
    // P6.1: return pointers into the stored buffer (must outlive the call —
    // the caller uses *buf after VerQueryValueW returns; a local clone would
    // be a use-after-free that corrupts the host heap).
    query_raw(vi.data.as_ptr(), &key, buf, len)
}
fn query_raw(raw: *const u8, key: &str, buf: *mut *mut c_void, len: *mut u32) -> i32 {
    unsafe {
        let rd16 = |o: usize| -> usize { u16::from_le_bytes([*raw.add(o), *raw.add(o + 1)]) as usize };
        let rd32 = |o: usize| -> u32 { u32::from_le_bytes([*raw.add(o), *raw.add(o + 1), *raw.add(o + 2), *raw.add(o + 3)]) };
        let total = rd16(0);
        if total < 6 { return 0; }
        // Block header: wLength, wValueLength, wType, szKey (UTF-16 NUL), value.
        struct Blk { len: usize, vlen: usize, typ: usize, key: String, val: usize, end: usize }
        let parse = |off: usize, limit: usize| -> Option<Blk> {
            if off + 6 > limit { return None; }
            let len = rd16(off);
            let vlen = rd16(off + 2);
            let typ = rd16(off + 4);
            if len < 6 || off + len > limit { return None; }
            let mut n = 0usize;
            while off + 6 + (n + 1) * 2 <= off + len && rd16(off + 6 + n * 2) != 0 { n += 1; }
            if n > 256 { return None; }
            let key_w: Vec<u16> = (0..n).map(|i| u16::from_le_bytes([*raw.add(off + 6 + i * 2), *raw.add(off + 7 + i * 2)])).collect();
            let key = String::from_utf16_lossy(&key_w);
            // Value starts at the next 32-bit boundary after szKey + NUL.
            let key_end = off + 6 + (n + 1) * 2;
            let val = (key_end + 3) & !3;
            Some(Blk { len, vlen, typ, key, val: val.min(off + len), end: off + len })
        };
        // Children of a block start after its value (aligned when non-empty).
        let first_child = |b: &Blk| -> usize {
            if b.vlen == 0 { b.val } else { (b.val + b.vlen + 3) & !3 }
        };
        // Iterate sibling blocks, tolerating tightly packed (non-dword-aligned)
        // children produced by some resource compilers.
        let siblings = |start: usize, end: usize| -> Vec<Blk> {
            let mut out = Vec::new();
            let mut off = start;
            while off + 6 <= end {
                if rd16(off) == 0 { off += 2; continue; }
                match parse(off, end) {
                    Some(b) => { let next = b.end; out.push(b); off = next; }
                    None => { off += 2; }
                }
            }
            out
        };
        let root = match parse(0, total) { Some(b) => b, None => return 0 };
        if std::env::var_os("WINDULATOR_TRACE_VER").is_some() {
            eprintln!("[ver] query {:?} root key={:?} len={} vlen={} val={} total={}", key, root.key, root.len, root.vlen, root.val, total);
        }
        if key.is_empty() || key == "\\" {
            *buf = raw.add(root.val) as *mut c_void;
            *len = if root.vlen > 0 { root.vlen as u32 } else { 52 };
            return 1;
        }
        // Real Windows tolerates repeated separators ("\\StringFileInfo\\000004B0\\X"
        // is what .NET's FileVersionInfo passes): drop empty components.
        let parts: Vec<&str> = key.split('\\').filter(|p| !p.is_empty()).collect();
        if parts.len() < 2 { return 0; }
        let l1 = siblings(first_child(&root), total);
        if std::env::var_os("WINDULATOR_TRACE_VER").is_some() {
            eprintln!("[ver] l1 = {:?}", l1.iter().map(|b| (&b.key, b.len, b.vlen, b.val)).collect::<Vec<_>>());
        }
        let Some(top) = l1.iter().find(|b| b.key.eq_ignore_ascii_case(parts[0])) else { return 0; };
        let l2 = siblings(first_child(top), top.end);
        if std::env::var_os("WINDULATOR_TRACE_VER").is_some() {
            eprintln!("[ver] l2 = {:?}", l2.iter().map(|b| (&b.key, b.len, b.vlen, b.val)).collect::<Vec<_>>());
        }
        let l2 = siblings(first_child(top), top.end);
        if parts.len() == 1 {
            *buf = raw.add(top.val) as *mut c_void;
            *len = top.vlen as u32;
            return 1;
        }
        let Some(mid) = l2.iter().find(|b| b.key.eq_ignore_ascii_case(parts[1])) else { return 0; };
        if parts.len() == 2 {
            // VarFileInfo\Translation: binary value.
            *buf = raw.add(mid.val) as *mut c_void;
            *len = mid.vlen as u32;
            return 1;
        }
        let l3 = siblings(first_child(mid), mid.end);
        let Some(leaf) = l3.iter().find(|b| b.key.eq_ignore_ascii_case(parts[2])) else { return 0; };
        *buf = raw.add(leaf.val) as *mut c_void;
        // For string values (wType == 1) wValueLength is in UTF-16 code units.
        *len = if leaf.typ == 1 { (leaf.vlen * 2) as u32 } else { leaf.vlen as u32 };
        let _ = rd32;
        1
    }
}
pub extern "win64" fn version_query_value_a(block: *const c_void, sub: *const u8, buf: *mut *mut c_void, len: *mut u32) -> i32 {
    let key = unsafe { cstr(sub) };
    let g = versions().lock().unwrap();
    if let Some(vi) = g.get(&(block as usize)) {
        return query_raw(vi.data.as_ptr(), &key, buf, len);
    }
    drop(g);
    query_raw(block as *const u8, &key, buf, len)
}

// P3: WinForms default-icon helpers.
extern "win64" fn shell_get_stock_icon_info(siid: i32, flags: u32, out: *mut u8) -> i32 {
    let _ = (siid, flags);
    if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 0x3b0); *(out as *mut u32) = 0x20; /* SHGFI_ICON */ *(out.add(0x14) as *mut u64) = 0x7720; /* hIcon */ } }
    0
}
extern "win64" fn shell_def_extract_icon_w(_file: *const u16, _idx: i32, _large: u32, _hicon: *mut u64, _sizes: *mut u16, _n: u32) -> i32 {
    // S_FALSE: no icon extracted (caller falls back to a default icon).
    1
}
/// SHGetPropertyStoreForWindow(hwnd, riid, ppv): no window property store is
/// modeled, so report E_NOTIMPL (callers like WebView2's controller fall back).
/// GetCurrentProcessExplicitAppUserModelID(PWSTR *AppID): no explicit
/// AppUserModelID was set for the process -> APPMODEL_ERROR_NO_APPUSERMODELID
/// (0x80070490), *AppID = NULL (WebView2's controller fallback path).
extern "win64" fn shell_get_current_process_explicit_app_user_model_id(out: *mut *mut u16) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    0x8007_0490u32 as i32
}
/// SHCreateAssociationRegistration(riid, ppv): no association registration is
/// modeled; return E_NOTIMPL so callers fall back (Chromium probes it for the
/// default-browser registration path).
extern "win64" fn shell_shcreate_association_registration(riid: *const u8, ppv: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GETPROC").is_some() { eprintln!("[assoc] SHCreateAssociationRegistration riid={:?} ppv={:?}", riid, ppv); }
    if !ppv.is_null() { unsafe { *ppv = core::ptr::null_mut(); } }
    0x8000_4001u32 as i32 // E_NOTIMPL
}
extern "win64" fn shell_shgetpropertystore_for_window(_hwnd: *mut c_void, _riid: *const u8, ppv: *mut *mut c_void) -> i32 {
    if !ppv.is_null() { unsafe { *ppv = core::ptr::null_mut(); } }
    0x8000_4001u32 as i32 // E_NOTIMPL
}

pub fn shell32_table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("SHGetFolderPathW", shell_shgetfolderpath_w as usize),
        ("SHGetFolderPathA", shell_shgetfolderpath_w as usize),
        ("SHGetSpecialFolderPathW", shell_shgetspecialfolderpath_w as usize),
        ("SHGetKnownFolderPath", shell_shgetknownfolderpath as usize),
        ("SHGetKnownFolderIDList", shell_shgetknownfolderidlist as usize),
        ("ShellExecuteExW", shell_execute_ex as usize),
        ("ShellExecuteExA", shell_execute_ex as usize),
        ("ShellExecuteW", shell_execute_w as usize),
        ("ShellExecuteA", shell_execute_a as usize),
        ("SHCreateDirectoryExW", shell_shcreatedirectory_ex_w as usize),
        ("SHFileOperationW", shell_shfileoperation_w as usize),
        ("SHFileOperationA", shell_shfileoperation_w as usize),
        ("IsUserAnAdmin", shell_is_user_an_admin as usize),
        ("#680", shell_is_user_an_admin as usize), // SHELL32 ordinal 680 = IsUserAnAdmin
        ("CommandLineToArgvW", shell_command_line_to_argv_w as usize),
        ("SHGetPropertyStoreForWindow", shell_shgetpropertystore_for_window as usize),
        ("SHCreateAssociationRegistration", shell_shcreate_association_registration as usize),
        ("GetCurrentProcessExplicitAppUserModelID", shell_get_current_process_explicit_app_user_model_id as usize),
        ("ExtractIconW", shell_extract_icon_w as usize),
        ("SHGetFileInfoW", shell_get_file_info_w as usize),
        ("SHGetStockIconInfo", shell_get_stock_icon_info as usize),
        ("SHDefExtractIconW", shell_def_extract_icon_w as usize),
        ("ExtractIconExW", shell_extract_icon_ex_w as usize),
        ("SHBrowseForFolderW", shell_browse_for_folder_w as usize),
        ("SHChangeNotify", shell_change_notify as usize),
        ("SHGetDesktopFolder", shell_get_desktop_folder as usize),
        ("SHGetSpecialFolderLocation", shell_get_special_folder_location as usize),
        ("SHGetPathFromIDListW", shell_get_path_from_id_list_w as usize),
        ("SHGetPathFromIDListA", shell_get_path_from_id_list_w as usize),
        // shlwapi functions that mingw's shell32 import library also exports.
        ("StrStrIW", shlw_strstr_i_w as usize),
        ("StrCmpIW", shlw_str_cmp_i_w as usize),
        ("StrCmpNIW", shlw_str_cmp_n_i_w as usize),
        ("PathFileExistsW", shlw_path_file_exists_w as usize),
        ("PathCombineW", shlw_path_combine_w as usize),
        ("PathRemoveFileSpecW", shlw_path_remove_file_spec_w as usize),
        ("PathFindFileNameW", shlw_path_find_file_name_w as usize),
        ("PathFindExtensionW", shlw_path_find_extension_w as usize),
        ("PathIsRelativeW", shlw_path_is_relative_w as usize),
        ("PathIsRelativeA", shlw_path_is_relative_a as usize),
    ];
    let mut m: HashMap<String, u64> = entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect();
    for (n, f) in crate::shell_modern::shell32_modern_exports() { m.insert(n.to_string(), f as u64); }
    for (n, f) in crate::shell_extra::shell32_exports() { m.insert(n.to_string(), f as u64); }
    m
}
pub extern "win64" fn shell_extract_icon_ex_w(_file: *const u16, _index: i32, large: *mut u64, small: *mut u64, _count: *mut u32) -> u32 {
    // WPF's Window.UpdateIcon calls ExtractIconEx(file, -1, &large, &small, 1)
    // — with index == -1 it passes `large` as the *count* pointer.  Windows
    // distinguishes: index >= 0 -> large/small are HICON outputs; index == -1
    // -> large is a UINT* count.  Handle both safely.
    // ExtractIconEx(file, index, large, small, count): when there is no
    // executable/icon resource, return 0 icons and leave outputs untouched
    // (WPF's IconHelper treats "no default icon" as a benign state).
    let _ = (_file, _index, large, small, _count);
    0
}
pub extern "win64" fn shell_browse_for_folder_w(_bi: *mut u8) -> u64 {
    // No interactive shell: cancel.
    0
}
pub extern "win64" fn shell_change_notify(_event: u32, _item1: u64, _item2: u64, _flags: u32) {}
pub use crate::shell_folder::shell_get_desktop_folder;
pub extern "win64" fn shell_get_special_folder_location(_hwnd: u64, _csidl: i32, pidl: *mut *mut c_void) -> i32 {
    if pidl.is_null() { return 0x8007_0057u32 as i32; }
    // Return a fake PIDL (pointer to a NUL-terminated UTF-16 path) so callers
    // that only pass it back to SHGetPathFromIDListW succeed.
    let dir = known_dir_windows_path(csidl_to_known(_csidl));
    let w: Vec<u16> = dir.encode_utf16().chain(Some(0)).collect();
    let p = unsafe { crate::seh_bridge::crt_malloc(w.len() * 2) } as *mut u16;
    if p.is_null() { return 0x8007_000Eu32 as i32; }
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); *pidl = p as *mut c_void; }
    0
}
pub extern "win64" fn shell_get_path_from_id_list_w(pidl: *const c_void, path: *mut u16) -> i32 {
    if pidl.is_null() || path.is_null() { return 0; }
    // PIDL is our fake NUL-terminated UTF-16 path.
    let p = pidl as *const u16;
    let mut n = 0usize;
    unsafe { while n < 260 && *p.add(n) != 0 { n += 1; } }
    unsafe { core::ptr::copy_nonoverlapping(p, path, n); *path.add(n) = 0; }
    1
}
pub extern "win64" fn shell_extract_icon_w(_file: *const u16, _index: i32, _large: *mut u16) -> usize {
    if !_large.is_null() { unsafe { *_large = 0; } }
    0
}
/// SHFILEINFOW x64: hIcon@0, iIcon@8, dwAttributes@12, szDisplayName@16[260],
/// szTypeName@536[80].  Returns nonzero on success; fills attributes/name.
pub extern "win64" fn shell_get_file_info_w(path: *const u16, flags: u32, info: *mut u8, cb: u32, _flags2: u32) -> usize {
    if info.is_null() || cb < 0x40 { return 0; }
    unsafe { core::ptr::write_bytes(info, 0, cb as usize); }
    let p = unsafe { wstr(path) };
    let host = windulator_desktop::host_path(&p);
    let hp = if std::path::Path::new(&host).exists() { host } else { p.replace('\\', "/") };
    let (attr, name): (u32, String) = match windulator_sys::fs::metadata(&hp) {
        Ok(m) => (if m.is_dir() { 0x10 } else { 0x80 }, p.rsplit(['\\', '/']).next().unwrap_or(&p).to_string()),
        Err(_) => (0xffff_ffff, p.clone()),
    };
    unsafe {
        *(info.add(8) as *mut i32) = 0;       // iIcon
        *(info.add(12) as *mut u32) = attr;   // dwAttributes
        let w: Vec<u16> = name.encode_utf16().collect();
        let n = w.len().min(259);
        core::ptr::copy_nonoverlapping(w.as_ptr(), info.add(16) as *mut u16, n);
    }
    let _ = flags;
    1
}

/// QISearch (shlwapi ordinal 219): table-driven QueryInterface.  The table
/// (QITAB { const GUID *piid; int offset; } on 64-bit with 8-byte alignment -
/// the caller passes `const QITAB *`, first field piid; a NULL piid ends it)
/// is scanned for an IID equal to *riid; when found, the object's
/// QueryInterface(that, riid, ppv) is invoked.
pub extern "win64" fn shlw_qisearch(that: *mut c_void, pqit: *const u8, riid: *const u8, ppv: *mut *mut c_void) -> i32 {
    if that.is_null() || pqit.is_null() || riid.is_null() || ppv.is_null() { return 0x8000_4003u32 as i32; }
    let want = unsafe { core::slice::from_raw_parts(riid, 16) };
    // IID_IUnknown {00000000-0000-0000-c000-000000000046}: use the first entry.
    const IID_IUNKNOWN: [u8; 16] = [0,0,0,0, 0,0, 0,0, 0xc0,0, 0,0,0,0,0,0x46];
    let mut p = pqit;
    let mut found: Option<*mut u8> = None;
    let mut first_iface: Option<*mut u8> = None;
    loop {
        // QITAB { const GUID *piid; int dwOffset; } — dwOffset locates the
        // interface sub-object pointer inside `that`.  QISearch does NOT call
        // QueryInterface: it matches the table, returns that pointer and calls
        // IUnknown::AddRef on it (which is why wrappers can delegate their QI
        // to QISearch without recursion).
        let piid = unsafe { *(p as *const *const u8) };
        if piid.is_null() { break; }
        let off = unsafe { *(p.add(8) as *const i32) };
        let iface = unsafe { (that as *mut u8).offset(off as isize) };
        if first_iface.is_none() { first_iface = Some(iface); }
        let cand = unsafe { core::slice::from_raw_parts(piid, 16) };
        if cand == want { found = Some(iface); break; }
        p = unsafe { p.add(16) };
    }
    let iface = match found.or_else(|| if want == IID_IUNKNOWN { first_iface } else { None }) {
        Some(i) => i,
        None => return 0x8000_4002u32 as i32, // E_NOINTERFACE
    };
    let vt = unsafe { *(iface as *const *const usize) };
    if vt.is_null() { return 0x8000_4003u32 as i32; }
    let addref: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*vt.add(1)) };
    addref(iface as *mut c_void);
    unsafe { *ppv = iface as *mut c_void; }
    0 // S_OK
}
/// SHCreateMemStream (shlwapi ordinal 12): create an IStream over a memory
/// buffer.  Returns a stream object or NULL.
pub extern "win64" fn shlw_sh_create_mem_stream(data: *const u8, size: u32) -> *mut c_void {
    let mut out: *mut c_void = core::ptr::null_mut();
    let hr = crate::storage::create_stream_on_hglobal(core::ptr::null_mut(), 0, &mut out);
    if hr < 0 || out.is_null() { return core::ptr::null_mut(); }
    // Fill the stream from the caller's buffer via IStream::Write (slot 4).
    if !data.is_null() && size > 0 {
        let vt = unsafe { *(out as *const *const usize) };
        let write: extern "win64" fn(*mut c_void, *const u8, u32, *mut u32) -> i32 = unsafe { core::mem::transmute(*vt.add(4)) };
        let mut written = 0u32;
        write(out, data, size, &mut written);
        // rewind to the start (IStream::Seek slot 5: pos, origin=0)
        let seek: extern "win64" fn(*mut c_void, i64, u32, *mut u64) -> i32 = unsafe { core::mem::transmute(*vt.add(5)) };
        let mut np = 0u64;
        seek(out, 0, 0, &mut np);
    }
    out
}
pub fn shlwapi_table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("PathCombineW", shlw_path_combine_w as usize),
        ("PathCombineA", shlw_path_combine_a as usize),
        ("PathFileExistsW", shlw_path_file_exists_w as usize),
        ("PathFileExistsA", shlw_path_file_exists_a as usize),
        ("PathIsDirectoryW", shlw_path_is_directory_w as usize),
        ("PathRemoveFileSpecW", shlw_path_remove_file_spec_w as usize),
        ("PathRemoveFileSpecA", shlw_path_remove_file_spec_a as usize),
        ("PathFindFileNameW", shlw_path_find_file_name_w as usize),
        ("PathFindExtensionW", shlw_path_find_extension_w as usize),
        ("PathRenameExtensionW", shlw_path_rename_extension_w as usize),
        ("PathAddBackslashW", shlw_path_add_backslash_w as usize),
        ("PathRemoveBackslashW", shlw_path_remove_backslash_w as usize),
        ("PathCanonicalizeW", shlw_path_canonicalize_w as usize),
        ("PathAppendW", shlw_path_append_w as usize),
        ("PathIsRelativeA", shlw_path_is_relative_a as usize),
        ("PathIsRelativeW", shlw_path_is_relative_w as usize),
        ("PathIsRelativeW", shlw_path_is_relative_w as usize),
        ("PathStripToRootW", shlw_path_strip_to_root_w as usize),
        ("PathStripPathW", shlw_path_strip_path_w as usize),
        ("CharLowerW", shlw_char_lower_w as usize),
        ("CharLowerA", shlw_char_lower_a as usize),
        ("CharUpperW", shlw_char_upper_w as usize),
        ("CharUpperA", shlw_char_upper_a as usize),
        ("CharLowerBuffW", shlw_char_lower_buff_w as usize),
        ("CharUpperBuffW", shlw_char_upper_buff_w as usize),
        ("CharLowerBuffA", shlw_char_lower_buff_a as usize),
        ("CharUpperBuffA", shlw_char_upper_buff_a as usize),
        ("StrStrIW", shlw_strstr_i_w as usize),
        ("StrCmpIW", shlw_str_cmp_i_w as usize),
        ("StrCmpNIW", shlw_str_cmp_n_i_w as usize),
        ("QISearch", shlw_qisearch as usize),
        ("SHCreateMemStream", shlw_sh_create_mem_stream as usize),
        // Ordinal-only exports used by Edge/WebView2 delay imports:
        //   #219 QISearch, #12 SHCreateMemStream
        ("#219", shlw_qisearch as usize),
        ("#12", shlw_sh_create_mem_stream as usize),
        // #437 IsOS (exported by ordinal on older Windows).
        ("#437", shlw_is_os as usize),
        ("IsOS", shlw_is_os as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}

pub fn version_table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("GetFileVersionInfoSizeW", version_get_size_w as usize),
        ("GetFileVersionInfoSizeA", version_get_size_a as usize),
        ("GetFileVersionInfoW", version_get_info_w as usize),
        ("GetFileVersionInfoA", version_get_info_a as usize),
        ("VerQueryValueW", version_query_value_w as usize),
        ("VerQueryValueA", version_query_value_a as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
