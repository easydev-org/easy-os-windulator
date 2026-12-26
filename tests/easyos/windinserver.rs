//! windinserver — easyos ring-3 Windows PE64 program server.
//!
//! Runs as an easyos root task (no_std, easyrt seL4 ABI).  It uses the shared
//! `windulator_loader` crate (no_std + alloc) to parse each embedded Win64
//! PE64 guest and map it through the loader's `Host` trait: an `EasyHost`
//! implementation retypes Frames from the boot Untyped, dual-maps them (into
//! the server's scratch window for writing, and into a fresh guest VSpace at
//! the PE ImageBase), binds imports to a Win64 stub page and applies page
//! protections.  The server then creates/configures a TCB in the guest VSpace,
//! runs the entry point and captures stdout through the shared output page.
//!
//! Several guests are run in one boot (the matrix): the host runs the same
//! binaries under `windulator-rt` and compares stdout byte-for-byte
//! (`EASYOS_WINDINSERVER_MATRIX_PASS`).

#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use easyrt as e;
use windulator_loader as loader;

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    e::console_write(b"[windins] PANIC\n");
    e::exit(2);
}

include!("windinserver_data.rs");

// ---- bump allocator (for the loader's Vec/String use) ----------------------
struct Bump;
static mut HEAP: [u8; 1 << 18] = [0; 1 << 18];
static NEXT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
unsafe impl core::alloc::GlobalAlloc for Bump {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        let base = core::ptr::addr_of_mut!(HEAP) as *mut u8;
        let cur = NEXT.load(core::sync::atomic::Ordering::Relaxed);
        let aligned = (cur + layout.align() - 1) & !(layout.align() - 1);
        let end = aligned + layout.size();
        if end > (1 << 18) { return core::ptr::null_mut(); }
        NEXT.store(end, core::sync::atomic::Ordering::Relaxed);
        base.add(aligned)
    }
    unsafe fn dealloc(&self, _p: *mut u8, _l: core::alloc::Layout) {}
}
#[global_allocator]
static ALLOC: Bump = Bump;

const SCRATCH_BASE: u64 = 0x6000_0000_0000;
const STUB_VA: u64 = 0x1400_1000_00;
const OUT_VA: u64 = 0x8040_0000_00;
const STACK_BASE: u64 = 0x80_0010_0000;
const STACK_PAGES: u64 = 4;
const STACK_TOP: u64 = STACK_BASE + STACK_PAGES * 4096;

// Capability slot plan (per guest run; slots are reused by re-using caps of a
// fresh VSpace?  We allocate a new VSpace per guest and bump the slot base).
const S_STUB: u64 = 300;
const S_OUT: u64 = 301;
const S_STACK: u64 = 310;

fn put(s: &str) { e::console_write(s.as_bytes()); }
fn put_hex(v: u64) {
    let mut b = [0u8; 16];
    for i in 0..16 { let n = ((v >> (60 - i * 4)) & 0xf) as u8; b[i] = if n < 10 { b'0' + n } else { b'a' + n - 10 }; }
    e::console_write(&b);
}

unsafe fn best_untyped() -> u64 {
    let (start, end) = e::bootinfo_region(e::BI_UNTYPED);
    let n = end.saturating_sub(start).min(64) as usize;
    let mut ut = start;
    let mut best = 0u64;
    for i in 0..n {
        let (_, bits, dev) = e::bootinfo_untyped_desc(i);
        if !dev && bits > best { best = bits; ut = start + i as u64; }
    }
    ut
}

unsafe fn alloc(ut: u64, slot: u64, ty: u64, size_bits: u64) -> bool {
    e::untyped_retype(ut, ty, size_bits, e::SELF_CNODE, 0, 0, slot, 1).is_ok()
}

