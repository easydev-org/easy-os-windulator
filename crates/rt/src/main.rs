//! windulator-rt — base-linux runner for Win64 PE images.
//!
//! Loads a PE64 executable via `windulator-loader`, binds its imports against
//! the Rust DLL implementations (phase 0: kernel32), installs a minimal TEB via
//! `arch_prctl(ARCH_SET_GS)` (the Linux-host equivalent of Wine's TEB setup),
//! and calls the PE entry point using the Microsoft x64 ABI.
//!
//! The easyos backend will reuse `windulator-loader` with a `Host` trait that
//! maps pages through easyrt (`VSPACE_MAP`/`FRAME_MAP`) instead of host mmap.

use std::collections::HashMap;

use windulator_loader as loader;
use windulator_peapi as peapi;

extern "C" {
    fn syscall(n: i64, ...) -> i64;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}

const SYS_ARCH_PRCTL: i64 = 158;
const ARCH_SET_GS: i64 = 0x1001;

// ---- Linux-host TEB / GS base -------------------------------------------------
//
// On Windows x64, `gs:[0x30]` points at the TEB (thread environment block) and
// `gs:[0x60]` at the PEB.  The base-linux backend sets the GS base to an
// anonymous page holding a minimal TEB: we emulate this with arch_prctl, which
// is the same technique used by Wine on Linux.  The easyos backend will map
// the TEB as a per-thread page and use its native GS-base syscall.

pub struct WindowsTeb {
    pub teb_addr: u64,
    pub peb_addr: u64,
}

pub fn install_teb(stack_base: u64, stack_limit: u64) -> WindowsTeb {
    unsafe {
        let teb = mmap(std::ptr::null_mut(), 0x2000, 3 /* RW */, 0x22 /* PRIVATE|ANON */, -1, 0);
        if teb == !0usize as *mut u8 || teb.is_null() {
            panic!("windulator: failed to map TEB");
        }
        let peb = teb.add(0x1000);
        let teb_addr = teb as u64;
        let peb_addr = peb as u64;
        // TEB: NT_TIB (self at +0x30, stack base/limit), PEB pointer at +0x60,
        // ClientId at +0x40 (UniqueProcess) / +0x48 (UniqueThread).
        *(teb.add(0x08) as *mut u64) = stack_base;
        *(teb.add(0x10) as *mut u64) = stack_limit;
        *(teb.add(0x30) as *mut u64) = teb_addr;
        *(teb.add(0x40) as *mut u64) = std::process::id() as u64;
        *(teb.add(0x48) as *mut u64) = std::process::id() as u64;
        *(teb.add(0x60) as *mut u64) = peb_addr;
        // PEB minimal: ImageBaseAddress at +0x10, BeingDebugged (+2) = 0.
        *(peb.add(0x10) as *mut u64) = 0x140000000;
        let r = syscall(SYS_ARCH_PRCTL, ARCH_SET_GS, teb_addr as usize);
        if r != 0 {
            panic!("windulator: arch_prctl(ARCH_SET_GS) failed: {r}");
        }
        WindowsTeb { teb_addr, peb_addr }
    }
}

// ---- symbol resolution ------------------------------------------------------

fn build_symbol_tables() -> HashMap<String, HashMap<String, u64>> {
    let mut dlls: HashMap<String, HashMap<String, u64>> = HashMap::new();
    dlls.insert("kernel32.dll".into(), windulator_kernel32::symbol_table());
    // Common Windows aliases.
    dlls.insert("kernelbase.dll".into(), windulator_kernel32::symbol_table());
    dlls.insert("api-ms-win-core-kernel32-legacy-l1-1-0.dll".into(), windulator_kernel32::symbol_table());
    // msvcrt.dll / ucrtbase.dll: the CRT table plus the ntdll SEH/Rtl
    // surface (mingw binaries import __C_specific_handler from msvcrt.dll,
    // modern MSVC ones from vcruntime/ucrtbase).
    let mut crt = windulator_msvcrt::symbol_table();
    for (n, a) in windulator_win32::seh::symbol_table() { crt.entry(n).or_insert(a); }
    dlls.insert("msvcrt.dll".into(), crt.clone());
    dlls.insert("vcruntime140.dll".into(), crt.clone());
    dlls.insert("vcruntime140_1.dll".into(), crt.clone());
    dlls.insert("api-ms-win-crt-runtime-l1-1-0.dll".into(), crt.clone());
    // Modern MSVC C runtime aliases (phase 1: same table).
    dlls.insert("ucrtbase.dll".into(), crt);
    for (k, v) in windulator_win32::symbol_tables() { dlls.insert(k, v); }
    dlls
}

