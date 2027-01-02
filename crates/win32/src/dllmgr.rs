//! win32 DLL manager: loads real PE64 DLLs from the application directory and
//! `C:\Windows\System32`-style search paths, binds their imports against the
//! registered symbol tables (and previously loaded DLLs), resolves exports
//! (including forwarded exports), runs `DllMain(DLL_PROCESS_ATTACH)` and keeps
//! the module list for `GetModuleHandle`/`GetProcAddress`/PEB `Ldr`.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

pub type SymbolResolver = fn(&str, Option<&str>, u16, bool) -> Option<u64>;

#[derive(Clone)]
pub struct ModuleInfo {
    pub name: String,       // lower-case file name, e.g. "libcurl-x64.dll"
    pub path: String,       // host path
    pub base: u64,
    pub size: u64,
    pub entry: u64,
    pub exports: HashMap<String, u64>,
    pub ordinal_exports: HashMap<u16, u64>,
    pub is_dll: bool,
}

struct Manager {
    modules: Vec<ModuleInfo>,
    resolver: Option<SymbolResolver>,
    search_dirs: Vec<String>,
    stubs: HashMap<String, u64>,
    stub_labels: Vec<String>,
    stub_page: usize,
    stub_next: usize,
    exe_path: String,
}

static MANAGER: OnceLock<Mutex<Manager>> = OnceLock::new();

fn manager() -> &'static Mutex<Manager> {
    MANAGER.get_or_init(|| Mutex::new(Manager {
        modules: Vec::new(), resolver: None, search_dirs: Vec::new(),
        stubs: HashMap::new(), stub_labels: Vec::new(), stub_page: 0, stub_next: 0, exe_path: String::new(),
    }))
}

pub fn set_resolver(r: SymbolResolver) {
    manager().lock().unwrap().resolver = Some(r);
}

/// Register the main executable image (already mapped by the runner).
pub fn register_main_image(path: &str, base: u64, size: u64, entry: u64, is_dll: bool) {
    // Store an absolute host path for the main image so GetModuleFileName
    // returns a usable full path (CoreCLR apphost derives the managed DLL
    // path from it).
    let abs_path = if std::path::Path::new(path).is_absolute() {
        path.to_string()
    } else {
        windulator_sys::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string())
    };
    let path = abs_path.as_str();
    let mut m = manager().lock().unwrap();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    m.exe_path = path.to_string();
    if let Some(dir) = path.rsplit_once(['/', '\\']).map(|x| x.0.to_string()) {
        m.search_dirs.push(dir);
    }
    // Search next to the exe, and a System32-like directory if present.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() { m.search_dirs.push(d.to_string_lossy().into_owned()); }
    }
    m.modules.push(ModuleInfo {
        name: name.clone(), path: path.to_string(), base, size, entry,
        exports: HashMap::new(), ordinal_exports: HashMap::new(), is_dll,
    });
    // Also register common expected DLL names -> main image for GetModuleHandle.
    let _ = name;
}

pub fn add_search_dir(dir: &str) {
    manager().lock().unwrap().search_dirs.push(dir.to_string());
}

pub fn set_main_exports(exports: &[(String, u64)]) {
    let mut m = manager().lock().unwrap();
    if let Some(main) = m.modules.first_mut() {
        for (n, a) in exports { main.exports.insert(n.clone(), *a); }
    }
}

/// Build a minimal PEB->Ldr InMemoryOrderModuleList (LDR_DATA_TABLE_ENTRY
/// chain) in host-allocated memory.  Returns (ldr_ptr, module_list_head).
/// Each entry: { InMemoryOrderLinks(16), DllBase(8), EntryPoint(8), SizeOfImage(4),
/// FullDllName UNICODE_STRING(16), BaseDllName UNICODE_STRING(16) } — offsets
/// match winternl.h on x64 (Flink@0, Blink@8, DllBase@0x30, EntryPoint@0x38,
/// SizeOfImage@0x40, FullDllName@0x48, BaseDllName@0x58).
pub fn build_peb_ldr() -> (u64, u64) {
    // Use host mmap for the Ldr structures so the mid-range pointers are
    // consistent with the mapped PE image checks (below 2GB or shared pages).
    use std::alloc::{alloc_zeroed, Layout};
    let mods = list_modules();
    let n = mods.len();
    let ldr_size = 0x80usize;
    let ent_size = 0x120usize;
    // P6.1: the unicode pool must hold every module's full path and base name
    // (rounded up to 8 bytes each).  A fixed 16 KB pool overflowed the
    // allocation once MSBuild loaded many modules -> heap corruption
    // (0xc0000005 in the CLR, corrupted double-linked list in glibc).
    let unicode_pool = mods.iter().map(|m| {
        let full = m.path.encode_utf16().count();
        let base = m.name.encode_utf16().count();
        ((full + 1) * 2 + 7) & !7usize
    }).sum::<usize>() + mods.iter().map(|m| {
        let base = m.name.encode_utf16().count();
        ((base + 1) * 2 + 7) & !7usize
    }).sum::<usize>() + 64;
    unsafe {
        let layout = Layout::from_size_align(ldr_size + ent_size * n + unicode_pool, 16).unwrap();
        let base = alloc_zeroed(layout) as *mut u8;
        let ldr = base;
        // PEB_LDR_DATA: InLoadOrderModuleList @0x10, InMemoryOrderModuleList @0x20,
        // InInitializationOrderModuleList @0x30.
        let inload = ldr.add(0x10);
        let inmem = ldr.add(0x20);
        let ininit = ldr.add(0x30);
        for h in [inload, inmem, ininit] {
            *(h as *mut u64) = h as u64;
            *(h.add(8) as *mut u64) = h as u64;
        }
        let mut upool = base.add(ldr_size + ent_size * n);
        let mut prev_mem: *mut u8 = inmem;
        let mut prev_load: *mut u8 = inload;
        let mut prev_init: *mut u8 = ininit;
        for (i, m) in mods.iter().enumerate() {
            let e = base.add(ldr_size + i * ent_size);
            // LDR_DATA_TABLE_ENTRY x64: InLoadOrderLinks@0x00,
            // InMemoryOrderLinks@0x10, InInitializationOrderLinks@0x20,
            // DllBase@0x30, EntryPoint@0x38, SizeOfImage@0x40,
            // FullDllName@0x48, BaseDllName@0x58.
            let link_at = |p: *mut u8| -> *mut u8 { p };
            // helper to append node into a list (link field at e+off)
            let mut append = |head: *mut u8, prev: &mut *mut u8, off: usize| {
                let node = e.add(off);
                *(*prev as *mut u64) = node as u64;
                *(node.add(8) as *mut u64) = *prev as u64;
                *(node as *mut u64) = head as u64;
                *(head.add(8) as *mut u64) = node as u64;
                *prev = node;
            };
            append(inload, &mut prev_load, 0x00);
            append(inmem, &mut prev_mem, 0x10);
            append(ininit, &mut prev_init, 0x20);
            let _ = link_at;
            *(e.add(0x30) as *mut u64) = m.base;
            *(e.add(0x38) as *mut u64) = m.entry;
            *(e.add(0x40) as *mut u32) = m.size as u32;
            let full: Vec<u16> = m.path.encode_utf16().collect();
            let b = upool as *mut u16;
            for (j, ch) in full.iter().enumerate() { *b.add(j) = *ch; }
            *b.add(full.len()) = 0;
            *(e.add(0x48) as *mut u16) = (full.len() * 2) as u16;
            *(e.add(0x4a) as *mut u16) = ((full.len() + 1) * 2) as u16;
            *(e.add(0x50) as *mut u64) = b as u64;
            upool = upool.add(((full.len() + 1) * 2 + 7) & !7);
            let base_n: Vec<u16> = m.name.encode_utf16().collect();
            let bb = upool as *mut u16;
            for (j, ch) in base_n.iter().enumerate() { *bb.add(j) = *ch; }
            *bb.add(base_n.len()) = 0;
            *(e.add(0x58) as *mut u16) = (base_n.len() * 2) as u16;
            *(e.add(0x5a) as *mut u16) = ((base_n.len() + 1) * 2) as u16;
            *(e.add(0x60) as *mut u64) = bb as u64;
            upool = upool.add(((base_n.len() + 1) * 2 + 7) & !7);
        }
        if std::env::var_os("WINDULATOR_VERBOSE").is_some() {
            eprintln!("[windulator] Ldr built at {:#x}: head={:#x} flink={:#x} n={}", ldr as u64, inmem as u64, *(inmem as *const u64), n);
        }
        (ldr as u64, inmem as u64)
    }
}

