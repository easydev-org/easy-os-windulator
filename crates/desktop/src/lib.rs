//! windulator-desktop — Windows desktop shell components (Rust): shortcut
//! (.lnk) parsing, file-association database, .wapp application bundles, and
//! the desktop/shell helper logic used by shell32 (ShellExecuteExW,
//! SHGetKnownFolderPath).
//!
//! These are the host-side equivalents of explorer.exe / shell32 pieces and
//! remain valid on easyos (pure Rust, only std file I/O).

pub mod manifest;
pub mod desktop;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::OnceLock;

/// Windows shell-link (.lnk) parser (MS-SHLLINK): extracts the local base path
/// and arguments from a shell link file.
pub fn parse_lnk(data: &[u8]) -> Option<(String, String)> {
    if data.len() < 0x4c { return None; }
    let hdr_size = u32::from_le_bytes(data[0..4].try_into().ok()?) as usize;
    if hdr_size < 0x4c { return None; }
    let link_flags = u32::from_le_bytes(data[20..24].try_into().ok()?);
    let mut off = hdr_size;
    let mut base_path = String::new();
    let mut args = String::new();
    // LinkTargetIDList
    if link_flags & 0x1 != 0 && off + 2 <= data.len() {
        let idlist_size = u16::from_le_bytes(data[off..off + 2].try_into().ok()?) as usize;
        off += 2 + idlist_size;
    }
    // LinkInfo
    if link_flags & 0x2 != 0 && off + 4 <= data.len() {
        let li_size = u32::from_le_bytes(data[off..off + 4].try_into().ok()?) as usize;
        let li = off;
        if li + 0x1c <= data.len() {
            let lp_offset = u32::from_le_bytes(data[li + 16..li + 20].try_into().ok()?) as usize;
            let local = li + lp_offset;
            if local < data.len() && local < li + li_size {
                let mut end = local;
                while end < data.len() && end < li + li_size && data[end] != 0 { end += 1; }
                base_path = String::from_utf8_lossy(&data[local..end]).into_owned();
            }
        }
        off += li_size;
    }
    // StringData: only NAME_STRING (flags bit 2) and RELATIVE_PATH (bit 3) are
    // known by count; skip their variable lengths when flags say present.
    let skip_string = |data: &[u8], off: &mut usize| -> String {
        if *off + 2 > data.len() { return String::new(); }
        let count = u16::from_le_bytes(data[*off..*off + 2].try_into().unwrap_or([0, 0])) as usize;
        *off += 2;
        let wide = link_flags & 0x80 != 0;
        let n = if wide { count * 2 } else { count };
        if *off + n <= data.len() { *off += n; }
        String::new()
    };
    if link_flags & 0x4 != 0 { skip_string(data, &mut off); }
    if link_flags & 0x8 != 0 { skip_string(data, &mut off); }
    if link_flags & 0x10 != 0 { skip_string(data, &mut off); }
    if link_flags & 0x20 != 0 { skip_string(data, &mut off); }
    if link_flags & 0x40 != 0 && off + 2 <= data.len() {
        let count = u16::from_le_bytes(data[off..off + 2].try_into().ok()?) as usize;
        off += 2;
        if link_flags & 0x80 != 0 {
            let n = count * 2;
            if off + n <= data.len() {
                let u: Vec<u16> = (0..count).map(|i| u16::from_le_bytes([data[off + i * 2], data[off + i * 2 + 1]])).collect();
                args = String::from_utf16_lossy(&u);
            }
        }
    }
    if base_path.is_empty() { return None; }
    Some((base_path, args))
}

// ---- application bundles (.wapp) -------------------------------------------

#[derive(Clone, Debug)]
pub struct WappInfo { pub name: String, pub entry: String, pub args: String }

/// A `.wapp` bundle is a directory with a `wapp.toml`-style key/value file:
///   name=...
///   exe=bin/app.exe
///   args=...
pub fn load_wapp(dir: &Path) -> Option<WappInfo> {
    let text = windulator_sys::fs::read_to_string(dir.join("wapp.conf")).ok()?;
    let mut kv = HashMap::new();
    for l in text.lines() {
        if let Some((k, v)) = l.split_once('=') { kv.insert(k.trim().to_string(), v.trim().to_string()); }
    }
    Some(WappInfo {
        name: kv.get("name").cloned().unwrap_or_else(|| dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()),
        entry: kv.get("exe").cloned().unwrap_or_else(|| "app.exe".into()),
        args: kv.get("args").cloned().unwrap_or_default(),
    })
}

