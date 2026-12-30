//! windulator-loader — PE/COFF (Win64) parser and in-process mapper.
//!
//! Phase 0 scope: parse the DOS/NT headers, optional header, section table,
//! import directory (including delay imports), base relocation directory and
//! export directory; map sections at ImageBase with Win64 page protections;
//! resolve imports through a caller-provided symbol resolver; apply base
//! relocations if the image is not loaded at its preferred base; return the
//! entry point address.
//!
//! The parser and the `Host`-driven mapper are `no_std` + `alloc` so the same
//! code runs on the base-linux runner and inside the easyos ring-3
//! `windinserver` (which supplies a `Host` that maps Frames into a guest VSpace).
//! The default `std` feature adds the base-linux `LinuxHost` backend.
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::format;

pub mod easyos;

pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x20b;

pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;
pub const IMAGE_SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;

#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
    pub characteristics: u32,
}

#[derive(Debug, Clone)]
pub struct ImportSymbol {
    pub dll: String,
    /// Import by name, or ordinal when `by_ordinal` is set.
    pub name: Option<String>,
    pub ordinal: u16,
    pub by_ordinal: bool,
    /// RVA of the IAT slot to patch.
    pub iat_rva: u32,
}

#[derive(Debug, Clone)]
pub struct ImportLibrary {
    pub name: String,
    pub functions: Vec<ImportSymbol>,
}

#[derive(Debug, Clone)]
pub struct ExportSymbol {
    pub name: String,
    pub rva: u32,
    pub ordinal: u32,
}

#[derive(Debug, Clone)]
pub struct BaseReloc {
    pub rva: u32,
    pub typ: u16,
}

#[derive(Debug, Clone)]
pub struct Pe {
    pub image_base: u64,
    pub entry_rva: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub sections: Vec<Section>,
    pub imports: Vec<ImportLibrary>,
    pub exports: Vec<ExportSymbol>,
    pub relocs: Vec<BaseReloc>,
    pub has_reloc_dir: bool,
}