pub fn main_base() -> u64 {
    manager().lock().unwrap().modules.first().map(|m| m.base).unwrap_or(0)
}

pub fn list_modules() -> Vec<ModuleInfo> {
    manager().lock().unwrap().modules.clone()
}

fn find_module_locked(m: &Manager, name: &str) -> Option<ModuleInfo> {
    let n = name.to_ascii_lowercase();
    let n = if n.contains('.') { n } else { format!("{n}.dll") };
    m.modules.iter().find(|mi| mi.name == n).cloned()
}

pub fn find_module(name: &str) -> Option<ModuleInfo> { find_module_locked(&manager().lock().unwrap(), name) }

pub fn find_module_by_addr(addr: u64) -> Option<ModuleInfo> {
    manager().lock().unwrap().modules.iter().find(|m| addr >= m.base && addr < m.base + m.size).cloned()
}

pub fn find_module_by_base(base: u64) -> Option<ModuleInfo> {
    manager().lock().unwrap().modules.iter().find(|m| m.base == base).cloned()
}

pub fn export_of(hmodule: u64, name: Option<&str>, ordinal: u16) -> Option<u64> {
    let m = manager().lock().unwrap();
    let mi = m.modules.iter().find(|x| x.base == hmodule)?;
    match name {
        Some(n) => mi.exports.get(n).copied().or_else(|| mi.exports.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| *v)),
        None => mi.ordinal_exports.get(&ordinal).copied(),
    }
}

/// The PEB address captured at startup (set by the runner) so newly loaded
/// modules can be appended to PEB->Ldr.
static PEB_ADDR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn set_peb(addr: u64) { PEB_ADDR.store(addr, std::sync::atomic::Ordering::SeqCst); }
/// The process PEB captured at startup (threads share the process PEB).
pub fn primary_peb() -> u64 { PEB_ADDR.load(std::sync::atomic::Ordering::SeqCst) }
fn refresh_peb_ldr() {
    let peb = PEB_ADDR.load(std::sync::atomic::Ordering::SeqCst);
    if peb == 0 { return; }
    let (ldr, _) = build_peb_ldr();
    unsafe { *((peb + 0x18) as *mut u64) = ldr; }
}

/// Resolve an export address in a mapped PE image, handling forwarded exports
/// ("OTHERDLL.Symbol" string RVAs inside the export directory).
fn parse_export_table(file: &[u8], pe: &windulator_loader::Pe, base: u64, path: &str, resolver: SymbolResolver) -> (HashMap<String, u64>, HashMap<u16, u64>) {
    use windulator_loader as loader;
    let mut names = HashMap::new();
    let mut ords = HashMap::new();
    // Re-parse the export directory from the raw file to detect forwarders.
    // The loader gives us named exports; forwarded ones have rva pointing into
    // the export directory range.  Simpler: check whether base+rva lands in the
    // .edata section by testing rva against export dir RVA range from headers.
    let exp_dir = export_dir_range(file);
    for e in &pe.exports {
        let addr = if let Some((lo, hi)) = exp_dir {
            if e.rva >= lo && e.rva < hi {
                // Forwarded export: string at file offset.
                let s = rva_string(file, &pe, e.rva).unwrap_or_default();
                if let Some((dll, sym)) = s.split_once('.') {
                    resolve_from_dll(&dll, &sym, 0, false, resolver).unwrap_or(0)
                } else { 0 }
            } else { base + e.rva as u64 }
        } else { base + e.rva as u64 };
        names.insert(e.name.clone(), addr);
        ords.insert(e.ordinal as u16, addr);
    }
    let _ = path;
    (names, ords)
}

fn export_dir_range(file: &[u8]) -> Option<(u32, u32)> {
    if file.len() < 0x40 { return None; }
    let e_lfanew = u32::from_le_bytes(file[0x3c..0x40].try_into().ok()?) as usize;
    let opt = e_lfanew + 24;
    if opt + 112 + 16 > file.len() { return None; }
    let exp_rva = u32::from_le_bytes(file[opt + 112..opt + 116].try_into().ok()?);
    let exp_size = u32::from_le_bytes(file[opt + 116..opt + 120].try_into().ok()?);
    if exp_rva == 0 { None } else { Some((exp_rva, exp_rva + exp_size)) }
}

fn rva_string(file: &[u8], pe: &windulator_loader::Pe, rva: u32) -> Option<String> {
    if rva < pe.size_of_headers { return None; }
    for s in &pe.sections {
        let end = s.virtual_address + s.virtual_size.max(s.size_of_raw_data);
        if rva >= s.virtual_address && rva < end {
            let delta = rva - s.virtual_address;
            if delta < s.size_of_raw_data {
                let off = (s.pointer_to_raw_data + delta) as usize;
                if off >= file.len() { return None; }
                let rest = &file[off..];
                let n = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
                return Some(String::from_utf8_lossy(&rest[..n]).into_owned());
            }
        }
    }
    None
}

/// Resolve (dll, symbol) from loaded modules first, then the built-in tables.
fn resolve_from_dll(dll: &str, name: &str, ordinal: u16, by_ord: bool, resolver: SymbolResolver) -> Option<u64> {
    let lower = dll.to_ascii_lowercase();
    // P1: if the guest ships a real DLL for this name (e.g. link.exe's
    // tbbmalloc.dll), prefer its exports over the generic built-in stubs.
    // Otherwise a Rust stub would be mixed with the real DLL's internal
    // allocator state.
    if let Some(a) = resolve_disk_export(&lower, name, ordinal, by_ord) {
        return Some(a);
    }
    // A real DLL already loaded with this name.
    {
        let m = manager().lock().unwrap();
        if let Some(mi) = m.modules.iter().find(|x| x.name == lower || x.name == format!("{lower}.dll")) {
            let r = if by_ord { mi.ordinal_exports.get(&ordinal).copied() }
                    else { mi.exports.get(name).copied().or_else(|| mi.exports.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v)) };
            if let Some(a) = r { return Some(a); }
        }
    }
    // Built-in Rust DLL table (includes API-set mapping).
    if let Some(a) = resolver(&lower, if by_ord { None } else { Some(name) }, ordinal, by_ord) {
        return Some(a);
    }
    // Otherwise: load the real PE DLL from the search path.
    if let Some(mi) = load_library(&lower) {
        let r = if by_ord { mi.ordinal_exports.get(&ordinal).copied() }
                else { mi.exports.get(name).copied().or_else(|| mi.exports.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v)) };
        if let Some(a) = r { return Some(a); }
    }
    None
}

