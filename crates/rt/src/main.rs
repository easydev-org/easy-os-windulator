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
        // TEB: NT_TIB (self at +0x30, stack base/limit), PEB pointer at +0x60.
        *(teb.add(0x08) as *mut u64) = stack_base;
        *(teb.add(0x10) as *mut u64) = stack_limit;
        *(teb.add(0x30) as *mut u64) = teb_addr;
        *(teb.add(0x60) as *mut u64) = peb_addr;
        // PEB minimal: ImageBaseAddress at +0x10, ProcessHeap at +0x30.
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
    dlls.insert("msvcrt.dll".into(), windulator_msvcrt::symbol_table());
    // Modern MSVC C runtime aliases (phase 1: same table).
    dlls.insert("ucrtbase.dll".into(), windulator_msvcrt::symbol_table());
    dlls
}

fn resolve_import(
    tables: &HashMap<String, HashMap<String, u64>>,
    dll: &str,
    name: Option<&str>,
    ordinal: u16,
    by_ordinal: bool,
) -> Option<u64> {
    let _ = ordinal;
    let t = tables.get(dll)?;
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: windulator-rt <app.exe> [args...]");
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
    eprintln!(
        "[windulator] image base={:#x} entry_rva={:#x} size={:#x} sections={} imports={} relocs={}",
        pe.image_base, pe.entry_rva, pe.size_of_image, pe.sections.len(),
        pe.imports.iter().map(|l| l.functions.len()).sum::<usize>(), pe.relocs.len()
    );

    let tables = build_symbol_tables();
    let mut unresolved: Vec<String> = Vec::new();
    let mut bound = 0usize;
    let img = match loader::map_image(&file, &pe, |dll, name, ord, by_ord| {
        match resolve_import(&tables, dll, name, ord, by_ord) {
            Some(a) => { bound += 1; Some(a) }
            None => {
                unresolved.push(format!("{}!{}", dll, name.map(|s| s.to_string()).unwrap_or_else(|| format!("#{ord}"))));
                None
            }
        }
    }) {
        Ok(img) => img,
        Err(e) => { eprintln!("windulator: map {path}: {e}"); std::process::exit(1); }
    };
    eprintln!("[windulator] mapped base={:#x} entry={:#x} bound_imports={} unresolved={}",
        img.base, img.entry, bound, unresolved.len());
    for u in unresolved.iter().take(40) {
        eprintln!("[windulator] UNRESOLVED import: {u}");
    }

    // Install GS/TEB before entering Windows code. Stack limits: use the
    // current process's stack bounds (best-effort; placeholders are sufficient
    // for phase 0).
    let teb = install_teb(0, 0);
    eprintln!("[windulator] TEB gs base={:#x} PEB={:#x}", teb.teb_addr, teb.peb_addr);

    // Call the PE entry point with the Microsoft x64 ABI.
    let entry: extern "win64" fn() -> i32 = unsafe { std::mem::transmute(img.entry) };
    let rc = entry();
    eprintln!("[windulator] entry returned {rc}");
    std::process::exit(rc & 0xff);
}