/// Map an API-set contract name (`api-ms-win-crt-stdio-l1-1-0.dll`,
/// `api-set-...`) to the host DLL that implements its exports.  On Windows
/// these are virtual contracts resolved through the API set schema; here we
/// use the same grouping (all `api-ms-win-crt-*` contracts are served by the
/// UCRT/msvcrt table, core contracts by kernel32, etc.).
/// Explicit API-set contract prefixes -> implementing DLL.  These are the
/// Windows 10/11 API-set schema groups we serve today; unknown contracts fall
/// back to the contract name itself (and are reported as unresolved).
pub const API_SET_MAP: &[(&str, &str)] = &[
    ("api-ms-win-crt-", "ucrtbase.dll"),
    ("api-set-ms-win-crt-", "ucrtbase.dll"),
    ("api-ms-win-core-", "kernel32.dll"),
    ("api-set-ms-win-core-", "kernel32.dll"),
    ("api-ms-win-security-", "advapi32.dll"),
    ("api-ms-win-service-", "advapi32.dll"),
    ("api-ms-win-shcore-", "shcore.dll"),
    ("api-ms-win-rtcore-", "ntdll.dll"),
];

fn map_api_set(dll: &str) -> String {
    let lower = dll.to_ascii_lowercase();
    for (prefix, target) in API_SET_MAP {
        if lower.starts_with(prefix) {
            return (*target).into();
        }
    }
    lower
}

fn resolve_import(
    tables: &HashMap<String, HashMap<String, u64>>,
    dll: &str,
    name: Option<&str>,
    ordinal: u16,
    by_ordinal: bool,
) -> Option<u64> {
    let _ = ordinal;
    let mapped = map_api_set(dll);
    let t = tables.get(&mapped).or_else(|| tables.get(&dll.to_ascii_lowercase()))?;
    if by_ordinal {
        // Phase 0: ordinal imports unsupported until ordinal tables exist.
        return None;
    }
    let n = name?;
    if let Some(a) = t.get(n) { return Some(*a); }
    // Case-insensitive fallback.
    for (k, v) in t.iter() {
        if k.eq_ignore_ascii_case(n) { return Some(*v); }
    }
    None
}

// ---- missing-import stubs ---------------------------------------------------
//
// While a Win32 surface is still being filled in, calls to unimplemented
// imports should produce a precise diagnostic instead of jumping to address 0.
// Each unresolved import gets a tiny trampoline on an executable page:
//     mov r11d, <index>; mov rax, <dispatch>; jmp rax
// `missing_dispatch` reports the DLL!symbol once and returns 0.

static mut MISSING: Vec<String> = Vec::new();
static mut STUB_PAGE: *mut u8 = core::ptr::null_mut();
static mut STUB_NEXT: usize = 0;

extern "win64" fn missing_dispatch(index: u32) -> u64 {
    unsafe {
        let name = MISSING.get(index as usize).cloned().unwrap_or_else(|| "?".into());
        if std::env::var_os("WINDULATOR_VERBOSE").is_some() {
            eprintln!("[windulator] MISSING import called: {name}");
        }
    }
    0
}

unsafe fn alloc_missing_stub(name: String) -> u64 {
    if STUB_PAGE.is_null() {
        let p = mmap(core::ptr::null_mut(), 0x10000, 7 /* RWX */, 0x22 /* PRIVATE|ANON */, -1, 0);
        if p == !0usize as *mut u8 || p.is_null() { return 0; }
        STUB_PAGE = p;
    }
    let idx = MISSING.len();
    MISSING.push(name);
    if STUB_NEXT >= 2048 { return 0; }
    let code = STUB_PAGE.add(STUB_NEXT * 32);
    STUB_NEXT += 1;
    // mov ecx, imm32  (Win64 first argument)
    *code.add(0) = 0xb9;
    core::ptr::write_unaligned(code.add(1) as *mut u32, idx as u32);
    // mov rax, imm64 (dispatch)
    *code.add(5) = 0x48; *code.add(6) = 0xb8;
    let dispatch = missing_dispatch as usize as u64;
    core::ptr::write_unaligned(code.add(7) as *mut u64, dispatch);
    // jmp rax
    *code.add(15) = 0xff; *code.add(16) = 0xe0;
    code as u64
}

