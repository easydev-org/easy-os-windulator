//! windinserver — easyos ring-3 Windows PE64 program server.
//!
//! Runs as an easyos root task (no_std, easyrt seL4 ABI).  It:
//!   1. parses the embedded Win64 PE64 guest image (`GUEST_PE`, generated from a
//!      real mingw-w64 hello.exe),
//!   2. allocates Frames from the boot Untyped (4 KiB objects), copies the PE
//!      headers/sections into them and maps them at the PE ImageBase in a fresh
//!      VSpace (OT_X64_PML4),
//!   3. parses the import directory and patches the IAT to point at a stub page
//!      that provides GetStdHandle/WriteFile in Win64 calling convention
//!      (redirecting output into a shared page mapped at 0x8040000000),
//!   4. creates and configures a TCB in that VSpace, seeds its registers with
//!      the PE entry point and a stack whose return address is a "done"
//!      sentinel, resumes it, and finally prints the captured guest output.
//!
//! The host runs the same hello.exe under `windulator-rt`; the E2E matrix
//! compares stdout byte-for-byte (`EASYOS_WINDINSERVER_PASS`).

#![no_std]
#![no_main]

use easyrt as e;

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    e::console_write(b"[windins] PANIC\n");
    e::exit(2);
}

include!("windinserver_data.rs");

const GUEST_BASE: u64 = 0x140000000;
const SCRATCH_BASE: u64 = 0x6000_0000_0000;
const STUB_VA: u64 = 0x140010000;
const OUT_VA: u64 = 0x8040_0000_00;
const OUT_SCRATCH: u64 = 0x6000_0001_0000;
const STACK_BASE: u64 = 0x8000_0010_0000;
const STACK_PAGES: u64 = 4;
const STACK_TOP: u64 = STACK_BASE + STACK_PAGES * 4096;

const S_FRAME: u64 = 100;
const S_STUB: u64 = 300;
const S_OUT: u64 = 301;
const S_STACK: u64 = 310;
const S_TCB: u64 = 400;
const S_VSPACE: u64 = 401;

fn put(s: &str) { e::console_write(s.as_bytes()); }
fn put_hex(v: u64) {
    let mut b = [0u8; 16];
    for i in 0..16 { let n = ((v >> (60 - i * 4)) & 0xf) as u8; b[i] = if n < 10 { b'0' + n } else { b'a' + n - 10 }; }
    e::console_write(&b);
}

fn rd16(p: &[u8], off: usize) -> u32 { (p[off] as u32) | ((p[off + 1] as u32) << 8) }
fn rd32(p: &[u8], off: usize) -> u32 {
    (p[off] as u32) | ((p[off + 1] as u32) << 8) | ((p[off + 2] as u32) << 16) | ((p[off + 3] as u32) << 24)
}
fn rd64(p: &[u8], off: usize) -> u64 { rd32(p, off) as u64 | ((rd32(p, off + 4) as u64) << 32) }
fn wr32(p: &[u8], off: usize, v: u32) {
    let _ = p; let _ = off; let _ = v;
}

fn cstr_at(p: &[u8], off: usize) -> &[u8] {
    let mut n = 0usize;
    while off + n < p.len() && p[off + n] != 0 { n += 1; }
    &p[off..off + n]
}

/// Largest non-device untyped capability slot from BootInfo.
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

/// Retype one object at `slot` from the largest untyped.
unsafe fn alloc(ut: u64, slot: u64, ty: u64, size_bits: u64) {
    if e::untyped_retype(ut, ty, size_bits, e::SELF_CNODE, 0, 0, slot, 1).is_err() {
        put("[windins] retype failed slot="); put_hex(slot); put(" ty="); put_hex(ty); put("\n");
        e::exit(3);
    }
}

/// Allocate a 4 KiB frame, map it into our VSpace at `scratch`, zero it, and
/// return the cap slot.  The scratch mapping stays valid for direct access.
unsafe fn frame_zeroed(ut: u64, slot: u64, scratch: u64) -> u64 {
    alloc(ut, slot, e::OT_X86_4K, 12);
    if e::frame_map(slot, e::SELF_VSPACE, scratch, e::CAP_READ_WRITE, 0).is_err() {
        put("[windins] self map failed at "); put_hex(scratch); put("\n");
        e::exit(4);
    }
    core::ptr::write_bytes(scratch as *mut u8, 0, 4096);
    slot
}

