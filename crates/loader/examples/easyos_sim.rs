//! P4.7 host-side verification of the easyos `EasyHost` backend.
//!
//! Runs `loader::easyos::EasyHost` over a simulated microkernel `EasySpace`:
//! frames are allocated from a heap arena, the guest VSpace is a separate
//! table, and the scratch mapping is the only host-writable view of each
//! frame (so any use of a guest address as a host pointer would crash or read
//! zeros).  Verifies section copying, import binding, page protection
//! recording, and base relocation when the preferred base is taken.
//!
//! Usage: easyos_sim <guest.exe>   (the PE bytes are read from stdin)

use windulator_loader::easyos::{EasyHost, EasySpace};
use windulator_loader::{Host, MappedImage};

const SCRATCH_PAGES: usize = 2048;

struct SimSpace {
    guest: Vec<(u64, u64, u64)>, // (vs, va, frame id)
    next_frame: u64,
    next_scratch: usize,
    scratch_base: u64,
    alloc_calls: usize,
    map_guest_calls: usize,
}
impl EasySpace for SimSpace {
    fn alloc_frame(&mut self) -> Option<u64> {
        if self.next_scratch >= SCRATCH_PAGES { return None; }
        let id = self.next_frame; self.next_frame += 1;
        self.next_scratch += 1;
        self.alloc_calls += 1;
        Some(id)
    }
    fn map_scratch(&mut self, frame: u64, va: u64) -> bool {
        // The kernel maps the frame at the requested scratch VA; our scratch
        // region is pre-mapped, so verify the VA matches the frame's slot.
        let expect = self.scratch_base + ((frame - 1) as u64) * 4096;
        va == expect
    }
    fn map_guest(&mut self, frame: u64, vs: u64, va: u64) -> bool {
        self.map_guest_calls += 1;
        self.guest.push((vs, va, frame));
        true
    }
}

fn resolve(dll: &str, name: Option<&str>, _ord: u16, by_ord: bool) -> Option<u64> {
    if by_ord { return Some(0x1000_0000); }
    let n = name.unwrap_or("");
    if dll.starts_with("kernel32") || dll.starts_with("kernelbase") {
        match n {
            "GetStdHandle" => return Some(0x2000_0000),
            "WriteFile" => return Some(0x2000_0100),
            "ExitProcess" => return Some(0x2000_0200),
            _ => {}
        }
    }
    None
}
fn missing(_dll: &str, _name: Option<&str>, _ord: u16, _by: bool) -> u64 { 0x3000_0000 }

fn new_scratch() -> u64 {
    let scratch = vec![0u8; SCRATCH_PAGES * 4096].into_boxed_slice();
    let base = scratch.as_ptr() as u64;
    std::mem::forget(scratch); // stable for the process lifetime
    base
}

fn run(file: &[u8]) -> bool {
    let pe = match windulator_loader::parse(file) { Ok(p) => p, Err(e) => { println!("parse failed: {e}"); return false; } };
    let scratch_base = new_scratch();
    let space = SimSpace { guest: Vec::new(), next_frame: 1, next_scratch: 0, scratch_base, alloc_calls: 0, map_guest_calls: 0 };
    let mut host = EasyHost::new(space, 0x40, 100, scratch_base, resolve, missing);
    let mapped: MappedImage = match windulator_loader::map_image_with(&mut host, file, &pe) { Ok(m) => m, Err(e) => { println!("map failed: {e}"); return false; } };
    let ok_base = mapped.base == pe.image_base;
    let ok_entry = mapped.entry == mapped.base + pe.entry_rva as u64;
    let pages = (pe.size_of_image as usize + 4095) / 4096;
    let guest_pages = host.space.guest.len();
    let ok_guest_pages = guest_pages == pages;
    let mut covered = true;
    for i in 0..pages as u64 {
        if !host.space.guest.iter().any(|&(vs, va, _)| vs == 0x40 && va == mapped.base + i * 4096) { covered = false; }
    }
    let mut ok_bytes = true;
    // IAT slots are patched by the loader; mask them out of the byte compare.
    let mut iat_rvas: Vec<u32> = Vec::new();
    for lib in &pe.imports { for f in &lib.functions { iat_rvas.push(f.iat_rva); } }
    unsafe {
        let hdr = host.writable(mapped.base);
        if hdr.is_null() || std::slice::from_raw_parts(hdr, 2) != b"MZ" { ok_bytes = false; }
        for s in &pe.sections {
            if s.size_of_raw_data == 0 { continue; }
            let n = (s.virtual_size.min(s.size_of_raw_data)) as usize;
            let dst = host.writable(mapped.base + s.virtual_address as u64);
            let src = &file[s.pointer_to_raw_data as usize..s.pointer_to_raw_data as usize + n];
            if dst.is_null() { ok_bytes = false; continue; }
            let got = std::slice::from_raw_parts(dst, n);
            for i in 0..n {
                let rva = s.virtual_address + i as u32;
                if iat_rvas.iter().any(|&r| rva >= r && rva < r + 8) { continue; }
                if got[i] != src[i] { ok_bytes = false; break; }
            }
        }
    }
    let mut ok_imports = 0usize; let mut bad_imports = 0usize;
    for lib in &pe.imports {
        for f in &lib.functions {
            let slot = unsafe { *(host.writable(mapped.base + f.iat_rva as u64) as *const u64) };
            let expect = if f.by_ordinal { 0x1000_0000 } else {
                resolve(&lib.name.to_lowercase(), f.name.as_deref(), f.ordinal, false).unwrap_or(0x3000_0000)
            };
            if slot == expect { ok_imports += 1; } else { bad_imports += 1; }
        }
    }
    let ok_protect = host.protected.len() >= pe.sections.len();
    let entry_ok = unsafe {
        let p = host.writable(mapped.entry);
        !p.is_null() && core::slice::from_raw_parts(p, 16).iter().any(|&b| b != 0)
    };
    println!("sim base_ok={} entry_ok={} guest_pages={}/{} covered={} bytes_ok={} imports_ok={} imports_bad={} protect={} entry_code={}",
        ok_base, ok_entry, guest_pages, pages, covered, ok_bytes, ok_imports, bad_imports, host.protected.len(), entry_ok);
    ok_base && ok_entry && ok_guest_pages && covered && ok_bytes && bad_imports == 0 && ok_imports > 0 && ok_protect && entry_ok
}