fn rd16(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
fn rd32(b: &[u8], o: usize) -> u32 { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
fn rd64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

fn cstr(b: &[u8], o: usize) -> String {
    if o >= b.len() { return String::new(); }
    let end = b[o..].iter().position(|&c| c == 0).map(|n| o + n).unwrap_or(b.len());
    String::from_utf8_lossy(&b[o..end]).into_owned()
}

fn rva_to_off(pe: &Pe, rva: u32) -> Option<usize> {
    if rva < pe.size_of_headers { return Some(rva as usize); }
    for s in &pe.sections {
        let start = s.virtual_address;
        let end = start.saturating_add(s.virtual_size.max(s.size_of_raw_data));
        if rva >= start && rva < end {
            let delta = rva - start;
            if delta < s.size_of_raw_data {
                return Some((s.pointer_to_raw_data + delta) as usize);
            }
        }
    }
    None
}

pub fn parse(file: &[u8]) -> Result<Pe, String> {
    if file.len() < 0x40 { return Err("file too small".into()); }
    if &file[0..2] != b"MZ" { return Err("not a PE file (missing MZ)".into()); }
    let e_lfanew = rd32(file, 0x3c) as usize;
    if e_lfanew + 24 > file.len() { return Err("bad e_lfanew".into()); }
    if &file[e_lfanew..e_lfanew + 4] != b"PE\0\0" { return Err("missing PE signature".into()); }
    let coff = e_lfanew + 4;
    let machine = rd16(file, coff);
    if machine != IMAGE_FILE_MACHINE_AMD64 {
        return Err(format!("unsupported machine {machine:#x} (want AMD64)"));
    }
    let num_sections = rd16(file, coff + 2) as usize;
    let size_of_optional_header = rd16(file, coff + 16) as usize;
    let opt = coff + 20;
    if opt + size_of_optional_header > file.len() { return Err("truncated optional header".into()); }
    let magic = rd16(file, opt);
    if magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
        return Err(format!("unsupported optional header magic {magic:#x} (want PE32+)"));
    }
    let entry_rva = rd32(file, opt + 16);
    let image_base = rd64(file, opt + 24);
    let section_alignment = rd32(file, opt + 32);
    let size_of_image = rd32(file, opt + 56);
    let size_of_headers = rd32(file, opt + 60);
    let subsystem = rd16(file, opt + 68);
    let dll_characteristics = rd16(file, opt + 70);
    let num_rva_and_sizes = rd32(file, opt + 108) as usize;
    let data_dirs = opt + 112;
    let dir_rva = |idx: usize| -> (u32, u32) {
        if idx >= num_rva_and_sizes { return (0, 0); }
        let o = data_dirs + idx * 8;
        if o + 8 > file.len() { return (0, 0); }
        (rd32(file, o), rd32(file, o + 4))
    };
    let (import_rva, import_size) = dir_rva(1);
    let (export_rva, export_size) = dir_rva(0);
    let (reloc_rva, reloc_size) = dir_rva(5);
    let _ = (section_alignment, size_of_image);
    let _ = (import_size, export_size, reloc_size);

    let sec_table = opt + size_of_optional_header;
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let o = sec_table + i * 40;
        if o + 40 > file.len() { return Err("truncated section table".into()); }
        let mut name = String::new();
        for &c in &file[o..o + 8] { if c == 0 { break; } name.push(c as char); }
        sections.push(Section {
            name,
            virtual_size: rd32(file, o + 8),
            virtual_address: rd32(file, o + 12),
            size_of_raw_data: rd32(file, o + 16),
            pointer_to_raw_data: rd32(file, o + 20),
            characteristics: rd32(file, o + 36),
        });
    }

    let mut pe = Pe {
        image_base, entry_rva, size_of_image, size_of_headers, subsystem, dll_characteristics,
        sections, imports: Vec::new(), exports: Vec::new(), relocs: Vec::new(),
        has_reloc_dir: reloc_rva != 0 && reloc_size != 0,
    };

    // Imports: IMAGE_IMPORT_DESCRIPTOR[20] entries terminated by a zero entry.
    if import_rva != 0 {
        let mut off = rva_to_off(&pe, import_rva).ok_or("bad import directory rva")?;
        loop {
            if off + 20 > file.len() { break; }
            let ilt_rva = rd32(file, off);
            let name_rva = rd32(file, off + 12);
            let iat_rva = rd32(file, off + 16);
            if ilt_rva == 0 && name_rva == 0 && iat_rva == 0 { break; }
            let dll = cstr(file, rva_to_off(&pe, name_rva).unwrap_or(0));
            let mut functions = Vec::new();
            let thunk_rva = if ilt_rva != 0 { ilt_rva } else { iat_rva };
            if let Some(mut toff) = rva_to_off(&pe, thunk_rva) {
                let mut i = 0u32;
                loop {
                    if toff + 8 > file.len() { break; }
                    let val = rd64(file, toff);
                    if val == 0 { break; }
                    let slot = iat_rva + i * 8;
                    let (name, ordinal, by_ordinal) = if val & (1 << 63) != 0 {
                        (None, (val & 0xffff) as u16, true)
                    } else {
                        let hint_name = val as u32;
                        if let Some(hoff) = rva_to_off(&pe, hint_name) {
                            (Some(cstr(file, hoff + 2)), 0, false)
                        } else { (None, 0, false) }
                    };
                    functions.push(ImportSymbol { dll: dll.clone(), name, ordinal, iat_rva: slot, by_ordinal });
                    toff += 8;
                    i += 1;
                }
            }
            pe.imports.push(ImportLibrary { name: dll, functions });
            off += 20;
        }
    }

    // Exports: IMAGE_EXPORT_DIRECTORY (40 bytes).
    if export_rva != 0 {
        if let Some(off) = rva_to_off(&pe, export_rva) {
            if off + 40 <= file.len() {
                let num_functions = rd32(file, off + 20);
                let num_names = rd32(file, off + 24);
                let addr_funcs = rd32(file, off + 28);
                let addr_names = rd32(file, off + 32);
                let addr_ords = rd32(file, off + 36);
                let funcs_off = rva_to_off(&pe, addr_funcs).unwrap_or(0);
                let names_off = rva_to_off(&pe, addr_names).unwrap_or(0);
                let ords_off = rva_to_off(&pe, addr_ords).unwrap_or(0);
                let base_ord = rd32(file, off + 16);
                for n in 0..num_names {
                    let no = names_off + (n as usize) * 4;
                    let oo = ords_off + (n as usize) * 2;
                    if no + 4 > file.len() || oo + 2 > file.len() { break; }
                    let name_rva = rd32(file, no);
                    let ord_idx = rd16(file, oo) as usize;
                    let fo = funcs_off + ord_idx * 4;
                    if fo + 4 > file.len() { continue; }
                    let rva = rd32(file, fo);
                    pe.exports.push(ExportSymbol {
                        name: cstr(file, rva_to_off(&pe, name_rva).unwrap_or(0)),
                        rva,
                        ordinal: base_ord + ord_idx as u32,
                    });
                }
                let _ = num_functions;
            }
        }
    }

    // Base relocations: blocks of {PageRVA, BlockSize, entries[16-bit]}.
    if reloc_rva != 0 && reloc_size != 0 {
        if let Some(mut off) = rva_to_off(&pe, reloc_rva) {
            let end = off + reloc_size as usize;
            while off + 8 <= file.len() && off < end {
                let page_rva = rd32(file, off);
                let block_size = rd32(file, off + 4) as usize;
                if block_size < 8 { break; }
                let count = (block_size - 8) / 2;
                for i in 0..count {
                    let eo = off + 8 + i * 2;
                    if eo + 2 > file.len() { break; }
                    let e = rd16(file, eo);
                    pe.relocs.push(BaseReloc { rva: page_rva + (e & 0x0fff) as u32, typ: e >> 12 });
                }
                off += block_size;
            }
        }
    }

    Ok(pe)
}