// ---- file associations -----------------------------------------------------

static ASSOC: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
fn assoc() -> &'static Mutex<HashMap<String, String>> { ASSOC.get_or_init(|| {
    let mut m = HashMap::new();
    for (ext, prog) in [
        (".txt", "notepad"), (".md", "notepad"), (".json", "jq"), (".log", "notepad"),
        (".html", "browser"), (".png", "viewer"), (".bmp", "viewer"), (".wapp", "windulator-desktop"),
        (".exe", "exec"), (".bat", "cmd"), (".cmd", "cmd"),
    ] { m.insert(ext.to_string(), prog.to_string()); }
    Mutex::new(m)
}) }

pub fn association_for(path: &str) -> Option<String> {
    let ext = Path::new(path).extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))?;
    assoc().lock().ok()?.get(&ext).cloned()
}

/// Resolve a shell "open" target to an executable path + arguments.  Handles
/// `.lnk` shell links, `.wapp` bundles, and plain executables.
pub fn resolve_exec(target: &str, params: &str) -> Option<(PathBuf, String)> {
    let p = Path::new(target);
    if p.extension().map(|e| e.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
        let data = windulator_sys::fs::read(p).ok()?;
        let (base, args) = parse_lnk(&data)?;
        return Some((PathBuf::from(base), format!("{args} {params}").trim().to_string()));
    }
    if p.extension().map(|e| e.eq_ignore_ascii_case("wapp")).unwrap_or(false) {
        let info = load_wapp(p)?;
        return Some((p.join(info.entry), format!("{} {params}", info.args).trim().to_string()));
    }
    if p.is_file() {
        return Some((p.to_path_buf(), params.to_string()));
    }
    None
}

/// Known folder resolution for SHGetKnownFolderPath / SHGetFolderPathW.
pub fn known_folder(name: &str) -> PathBuf {
    let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("C:/Users/user"));
    let root = home.join("windulator");
    match name {
        "desktop" => root.join("Desktop"),
        "documents" => root.join("Documents"),
        "downloads" => root.join("Downloads"),
        "pictures" => root.join("Pictures"),
        "music" => root.join("Music"),
        "videos" => root.join("Videos"),
        "profile" => root.join("Profile"),
        "programs" => root.join("Programs"),
        _ => root,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wapp_bundle() {
        let dir = std::env::temp_dir().join(format!("wapp_test_{}", windulator_sys::process::id()));
        let _ = windulator_sys::fs::create_dir_all(&dir);
        windulator_sys::fs::write(dir.join("wapp.conf"), "name=Demo\nexe=bin/demo.exe\nargs=--run\n").unwrap();
        let w = load_wapp(&dir).unwrap();
        assert_eq!(w.name, "Demo");
        assert_eq!(w.entry, "bin/demo.exe");
        assert_eq!(w.args, "--run");
        let _ = windulator_sys::fs::remove_dir_all(&dir);
    }
    #[test]
    fn associations() {
        assert_eq!(association_for("a.txt").as_deref(), Some("notepad"));
        assert_eq!(association_for("a.json").as_deref(), Some("jq"));
        assert_eq!(association_for("a.exe").as_deref(), Some("exec"));
    }
    #[test]
    fn windir_layout_and_start_menu() {
        let root = std::env::temp_dir().join(format!("windir_test_{}", windulator_sys::process::id()));
        std::env::set_var("WINDULATOR_ROOT", &root);
        let r = ensure_windows_layout();
        assert_eq!(r, root);
        assert!(root.join("C:/Windows/System32").is_dir());
        assert!(root.join("C:/Users/user/Documents").is_dir());
        assert!(root.join("C:/Users/user/AppData/Roaming/Microsoft/Windows/Start Menu/Programs").is_dir());
        let n = populate_start_menu(&[("Demo", "C:\\Apps\\demo.exe")]);
        assert_eq!(n, 1);
        let list = list_start_menu();
        assert!(list.iter().any(|(name, t)| name == "Demo.lnk" && t == "C:\\Apps\\demo.exe"));
        let _ = windulator_sys::fs::remove_dir_all(&root);
    }
    #[test]
    fn lnk_writer_and_parser() {
        let data = write_lnk("C:\\Program Files\\App\\app.exe", "");
        let (base, _) = parse_lnk(&data).unwrap();
        assert_eq!(base, "C:\\Program Files\\App\\app.exe");
    }
    #[test]
    fn lnk_roundtrip() {
        // Minimal shell-link header + LinkInfo with a local base path.
        let mut d = vec![0u8; 0x4c];
        d[0..4].copy_from_slice(&0x4cu32.to_le_bytes());
        d[20..24].copy_from_slice(&0x2u32.to_le_bytes()); // HasLinkInfo
        let target = b"C:\\Apps\\demo.exe\0";
        let mut li = vec![0u8; 0x1c];
        let total = 0x1c + target.len();
        li[0..4].copy_from_slice(&(total as u32).to_le_bytes());
        li[8..12].copy_from_slice(&1u32.to_le_bytes());   // LinkInfoFlags = VolumeIDAndLocalBasePath
        li[16..20].copy_from_slice(&0x1cu32.to_le_bytes()); // LocalBasePathOffset
        d.extend_from_slice(&li);
        d.extend_from_slice(target);
        let (base, _args) = parse_lnk(&d).unwrap();
        assert_eq!(base, "C:\\Apps\\demo.exe");
    }
}

