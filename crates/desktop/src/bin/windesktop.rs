//! windesktop — the Windows-style desktop shell / system tools for windulator,
//! written in Rust (host-side equivalents of explorer, regedit, taskmgr,
//! services.msc and settings).  One multicall binary:
//!
//!   windesktop layout                 create/print C:\... layout
//!   windesktop ls [DIR]               list a Windows or host directory
//!   windesktop cat FILE               print a file
//!   windesktop run TARGET [ARGS...]   resolve .lnk/.wapp/.exe and launch
//!   windesktop reg list               list registry keys/values
//!   windesktop reg get KEY NAME       read a value
//!   windesktop reg set KEY NAME VAL   write REG_SZ value
//!   windesktop svc list               list services
//!   windesktop svc start|stop NAME    control a service
//!   windesktop proc list              list host processes
//!   windesktop startmenu [add NAME TARGET]
//!   windesktop settings [get|set K V]

use std::path::PathBuf;
use windulator_desktop as desk;

fn root() -> PathBuf { desk::win_root() }

fn reg_path() -> PathBuf {
    if let Ok(p) = std::env::var("WINDULATOR_REGISTRY") { return PathBuf::from(p); }
    root().join("registry.txt")
}
fn svc_path() -> PathBuf {
    if let Ok(p) = std::env::var("WINDULATOR_SERVICES") { return PathBuf::from(p); }
    root().join("services.txt")
}
fn settings_path() -> PathBuf { root().join("settings.conf") }

fn read_kv(path: &PathBuf) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(t) = windulator_sys::fs::read_to_string(path) {
        for l in t.lines() {
            if let Some((k, v)) = l.split_once('=') { out.push((k.to_string(), v.to_string())); }
        }
    }
    out
}
fn write_kv(path: &PathBuf, kv: &[(String, String)]) {
    if let Some(d) = path.parent() { let _ = windulator_sys::fs::create_dir_all(d); }
    let mut s = String::new();
    for (k, v) in kv { s.push_str(&format!("{k}={v}\n")); }
    let _ = windulator_sys::fs::write(path, s);
}