/// Map the image into memory like the Windows loader would. `resolve` is called
/// for each import with (dll_lower, symbol_name_or_ordinal) and returns the
/// address to write into the IAT. The image is mapped at its preferred
/// `image_base` with `mmap(MAP_FIXED_NOREPLACE)`; on failure we map anywhere
/// and apply base relocations.
pub struct MappedImage {

    pub base: u64,
    pub size: usize,
    pub entry: u64,
    pub pe: Pe,
}

impl MappedImage {
    /// Resolve an RVA against the mapped image.
    pub fn rva(&self, rva: u32) -> u64 { self.base + rva as u64 }
}

/// Page protection for a section.
pub fn prot_for(ch: u32) -> i32 {
    let r = ch & IMAGE_SCN_MEM_READ != 0;
    let w = ch & IMAGE_SCN_MEM_WRITE != 0;
    let x = ch & IMAGE_SCN_MEM_EXECUTE != 0;
    // PROT_READ=1, PROT_WRITE=2, PROT_EXEC=4
    if x { if r { 5 } else { 4 } } else if w { 3 } else if r { 1 } else { 0 }
}

// ---- Host abstraction --------------------------------------------------------
//
// `Host` is the backend contract used by the PE mapper: reserve/commit memory
// at a virtual address, change page protections and resolve import symbols.
// The base-linux backend (`LinuxHost`) maps anonymous pages with mmap/mprotect;
// an easyos ring-3 server can supply a `Host` that maps Frames into a fresh
// VSpace (see tests/easyos/windinserver.rs, which implements the same mapping
// sequence directly with easyrt).  Keeping the mapper behind this trait lets
// the loader run on both backends without touching the PE parsing code.