fn locate_dll(name: &str) -> Option<String> {
    let n = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    let candidates = [n.clone(), if n.ends_with(".dll") { n.clone() } else { format!("{n}.dll") }];
    let dirs = manager().lock().unwrap().search_dirs.clone();
    for c in &candidates {
        for d in &dirs {
            let p = format!("{d}/{c}");
            if std::path::Path::new(&p).is_file() { return Some(p); }
        }
        // P1: MUI resource DLLs (clui.dll, linkui.dll, ...) live in a `1033/`
        // language subdirectory next to the tool; mirror Windows' MUI loader.
        for d in &dirs {
            let p = format!("{d}/1033/{c}");
            if std::path::Path::new(&p).is_file() { return Some(p); }
        }
        // Also try the current directory.
        if std::path::Path::new(c).is_file() { return Some(c.clone()); }
    }
    None
}

/// Load a real PE64 DLL (or find one already loaded). Returns its ModuleInfo.
pub fn load_library(name: &str) -> Option<ModuleInfo> {
    let lower = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    let lower = if lower.ends_with(".dll") { lower } else { format!("{lower}.dll") };
    if let Some(m) = find_module(&lower) { return Some(m); }
    let resolver = manager().lock().unwrap().resolver?;
    // Full / relative path given: try it directly (Win32 backslash paths,
    // leading "\" from a Windows-style root like "\tmp\...", or a host path).
    let path = {
        // Normalize Win32 paths: drive-qualified ("C:\\tmp\\x.dll"), POSIX-rooted
        // ("\\tmp\\x.dll") and host ("/tmp/x.dll") forms all locate the same file.
        let mut w = name.to_string();
        let bytes = w.as_bytes();
        let mut root_alt: Option<String> = None;
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            if let Ok(root) = std::env::var("WINDULATOR_ROOT") {
                let drive = (bytes[0] as char).to_ascii_uppercase();
                let rest = w[2..].replace('\\', "/");
                let rest = rest.trim_start_matches('/');
                root_alt = Some(format!("{}/{drive}:/{}", root.trim_end_matches('/'), rest));
            }
            w = w[2..].to_string();
        }
        let direct = w.replace('\\', "/");
        let cand = if direct.starts_with('/') { direct.clone() } else { format!("/{direct}") };
        if let Some(alt) = root_alt { if std::path::Path::new(&alt).is_file() { alt } else if std::path::Path::new(&direct).is_file() { direct } else if std::path::Path::new(&cand).is_file() { cand } else { locate_dll(&lower)? } }
        else if std::path::Path::new(&direct).is_file() { direct }
        else if std::path::Path::new(&cand).is_file() { cand }
        else { locate_dll(&lower)? }
    };
    let file = windulator_sys::fs::read(&path).ok()?;
    let pe = match windulator_loader::parse(&file) {
        Ok(p) => p,
        Err(_) => {
            // Managed assemblies are often IL-only PE32 (x86) images: map them
            // flat as data (headers + sections) for metadata reading.
            return map_flat_pe(&file, &path, &lower);
        }
    };
    // Map the DLL with a resolver that can recursively load other real DLLs.
    let img = windulator_loader::map_image(&file, &pe, |dll, sym, ord, by_ord| {
        let base_addr = {
            let m = manager().lock().unwrap();
            m.modules.iter().find(|x| x.base == 0).map(|_| 0u64).unwrap_or(0)
        };
        let _ = base_addr;
        if let Some(a) = resolve_from_dll(dll, sym.unwrap_or(""), ord, by_ord, resolver) {
            return Some(a);
        }
        // Unresolved: get a diagnostic stub from the runner's allocator.
        Some(alloc_stub(&format!("{}!{}", dll, sym.unwrap_or("?"))))
    }).ok()?;
    let (exports, ordinal_exports) = parse_export_table(&file, &pe, img.base, &path, resolver);
    let entry = if pe.entry_rva != 0 { img.base + pe.entry_rva as u64 } else { 0 };
    let info = ModuleInfo {
        name: lower.clone(), path: path.clone(), base: img.base, size: img.size as u64, entry,
        exports, ordinal_exports, is_dll: true,
    };
    manager().lock().unwrap().modules.push(info.clone());
    refresh_peb_ldr();
    // P7: optional host-side probe.  When `WINDULATOR_PROBE=<hex-offset>[,...]`
    // is set, patch a 12-byte absolute jump at `base+offset` to a logging
    // thunk so a specific function entry (e.g. msedge.dll +0x7dd1b0) can be
    // observed without a debugger.  Only "msedge.dll" is instrumented.
    if lower == "msedge.dll" || lower == "embeddedbrowserwebview.dll" { install_offsets_probe(&img); install_store_probes(&img); }
    // Register unwind tables so SEH works inside the DLL.
    crate::seh::register_pe_tables(img.base, img.size as u64);
    crate::tls::register_image(img.base, img.size as u64);
    // TLS callbacks run with DLL_PROCESS_ATTACH before DllMain, like Windows.
    crate::tls::run_image_callbacks(img.base, 1);
    // DllMain(hinstDLL, DLL_PROCESS_ATTACH, NULL).
    if entry != 0 {
        let f: extern "win64" fn(u64, u32, *mut c_void) -> i32 = unsafe { core::mem::transmute(entry) };
        let _ = f(img.base, 1, core::ptr::null_mut());
    }
    Some(info)
}

/// P6.2: GPU DLLs that should use the real PE implementation when the guest
/// ships one (DXVK's d3d11.dll/dxgi.dll, vkd3d-proton's d3d12.dll, the real
/// d3dcompiler_47.dll) instead of the built-in software implementation.
pub fn prefer_disk_gpu_dll(name: &str) -> bool {
    let n = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    let n = if n.ends_with(".dll") { n } else { format!("{n}.dll") };
    matches!(n.as_str(), "d3d11.dll" | "dxgi.dll" | "d3d12.dll" | "d3d10.dll" | "d3d10_1.dll"
        | "d3d10core.dll" | "d3d9.dll" | "d3dcompiler_47.dll" | "d3dcompiler_43.dll" | "vulkan-1.dll")
}

/// Resolve a symbol from a real PE DLL on disk (used by the runner when the
/// built-in table has no implementation and the guest ships the real DLL, e.g.
/// link.exe's tbbmalloc.dll).  Does NOT consult the built-in table again.
pub fn resolve_disk_export(dll: &str, name: &str, ordinal: u16, by_ord: bool) -> Option<u64> {
    let mi = load_library(dll)?;
    if by_ord { mi.ordinal_exports.get(&ordinal).copied() }
    else { mi.exports.get(name).copied().or_else(|| mi.exports.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v)) }
}

