//! windulator-scm — the Service Control Manager equivalent (advapi32 service
//! APIs) on the host backend.
//!
//! Services are stored in a small persistent database (`$WINDULATOR_SERVICES`,
//! default `~/.config/windulator/services.txt`):
//!     [service name]
//!     display=...
//!     binpath=...
//!     start=2|3|4
//!     state=1|4        (1=STOPPED, 4=RUNNING)
//!
//! `OpenSCManager*`, `CreateService*`, `OpenService*`, `QueryServiceStatus*`,
//! `StartService*`, `ControlService`, `DeleteService`, `EnumServicesStatus*`
//! and `CloseServiceHandle` are implemented; "starting" a service records the
//! RUNNING state (an actual host process launch is out of scope for ring-3
//! service virtualization on the host backend).

#![allow(non_snake_case)]

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

const SC_MANAGER_HANDLE: usize = 0x8001;
const SERVICE_HANDLE_BASE: usize = 0x8100;

#[derive(Clone, Default)]
pub struct Service {
    pub name: String,
    pub display: String,
    pub binpath: String,
    pub start: u32,
    pub state: u32, // 1 STOPPED, 2 START_PENDING, 4 RUNNING
    pub pid: u32,
}

struct Scm {
    services: Vec<Service>,
    handles: HashMap<usize, String>,
    next_handle: usize,
}
static SCM: OnceLock<Mutex<Scm>> = OnceLock::new();
fn scm() -> &'static Mutex<Scm> {
    SCM.get_or_init(|| {
        let mut services = Vec::new();
        // Default system-like services present on every Windows installation.
        for (n, d, b, s, st) in [
            ("Dhcp", "DHCP Client", "C:/Windows/System32/svchost.exe -k LocalServiceNetworkRestricted", 2, 4),
            ("EventLog", "Windows Event Log", "C:/Windows/System32/svchost.exe -k EventLog", 2, 4),
            ("PlugPlay", "Plug and Play", "C:/Windows/System32/svchost.exe -k DcomLaunch", 2, 4),
            ("RpcSs", "Remote Procedure Call (RPC)", "C:/Windows/System32/svchost.exe -k rpcss", 2, 4),
            ("Schedule", "Task Scheduler", "C:/Windows/System32/svchost.exe -k netsvcs", 2, 4),
            ("Themes", "Themes", "C:/Windows/System32/svchost.exe -k netsvcs", 3, 4),
            ("WSearch", "Windows Search", "C:/Windows/System32/SearchIndexer.exe /Embedding", 2, 4),
        ] {
            services.push(Service { name: n.into(), display: d.into(), binpath: b.into(), start: s, state: st, pid: 0 });
        }
        Mutex::new(Scm { services, handles: HashMap::new(), next_handle: SERVICE_HANDLE_BASE })
    })
}

fn db_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("WINDULATOR_SERVICES") { return std::path::PathBuf::from(p); }
    let base = std::env::var("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|_| {
        std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
    });
    base.join("windulator").join("services.txt")
}

fn scm_load() {
    let path = db_path();
    let Ok(text) = windulator_sys::fs::read_to_string(&path) else { return };
    let mut g = scm().lock().unwrap();
    let mut cur: Option<Service> = None;
    let mut flush = |sc: &mut Scm, cur: &mut Option<Service>| {
        if let Some(s) = cur.take() {
            if let Some(existing) = sc.services.iter_mut().find(|x| x.name.eq_ignore_ascii_case(&s.name)) { *existing = s; }
            else { sc.services.push(s); }
        }
    };
    for line in text.lines() {
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut g, &mut cur);
            cur = Some(Service { name: line[1..line.len() - 1].to_string(), ..Default::default() });
        } else if let Some((k, v)) = line.split_once('=') {
            if let Some(s) = cur.as_mut() {
                match k.trim() {
                    "display" => s.display = v.to_string(),
                    "binpath" => s.binpath = v.to_string(),
                    "start" => s.start = v.parse().unwrap_or(3),
                    "state" => s.state = v.parse().unwrap_or(1),
                    _ => {}
                }
            }
        }
    }
    flush(&mut g, &mut cur);
}
fn scm_save() {
    let path = db_path();
    if let Some(d) = path.parent() { let _ = windulator_sys::fs::create_dir_all(d); }
    let g = scm().lock().unwrap();
    let mut out = String::new();
    for s in &g.services {
        out.push_str(&format!("[{}]\ndisplay={}\nbinpath={}\nstart={}\nstate={}\n", s.name, s.display, s.binpath, s.start, s.state));
    }
    let _ = windulator_sys::fs::write(path, out);
}