pub trait Host {
    /// Reserve `len` bytes for the image at guest virtual address `preferred`
    /// (or anywhere when `preferred == 0`); returns the guest base address.
    fn alloc(&mut self, preferred: u64, len: usize) -> Option<u64>;
    /// Return a writable pointer (in the host's own address space) for guest
    /// memory at `addr`.  On base-linux this is the address itself; on easyos
    /// the image is dual-mapped so this is the server's scratch mapping.
    fn writable(&mut self, addr: u64) -> *mut u8;
    /// Change protection of guest memory `[addr, addr+len)`.
    fn protect(&mut self, addr: u64, len: usize, prot: i32);
    /// Resolve an imported symbol (dll, name/ordinal) to an address.
    fn resolve(&mut self, dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> Option<u64>;
    /// Optional diagnostic stub for unresolved imports.
    fn missing(&mut self, dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> u64 {
        let _ = (dll, name, ordinal, by_ordinal);
        0
    }
}

/// Map an image through an explicit `Host` implementation.  This is the shared
/// mapping path: copy headers/sections, apply base relocations, bind imports
/// through `host.resolve`, then apply page protections.
pub fn map_image_with<H: Host>(host: &mut H, file: &[u8], pe: &Pe) -> Result<MappedImage, String> {
    let size = (pe.size_of_image as usize + 0xfff) & !0xfff;
    let base_addr = host.alloc(pe.image_base, size).ok_or_else(|| "host alloc failed".to_string())?;
    let relocated = base_addr != pe.image_base;
    let slide = if relocated { base_addr.wrapping_sub(pe.image_base) } else { 0 };

    let hdr = (pe.size_of_headers as usize).min(file.len());
    unsafe { core::ptr::copy_nonoverlapping(file.as_ptr(), host.writable(base_addr), hdr); }
    let mut protected: Vec<(u32, u32, i32)> = Vec::new();
    for s in &pe.sections {
        let vo = s.virtual_address as usize;
        let raw = s.size_of_raw_data as usize;
        let copy_len = raw.min(s.virtual_size as usize);
        if raw > 0 && copy_len > 0 {
            let src = s.pointer_to_raw_data as usize;
            if src + copy_len <= file.len() && vo + copy_len <= size {
                unsafe { core::ptr::copy_nonoverlapping(file.as_ptr().add(src), host.writable(base_addr + vo as u64), copy_len); }
            }
        }
        protected.push((s.virtual_address, s.virtual_size.max(s.size_of_raw_data), prot_for(s.characteristics)));
    }
    if slide != 0 {
        // Images without a relocation directory (e.g. IL-only managed
        // assemblies) are mapped at any free base without fixups, like the
        // Windows loader does; only apply relocations when present.
        for r in &pe.relocs {
            let off = rva_to_off(pe, r.rva).ok_or("bad reloc rva")?;
            match r.typ {
                // IMAGE_REL_BASED_DIR64 (10) on x64; HIGHLOW (3) for completeness.
                3 | 10 => {
                    if off + 8 > file.len() { continue; }
                    let cur = rd64(file, off);
                    let nv = cur.wrapping_add(slide);
                    unsafe { *(host.writable(base_addr + r.rva as u64) as *mut u64) = nv; }
                }
                0 => {}
                _ => {}
            }
        }
    }
    for lib in &pe.imports {
        let dll = lib.name.to_lowercase();
        for f in &lib.functions {
            let addr = match host.resolve(&dll, f.name.as_deref(), f.ordinal, f.by_ordinal) {
                Some(a) => a,
                None => host.missing(&dll, f.name.as_deref(), f.ordinal, f.by_ordinal),
            };
            if (f.iat_rva as usize) + 8 > size { return Err("bad IAT rva".into()); }
            unsafe { *(host.writable(base_addr + f.iat_rva as u64) as *mut u64) = addr; }
        }
    }
    for (rva, len, prot) in protected {
        let start = (rva as usize) & !0xfff;
        let end = ((rva as usize) + (len as usize) + 0xfff) & !0xfff;
        if end > size { continue; }
        host.protect(base_addr + start as u64, end - start, prot);
    }
    host.protect(base_addr, pe.size_of_headers as usize, PROT_READ);
    Ok(MappedImage { base: base_addr, size, entry: base_addr + pe.entry_rva as u64, pe: pe.clone() })
}

// ---- Linux host mapping (base-linux backend) ------------------------------

#[cfg(feature = "std")]
extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
}

/// base-linux `Host` implementation (anonymous mmap/mprotect).
#[cfg(feature = "std")]
pub struct LinuxHost<R> {
    pub resolve_fn: R,
    pub stubs: bool,
}
#[cfg(feature = "std")]
impl<R: FnMut(&str, Option<&str>, u16, bool) -> Option<u64>> Host for LinuxHost<R> {
    fn alloc(&mut self, preferred: u64, len: usize) -> Option<u64> {
        let pref = preferred as *mut u8;
        let mut base = if preferred != 0 {
            unsafe { mmap(pref, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0) }
        } else { !0usize as *mut u8 };
        if base == !0usize as *mut u8 || base.is_null() {
            base = unsafe { mmap(core::ptr::null_mut(), len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) };
        }
        if base == !0usize as *mut u8 || base.is_null() { None } else { Some(base as u64) }
    }
    fn writable(&mut self, addr: u64) -> *mut u8 { addr as *mut u8 }
    fn protect(&mut self, addr: u64, len: usize, prot: i32) {
        if addr != 0 && len > 0 { unsafe { mprotect(addr as *mut u8, len, prot); } }
    }
    fn resolve(&mut self, dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> Option<u64> {
        (self.resolve_fn)(dll, name, ordinal, by_ordinal)
    }
    fn missing(&mut self, dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> u64 {
        missing_stub(dll, name, ordinal, by_ordinal)
    }
}

const PROT_READ: i32 = 1;
#[cfg(feature = "std")]
const PROT_WRITE: i32 = 2;
#[cfg(feature = "std")]
const PROT_EXEC: i32 = 4;
const MAP_PRIVATE: i32 = 0x02;
const MAP_ANONYMOUS: i32 = 0x20;
const MAP_FIXED_NOREPLACE: i32 = 0x100000;

/// Map the PE image into the current process (base-linux backend).
/// Sections are copied to `ImageBase + VirtualAddress`, the IAT is bound via
/// `resolve`, and base relocations are applied when the image was not loaded
/// at its preferred base.
#[cfg(feature = "std")]
pub fn map_image(
    file: &[u8],
    pe: &Pe,
    resolve: impl FnMut(&str, Option<&str>, u16, bool) -> Option<u64>,
) -> Result<MappedImage, String> {
    let mut host = LinuxHost { resolve_fn: resolve, stubs: true };
    map_image_with(&mut host, file, pe)
}

/// A small trampoline written with an `int3` so unresolved imports trap with a
/// clear fault instead of jumping to 0.
#[cfg(feature = "std")]
fn missing_stub(dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> u64 {
    static PAGE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    unsafe {
        let mut p = PAGE.load(std::sync::atomic::Ordering::SeqCst) as *mut u8;
        if p.is_null() {
            let np = mmap(core::ptr::null_mut(), 4096, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
            if np == !0usize as *mut u8 { return 0; }
            // int3; ret
            *np = 0xcc; *np.add(1) = 0xc3;
            let old = PAGE.compare_exchange(0, np as usize, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst);
            p = match old { Ok(_) => np, Err(v) => v as *mut u8 };
        }
        // TODO: maintain a table of stubs with names for diagnostics.
        let _ = (dll, name, ordinal, by_ordinal);
        p as u64
    }
}