/// Free a loaded module (we keep the mapping until process exit, like
/// Windows refcounted modules; FreeLibrary just drops the reference).
/// Map an arbitrary PE image (including IL-only PE32 managed assemblies) flat
/// at a free address: copy headers and each section at its RVA.  No imports,
/// relocations or DllMain are processed.
fn map_flat_pe(file: &[u8], path: &str, lower: &str) -> Option<ModuleInfo> {
    if file.len() < 0x40 || &file[0..2] != b"MZ" { return None; }
    let e_lfanew = u32::from_le_bytes(file[0x3c..0x40].try_into().ok()?) as usize;
    if e_lfanew + 24 > file.len() || &file[e_lfanew..e_lfanew + 4] != b"PE\0\0" { return None; }
    let coff = e_lfanew + 4;
    let nsec = u16::from_le_bytes(file[coff + 2..coff + 4].try_into().ok()?) as usize;
    let optsz = u16::from_le_bytes(file[coff + 16..coff + 18].try_into().ok()?) as usize;
    let opt = coff + 20;
    let magic = u16::from_le_bytes(file[opt..opt + 2].try_into().ok()?);
    let (size_of_image, size_of_headers) = if magic == 0x20b {
        (u32::from_le_bytes(file[opt + 56..opt + 60].try_into().ok()?),
         u32::from_le_bytes(file[opt + 60..opt + 64].try_into().ok()?))
    } else if magic == 0x10b {
        (u32::from_le_bytes(file[opt + 56..opt + 60].try_into().ok()?),
         u32::from_le_bytes(file[opt + 60..opt + 64].try_into().ok()?))
    } else { return None; };
    let size = (size_of_image as usize + 0xfff) & !0xfff;
    
    let p = unsafe { windulator_sys::libc::mmap(core::ptr::null_mut(), size, 3, 0x22, -1, 0) };
    if p == !0usize as *mut u8 || p.is_null() { return None; }
    let base = p as u64;
    let hdr = (size_of_headers as usize).min(file.len()).min(size);
    unsafe { core::ptr::copy_nonoverlapping(file.as_ptr(), p, hdr); }
    let sec_table = opt + optsz;
    for i in 0..nsec {
        let o = sec_table + i * 40;
        if o + 40 > file.len() { break; }
        let vsz = u32::from_le_bytes(file[o + 8..o + 12].try_into().ok()?) as usize;
        let va = u32::from_le_bytes(file[o + 12..o + 16].try_into().ok()?) as usize;
        let raw = u32::from_le_bytes(file[o + 16..o + 20].try_into().ok()?) as usize;
        let ptr = u32::from_le_bytes(file[o + 20..o + 24].try_into().ok()?) as usize;
        let len = raw.min(vsz.max(raw)).min(file.len().saturating_sub(ptr));
        if len > 0 && va + len <= size {
            unsafe { core::ptr::copy_nonoverlapping(file.as_ptr().add(ptr), p.add(va), len); }
        }
    }
    let info = ModuleInfo {
        name: lower.to_string(), path: path.to_string(), base, size: size as u64,
        entry: 0, exports: HashMap::new(), ordinal_exports: HashMap::new(), is_dll: true,
    };
    manager().lock().unwrap().modules.push(info.clone());
    refresh_peb_ldr();
    Some(info)
}

/// Load a PE file as a data file (LOAD_LIBRARY_AS_DATAFILE): map its bytes at a
/// fresh base without relocations, imports or DllMain.  Used by CoreCLR to read
/// managed assemblies (which are IL-only, may lack relocations, and share the
/// host executable's preferred base).
pub fn load_library_as_data(name: &str) -> Option<ModuleInfo> {
    let lower = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
    let lower = if lower.ends_with(".dll") { lower } else { format!("{lower}.dll") };
    if let Some(m) = find_module(&lower) { return Some(m); }
    let mut w = name.to_string();
    let bytes = w.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() { w = w[2..].to_string(); }
    let direct = w.replace('\\', "/");
    let cand = if direct.starts_with('/') { direct.clone() } else { format!("/{direct}") };
    let path = if std::path::Path::new(&direct).is_file() { direct }
        else if std::path::Path::new(&cand).is_file() { cand }
        else {
            // Resource/satellite DLLs requested by full path (e.g.
            // C:\...\out\en-US\mscorrc.dll) fall back to the bare file name
            // searched next to the application (en-US resources are not
            // shipped, only the neutral mscorrc.dll).
            let base = lower.clone();
            if let Some(p) = locate_dll(&base) { p } else { return None; }
        };
    let file = windulator_sys::fs::read(&path).ok()?;
    let pe = windulator_loader::parse(&file).ok()?;
    let mut host = DataHost;
    let img = windulator_loader::map_image_with(&mut host, &file, &pe).ok()?;
    let info = ModuleInfo {
        name: lower.clone(), path: path.clone(), base: img.base, size: img.size as u64,
        entry: 0, exports: HashMap::new(), ordinal_exports: HashMap::new(), is_dll: true,
    };
    manager().lock().unwrap().modules.push(info.clone());
    refresh_peb_ldr();
    // CoreCLR loads managed assemblies with LOAD_LIBRARY_AS_DATAFILE but still
    // executes ReadyToRun native code from them (e.g. System.Private.CoreLib),
    // so their .pdata unwind tables must be registered for SEH.
    crate::seh::register_pe_tables(img.base, img.size as u64);
    Some(info)
}

/// Host that maps a PE image at any free address and performs no relocation or
/// import resolution (data-file semantics).
struct DataHost;
impl windulator_loader::Host for DataHost {
    fn alloc(&mut self, _preferred: u64, len: usize) -> Option<u64> {
        
        let p = unsafe { windulator_sys::libc::mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0) };
        if p == !0usize as *mut u8 || p.is_null() { None } else { Some(p as u64) }
    }
    fn writable(&mut self, addr: u64) -> *mut u8 { addr as *mut u8 }
    fn protect(&mut self, addr: u64, len: usize, prot: i32) {
        
        unsafe { windulator_sys::libc::mprotect(addr as *mut u8, len, prot); }
    }
    fn resolve(&mut self, _dll: &str, _name: Option<&str>, _ord: u16, _by_ord: bool) -> Option<u64> { Some(0) }
    fn missing(&mut self, _dll: &str, _name: Option<&str>, _ord: u16, _by_ord: bool) -> u64 { 0 }
}

pub fn free_library(_base: u64) -> bool { true }

fn alloc_stub(label: &str) -> u64 {
    let mut m = manager().lock().unwrap();
    if let Some(a) = m.stubs.get(label) { return *a; }
    unsafe {
        if m.stub_page == 0 {
            
            let p = windulator_sys::libc::mmap(core::ptr::null_mut(), 0x10000, 7, 0x22, -1, 0);
            if p == !0usize as *mut u8 || p.is_null() { return 0; }
            m.stub_page = p as usize;
        }
        let code = (m.stub_page as *mut u8).add(m.stub_next * 32);
        m.stub_next += 1;
        let idx = 0x7fff_0000u32 + m.stubs.len() as u32;
        // mov ecx, idx; mov rax, <missing_handler>; jmp rax
        *code.add(0) = 0xb9;
        core::ptr::write_unaligned(code.add(1) as *mut u32, idx);
        *code.add(5) = 0x48; *code.add(6) = 0xb8;
        let handler: extern "win64" fn(u32) -> u64 = missing_stub_handler;
        core::ptr::write_unaligned(code.add(7) as *mut u64, handler as usize as u64);
        *code.add(15) = 0xff; *code.add(16) = 0xe0;
        let addr = code as u64;
        m.stub_labels.push(label.to_string());
        m.stubs.insert(label.to_string(), addr);
        addr
    }
}