fn cmd_layout() {
    let r = desk::ensure_windows_layout();
    println!("root={}", r.display());
    for d in desk::SYSTEM_DIRS { println!("{d} -> {}", desk::host_path(d)); }
}
fn cmd_ls(args: &[String]) {
    let target = args.first().map(|s| s.as_str()).unwrap_or(".");
    let p = desk::host_path(target);
    match windulator_sys::fs::read_dir(&p) {
        Ok(rd) => {
            let mut items: Vec<String> = rd.flatten().map(|e| {
                let mut n = e.file_name().to_string_lossy().into_owned();
                if e.path().is_dir() { n.push('/'); }
                n
            }).collect();
            items.sort();
            for i in items { println!("{i}"); }
        }
        Err(e) => { eprintln!("ls: {p}: {e}"); windulator_sys::process::exit(1); }
    }
}
fn cmd_cat(args: &[String]) {
    let Some(f) = args.first() else { eprintln!("usage: windesktop cat FILE"); windulator_sys::process::exit(2); };
    let p = desk::host_path(f);
    match windulator_sys::fs::read(&p) {
        Ok(d) => { use std::io::Write; let _ = std::io::stdout().write_all(&d); }
        Err(e) => { eprintln!("cat: {p}: {e}"); windulator_sys::process::exit(1); }
    }
}
fn cmd_run(args: &[String]) {
    let Some(target) = args.first() else { eprintln!("usage: windesktop run TARGET [ARGS...]"); windulator_sys::process::exit(2); };
    let params = args[1..].join(" ");
    let host = desk::host_path(target);
    let resolved = desk::resolve_exec(&host, &params).or_else(|| desk::resolve_exec(target, &params));
    let Some((exe, a)) = resolved else { eprintln!("run: cannot resolve {target}"); windulator_sys::process::exit(1); };
    let rt = std::env::var("WINDULATOR_RT").unwrap_or_else(|_| "windulator-rt".into());
    let mut cmd = windulator_sys::process::Command::new(&rt);
    cmd.arg(&exe);
    for x in a.split_whitespace() { cmd.arg(x); }
    match cmd.status() {
        Ok(st) => windulator_sys::process::exit(st.code().unwrap_or(1)),
        Err(e) => { eprintln!("run: {rt}: {e}"); windulator_sys::process::exit(1); }
    }
}
fn cmd_reg(args: &[String]) {
    let path = reg_path();
    match args.first().map(|s| s.as_str()) {
        Some("list") | None => {
            if let Ok(t) = windulator_sys::fs::read_to_string(&path) { print!("{t}"); }
            else { println!("(empty registry at {})", path.display()); }
        }
        Some("get") => {
            let (key, name) = (args.get(1).cloned().unwrap_or_default(), args.get(2).cloned().unwrap_or_default());
            let mut cur = String::new();
            for l in windulator_sys::fs::read_to_string(&path).unwrap_or_default().lines() {
                if l.starts_with('[') && l.ends_with(']') { cur = l[1..l.len() - 1].to_string(); }
                else if cur.eq_ignore_ascii_case(&key) {
                    if let Some((n, hex)) = l.split_once(':') {
                        if n.eq_ignore_ascii_case(&name) {
                            let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
                            let u: Vec<u16> = bytes.chunks(2).filter(|c| c.len() == 2 && (c[0] != 0 || c[1] != 0)).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                            println!("{}", String::from_utf16_lossy(&u));
                            return;
                        }
                    }
                }
            }
            eprintln!("reg: value not found"); windulator_sys::process::exit(1);
        }
        Some("set") => {
            let (key, name, val) = (args.get(1).cloned().unwrap_or_default(), args.get(2).cloned().unwrap_or_default(), args.get(3).cloned().unwrap_or_default());
            let mut lines: Vec<String> = windulator_sys::fs::read_to_string(&path).unwrap_or_default().lines().map(|s| s.to_string()).collect();
            let mut cur = String::new();
            let mut found_key = false; let mut replaced = false;
            let mut out = Vec::new();
            let hex: String = val.encode_utf16().flat_map(|c| c.to_le_bytes()).chain([0u8, 0]).map(|b| format!("{b:02x}")).collect();
            for l in lines.drain(..) {
                if l.starts_with('[') && l.ends_with(']') {
                    let k = l[1..l.len() - 1].to_string();
                    cur = k.clone();
                    if k.eq_ignore_ascii_case(&key) { found_key = true; }
                    out.push(l);
                } else if cur.eq_ignore_ascii_case(&key) {
                    if let Some((n, _)) = l.split_once(':') {
                        if n.eq_ignore_ascii_case(&name) { out.push(format!("{name}:{hex}")); replaced = true; continue; }
                    }
                    out.push(l);
                } else { out.push(l); }
            }
            if !found_key { out.push(format!("[{key}]")); }
            if !replaced { out.push(format!("{name}:{hex}")); }
            if let Some(d) = path.parent() { let _ = windulator_sys::fs::create_dir_all(d); }
            let _ = windulator_sys::fs::write(&path, out.join("\n") + "\n");
            println!("ok");
        }
        _ => { eprintln!("usage: windesktop reg list|get KEY NAME|set KEY NAME VAL"); windulator_sys::process::exit(2); }
    }
}
struct Svc { name: String, display: String, binpath: String, start: u32, state: u32 }
fn read_svcs() -> Vec<Svc> {
    let mut out: Vec<Svc> = Vec::new();
    if let Ok(t) = windulator_sys::fs::read_to_string(svc_path()) {
        let mut cur: Option<Svc> = None;
        for l in t.lines() {
            if l.starts_with('[') && l.ends_with(']') {
                if let Some(s) = cur.take() { out.push(s); }
                cur = Some(Svc { name: l[1..l.len() - 1].into(), display: String::new(), binpath: String::new(), start: 3, state: 1 });
            } else if let Some((k, v)) = l.split_once('=') {
                if let Some(s) = cur.as_mut() {
                    match k { "display" => s.display = v.into(), "binpath" => s.binpath = v.into(), "start" => s.start = v.parse().unwrap_or(3), "state" => s.state = v.parse().unwrap_or(1), _ => {} }
                }
            }
        }
        if let Some(s) = cur.take() { out.push(s); }
    }
    out
}
fn write_svcs(s: &[Svc]) {
    let p = svc_path();
    if let Some(d) = p.parent() { let _ = windulator_sys::fs::create_dir_all(d); }
    let mut out = String::new();
    for x in s { out.push_str(&format!("[{}]\ndisplay={}\nbinpath={}\nstart={}\nstate={}\n", x.name, x.display, x.binpath, x.start, x.state)); }
    let _ = windulator_sys::fs::write(p, out);
}
fn cmd_svc(args: &[String]) {
    let mut svcs = read_svcs();
    match args.first().map(|s| s.as_str()) {
        Some("list") | None => {
            for s in &svcs { println!("{:<16} {:<10} {}", s.name, if s.state == 4 { "RUNNING" } else { "STOPPED" }, s.display); }
        }
        Some("start") | Some("stop") => {
            let act = &args[0]; let Some(name) = args.get(1) else { eprintln!("usage: windesktop svc {act} NAME"); windulator_sys::process::exit(2); };
            let mut found = None;
            for s in svcs.iter_mut() {
                if s.name.eq_ignore_ascii_case(name) {
                    s.state = if act == "start" { 4 } else { 1 };
                    found = Some((s.name.clone(), s.state));
                    break;
                }
            }
            match found {
                Some((nm, st)) => { write_svcs(&svcs); println!("{} -> {}", nm, if st == 4 { "RUNNING" } else { "STOPPED" }); }
                None => { eprintln!("svc: {name}: not found"); windulator_sys::process::exit(1); }
            }
        }
        Some("create") => {
            let (name, bin) = (args.get(1).cloned().unwrap_or_default(), args.get(2).cloned().unwrap_or_default());
            svcs.push(Svc { name: name.clone(), display: name, binpath: bin, start: 3, state: 1 });
            write_svcs(&svcs); println!("created");
        }
        _ => { eprintln!("usage: windesktop svc list|start NAME|stop NAME|create NAME BINPATH"); windulator_sys::process::exit(2); }
    }
}
fn cmd_proc() {
    println!("{:>8}  {:<24} {}", "PID", "NAME", "CMD");
    if let Ok(rd) = windulator_sys::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.chars().all(|c| c.is_ascii_digit()) { continue; }
            let cmd = windulator_sys::fs::read_to_string(e.path().join("cmdline")).unwrap_or_default().replace('\0', " ");
            let comm = windulator_sys::fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_string();
            println!("{:>8}  {:<24} {}", n, comm, cmd.trim());
        }
    }
}
fn cmd_startmenu(args: &[String]) {
    let _ = desk::ensure_windows_layout();
    match args.first().map(|s| s.as_str()) {
        Some("add") => {
            let (name, target) = (args.get(1).cloned().unwrap_or_default(), args.get(2).cloned().unwrap_or_default());
            let n = desk::populate_start_menu(&[(&name, &target)]);
            println!("added {n} shortcut(s)");
        }
        _ => {
            let mut entries = desk::list_start_menu();
            if entries.is_empty() {
                desk::populate_start_menu(&[
                    ("Windulator Shell", "windesktop"),
                    ("Windows Explorer", "windesktop ls"),
                    ("Registry Editor", "windesktop reg list"),
                    ("Task Manager", "windesktop proc"),
                    ("Services", "windesktop svc list"),
                    ("Settings", "windesktop settings"),
                ]);
                entries = desk::list_start_menu();
            }
            for (n, t) in entries { println!("{n} -> {t}"); }
        }
    }
}
fn cmd_settings(args: &[String]) {
    let p = settings_path();
    match args.first().map(|s| s.as_str()) {
        Some("set") => {
            let (k, v) = (args.get(1).cloned().unwrap_or_default(), args.get(2).cloned().unwrap_or_default());
            let mut kv = read_kv(&p);
            if let Some(e) = kv.iter_mut().find(|(x, _)| x == &k) { e.1 = v; } else { kv.push((k, v)); }
            write_kv(&p, &kv); println!("ok");
        }
        Some("get") => {
            let k = args.get(1).cloned().unwrap_or_default();
            for (a, b) in read_kv(&p) { if a == k { println!("{b}"); return; } }
            windulator_sys::process::exit(1);
        }
        _ => {
            let kv = read_kv(&p);
            if kv.is_empty() {
                let defaults = [("theme", "classic"), ("wallpaper", "solid:#0078d7"), ("user", "user"), ("shell", "windesktop")];
                for (k, v) in defaults { println!("{k}={v}"); }
            } else { for (k, v) in kv { println!("{k}={v}"); } }
        }
    }
}
fn help() {
    eprintln!("usage: windesktop <desktop [--start] [--out FILE]|manifest|layout|ls [DIR]|cat FILE|run TARGET [ARGS...]|reg list|reg get KEY NAME|reg set KEY NAME VAL|svc list|svc start|stop NAME|proc|startmenu [add NAME TARGET]|settings [get K|set K V]>");
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else { help(); windulator_sys::process::exit(2); };
    let rest = &args[1..];
    match cmd.as_str() {
        "layout" => cmd_layout(),
        "ls" => cmd_ls(rest),
        "cat" => cmd_cat(rest),
        "run" => cmd_run(rest),
        "reg" => cmd_reg(rest),
        "svc" => cmd_svc(rest),
        "proc" => cmd_proc(),
        "startmenu" => cmd_startmenu(rest),
        "settings" => cmd_settings(rest),
        "desktop" => {
            // Render the Windows-style desktop (wallpaper, taskbar, Start
            // button, clock, optional Start menu and sample windows) to PPM.
            let start_open = rest.iter().any(|a| a == "--start");
            let out_path = rest.iter().position(|a| a == "--out").and_then(|i| rest.get(i + 1)).cloned()
                .unwrap_or_else(|| "windesktop.ppm".into());
            let windows = vec![
                desk::desktop::ShellWindow { title: "Windulator Explorer".into(), x: 120, y: 90, w: 380, h: 220, color: desk::desktop::Rgb(0xf0, 0xf0, 0xf0) },
                desk::desktop::ShellWindow { title: "Registry Editor".into(), x: 540, y: 150, w: 320, h: 180, color: desk::desktop::Rgb(0xff, 0xff, 0xff) },
            ];
            let fb = desk::desktop::render_desktop(&windows, start_open, desk::desktop::default_menu_items(), "12:00");
            let ppm = fb.to_ppm();
            if let Err(e) = windulator_sys::fs::write(&out_path, &ppm) { eprintln!("desktop: {out_path}: {e}"); windulator_sys::process::exit(1); }
            println!("desktop {}x{} start={} -> {} ({} bytes)", fb.w, fb.h, start_open, out_path, ppm.len());
        }
        "summary" => {
            println!("WINDESKTOP_SUMMARY_BEGIN");
            println!("dirs={}", desk::manifest::SYSTEM_DIRS.len());
            println!("assocs={}", desk::manifest::ASSOCIATIONS.len());
            println!("shell=windesktop");
            println!("taskbar=windesktop-taskbar");
            println!("startmenu=windesktop-startmenu");
            println!("explorer=windesktop-explorer");
            println!("regedit=windesktop-regedit");
            println!("taskmgr=windesktop-taskmgr");
            println!("services=windesktop-services");
            println!("settings=windesktop-settings");
            println!("dialogs=windesktop-dialogs");
            println!("WINDESKTOP_SUMMARY_END");
        }
        "manifest" => {
            let mut buf = vec![0u8; 4096];
            let n = desk::manifest::write_manifest(&mut buf);
            use std::io::Write;
            let _ = std::io::stdout().write_all(&buf[..n]);
        }
        "-h" | "--help" | "help" => help(),
        _ => { help(); windulator_sys::process::exit(2); }
    }
}
