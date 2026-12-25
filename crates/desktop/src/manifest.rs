//! no_std-compatible canonical desktop manifest shared by the host shell
//! (`windesktop manifest`) and the easyos ring-3 guest (`windesktop_guest`).
//! The exact byte sequence is part of the host/easyos matrix test.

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

pub const ASSOCIATIONS: &[(&str, &str)] = &[
    (".bmp", "viewer"), (".cmd", "cmd"), (".exe", "exec"), (".html", "browser"),
    (".json", "jq"), (".log", "notepad"), (".md", "notepad"), (".png", "viewer"),
    (".txt", "notepad"), (".wapp", "windulator-desktop"),
];

/// Write the canonical manifest bytes into `out`; returns the number of bytes
/// written (always <= out.len()).
pub fn write_manifest(out: &mut [u8]) -> usize {
    let mut n = 0usize;
    let mut push = |s: &str, out: &mut [u8], n: &mut usize| {
        for &b in s.as_bytes() {
            if *n < out.len() { out[*n] = b; *n += 1; }
        }
    };
    push("windulator-desktop manifest v1\n", out, &mut n);
    for d in SYSTEM_DIRS {
        push(d, out, &mut n); push("\n", out, &mut n);
    }
    for (ext, assoc) in ASSOCIATIONS {
        push(ext, out, &mut n); push("=", out, &mut n); push(assoc, out, &mut n); push("\n", out, &mut n);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_is_stable() {
        let mut buf = [0u8; 4096];
        let n = write_manifest(&mut buf);
        let s = core::str::from_utf8(&buf[..n]).unwrap();
        assert!(s.starts_with("windulator-desktop manifest v1\nC:/Windows\n"));
        assert!(s.contains(".json=jq\n"));
        assert!(s.ends_with(".wapp=windulator-desktop\n"));
    }
}