// ---- Windows drive layout (windir) -----------------------------------------

/// Root under which the synthetic Windows filesystem lives.  `$WINDULATOR_ROOT`
/// overrides; default is `~/.windulator`.
///
/// P6.1: GetCurrentDirectoryW returns the host cwd, and Windows code (the
/// .NET host resolves `C:\tools\dotnet` relative to it) concatenates that
/// with a drive-qualified path.  A drive-qualified path must therefore also
/// resolve under `win_root()` even when the string has a prefix before `C:`.
pub fn win_root() -> PathBuf {
    if let Ok(r) = std::env::var("WINDULATOR_ROOT") { return PathBuf::from(r); }
    let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    home.join(".windulator")
}

/// If `s` contains a drive-qualified Windows path anywhere (`.../C:/...` or
/// `C:\...`), return the substring starting at the drive letter.
pub fn find_drive_path(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i].is_ascii_alphabetic() && b[i + 1] == b':' && (b[i + 2] == b'/' || b[i + 2] == b'\\') {
            // A drive path must start at the beginning or after a separator/quote/whitespace.
            let ok = i == 0 || matches!(b[i - 1], b'/' | b'\\' | b'"' | b'\'' | b' ' | b'\t');
            if ok { return Some(&s[i..]); }
        }
        i += 1;
    }
    None
}

/// Translate a Windows path (`C:\Windows\System32\x.exe`, `C:/Users/u/...`)
/// into the host path under `win_root()`.  Relative/unix paths are returned
/// unchanged apart from backslash normalization.
pub fn host_path(p: &str) -> String {
    let s = p.replace('\\', "/");
    // P6.1: a drive-qualified path embedded after a host cwd prefix
    // ("/tmp/w/C:/tools/dotnet") resolves to <win_root>/C:/tools/dotnet.
    let s = match find_drive_path(&s) { Some(d) => d.to_string(), None => s };
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let drive = (b[0] as char).to_ascii_uppercase();
        let rest = s[2..].trim_start_matches('/');
        let root = win_root();
        if rest.is_empty() { return root.join(format!("{drive}:")).to_string_lossy().into_owned(); }
        return root.join(format!("{drive}:")).join(rest).to_string_lossy().into_owned();
    }
    s
}