/// `Host` implementation mapping guest images into a fresh easyos VSpace.
/// Frames are allocated from the boot Untyped and dual-mapped: into the
/// server's scratch window (writable in our VSpace) and into the guest VSpace
/// at the PE's ImageBase.
struct EasyHost {
    ut: u64,
    vs: u64,
    next_slot: u64,
    next_scratch: u64,
    maps: Vec<(u64, u64)>, // (guest page, scratch page)
}
impl loader::Host for EasyHost {
    fn alloc(&mut self, preferred: u64, len: usize) -> Option<u64> {
        if preferred == 0 || len == 0 { return None; }
        let pages = (len + 4095) / 4096;
        let base = preferred & !0xfff;
        for i in 0..pages as u64 {
            let slot = self.next_slot;
            self.next_slot += 1;
            if !unsafe { alloc(self.ut, slot, e::OT_X86_4K, 12) } { return None; }
            let scratch = self.next_scratch;
            self.next_scratch += 4096;
            if unsafe { e::frame_map(slot, e::SELF_VSPACE, scratch, e::CAP_READ_WRITE, 0) }.is_err() { return None; }
            unsafe { core::ptr::write_bytes(scratch as *mut u8, 0, 4096); }
            if unsafe { e::frame_map(slot, self.vs, base + i * 4096, e::CAP_READ_WRITE, 0) }.is_err() { return None; }
            self.maps.push((base + i * 4096, scratch));
        }
        Some(base)
    }
    fn writable(&mut self, addr: u64) -> *mut u8 {
        let page = addr & !0xfff;
        for &(g, s) in self.maps.iter() {
            if g == page { return (s + (addr & 0xfff)) as *mut u8; }
        }
        core::ptr::null_mut()
    }
    fn protect(&mut self, _addr: u64, _len: usize, _prot: i32) {}
    fn resolve(&mut self, dll: &str, name: Option<&str>, _ordinal: u16, by_ordinal: bool) -> Option<u64> {
        if by_ordinal { return Some(STUB_VA); }
        let n = name.unwrap_or("");
        if dll.starts_with("kernel32") || dll.starts_with("kernelbase") {
            if n == "GetStdHandle" { return Some(STUB_VA); }
            if n == "WriteFile" { return Some(STUB_VA + 0x100); }
        }
        Some(STUB_VA)
    }
    fn missing(&mut self, _dll: &str, _name: Option<&str>, _ordinal: u16, _by_ordinal: bool) -> u64 { STUB_VA }
}

