//! Debug global allocator (WINDULATOR_RUST_GUARD=1): every Rust allocation is
//! placed at the end of its own mmap region followed by a PROT_NONE guard
//! page, so a write past a Rust-owned buffer faults at the exact instruction.
use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

static MODE: AtomicU8 = AtomicU8::new(0); // 0 unknown, 1 on, 2 off
extern "C" { fn getenv(name: *const i8) -> *const i8; }

fn enabled() -> bool {
    let m = MODE.load(Ordering::Relaxed);
    if m != 0 { return m == 1; }
    let on = unsafe { !getenv(b"WINDULATOR_RUST_GUARD\0".as_ptr() as *const i8).is_null() };
    MODE.store(if on { 1 } else { 2 }, Ordering::Relaxed);
    on
}

fn guard_size() -> usize {
    static G: AtomicUsize = AtomicUsize::new(0);
    let v = G.load(Ordering::Relaxed);
    if v != 0 { return v; }
    let n = unsafe {
        let p = getenv(b"WINDULATOR_RUST_GUARD_MIN\0".as_ptr() as *const i8);
        if p.is_null() { 0 } else { c_atol(p) as usize }
    };
    G.store(n, Ordering::Relaxed);
    n
}
extern "C" { fn atol(s: *const i8) -> i64; }
unsafe fn c_atol(p: *const i8) -> i64 { atol(p) }

extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
    fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
}

const SLOTS: usize = 1 << 20;
static mut SLOT_PTR: [usize; SLOTS] = [0; SLOTS];
static mut SLOT_BASE: [usize; SLOTS] = [0; SLOTS];
static mut SLOT_LEN: [usize; SLOTS] = [0; SLOTS];
static LOCK: AtomicBool = AtomicBool::new(false);
static USED: AtomicUsize = AtomicUsize::new(0);

fn lock() { while LOCK.swap(true, Ordering::Acquire) { std::hint::spin_loop(); } }
fn unlock() { LOCK.store(false, Ordering::Release); }

unsafe fn insert(p: usize, base: usize, len: usize) {
    lock();
    let n = USED.load(Ordering::Relaxed);
    if n < SLOTS { SLOT_PTR[n] = p; SLOT_BASE[n] = base; SLOT_LEN[n] = len; USED.store(n + 1, Ordering::Relaxed); }
    unlock();
}
unsafe fn remove(p: usize) -> Option<(usize, usize)> {
    lock();
    let n = USED.load(Ordering::Relaxed);
    let mut out = None;
    for i in 0..n {
        if SLOT_PTR[i] == p {
            out = Some((SLOT_BASE[i], SLOT_LEN[i]));
            SLOT_PTR[i] = SLOT_PTR[n - 1]; SLOT_BASE[i] = SLOT_BASE[n - 1]; SLOT_LEN[i] = SLOT_LEN[n - 1];
            USED.store(n - 1, Ordering::Relaxed);
            break;
        }
    }
    unlock();
    out
}

pub struct GuardAlloc;

unsafe impl GlobalAlloc for GuardAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !enabled() || layout.size() < guard_size() { return std::alloc::System.alloc(layout); }
        let size = layout.size().max(1);
        let align = layout.align().max(16);
        let pages = (size + 0xfff) / 0x1000;
        let len = (pages + 1) * 0x1000;
        let base = mmap(core::ptr::null_mut(), len, 3, 0x22, -1, 0);
        if base.is_null() || base as usize == usize::MAX { return std::alloc::System.alloc(layout); }
        if mprotect(base.add(pages * 0x1000), 0x1000, 0) != 0 { munmap(base, len); return std::alloc::System.alloc(layout); }
        let end = base.add(pages * 0x1000);
        let p = ((end as usize - size) & !(align - 1)) as *mut u8;
        insert(p as usize, base as usize, len);
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if !enabled() || layout.size() < guard_size() {
            if let Some((base, len)) = remove(ptr as usize) { munmap(base as *mut u8, len); return; }
            return std::alloc::System.dealloc(ptr, layout);
        }
        if let Some((base, len)) = remove(ptr as usize) { munmap(base as *mut u8, len); return; }
        std::alloc::System.dealloc(ptr, layout);
    }
}