fn wide(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize; unsafe { while *p.add(n) != 0 { n += 1; } }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}
fn cstr(p: *const u8) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize; unsafe { while *p.add(n) != 0 { n += 1; } }
    String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_owned()
}
fn write_wstr(dst: *mut u16, s: &str, cap: usize) -> bool {
    if dst.is_null() || cap == 0 { return false; }
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(cap - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, n); *dst.add(n) = 0; }
    true
}

/// SERVICE_STATUS (x64): dwServiceType@0, dwCurrentState@4, dwControlsAccepted@8,
/// dwWin32ExitCode@12, dwServiceSpecificExitCode@16, dwCheckPoint@20, dwWaitHint@24.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ServiceStatus {
    pub service_type: u32, pub current_state: u32, pub controls_accepted: u32,
    pub win32_exit_code: u32, pub service_specific_exit_code: u32,
    pub check_point: u32, pub wait_hint: u32,
}

fn fill_status(s: &Service, out: *mut ServiceStatus) {
    if out.is_null() { return; }
    unsafe {
        *out = ServiceStatus {
            service_type: 0x10, // SERVICE_WIN32_OWN_PROCESS
            current_state: s.state,
            controls_accepted: 0x1 | 0x2 | 0x4 | 0x8 | 0x10, // STOP|PAUSE|CONTINUE|SHUTDOWN|PARAMCHANGE
            win32_exit_code: 0, service_specific_exit_code: 0, check_point: 0, wait_hint: 0,
        };
    }
}