extern "win64" fn missing_stub_handler(idx: u32) -> u64 {
    if std::env::var_os("WINDULATOR_VERBOSE").is_some() {
        let n = idx.wrapping_sub(0x7fff_0000) as usize;
        let label = { let m = manager().lock().unwrap(); m.stub_labels.get(n).cloned().unwrap_or_default() };
        eprintln!("[windulator] missing DLL import called (via dllmgr): {label}");
    }
    0
}


// ---- P7: host-side offset probes (no debugger needed) ------------------------
// Usage: WINDULATOR_PROBE=7dd1b0,181aca0 (comma separated hex RVAs, msedge.dll).
// Each entry is replaced by `jmp [rip+0]; dq thunk` (14 bytes); the thunk logs
// rcx/rdx/r8/r9 + memory hints, then executes the original 14 bytes and jumps
// back to site+14.  Only use on functions whose first 14 bytes are position
// independent (push/sub/lea reg,reg are fine).
/// Per-site record of the last observed `[rcx+0x20]` value so we can report
/// transitions (who changes it, from what to what).
static PROBE_LAST20: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<(usize, u64), (u64, u64)>>> = std::sync::OnceLock::new();
fn probe_last20() -> &'static std::sync::Mutex<std::collections::HashMap<(usize, u64), (u64, u64)>> {
    PROBE_LAST20.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[inline(never)]
#[no_mangle]
pub extern "win64" fn windulator_probe_log(site: usize, regs: *const u64) -> u64 {
    if regs.is_null() { return 0; }
    // Limit per-site verbosity (default 8 messages; override with
    // WINDULATOR_PROBE_LIMIT).
    {
        let limit: u32 = std::env::var("WINDULATOR_PROBE_LIMIT").ok()
            .and_then(|v| v.trim().parse().ok()).unwrap_or(8);
        static COUNTS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<usize, u32>>> = std::sync::OnceLock::new();
        let mut g = COUNTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())).lock().unwrap();
        let e = g.entry(site).or_insert(0);
        *e += 1;
        if *e > limit { return 0; }
    }
    let rsp = unsafe { *regs };
    let rcx = unsafe { *regs.add(1) };
    let rdx = unsafe { *regs.add(2) };
    let r8 = unsafe { *regs.add(3) };
    let r9 = unsafe { *regs.add(4) };
    let rsi = unsafe { *regs.add(5) };
    let rdi = unsafe { *regs.add(6) };
    let mut extra = String::new();
    // Safe read: only dereference pointers inside a readable host mapping.
    unsafe fn readable(a: u64, len: usize) -> bool {
        if a < 0x10000 || a > 0x0000_7fff_ffff_ffff { return false; }
        match windulator_sys::mem_lookup(a as usize) {
            Some((start, end, prot)) => prot & 1 != 0 && (a as usize) + len <= end && (a as usize) >= start,
            None => false,
        }
    }
    unsafe {
        // P7: if rdi looks like a heap/struct pointer with a refcount at +8
        // (e.g. 0x5d0966 lock decl 0x8(%rdi)), print it as rc.
        if readable(rdi, 0x10) {
            let rc = unsafe { *((rdi as *const u8).add(8) as *const u32) };
            extra.push_str(&format!(" rdi+8={}", rc));
        }
        if readable(rcx, 0x30) {
            let p = rcx as *const u64;
            extra.push_str(&format!(" rcx[0..4]={:x?}", [*p, *p.add(1), *p.add(2), *p.add(3)]));
            let p20 = *p.add(4);
            {
                let mut g = probe_last20().lock().unwrap();
                let e = g.entry((site, rcx)).or_insert((0, 0));
                if e.0 != p20 || e.1 != 0 && e.1 != p20 {
                    if e.0 != 0 {
                        eprintln!("[probe] TRANSITION site={:x} rcx={:x} +0x20: {:#x} -> {:#x}", site, rcx, e.0, p20);
                    }
                    e.0 = p20;
                }
            }
            if readable(p20, 0x10) {
                let q = p20 as *const u64;
                extra.push_str(&format!(" [rcx+0x20]={:x}->{:x?}", p20, [*q, *q.add(1)]));
            }
        }
        if readable(rcx, 0x170) {
            let p = rcx as *const u64;
            let p168 = *p.add(0x168 / 8);
            extra.push_str(&format!(" [rcx+0x168]={:x}", p168));
            if readable(p168, 0x10) {
                let q = p168 as *const u64;
                extra.push_str(&format!(" ->{:x?}", [*q, *q.add(1)]));
            }
            let pm8 = *p.sub(1);
            extra.push_str(&format!(" [rcx-8]={:x}", pm8));
            if readable(pm8, 0x10) {
                let q = pm8 as *const u64;
                extra.push_str(&format!(" ->{:x?}", [*q, *q.add(1)]));
            }
        }
        if readable(rdx, 0x10) {
            let p = rdx as *const u64;
            extra.push_str(&format!(" rdx[0..2]={:x?}", [*p, *p.add(1)]));
            let r0 = *p;
            if readable(r0, 0x10) {
                let q = r0 as *const u64;
                extra.push_str(&format!(" [rdx]->{:x?}", [*q, *q.add(1)]));
            }
        }
        if readable(r8, 0x10) {
            let p = r8 as *const u64;
            extra.push_str(&format!(" r8[0..2]={:x?}", [*p, *p.add(1)]));
            let r0 = *p;
            if readable(r0, 0x10) {
                let q = r0 as *const u64;
                extra.push_str(&format!(" [r8]->{:x?}", [*q, *q.add(1)]));
            }
        }
        if readable(rsp, 8) {
            let ret = *(rsp as *const u64);
            extra.push_str(&format!(" ret={:x} rsp={:x}", ret, rsp));
        }
        // P7: scan the guest stack for return addresses inside loaded PE
        // modules (msedge.dll etc) to get a call chain for mid-function probes.
        {
            let mut chain: Vec<String> = Vec::new();
            let mut a = rsp;
            let mut seen = 0usize;
            for _ in 0..512 {
                if !readable(a, 8) { break; }
                let v = *(a as *const u64);
                if v > 0x10000 {
                    if let Some(m) = crate::dllmgr::find_module_by_addr(v) {
                        if crate::seh::is_pe_code(v) {
                            let tag = format!("{}+{:#x}", m.name, v - m.base);
                            if !chain.contains(&tag) { chain.push(tag); seen += 1; if seen >= 10 { break; } }
                        }
                    }
                }
                a += 8;
            }
            if !chain.is_empty() { extra.push_str(&format!(" bt=[{}]", chain.join(","))); }
        }
        extra.push_str(&format!(" rsi={:x} rdi={:x}", rsi, rdi));
        if readable(rsi, 0x30) {
            let p = rsi as *const u64;
            extra.push_str(&format!(" rsi[0..4]={:x?}", [*p, *p.add(1), *p.add(2), *p.add(3)]));
        }
        if readable(rsi, 0xb0) {
            let b = rsi as *const u8;
            let f78 = unsafe { *b.add(0x78) };
            let f79 = unsafe { *b.add(0x79) };
            let a0 = unsafe { *b.add(0xa0) };
            let a8 = unsafe { *b.add(0xa8) };
            extra.push_str(&format!(" rsi.flags: 78={:#x} 79={:#x} a0={:#x} a8={:#x}", f78, f79, a0, a8));
        }
    }
    eprintln!("[probe] tid={} site={:x} rcx={:x} rdx={:x} r8={:x} r9={:x}{}", windulator_sys::thread_id(), site, rcx, rdx, r8, r9, extra);
    0
}

