//! windulator-desktop — Windows desktop shell components (Rust): shortcut
//! (.lnk) parsing, file-association database, .wapp application bundles, and
//! the desktop/shell helper logic used by shell32 (ShellExecuteExW,
//! SHGetKnownFolderPath).
//!
//! These are the host-side equivalents of explorer.exe / shell32 pieces and
//! remain valid on easyos (pure Rust, only std file I/O).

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
    let text = std::fs::read_to_string(dir.join("wapp.conf")).ok()?;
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
        let data = std::fs::read(p).ok()?;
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
        let dir = std::env::temp_dir().join(format!("wapp_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("wapp.conf"), "name=Demo\nexe=bin/demo.exe\nargs=--run\n").unwrap();
        let w = load_wapp(&dir).unwrap();
        assert_eq!(w.name, "Demo");
        assert_eq!(w.entry, "bin/demo.exe");
        assert_eq!(w.args, "--run");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn associations() {
        assert_eq!(association_for("a.txt").as_deref(), Some("notepad"));
        assert_eq!(association_for("a.json").as_deref(), Some("jq"));
        assert_eq!(association_for("a.exe").as_deref(), Some("exec"));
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