fn dump_exports(filter: Option<&str>) {
    let tables = build_symbol_tables();
    let mut dlls: Vec<&String> = tables.keys().collect();
    dlls.sort();
    for dll in dlls {
        if let Some(f) = filter {
            if !dll.eq_ignore_ascii_case(f) { continue; }
        }
        let mut names: Vec<&String> = tables[dll].keys().collect();
        names.sort();
        for n in names {
            println!("{} {}", dll, n);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--dump-exports" {
        dump_exports(args.get(2).map(|s| s.as_str()));
        return;
    }
    if args.len() >= 2 && args[1] == "--api-set-map" {
        // Print the API-set contract -> implementing DLL map used at bind time.
        for (contract, target) in API_SET_MAP {
            println!("{contract} {target}");
        }
        return;
    }
    if args.len() < 2 {
        eprintln!("usage: windulator-rt <app.exe> [args...] | --dump-exports [dll] | --api-set-map");
        std::process::exit(2);
    }
    let path = &args[1];
    let file = match std::fs::read(path) {
        Ok(f) => f,
        Err(e) => { eprintln!("windulator: cannot read {path}: {e}"); std::process::exit(1); }
    };

    let pe = match loader::parse(&file) {
        Ok(pe) => pe,
        Err(e) => { eprintln!("windulator: parse {path}: {e}"); std::process::exit(1); }
    };
    let verbose = std::env::var_os("WINDULATOR_VERBOSE").is_some();
    if verbose {
        eprintln!(
            "[windulator] image base={:#x} entry_rva={:#x} size={:#x} sections={} imports={} relocs={}",
            pe.image_base, pe.entry_rva, pe.size_of_image, pe.sections.len(),
            pe.imports.iter().map(|l| l.functions.len()).sum::<usize>(), pe.relocs.len()
        );
    }

    let tables = build_symbol_tables();
    let mut unresolved: Vec<String> = Vec::new();
    let mut bound = 0usize;
    let img = match loader::map_image(&file, &pe, |dll, name, ord, by_ord| {
        match resolve_import(&tables, dll, name, ord, by_ord) {
            Some(a) => { bound += 1; Some(a) }
            None => {
                let label = format!("{}!{}", dll, name.map(|s| s.to_string()).unwrap_or_else(|| format!("#{ord}")));
                unresolved.push(label.clone());
                let stub = unsafe { alloc_missing_stub(label) };
                if stub != 0 { Some(stub) } else { None }
            }
        }
    }) {
        Ok(img) => img,
        Err(e) => { eprintln!("windulator: map {path}: {e}"); std::process::exit(1); }
    };
    if verbose {
        eprintln!("[windulator] mapped base={:#x} entry={:#x} bound_imports={} unresolved={}",
            img.base, img.entry, bound, unresolved.len());
        for u in unresolved.iter().take(40) {
            eprintln!("[windulator] UNRESOLVED import: {u}");
        }
    }

    // Install GS/TEB before entering Windows code. Stack limits: use the
    // current process's stack bounds (best-effort; placeholders are sufficient
    // for phase 0).
    windulator_win32::seh::register_pe_tables(img.base, img.size as u64);

    let teb = install_teb(0, 0);
    if verbose {
        eprintln!("[windulator] TEB gs base={:#x} PEB={:#x}", teb.teb_addr, teb.peb_addr);
    }

    // PEB (from the just-installed TEB): ImageBaseAddress at +0x10.
    unsafe { *(teb.peb_addr as *mut u64).add(0x10 / 8) = img.base; }

    // Call the PE entry point once with the Microsoft x64 ABI (as Windows does
    // for an EXE image; CRT startup is part of the image's entry code).
    let entry: extern "win64" fn() -> i32 = unsafe { std::mem::transmute(img.entry) };
    let rc = entry();
    if verbose { eprintln!("[windulator] entry returned {rc}"); }
    std::process::exit(rc & 0xff);
}