/// Minimal x86-64 instruction length decoder (enough for typical prologues).
fn x64_insn_len(b: &[u8]) -> usize {
    let mut i = 0usize;
    // legacy prefixes
    while i < b.len() && matches!(b[i], 0x66 | 0x67 | 0xF0 | 0xF2 | 0xF3 | 0x2E | 0x36 | 0x3E | 0x26 | 0x64 | 0x65) { i += 1; }
    let mut rex = 0u8;
    if i < b.len() && (b[i] & 0xF0) == 0x40 { rex = b[i]; i += 1; }
    if i >= b.len() { return i; }
    let op = b[i]; i += 1;
    let has_rex_w = rex & 8 != 0;
    // 2-byte opcodes
    if op == 0x0F {
        if i >= b.len() { return i; }
        let op2 = b[i]; i += 1;
        match op2 {
            0x1F | 0x18 => { // nop/prefetch: modrm (+sib/disp)
                return i + modrm_len(&b[i..], 0, false);
            }
            0x80..=0x8F => { // jcc rel32
                return i + 4;
            }
            _ => {
                let l = modrm_len(&b[i..], 0, false);
                return i + l;
            }
        }
    }
    match op {
        0x50..=0x5F | 0x90 | 0x98 | 0x99 | 0xC3 | 0xCC | 0xF8 | 0xF9 | 0xFC | 0xFD => i,
        0x68 => i + 4,          // push imm32
        0x6A => i + 1,          // push imm8
        0xB0..=0xB7 => i + 1,   // mov r8, imm8
        0xB8..=0xBF => i + if has_rex_w { 8 } else { 4 },
        0xE8 | 0xE9 => i + 4,
        0xEB | 0xE0..=0xE3 | 0x70..=0x7F => i + 1,
        _ => {
            let imm = imm_size_for(op, has_rex_w);
            let l = modrm_len(&b[i..], imm as i32, has_rex_w);
            i + l + imm
        }
    }
}
fn imm_size_for(op: u8, rex_w: bool) -> usize {
    match op {
        0x80 | 0x82 | 0x83 | 0xC0 | 0xC1 | 0xC6 | 0x6B => 1,
        0xC7 => 4,
        // add/or/adc/sbb/and/sub/xor/cmp with modrm: imm32 (imm8 with 0x83 only)
        0x81 | 0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D => 4,
        0xB8..=0xBF => if rex_w { 8 } else { 4 },
        0x69 => 4,
        0xF6 => 1,
        0xF7 => 4,
        0xA9 => 4, // test eax, imm32
        _ => 0,
    }
}
fn modrm_len(b: &[u8], _imm: i32, _rex_w: bool) -> usize {
    if b.is_empty() { return 0; }
    let m = b[0];
    let modb = m >> 6;
    let rm = m & 7;
    let mut l = 1usize;
    if modb != 3 {
        if rm == 4 { l += 1; } // SIB
        if modb == 0 { if rm == 5 { l += 4; } }
        else if modb == 1 { l += 1; }
        else if modb == 2 { l += 4; }
    }
    l
}

/// If the instruction starting at `b` has a RIP-relative memory operand
/// (modrm mod=00 rm=101), return the byte offset of its disp32 within `b`.
fn riprel_disp_off(b: &[u8]) -> Option<usize> {
    let mut i = 0usize;
    while i < b.len() && matches!(b[i], 0x66 | 0x67 | 0xF0 | 0xF2 | 0xF3 | 0x2E | 0x36 | 0x3E | 0x26 | 0x64 | 0x65) { i += 1; }
    if i < b.len() && (b[i] & 0xF0) == 0x40 { i += 1; }
    if i >= b.len() { return None; }
    let op = b[i]; i += 1;
    let has_modrm = match op {
        0x0F => {
            if i >= b.len() { return None; }
            let op2 = b[i]; i += 1;
            // Only common two-byte opcodes with modrm; jcc has none.
            !(0x80..=0x8F).contains(&op2)
        }
        0x50..=0x5F | 0x90 | 0x98 | 0x99 | 0xC3 | 0xCC | 0xF8 | 0xF9 | 0xFC | 0xFD | 0x68 | 0x6A
        | 0xB0..=0xB7 | 0xB8..=0xBF | 0xE8 | 0xE9 | 0xEB | 0xE0..=0xE3 | 0x70..=0x7F => false,
        _ => true,
    };
    if !has_modrm || i >= b.len() { return None; }
    let m = b[i];
    if (m >> 6) == 0 && (m & 7) == 5 { return Some(i + 1); }
    None
}

/// Log a mid-function store captured by `WINDULATOR_PROBE_STORE`.
#[inline(never)]
#[no_mangle]
pub extern "win64" fn windulator_store_probe_log(addr: u64, val: u64, frame: u64) -> u64 {
    let old = if addr > 0x10000 && addr < 0x0000_7fff_ffff_ffff {
        let p = addr as *const u64;
        unsafe { *p }
    } else { 0 };
    let mut bt = String::new();
    if frame > 0x10000 && frame < 0x0000_7fff_ffff_ffff {
        let mut a = frame + 8;
        let mut chain: Vec<String> = Vec::new();
        for _ in 0..512 {
            if !windulator_sys::mem_range_ok(a as usize, 8, false) { break; }
            let v = unsafe { *(a as *const u64) };
            if v > 0x10000 {
                if let Some(m) = crate::dllmgr::find_module_by_addr(v) {
                    if crate::seh::is_pe_code(v) {
                        let tag = format!("{}+{:#x}", m.name, v - m.base);
                        if !chain.contains(&tag) { chain.push(tag); if chain.len() >= 10 { break; } }
                    }
                }
            }
            a += 8;
        }
        if !chain.is_empty() { bt = format!(" bt=[{}]", chain.join(",")); }
    }
    let mut regs = String::new();
    if frame > 0x10000 && frame < 0x0000_7fff_ffff_ffff {
        let rd = |off: i64| -> u64 {
            let a = (frame as i64 + off) as u64;
            if windulator_sys::mem_range_ok(a as usize, 8, false) { unsafe { *(a as *const u64) } } else { 0 }
        };
        regs = format!(" rsi={:#x} rdi={:#x} rax={:#x}", rd(-8), rd(-16), rd(-72));
    }
    eprintln!("[store] tid={} addr={:#x} old={:#x} new={:#x}{}{}", windulator_sys::thread_id(), addr, old, val, regs, bt);
    0
}