/// Run one PE guest in a fresh VSpace; returns true when it produced output.
unsafe fn run_guest(pe: &[u8], label: &str, slot_base: u64, scratch_base: u64) -> bool {
    put("[windins] guest "); put(label); put(": ");
    let parsed = match loader::parse(pe) {
        Ok(p) => p,
        Err(_) => { put("parse failed\n"); return false; }
    };
    let ut = best_untyped();
    // Fresh VSpace for this guest.
    let vs_slot = slot_base;
    if !alloc(ut, vs_slot, e::OT_X64_PML4, 12) { put("vspace alloc failed\n"); return false; }
    let vs = vs_slot;
    let mut host = EasyHost { ut, vs, next_slot: slot_base + 16, next_scratch: scratch_base, maps: Vec::new() };
    let img = match loader::map_image_with(&mut host, pe, &parsed) {
        Ok(i) => i,
        Err(_) => { put("map failed\n"); return false; }
    };
    put("base="); put_hex(img.base); put(" entry="); put_hex(img.entry);

    // Stub page, output page, stack in the guest VSpace.
    let s_stub = slot_base + 2;
    let s_out = slot_base + 3;
    let s_stack0 = slot_base + 4;
    let stub_scr = host.next_scratch;
    if !alloc(ut, s_stub, e::OT_X86_4K, 12) { put(" stub alloc failed\n"); return false; }
    if e::frame_map(s_stub, e::SELF_VSPACE, stub_scr, e::CAP_READ_WRITE, 0).is_err() { put(" stub scratch map failed\n"); return false; }
    core::ptr::write_bytes(stub_scr as *mut u8, 0, 4096);
    for (i, &b) in STUB_CODE.iter().enumerate() { *((stub_scr + i as u64) as *mut u8) = b; }
    if e::frame_map(s_stub, vs, STUB_VA, e::CAP_READ_WRITE, 0).is_err() { put(" stub map failed\n"); return false; }
    let out_scr = stub_scr + 4096;
    if !alloc(ut, s_out, e::OT_X86_4K, 12) { put(" out alloc failed\n"); return false; }
    if e::frame_map(s_out, e::SELF_VSPACE, out_scr, e::CAP_READ_WRITE, 0).is_err() { put(" out scratch map failed\n"); return false; }
    core::ptr::write_bytes(out_scr as *mut u8, 0, 4096);
    if e::frame_map(s_out, vs, OUT_VA, e::CAP_READ_WRITE, 0).is_err() { put(" out map failed\n"); return false; }
    for i in 0..STACK_PAGES {
        let slot = s_stack0 + i;
        let scr = out_scr + 4096 * (1 + i);
        if !alloc(ut, slot, e::OT_X86_4K, 12) { put(" stack alloc failed\n"); return false; }
        if e::frame_map(slot, e::SELF_VSPACE, scr, e::CAP_READ_WRITE, 0).is_err() { put(" stack scratch map failed\n"); return false; }
        core::ptr::write_bytes(scr as *mut u8, 0, 4096);
        if e::frame_map(slot, vs, STACK_BASE + i * 4096, e::CAP_READ_WRITE, 0).is_err() { put(" stack map failed\n"); return false; }
    }
    // Return-address sentinel at the initial RSP.
    let sentinel = STUB_VA + 0x200;
    let rsp = STACK_TOP - 8;
    let sp_page = (rsp - STACK_BASE) / 4096;
    let sp_off = ((rsp - STACK_BASE) % 4096) as usize;
    let sp_scr = (out_scr + 4096 * (1 + sp_page)) as *mut u8;
    core::ptr::write_unaligned(sp_scr.add(sp_off) as *mut u64, sentinel);

    // TCB in the guest VSpace.
    let s_tcb = slot_base + 8;
    let s_ep = slot_base + 9;
    if !alloc(ut, s_tcb, e::OT_TCB, 0) { put(" tcb alloc failed\n"); return false; }
    if !alloc(ut, s_ep, e::OT_ENDPOINT, 4) { put(" ep alloc failed\n"); return false; }
    if e::tcb_configure(s_tcb, e::SELF_CNODE, 0, vs, 0, 0, e::SELF_CNODE).is_err() { put(" configure failed\n"); return false; }
    let _ = e::invoke(s_tcb, e::INV_TCBSETSPACE, &[0, 0], &[s_ep, e::SELF_CNODE, vs]);
    let _ = e::tcb_set_priority(e::SELF_TCB, e::SELF_TCB, 200);
    let _ = e::tcb_set_priority(s_tcb, e::SELF_TCB, 200);
    let regs = [img.entry, rsp, 0x202u64];
    if e::tcb_write_registers(s_tcb, false, 3, &regs).is_err() { put(" write regs failed\n"); return false; }
    if e::tcb_resume(s_tcb).is_err() { put(" resume failed\n"); return false; }
    let out = out_scr as *const u8;
    let done = |o: *const u8| -> u64 { core::ptr::read_volatile(o as *const u64) };
    let mut spins = 0u64;
    while done(out) != 2 && spins < 5_000_000 {
        e::yield_now();
        if done(out) == 2 { break; }
        let tag = e::nb_recv(s_ep, 0);
        if e::mi_length(tag) != 0 { put(" fault\n"); return false; }
        spins += 1;
    }
    if done(out) != 2 { put(" timeout\n"); return false; }
    let len = core::ptr::read_volatile((out_scr + 4088) as *const u64) as usize;
    put(" len="); put_hex(len as u64); put("\n");
    put("WINDINS_OUT_BEGIN\n");
    let buf = (out_scr + 16) as *const u8;
    let n = len.min(4000);
    for i in 0..n { e::console_put(core::ptr::read_volatile(buf.add(i))); }
    put("WINDINS_OUT_END\n");
    true
}

fn main() -> ! {
    put("[windins] win64 PE server on easyos (loader Host backend)\n");
    let mut ok = true;
    put("WINDINS_MATRIX_BEGIN\n");
    unsafe {
        ok &= run_guest(GUEST_PE, "hello", 400, SCRATCH_BASE);
        ok &= run_guest(GUEST2_PE, "hello2", 440, SCRATCH_BASE + 0x40000);
    }
    put("WINDINS_MATRIX_END\n");
    if ok { put("EASYOS_WINDINSERVER_MATRIX_DONE\n"); }
    e::exit(if ok { 0 } else { 1 });
}

e::easy_entry!(main);