/// The canonical Windows directory names for the synthetic system drive.
pub const SYSTEM_DIRS: &[&str] = &[
    "C:/Windows",
    "C:/Windows/System32",
    "C:/Windows/System32/drivers",
    "C:/Windows/Temp",
    "C:/Windows/Fonts",
    "C:/Program Files",
    "C:/Program Files (x86)",
    "C:/ProgramData",
    "C:/Users/user",
    "C:/Users/user/AppData/Roaming",
    "C:/Users/user/AppData/Local",
    "C:/Users/user/Desktop",
    "C:/Users/user/Documents",
    "C:/Users/user/Downloads",
    "C:/Users/user/Pictures",
    "C:/Users/user/Music",
    "C:/Users/user/Videos",
    "C:/Users/user/AppData/Roaming/Microsoft/Windows/Start Menu/Programs",
    "C:/ProgramData/Microsoft/Windows/Start Menu/Programs",
];

/// Create the `C:\...` directory tree under `win_root()` (idempotent) and
/// return the host root path.  Also drops a `windir.txt` manifest.
pub fn ensure_windows_layout() -> PathBuf {
    let root = win_root();
    for d in SYSTEM_DIRS {
        let _ = windulator_sys::fs::create_dir_all(host_path(d));
    }
    let _ = windulator_sys::fs::write(root.join("windir.txt"), SYSTEM_DIRS.join("\n") + "\n");
    root
}

/// Minimal MS-SHLLINK writer: emits a header with `HasLinkInfo` and a local
/// base path so other Windows tools (and our parser) can resolve it.
pub fn write_lnk(target: &str, args: &str) -> Vec<u8> {
    let mut d = vec![0u8; 0x4c];
    d[0..4].copy_from_slice(&0x4cu32.to_le_bytes());
    let mut flags = 0x2u32; // HasLinkInfo
    if !args.is_empty() { flags |= 0x20; } // HasExpString-bit not used; keep args in header-compatible form
    d[20..24].copy_from_slice(&flags.to_le_bytes());
    let tbytes = target.as_bytes();
    let mut li = vec![0u8; 0x1c];
    let total = 0x1c + tbytes.len() + 1;
    li[0..4].copy_from_slice(&(total as u32).to_le_bytes());
    li[4..8].copy_from_slice(&0x1cu32.to_le_bytes()); // VolumeIDOffset
    li[8..12].copy_from_slice(&1u32.to_le_bytes());   // LocalBasePath present
    li[12..16].copy_from_slice(&0x1cu32.to_le_bytes()); // CommonNetworkRelativeLinkOffset
    li[16..20].copy_from_slice(&0x1cu32.to_le_bytes()); // LocalBasePathOffset
    li[20..24].copy_from_slice(&0u32.to_le_bytes());
    d.extend_from_slice(&li);
    d.extend_from_slice(tbytes);
    d.push(0);
    // CommandLineArguments as a StringData section (unicode) when present.
    if !args.is_empty() {
        let aw: Vec<u16> = args.encode_utf16().collect();
        d.extend_from_slice(&(aw.len() as u16).to_le_bytes());
        for c in &aw { d.extend_from_slice(&c.to_le_bytes()); }
    }
    d
}

/// Build the Start Menu: one `.lnk` per entry under the user's Programs dir.
pub fn populate_start_menu(entries: &[(&str, &str)]) -> usize {
    let _ = ensure_windows_layout();
    let dir = host_path("C:/Users/user/AppData/Roaming/Microsoft/Windows/Start Menu/Programs");
    let _ = windulator_sys::fs::create_dir_all(&dir);
    let mut n = 0;
    for (name, target) in entries {
        let p = Path::new(&dir).join(format!("{name}.lnk"));
        if windulator_sys::fs::write(&p, write_lnk(target, "")).is_ok() { n += 1; }
    }
    n
}

pub fn list_start_menu() -> Vec<(String, String)> {
    let dir = host_path("C:/Users/user/AppData/Roaming/Microsoft/Windows/Start Menu/Programs");
    let mut out = Vec::new();
    if let Ok(rd) = windulator_sys::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
                if let Ok(data) = windulator_sys::fs::read(&p) {
                    if let Some((base, _)) = parse_lnk(&data) {
                        out.push((e.file_name().to_string_lossy().into_owned(), base));
                    }
                }
            }
        }
    }
    out.sort();
    out
}