/// `WINDULATOR_PROBE_STORE=<hex RVA>[,<hex RVA>...]` (msedge.dll): patch a
/// mid-function **store** instruction (`mov [rdx], r8` style) so the value
/// written (from r8, destination rdx) is logged before the store executes.
/// The original instructions (decoded whole until >= 5 bytes) run in the thunk
/// and execution resumes after them.
fn install_store_probes(img: &windulator_loader::MappedImage) {
    let Ok(spec) = std::env::var("WINDULATOR_PROBE_STORE") else { return };
    let offsets: Vec<u64> = spec.split(',').filter_map(|s| u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()).collect();
    if offsets.is_empty() { return; }
    let page_size = 0x1000usize;
    for off in offsets.iter() {
        let site = img.base + *off;
        if *off + 0x80 >= img.size as u64 { continue; }
        unsafe {
            let orig_area: [u8; 32] = core::ptr::read_volatile(site as *const [u8; 32]);
            let mut n = 0usize;
            let mut has_short_branch = false;
            while n < 5 && n < 24 {
                let l = x64_insn_len(&orig_area[n..]);
                if l == 0 { break; }
                let op = orig_area[n];
                // Short relative branches (rel8) cannot be relocated into the
                // far thunk; skip such sites instead of silently corrupting control flow.
                if matches!(op, 0x70..=0x7F | 0xEB | 0xE0..=0xE3) { has_short_branch = true; }
                n += l;
            }
            if n < 5 || n > 24 || has_short_branch { if has_short_branch { eprintln!("[probe] skip {:#x}: short branch in prefix", site); } continue; }
            // Allocate thunk within ±2GB.
            let mut thunk = 0usize;
            let mut delta: i64 = 0x10000;
            while delta < 0x7000_0000 {
                for sign in [1i64, -1i64] {
                    let hint = (site as i64 + sign * delta) as usize;
                    let p = windulator_sys::libc::mmap(hint as *mut u8, page_size, 7, 0x22, -1, 0);
                    if !p.is_null() && p as usize != !0usize {
                        let addr = p as usize;
                        if (addr as i64 - site as i64).abs() < 0x7fff_0000 { thunk = addr; break; }
                        let _ = windulator_sys::libc::munmap(p, page_size);
                    }
                }
                if thunk != 0 { break; }
                delta *= 2;
            }
            if thunk == 0 { continue; }
            let mut code: Vec<u8> = Vec::new();
            // Frame with rbp so the stack can be realigned safely and the
            // saved registers restored from rbp-relative offsets (a previous
            // version stored the saved rsp in the shadow space, which the
            // callee clobbered -> crash).
            code.extend_from_slice(&[0x55]);                             // push rbp
            code.extend_from_slice(&[0x48, 0x89, 0xE5]);                 // mov rbp, rsp
            // Save rsi, rdi, r11, r10, r9, r8, rdx, rcx, rax then flags.
            code.extend_from_slice(&[0x56, 0x57, 0x41, 0x53, 0x41, 0x52, 0x41, 0x51, 0x41, 0x50, 0x52, 0x51, 0x50]);
            code.extend_from_slice(&[0x9C]);                             // pushfq
            // rcx = rdx (address), rdx = r8 (value), r8 = rbp (frame for bt)
            code.extend_from_slice(&[0x48, 0x89, 0xD1]);                 // mov rcx, rdx
            code.extend_from_slice(&[0x4C, 0x89, 0xC2]);                 // mov rdx, r8
            code.extend_from_slice(&[0x49, 0x89, 0xE8]);                 // mov r8, rbp
            code.extend_from_slice(&[0x48, 0x83, 0xE4, 0xF0]);           // and rsp, -16
            code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x20]);           // sub rsp, 0x20 (shadow)
            code.push(0x48); code.push(0xB8); code.extend_from_slice(&(windulator_store_probe_log as u64).to_le_bytes());
            code.extend_from_slice(&[0xFF, 0xD0]);                       // call rax
            // rbp-0x50 = 9 pushes (72) + flags (8) = 80 bytes below rbp
            code.extend_from_slice(&[0x48, 0x8D, 0x65, 0xB0]);           // lea rsp, [rbp-0x50]
            code.extend_from_slice(&[0x9D]);                             // popfq
            // pop in reverse: rax,rcx,rdx,r8,r9,r10,r11,rdi,rsi
            code.extend_from_slice(&[0x58, 0x59, 0x5A, 0x41, 0x58, 0x41, 0x59, 0x41, 0x5A, 0x41, 0x5B, 0x5F, 0x5E]);
            code.extend_from_slice(&[0x48, 0x89, 0xEC]);                 // mov rsp, rbp
            code.extend_from_slice(&[0x5D]);                             // pop rbp
            // Copy original bytes with relative branches relocated.
            {
                let mut copied: Vec<u8> = orig_area[..n].to_vec();
                let delta = site as i64 - (thunk as i64 + code.len() as i64);
                let mut pos = 0usize;
                while pos < n {
                    let l = x64_insn_len(&orig_area[pos..]);
                    if l == 0 { break; }
                    let op = orig_area[pos];
                    if (op == 0xE8 || op == 0xE9) && l >= 5 && pos + 5 <= n {
                        let d = i32::from_le_bytes(orig_area[pos+1..pos+5].try_into().unwrap());
                        let nd = (d as i64 + delta) as i32;
                        copied[pos+1..pos+5].copy_from_slice(&nd.to_le_bytes());
                    }
                    pos += l;
                }
                code.extend_from_slice(&copied);
            }
            code.push(0x49); code.push(0xBB); code.extend_from_slice(&(site + n as u64).to_le_bytes());
            code.extend_from_slice(&[0x41, 0xFF, 0xE3]);
            core::ptr::copy_nonoverlapping(code.as_ptr(), thunk as *mut u8, code.len());
            let pstart = (site as usize) & !(page_size - 1);
            let _ = windulator_sys::mem_protect(pstart, page_size * 2, 1 | 2 | 4);
            let rel = (thunk as i64 - (site as i64 + 5)) as i32;
            let mut patch = vec![0x90u8; n];
            patch[0] = 0xE9;
            patch[1..5].copy_from_slice(&rel.to_le_bytes());
            core::ptr::copy_nonoverlapping(patch.as_ptr(), site as *mut u8, n);
            eprintln!("[store] probe installed at {:#x} n={} thunk={:#x}", site, n, thunk);
        }
    }
}

