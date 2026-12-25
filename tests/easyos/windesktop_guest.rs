//! windesktop_guest — easyos ring-3 (no_std) desktop shell probe.
//!
//! Runs on the easyos microkernel (seL4-style ABI via easyrt) and emits the
//! canonical desktop manifest plus the Start Menu / association tables to the
//! console.  The host side (`windesktop manifest`) produces the same bytes; the
//! E2E matrix compares the guest serial log against the host output
//! byte-for-byte.

#![no_std]
#![no_main]

extern crate alloc;

use easyrt as e;

#[path = "../../crates/desktop/src/manifest.rs"]
mod manifest;

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    e::console_write(b"[windesktop_guest] PANIC\n");
    e::exit(2);
}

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

fn put(s: &str) { e::console_write(s.as_bytes()); }
fn putn(mut v: u64) {
    let mut b = [0u8; 20];
    let mut n = 0usize;
    if v == 0 { b[0] = b'0'; n = 1; }
    while v > 0 { b[n] = b'0' + (v % 10) as u8; n += 1; v /= 10; }
    for i in 0..n { e::console_put(b[n - 1 - i]); }
}

fn main() -> ! {
    put("WINDESKTOP_MANIFEST_BEGIN\n");
    let mut buf = [0u8; 4096];
    let n = manifest::write_manifest(&mut buf);
    for &b in &buf[..n] { e::console_put(b); }
    put("WINDESKTOP_MANIFEST_END\n");
    // System summary lines (mirrored by `windesktop summary` on the host).
    put("WINDESKTOP_SUMMARY_BEGIN\n");
    put("dirs="); putn(manifest::SYSTEM_DIRS.len() as u64); put("\n");
    put("assocs="); putn(manifest::ASSOCIATIONS.len() as u64); put("\n");
    put("shell=windesktop\n");
    put("taskbar=windesktop-taskbar\n");
    put("startmenu=windesktop-startmenu\n");
    put("explorer=windesktop-explorer\n");
    put("regedit=windesktop-regedit\n");
    put("taskmgr=windesktop-taskmgr\n");
    put("services=windesktop-services\n");
    put("settings=windesktop-settings\n");
    put("dialogs=windesktop-dialogs\n");
    put("WINDESKTOP_SUMMARY_END\n");
    e::log(0x5744_0001); // WINDESKTOP_GUEST_OK
    e::exit(0);
}
e::easy_entry!(main);