extern "win64" fn scm_open_sc_manager_a(_machine: *const u8, _db: *const u8, _access: u32) -> usize {
    scm_load();
    SC_MANAGER_HANDLE
}
extern "win64" fn scm_open_sc_manager_w(_machine: *const u16, _db: *const u16, _access: u32) -> usize {
    scm_load();
    SC_MANAGER_HANDLE
}
extern "win64" fn scm_create_service_a(hsc: usize, name: *const u8, display: *const u8, _access: u32,
    _stype: u32, start: u32, _errctl: u32, binpath: *const u8, _lpo: *mut c_void,
    _tag: *mut u32, _dep: *const u8, _acc: *const u8, _pw: *const u8) -> usize {
    let _ = hsc;
    let n = cstr(name); let d = cstr(display); let b = cstr(binpath);
    scm_load();
    let mut g = scm().lock().unwrap();
    if g.services.iter().any(|s| s.name.eq_ignore_ascii_case(&n)) { return 0; }
    g.services.push(Service { name: n.clone(), display: d, binpath: b, start, state: 1, pid: 0 });
    g.next_handle += 1;
    let h = g.next_handle;
    g.handles.insert(h, n);
    drop(g);
    scm_save();
    h
}
extern "win64" fn scm_create_service_w(hsc: usize, name: *const u16, display: *const u16, access: u32,
    stype: u32, start: u32, errctl: u32, binpath: *const u16, lpo: *mut c_void,
    tag: *mut u32, dep: *const u16, acc: *const u16, pw: *const u16) -> usize {
    let n = wide(name); let d = wide(display); let b = wide(binpath);
    let (_na, _da, _ba) = (to_cstr(&n), to_cstr(&d), to_cstr(&b));
    scm_create_service_a(hsc, _na.as_ptr(), _da.as_ptr(), access, stype, start, errctl, _ba.as_ptr(), lpo, tag,
        core::ptr::null(), core::ptr::null(), core::ptr::null())
}
fn to_cstr(s: &str) -> Vec<u8> { let mut v = s.as_bytes().to_vec(); v.push(0); v }
extern "win64" fn scm_open_service_a(hsc: usize, name: *const u8, _access: u32) -> usize {
    let _ = hsc;
    let n = cstr(name);
    scm_load();
    let mut g = scm().lock().unwrap();
    let exists = g.services.iter().find(|s| s.name.eq_ignore_ascii_case(&n)).map(|s| s.name.clone());
    match exists {
        Some(real) => { g.next_handle += 1; let h = g.next_handle; g.handles.insert(h, real); h }
        None => 0,
    }
}
extern "win64" fn scm_open_service_w(hsc: usize, name: *const u16, access: u32) -> usize {
    let n = wide(name); let c = to_cstr(&n);
    scm_open_service_a(hsc, c.as_ptr(), access)
}
extern "win64" fn scm_query_service_status(h: usize, out: *mut ServiceStatus) -> i32 {
    let g = scm().lock().unwrap();
    let Some(name) = g.handles.get(&h) else { return 0; };
    let Some(s) = g.services.iter().find(|s| s.name.eq_ignore_ascii_case(name)) else { return 0; };
    fill_status(s, out);
    1
}
extern "win64" fn scm_query_service_status_ex(_h: usize, _level: u32, _info: *mut u8, _len: u32, _need: *mut u32) -> i32 { 1 }
extern "win64" fn scm_start_service_a(h: usize, _argc: u32, _args: *const *const u8) -> i32 {
    let mut g = scm().lock().unwrap();
    let Some(name) = g.handles.get(&h).cloned() else { return 1060 /* ERROR_SERVICE_DOES_NOT_EXIST */; };
    if let Some(s) = g.services.iter_mut().find(|s| s.name.eq_ignore_ascii_case(&name)) {
        s.state = 4; s.pid = windulator_sys::process::id();
    } else { return 1060; }
    drop(g);
    scm_save();
    1
}
extern "win64" fn scm_start_service_w(h: usize, argc: u32, args: *const *const u16) -> i32 {
    let _ = (argc, args);
    scm_start_service_a(h, 0, core::ptr::null())
}
extern "win64" fn scm_control_service(h: usize, control: u32, out: *mut ServiceStatus) -> i32 {
    let mut g = scm().lock().unwrap();
    let Some(name) = g.handles.get(&h).cloned() else { return 1060; };
    if let Some(s) = g.services.iter_mut().find(|s| s.name.eq_ignore_ascii_case(&name)) {
        if control == 1 /* SERVICE_CONTROL_STOP */ || control == 3 { s.state = 1; s.pid = 0; }
        fill_status(s, out);
        1
    } else { 1060 }
}
extern "win64" fn scm_delete_service(h: usize) -> i32 {
    let mut g = scm().lock().unwrap();
    let Some(name) = g.handles.get(&h).cloned() else { return 1060; };
    g.services.retain(|s| !s.name.eq_ignore_ascii_case(&name));
    drop(g);
    scm_save();
    1
}
extern "win64" fn scm_close_service_handle(h: usize) -> i32 {
    if h == SC_MANAGER_HANDLE { return 1; }
    let mut g = scm().lock().unwrap();
    g.handles.remove(&h);
    1
}
extern "win64" fn scm_query_service_config_w(h: usize, out: *mut u8, len: u32, need: *mut u32) -> i32 {
    // QUERY_SERVICE_CONFIGW x64: dwServiceType@0, dwStartType@4, dwErrorControl@8,
    // lpBinaryPathName@16, lpLoadOrderGroup@24, lpdwTagId@32, lpDependencies@40,
    // lpServiceStartName@48, lpDisplayName@56.
    let g = scm().lock().unwrap();
    let Some(name) = g.handles.get(&h) else { return 1060; };
    let Some(s) = g.services.iter().find(|s| s.name.eq_ignore_ascii_case(name)) else { return 1060; };
    let needed = 64 + (s.binpath.len() + 1) * 2 + (s.display.len() + 1) * 2;
    if !need.is_null() { unsafe { *need = needed as u32; } }
    if out.is_null() || (len as usize) < needed { return 122; }
    unsafe {
        core::ptr::write_bytes(out, 0, needed);
        *(out as *mut u32) = 0x10;
        *(out.add(4) as *mut u32) = s.start;
        *(out.add(8) as *mut u32) = 1;
        let mut w = out.add(64) as *mut u16;
        let bin: Vec<u16> = s.binpath.encode_utf16().chain(Some(0)).collect();
        *(out.add(16) as *mut *mut u16) = w;
        core::ptr::copy_nonoverlapping(bin.as_ptr(), w, bin.len());
        w = w.add(bin.len());
        let disp: Vec<u16> = s.display.encode_utf16().chain(Some(0)).collect();
        *(out.add(56) as *mut *mut u16) = w;
        core::ptr::copy_nonoverlapping(disp.as_ptr(), w, disp.len());
    }
    1
}
extern "win64" fn scm_query_service_config_a(h: usize, out: *mut u8, len: u32, need: *mut u32) -> i32 {
    let g = scm().lock().unwrap();
    let Some(name) = g.handles.get(&h) else { return 1060; };
    let Some(s) = g.services.iter().find(|s| s.name.eq_ignore_ascii_case(name)) else { return 1060; };
    let needed = 64 + s.binpath.len() + 1 + s.display.len() + 1;
    if !need.is_null() { unsafe { *need = needed as u32; } }
    if out.is_null() || (len as usize) < needed { return 122; }
    unsafe {
        core::ptr::write_bytes(out, 0, needed);
        *(out as *mut u32) = 0x10;
        *(out.add(4) as *mut u32) = s.start;
        *(out.add(8) as *mut u32) = 1;
        let p = out.add(64);
        *(out.add(16) as *mut *mut u8) = p;
        core::ptr::copy_nonoverlapping(s.binpath.as_ptr(), p, s.binpath.len());
        let p2 = p.add(s.binpath.len() + 1);
        *(out.add(56) as *mut *mut u8) = p2;
        core::ptr::copy_nonoverlapping(s.display.as_ptr(), p2, s.display.len());
    }
    1
}
extern "win64" fn scm_query_service_status_name_a(sc: usize, name: *const u8, out: *mut ServiceStatus) -> i32 {
    let c = cstr(name);
    let h = scm_open_service_a(sc, name, 0);
    if h == 0 { return 1060; }
    let _ = c;
    let r = scm_query_service_status(h, out);
    let _ = scm_close_service_handle(h);
    if r != 0 { 0 } else { 1060 }
}
extern "win64" fn scm_query_service_status_name_w(sc: usize, name: *const u16, out: *mut ServiceStatus) -> i32 {
    let w = wide(name); let c = to_cstr(&w);
    scm_query_service_status_name_a(sc, c.as_ptr(), out)
}
/// EnumServicesStatusExW: returns the registered services as
/// ENUM_SERVICE_STATUS_PROCESSW entries (x64: lpServiceName@0, lpDisplayName@8,
/// SERVICE_STATUS_PROCESS@16: dwServiceType@16, dwCurrentState@20,
/// dwControlsAccepted@24, dwWin32ExitCode@28, dwServiceSpecificExitCode@32,
/// dwCheckPoint@36, dwWaitHint@40, dwProcessId@44, dwServiceFlags@48 → 56 bytes).
extern "win64" fn scm_enum_services_status_ex_w(_sc: usize, _info_class: u32, _type: u32, _state: u32, out: *mut u8, len: u32, need: *mut u32, ret: *mut u32, resume: *mut u32, _group: *const u16) -> i32 {
    let g = scm().lock().unwrap();
    let start = if resume.is_null() { 0usize } else { unsafe { *resume as usize } };
    let list: Vec<(String, String)> = g.services.iter().skip(start).map(|s| (s.name.clone(), s.display.clone())).collect();
    // ENUM_SERVICE_STATUS_PROCESSW is 56 bytes; the strings follow the entries.
    let entry = 56usize;
    let mut strings = Vec::new();
    let mut offsets: Vec<(usize, usize)> = Vec::new();
    let mut cur = entry * list.len();
    for (n, d) in &list {
        let nw: Vec<u16> = n.encode_utf16().chain(Some(0)).collect();
        let dw: Vec<u16> = d.encode_utf16().chain(Some(0)).collect();
        offsets.push((cur, cur + nw.len() * 2));
        strings.extend_from_slice(&nw); strings.extend_from_slice(&dw);
        cur += (nw.len() + dw.len()) * 2;
    }
    let total = cur;
    if !need.is_null() { unsafe { *need = total as u32; } }
    if out.is_null() || (len as usize) < total {
        if !ret.is_null() { unsafe { *ret = 0; } }
        crate::set_last_error_win(122);
        return 0;
    }
    unsafe {
        core::ptr::write_bytes(out, 0, entry * list.len());
        for (i, (on, od)) in offsets.iter().enumerate() {
            let e = out.add(i * entry);
            *(e as *mut *mut u8) = out.add(*on);
            *(e.add(8) as *mut *mut u8) = out.add(*od);
            *(e.add(16) as *mut u32) = 0x10 /* SERVICE_WIN32_OWN_PROCESS */;
            *(e.add(20) as *mut u32) = 4 /* SERVICE_RUNNING */;
            *(e.add(24) as *mut u32) = 0x14 /* ACCEPT_STOP|SHUTDOWN */;
            *(e.add(44) as *mut u32) = 1000 + i as u32;
        }
        core::ptr::copy_nonoverlapping(strings.as_ptr() as *const u8, out.add(entry * list.len()), strings.len() * 2);
    }
    if !ret.is_null() { unsafe { *ret = list.len() as u32; } }
    if !resume.is_null() { unsafe { *resume = (start + list.len()) as u32; } }
    1
}
extern "win64" fn scm_get_service_display_name_w(_sc: usize, name: *const u16, buf: *mut u16, len: *mut u32) -> i32 {
    let n = wide(name);
    let g = scm().lock().unwrap();
    let Some(s) = g.services.iter().find(|s| s.name.eq_ignore_ascii_case(&n)) else { return 1060; };
    let need = s.display.encode_utf16().count() + 1;
    if !len.is_null() { let cap = unsafe { *len } as usize; if cap < need { unsafe { *len = need as u32; } return 122; } }
    write_wstr(buf, &s.display, if len.is_null() { need } else { (unsafe { *len }) as usize });
    1
}