fn main() -> ! {
    put("[windins] win64 PE server on easyos\n");
    let pe: &[u8] = GUEST_PE;
    if pe.len() < 0x40 || pe[0] != b'M' || pe[1] != b'Z' { put("[windins] not a PE\n"); e::exit(1); }
    let pe_off = rd32(pe, 0x3c) as usize;
    if rd32(pe, pe_off) != 0x0000_4550 { put("[windins] bad PE sig\n"); e::exit(1); }
    let nsec = rd16(pe, pe_off + 6) as usize;
    let opt = pe_off + 24;
    if rd16(pe, opt) != 0x20b { put("[windins] not PE32+\n"); e::exit(1); }
    let entry_rva = rd32(pe, opt + 16) as u64;
    let image_base = rd64(pe, opt + 24);
    let size_of_image = rd32(pe, opt + 56) as u64;
    let size_of_headers = rd32(pe, opt + 60) as u64;
    let sec_off = opt + 240;
    if image_base != GUEST_BASE { put("[windins] unexpected image base\n"); e::exit(1); }
    let pages = (size_of_image + 4095) / 4096;
    if pages == 0 || pages > 64 { put("[windins] image too big\n"); e::exit(1); }

    unsafe {
        let ut = best_untyped();
        // ---- 1) VSpace + guest image frames ----
        alloc(ut, S_VSPACE, e::OT_X64_PML4, 12);
        let vs = S_VSPACE;
        for i in 0..pages {
            let scratch = SCRATCH_BASE + i * 4096;
            frame_zeroed(ut, S_FRAME + i, scratch);
            if e::frame_map(S_FRAME + i, vs, image_base + i * 4096, e::CAP_READ_WRITE, 0).is_err() {
                put("[windins] guest map failed page "); put_hex(i); put("\n"); e::exit(5);
            }
        }
        // Copy PE headers.
        let hdr_n = size_of_headers.min(size_of_image).min(pe.len() as u64) as usize;
        let scratch0 = SCRATCH_BASE as *mut u8;
        for i in 0..hdr_n { *scratch0.add(i) = pe[i]; }
        // Copy sections.
        for s in 0..nsec {
            let o = sec_off + s * 40;
            let vsize = rd32(pe, o + 8) as u64;
            let va = rd32(pe, o + 12) as u64;
            let rawsize = rd32(pe, o + 16) as u64;
            let rawptr = rd32(pe, o + 20) as u64;
            let avail = (pe.len() as u64).saturating_sub(rawptr);
            let n = vsize.min(rawsize).min(avail);
            // Write through whichever guest frame covers each byte.
            let mut j = 0u64;
            while j < n {
                let off = va + j;
                let page = off / 4096;
                let poff = (off % 4096) as usize;
                if page >= pages { break; }
                let dst = (SCRATCH_BASE + page * 4096) as *mut u8;
                let chunk = core::cmp::min(4096 - poff, (n - j) as usize);
                for k in 0..chunk { *dst.add(poff + k) = pe[(rawptr + j) as usize + k]; }
                j += chunk as u64;
            }
        }

        // ---- 2) stub page, out page, stack ----
        frame_zeroed(ut, S_STUB, SCRATCH_BASE + pages * 4096);
        let stub_scratch = (SCRATCH_BASE + pages * 4096) as *mut u8;
        for (i, &b) in STUB_CODE.iter().enumerate() { *stub_scratch.add(i) = b; }
        if e::frame_map(S_STUB, vs, STUB_VA, e::CAP_READ_WRITE, 0).is_err() {
            put("[windins] stub map failed\n"); e::exit(5);
        }
        let out_scr = frame_zeroed(ut, S_OUT, OUT_SCRATCH);
        let _ = out_scr;
        if e::frame_map(S_OUT, vs, OUT_VA, e::CAP_READ_WRITE, 0).is_err() {
            put("[windins] out map failed\n"); e::exit(5);
        }
        for i in 0..STACK_PAGES {
            let scr = SCRATCH_BASE + (pages + 1 + i) * 4096;
            frame_zeroed(ut, S_STACK + i, scr);
            if e::frame_map(S_STACK + i, vs, STACK_BASE + i * 4096, e::CAP_READ_WRITE, 0).is_err() {
                put("[windins] stack map failed\n"); e::exit(5);
            }
        }
        // Return-address sentinel at the initial RSP.
        let sentinel = STUB_VA + 0x200;
        let rsp = STACK_TOP - 8;
        let sp_page = (rsp - STACK_BASE) / 4096;
        let sp_off = ((rsp - STACK_BASE) % 4096) as usize;
        let sp_scr = (SCRATCH_BASE + (pages + 1 + sp_page) * 4096) as *mut u8;
        core::ptr::write_unaligned(sp_scr.add(sp_off) as *mut u64, sentinel);

        // ---- 3) import resolution (IAT patch) ----
        let import_rva = rd32(pe, opt + 112 + 8) as u64;
        let mut fixed = 0u32;
        if import_rva != 0 {
            let mut idx = 0usize;
            loop {
                let desc = (SCRATCH_BASE + (import_rva / 4096) * 4096) as *const u8;
                let d_off = (import_rva % 4096) as usize + idx * 20;
                // descriptors can straddle; read via helper from guest image view
                let rdg32 = |off: u64| -> u32 {
                    let a = (SCRATCH_BASE + (off / 4096) * 4096) as *const u8;
                    let o = (off % 4096) as usize;
                    let _ = desc; let _ = d_off;
                    (core::ptr::read_unaligned(a.add(o)) as u32)
                        | ((core::ptr::read_unaligned(a.add(o + 1)) as u32) << 8)
                        | ((core::ptr::read_unaligned(a.add(o + 2)) as u32) << 16)
                        | ((core::ptr::read_unaligned(a.add(o + 3)) as u32) << 24)
                };
                let rdg64 = |off: u64| -> u64 { rdg32(off) as u64 | ((rdg32(off + 4) as u64) << 32) };
                let wrg64 = |off: u64, v: u64| {
                    let a = (SCRATCH_BASE + (off / 4096) * 4096) as *mut u8;
                    let o = (off % 4096) as usize;
                    let bytes = v.to_le_bytes();
                    for k in 0..8 { core::ptr::write_unaligned(a.add(o + k), bytes[k]); }
                };
                let _ = rdg64;
                let ilt = rdg32(import_rva + (idx as u64) * 20) as u64;
                let name_rva = rdg32(import_rva + (idx as u64) * 20 + 12) as u64;
                let iat = rdg32(import_rva + (idx as u64) * 20 + 16) as u64;
                if ilt == 0 && name_rva == 0 && iat == 0 { break; }
                let mut j = 0u64;
                loop {
                    let thunk_off = (if ilt != 0 { ilt } else { iat }) + j * 8;
                    let th = rdg64(thunk_off);
                    if th == 0 { break; }
                    let target = if th & 0x8000_0000 != 0 {
                        STUB_VA // ordinal import: generic stub
                    } else {
                        let name_off = (th & 0x7fff_ffff) as u64 + 2;
                        let name = cstr_at_guest(name_off);
                        if name == b"GetStdHandle" { STUB_VA } else if name == b"WriteFile" { STUB_VA + 0x100 } else { STUB_VA }
                    };
                    wrg64(iat + j * 8, target);
                    fixed += 1;
                    j += 1;
                }
                idx += 1;
                if idx > 16 { break; }
            }
        }
        put("[windins] imports fixed="); put_hex(fixed as u64); put(" entry="); put_hex(image_base + entry_rva); put("\n");

        // ---- 4) TCB create + configure + run ----
        alloc(ut, S_TCB, e::OT_TCB, 0);
        // Fault endpoint so user faults/timeouts are reported to the server.
        alloc(ut, 150, e::OT_ENDPOINT, 4);
        let ep = 150u64;
        put("[windins] tcb configured start\n");
        let r = e::tcb_configure(S_TCB, e::SELF_CNODE, 0, vs, 0, 0, e::SELF_CNODE);
        if let Err(err) = r { put("[windins] tcb_configure failed err="); put_hex(err as u64); put("\n"); e::exit(6); }
        let _ = e::invoke(S_TCB, e::INV_TCBSETSPACE, &[0, 0], &[ep, e::SELF_CNODE, vs]);
        let rr = e::tcb_read_registers(S_TCB, false, 2);
        if let Ok(v) = rr { put("[windins] tcb created tid="); put_hex(v[0]); put("\n"); }
        // Child TCBs default to priority 0; raise it above the server's so the
        // scheduler runs the guest when we yield.
        // The root task owns priority 255 (MAX_PRIO); lower ourselves and give
        // the guest a higher priority so the scheduler switches to it on yield.
        let _ = e::tcb_set_priority(e::SELF_TCB, e::SELF_TCB, 200);
        let _ = e::tcb_set_priority(S_TCB, e::SELF_TCB, 200);
        // TCB_WriteRegisters seeds the sched context; the initial trap frame
        // also needs user CS/SS in the saved context (x86_64 TrapFrame words:
        // cs=18, ss=21).  Use the TCB register context (FRAME_REGS order):
        // FaultIP(0), SP(1), FLAGS(2), ..., and write the saved frame via
        // the TCB's register set, then patch cs/ss through TCB_Configure's
        // frame.  easyrt exposes only the logical context, so set regs 0..3.
        let regs = [image_base + entry_rva, rsp, 0x202u64];
        if e::tcb_write_registers(S_TCB, false, 3, &regs).is_err() {
            put("[windins] tcb_write_registers failed\n"); e::exit(7);
        }
        if e::tcb_resume(S_TCB).is_err() {
            put("[windins] tcb_resume failed\n"); e::exit(8);
        }
        // Wait for the guest to finish (sentinel sets done=2).
        let out = OUT_SCRATCH as *const u8;
        for _ in 0..50 { e::yield_now(); }
        let mut cregs = [0u64; 4];
        if let Ok(v) = e::tcb_read_registers(S_TCB, false, 4) { cregs[0] = v[0]; cregs[1] = v[1]; cregs[2] = v[2]; cregs[3] = v[3]; }
        put("[windins] child rip="); put_hex(cregs[0]); put(" rsp="); put_hex(cregs[1]); put(" flags="); put_hex(cregs[2]); put("\n");
        let mut tc = [0u64; 4];
        if let Ok(v) = e::tcb_read_registers(e::SELF_TCB, false, 4) { tc[0]=v[0]; }
        put("[windins] own rip="); put_hex(tc[0]); put("\n");
        let done = |o: *const u8| -> u64 { core::ptr::read_volatile(o as *const u64) };
        let mut spins = 0u64;
        let mut got_fault = false;
        let mut fw = [0u64; 8];
        while done(out) != 2 && spins < 5_000_000 && !got_fault {
            let tag = e::nb_recv(ep, 0);
            let len = e::mi_length(tag);
            if len != 0 {
                got_fault = true;
                put("[windins] child msg tag="); put_hex(tag);
                for i in 0..4 { let v = unsafe { e::ipc_buf_get(e::IPC_W_MSG + i) }; put(" "); put_hex(v); }
                put("\n");
                break;
            }
            e::yield_now();
            spins += 1;
            if spins <= 3 || spins % 100000 == 0 { put("[windins] spin "); put_hex(spins); put(" done="); put_hex(done(out)); put("\n"); }
        }
        if got_fault {
            put("WINDINS_OUT_BEGIN\nWINDINS_OUT_END\n");
            e::exit(9);
        }
        let code = core::ptr::read_volatile((OUT_SCRATCH + 8) as *const u64);
        let len = core::ptr::read_volatile((OUT_SCRATCH + 4088) as *const u64) as usize;
        put("[windins] done="); put_hex(done(out)); put(" code="); put_hex(code);
        put(" len="); put_hex(len as u64); put(" spins="); put_hex(spins); put("\n");
        put("WINDINS_OUT_BEGIN\n");
        let buf = (OUT_SCRATCH + 16) as *const u8;
        let n = len.min(4000);
        for i in 0..n { e::console_put(core::ptr::read_volatile(buf.add(i))); }
        put("WINDINS_OUT_END\n");
        if done(out) == 2 && len > 0 { put("EASYOS_WINDINSERVER_GUEST_RAN\n"); }
        e::exit(0);
    }
}

fn cstr_at_guest(off: u64) -> &'static [u8] {
    unsafe {
        let p = (SCRATCH_BASE + (off / 4096) * 4096) as *const u8;
        let po = (off % 4096) as usize;
        let mut n = 0usize;
        while n < 128 && core::ptr::read_volatile(p.add(po + n)) != 0 { n += 1; }
        core::slice::from_raw_parts(p.add(po), n)
    }
}

e::easy_entry!(main);
