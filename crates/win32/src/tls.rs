//! PE TLS directory support: per-image TLS template, `_tls_index` and TLS
//! callbacks (run at process attach/detach and thread attach/detach).
//!
//! IMAGE_TLS_DIRECTORY64 (mapped image, fields are absolute VAs):
//!   +0x00 StartAddressOfRawData (u64)
//!   +0x08 EndAddressOfRawData   (u64)
//!   +0x10 AddressOfIndex        (u64 -> u32 slot)
//!   +0x18 AddressOfCallBacks    (u64 -> null-terminated fn ptr array)
//!   +0x20 SizeOfZeroFill        (u32)
//!   +0x24 Characteristics       (u32)

use std::sync::Mutex;
use std::sync::OnceLock;

struct TlsImage {
    base: u64,
    index_ptr: u64,
    callbacks: u64,
    raw_start: u64,
    raw_end: u64,
    zero_fill: u32,
}

static IMAGES: OnceLock<Mutex<Vec<TlsImage>>> = OnceLock::new();
fn images() -> &'static Mutex<Vec<TlsImage>> {
    IMAGES.get_or_init(|| Mutex::new(Vec::new()))
}

unsafe fn rd16(p: *const u8) -> u16 { *(p as *const u16) }
unsafe fn rd32(p: *const u8) -> u32 { *(p as *const u32) }
unsafe fn rd64(p: *const u8) -> u64 { *(p as *const u64) }

/// Parse the mapped image's TLS directory, register it and return the slot
/// index assigned to it (or None if the image has no TLS directory).
pub fn register_image(base: u64, size: u64) -> Option<u32> {
    if base == 0 { return None; }
    unsafe {
        let b = base as *const u8;
        if rd16(b) != 0x5a4d { return None; }
        let e_lfanew = rd32(b.add(0x3c)) as usize;
        if e_lfanew + 24 > size as usize { return None; }
        if rd32(b.add(e_lfanew)) != 0x0000_4550 { return None; }
        let opt = e_lfanew + 24;
        let num_dirs = rd32(b.add(opt + 108)) as usize;
        if num_dirs <= 9 { return None; }
        let tls_rva = rd32(b.add(opt + 112 + 9 * 8));
        if tls_rva == 0 { return None; }
        let d = b.add(tls_rva as usize);
        let raw_start = rd64(d);
        let raw_end = rd64(d.add(8));
        let index_ptr = rd64(d.add(16));
        let callbacks = rd64(d.add(24));
        let zero_fill = rd32(d.add(32));
        let mut g = images().lock().unwrap();
        let slot = g.len() as u32;
        g.push(TlsImage { base, index_ptr, callbacks, raw_start, raw_end, zero_fill });
        if index_ptr != 0 {
            *(index_ptr as *mut u32) = slot;
        }
        Some(slot)
    }
}

/// Invoke TLS callbacks of every registered image with `reason`
/// (1 = DLL_PROCESS_ATTACH, 2 = DLL_THREAD_ATTACH, 3 = DLL_THREAD_DETACH,
/// 0 = DLL_PROCESS_DETACH).
pub fn run_callbacks(reason: u32) {
    let list: Vec<(u64, u64)> = {
        let g = images().lock().unwrap();
        g.iter().filter(|i| i.callbacks != 0).map(|i| (i.base, i.callbacks)).collect()
    };
    for (base, cb) in list {
        unsafe {
            let mut p = cb as *const u64;
            let mut n = 0;
            while *p != 0 && n < 64 {
                let f: extern "win64" fn(u64, u32, *mut core::ffi::c_void) = core::mem::transmute(*p);
                f(base, reason, core::ptr::null_mut());
                p = p.add(1);
                n += 1;
            }
        }
    }
}

/// Copy an image's TLS template into a freshly allocated block (for MSVC
/// `__declspec(thread)` variables indexed through TEB->ThreadLocalStoragePointer).
pub fn alloc_tls_block() -> u64 {
    let g = images().lock().unwrap();
    if g.is_empty() { return 0; }
    let mut total = 0usize;
    for img in g.iter() {
        let raw = img.raw_end.saturating_sub(img.raw_start) as usize;
        total += (raw + img.zero_fill as usize + 15) & !15;
    }
    let block = unsafe {
        let layout = std::alloc::Layout::from_size_align(total.max(16), 16).unwrap();
        std::alloc::alloc_zeroed(layout)
    };
    let mut off = 0usize;
    for img in g.iter() {
        let raw = img.raw_end.saturating_sub(img.raw_start) as usize;
        if raw > 0 && img.raw_start != 0 {
            unsafe { core::ptr::copy_nonoverlapping(img.raw_start as *const u8, block.add(off), raw); }
        }
        off += (raw + img.zero_fill as usize + 15) & !15;
    }
    block as u64
}

/// TEB->ThreadLocalStoragePointer (+0x58) points at an array of per-image TLS
/// block pointers.  Called when a thread's TEB is created.
pub fn install_thread_tls(teb: u64) {
    let n = images().lock().unwrap().len();
    if n == 0 || teb == 0 { return; }
    let block = alloc_tls_block();
    let arr = unsafe {
        let layout = std::alloc::Layout::from_size_align(n * 8, 16).unwrap();
        std::alloc::alloc_zeroed(layout) as *mut u64
    };
    if block == 0 || arr.is_null() { return; }
    for i in 0..n {
        unsafe { *arr.add(i) = block; }
    }
    unsafe { *((teb + 0x58) as *mut u64) = arr as u64; }
}