// ---- relocation path: preferred base unavailable -> image relocated ----
struct NoFixedHost { inner: EasyHost<SimSpace>, forced_base: u64 }
impl Host for NoFixedHost {
    fn alloc(&mut self, _preferred: u64, len: usize) -> Option<u64> { self.inner.alloc(self.forced_base, len) }
    fn writable(&mut self, addr: u64) -> *mut u8 { self.inner.writable(addr) }
    fn protect(&mut self, addr: u64, len: usize, prot: i32) { self.inner.protect(addr, len, prot) }
    fn resolve(&mut self, dll: &str, name: Option<&str>, ord: u16, by: bool) -> Option<u64> { self.inner.resolve(dll, name, ord, by) }
    fn missing(&mut self, dll: &str, name: Option<&str>, ord: u16, by: bool) -> u64 { self.inner.missing(dll, name, ord, by) }
}

fn find_orig_u64(file: &[u8], pe: &windulator_loader::Pe, rva: u32) -> Option<u64> {
    if rva < pe.size_of_headers { let o = rva as usize; return Some(u64::from_le_bytes(file[o..o + 8].try_into().ok()?)); }
    for s in &pe.sections {
        let start = s.virtual_address; let end = start.saturating_add(s.virtual_size.max(s.size_of_raw_data));
        if rva >= start && rva < end {
            let d = rva - start;
            if d + 8 <= s.size_of_raw_data {
                let o = (s.pointer_to_raw_data + d) as usize;
                return Some(u64::from_le_bytes(file[o..o + 8].try_into().ok()?));
            }
        }
    }
    None
}

fn run_reloc(file: &[u8]) -> bool {
    let pe = match windulator_loader::parse(file) { Ok(p) => p, Err(_) => return false };
    if pe.relocs.is_empty() { println!("reloc skipped (no reloc dir)"); return true; }
    let scratch_base = new_scratch();
    let space = SimSpace { guest: Vec::new(), next_frame: 1, next_scratch: 0, scratch_base, alloc_calls: 0, map_guest_calls: 0 };
    let inner = EasyHost::new(space, 0x40, 100, scratch_base, resolve, missing);
    let forced = 0x0000_0001_4000_0000u64; // different from the PE's ImageBase
    let mut host = NoFixedHost { inner, forced_base: forced };
    let mapped = match windulator_loader::map_image_with(&mut host, file, &pe) { Ok(m) => m, Err(_) => return false };
    let mut ok_imports = 0usize; let mut bad = 0usize;
    for lib in &pe.imports {
        for f in &lib.functions {
            let slot = unsafe { *(host.writable(mapped.base + f.iat_rva as u64) as *const u64) };
            let expect = if f.by_ordinal { 0x1000_0000 } else { resolve(&lib.name.to_lowercase(), f.name.as_deref(), f.ordinal, false).unwrap_or(0x3000_0000) };
            if slot == expect { ok_imports += 1; } else { bad += 1; }
        }
    }
    let mut reloc_ok = 0usize; let mut reloc_bad = 0usize;
    for r in &pe.relocs {
        if r.typ != 10 { continue; }
        let orig = find_orig_u64(file, &pe, r.rva);
        let Some(orig) = orig else { continue; };
        let now = unsafe { *(host.writable(mapped.base + r.rva as u64) as *const u64) };
        let slide = forced.wrapping_sub(pe.image_base);
        if now == orig.wrapping_add(slide) { reloc_ok += 1; } else { reloc_bad += 1; }
    }
    println!("reloc base={:#x} (image_base={:#x}) imports_ok={} bad={} reloc_ok={} reloc_bad={}",
        mapped.base, pe.image_base, ok_imports, bad, reloc_ok, reloc_bad);
    mapped.base == forced && bad == 0 && reloc_bad == 0 && reloc_ok > 0
}

fn main() {
    let mut file = Vec::new();
    if std::io::Read::read_to_end(&mut std::io::stdin(), &mut file).is_err() || file.is_empty() {
        eprintln!("usage: easyos_sim < guest.exe"); return;
    }
    let ok1 = run(&file);
    let ok2 = run_reloc(&file);
    if ok1 && ok2 { println!("EASYOS_BACKEND_SIM_PASS"); } else { println!("EASYOS_BACKEND_SIM_FAIL"); }
}