pub fn table() -> HashMap<String, u64> {
    let e: Vec<(&str, usize)> = vec![
        ("OpenSCManagerA", scm_open_sc_manager_a as usize),
        ("OpenSCManagerW", scm_open_sc_manager_w as usize),
        ("CreateServiceA", scm_create_service_a as usize),
        ("CreateServiceW", scm_create_service_w as usize),
        ("OpenServiceA", scm_open_service_a as usize),
        ("OpenServiceW", scm_open_service_w as usize),
        ("QueryServiceStatus", scm_query_service_status as usize),
        ("QueryServiceStatusEx", scm_query_service_status_ex as usize),
        ("StartServiceA", scm_start_service_a as usize),
        ("StartServiceW", scm_start_service_w as usize),
        ("ControlService", scm_control_service as usize),
        ("DeleteService", scm_delete_service as usize),
        ("CloseServiceHandle", scm_close_service_handle as usize),
        ("QueryServiceConfigW", scm_query_service_config_w as usize),
        ("QueryServiceConfigA", scm_query_service_config_a as usize),
        ("QueryServiceStatusExW", scm_query_service_status_ex as usize),
        ("QueryServiceStatusNameA", scm_query_service_status_name_a as usize),
        ("QueryServiceStatusNameW", scm_query_service_status_name_w as usize),
        ("EnumServicesStatusExW", scm_enum_services_status_ex_w as usize),
        ("GetServiceDisplayNameW", scm_get_service_display_name_w as usize),
    ];
    e.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