fn install_offsets_probe(img: &windulator_loader::MappedImage) {
    let Ok(spec) = std::env::var("WINDULATOR_PROBE") else { return };
    let offsets: Vec<u64> = spec.split(',').filter_map(|s| u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()).collect();
    if offsets.is_empty() { return; }
    let page_size = 0x1000usize;
    for off in offsets.iter() {
        let site = img.base + *off;
        if *off + 0x80 >= img.size as u64 { continue; }
        unsafe {
            // Read enough original bytes and decode whole instructions until >= 5 bytes.
            let orig_area: [u8; 32] = core::ptr::read_volatile(site as *const [u8; 32]);
            let mut n = 0usize;
            let mut has_short_branch = false;
            while n < 5 && n < 24 {
                let l = x64_insn_len(&orig_area[n..]);
                if l == 0 { break; }
                // Short relative branches (rel8) cannot be relocated into the
                // far thunk; skip the site instead of corrupting control flow.
                if matches!(orig_area[n], 0x70..=0x7F | 0xEB | 0xE0..=0xE3) { has_short_branch = true; }
                n += l;
            }
            if n < 5 || n > 24 || has_short_branch {
                if has_short_branch { eprintln!("[probe] skip {:#x}: short branch in prefix", site); }
                continue;
            }
            // Allocate a thunk within ±2GB of the site (for a 5-byte rel32 jmp).
            let mut thunk = 0usize;
            let mut delta: i64 = 0x10000;
            while delta < 0x7000_0000 {
                for sign in [1i64, -1i64] {
                    let hint = (site as i64 + sign * delta) as usize;
                    let p = windulator_sys::libc::mmap(hint as *mut u8, page_size, 7, 0x22, -1, 0);
                    if !p.is_null() && p as usize != !0usize {
                        let addr = p as usize;
                        if (addr as i64 - site as i64).abs() < 0x7fff_0000 { thunk = addr; break; }
                        let _ = windulator_sys::libc::munmap(p, page_size);
                    }
                }
                if thunk != 0 { break; }
                delta *= 2;
            }
            if thunk == 0 { eprintln!("[probe] no thunk space near {:#x}", site); continue; }
            // thunk: push r11 ; movabs r11,site ; push r11 ; push r9/r8/rdx/rcx ;
            //        movabs r10,log ; call r10 ; add rsp,0x30 ; pop r11 ;
            //        <orig n bytes> ; movabs r11, site+n ; jmp r11
            // Thunk (Win64 ABI: rsp%16==0 before call):
            //   mov rax, rsp ; push rax ; push rcx ; push rdx ; push r8 ; push r9
            //   movabs rcx, site ; mov rdx, rsp
            //   movabs r10, probe_log ; call r10 ; add rsp, 40
            //   <orig n bytes> ; movabs r11, site+n ; jmp r11
            // The site is reached by a 5-byte jmp from the middle of a
            // function body, so rsp%16 can be either 0 or 8.  Align explicitly:
            //   push rbp ; mov rbp,rsp                 ; rsp0-8
            //   push rdi,rsi,r9,r8,rdx,rcx,rax         ; 7 qwords -> regs array
            //   mov rcx, site ; mov rdx, rsp           ; rdx = &regs
            //   and rsp, -16 ; sub rsp, 0x20           ; aligned + shadow space
            //   call probe_log
            //   lea rsp, [rbp-64] ; pop regs ; mov rsp,rbp ; pop rbp
            let mut code: Vec<u8> = Vec::new();
            code.extend_from_slice(&[0x48, 0x89, 0xE0]);                 // mov rax, rsp (save real rsp in rax slot)
            code.extend_from_slice(&[0x55]);                             // push rbp
            code.extend_from_slice(&[0x48, 0x89, 0xE5]);                 // mov rbp, rsp
            code.extend_from_slice(&[0x57, 0x56]);                       // push rdi, rsi
            code.extend_from_slice(&[0x41, 0x51, 0x41, 0x50, 0x52, 0x51, 0x50]); // push r9,r8,rdx,rcx,rax
            code.push(0x48); code.push(0xB9); code.extend_from_slice(&(site as u64).to_le_bytes()); // mov rcx, site
            code.extend_from_slice(&[0x48, 0x89, 0xE2]);                 // mov rdx, rsp
            code.extend_from_slice(&[0x48, 0x83, 0xE4, 0xF0]);           // and rsp, -16
            code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x20]);           // sub rsp, 0x20
            code.push(0x49); code.push(0xBA); code.extend_from_slice(&(windulator_probe_log as u64).to_le_bytes());
            code.extend_from_slice(&[0x41, 0xFF, 0xD2]);                 // call r10
            code.extend_from_slice(&[0x48, 0x8D, 0x65, 0xC8]);           // lea rsp, [rbp-0x38]
            code.extend_from_slice(&[0x58, 0x59, 0x5A, 0x41, 0x58, 0x41, 0x59]); // pop rax,rcx,rdx,r8,r9
            code.extend_from_slice(&[0x5E, 0x5F]);                       // pop rsi, rdi
            code.extend_from_slice(&[0x48, 0x89, 0xEC]);                 // mov rsp, rbp
            code.extend_from_slice(&[0x5D]);                             // pop rbp
            // Copy the original instructions, relocating any relative
            // call/jmp/jcc within the prefix (their rel32 is thunk-relative).
            {
                let mut pos = 0usize;
                let mut copied: Vec<u8> = orig_area[..n].to_vec();
                let delta = (site as i64 - (thunk as i64 + code.len() as i64));
                while pos < n {
                    let l = x64_insn_len(&orig_area[pos..]);
                    if l == 0 { break; }
                    let op = orig_area[pos];
                    if (op == 0xE8 || op == 0xE9) && l >= 5 && pos + 5 <= n {
                        let d = i32::from_le_bytes(orig_area[pos+1..pos+5].try_into().unwrap());
                        let nd = (d as i64 + delta) as i32;
                        copied[pos+1..pos+5].copy_from_slice(&nd.to_le_bytes());
                    } else if op == 0x0F && pos + 6 <= n && (0x80..=0x8F).contains(&orig_area[pos+1]) && l >= 6 {
                        let d = i32::from_le_bytes(orig_area[pos+2..pos+6].try_into().unwrap());
                        let nd = (d as i64 + delta) as i32;
                        copied[pos+2..pos+6].copy_from_slice(&nd.to_le_bytes());
                    } else if let Some(doff) = riprel_disp_off(&orig_area[pos..pos + l]) {
                        if pos + doff + 4 <= n {
                            let d = i32::from_le_bytes(orig_area[pos+doff..pos+doff+4].try_into().unwrap());
                            let nd = (d as i64 + delta) as i32;
                            copied[pos+doff..pos+doff+4].copy_from_slice(&nd.to_le_bytes());
                        }
                    }
                    pos += l;
                }
                code.extend_from_slice(&copied);
            }
            code.push(0x49); code.push(0xBB); code.extend_from_slice(&(site + n as u64).to_le_bytes());
            code.extend_from_slice(&[0x41, 0xFF, 0xE3]);
            core::ptr::copy_nonoverlapping(code.as_ptr(), thunk as *mut u8, code.len());
            // Patch site: e9 rel32 ; nops to n
            let pstart = (site as usize) & !(page_size - 1);
            let _ = windulator_sys::mem_protect(pstart, page_size * 2, 1 | 2 | 4);
            let rel = (thunk as i64 - (site as i64 + 5)) as i32;
            let mut patch = vec![0x90u8; n];
            patch[0] = 0xE9;
            patch[1..5].copy_from_slice(&rel.to_le_bytes());
            core::ptr::copy_nonoverlapping(patch.as_ptr(), site as *mut u8, n);
            eprintln!("[probe] installed at {:#x} n={} thunk={:#x}", site, n, thunk);
        }
    }
}
