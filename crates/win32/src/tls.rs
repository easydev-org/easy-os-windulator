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
//!
//! Win64 TLS access goes through `gs:[0x58]` (ThreadLocalStoragePointer): an
//! array of per-image block pointers indexed by `_tls_index`.  Images can be
//! loaded (LoadLibrary) after threads already exist, so each thread's pointer
//! array is kept in a registry and extended when a new image registers.

use std::sync::Mutex;
use std::sync::OnceLock;

const MAX_TLS_IMAGES: usize = 64;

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

/// Per-thread TLS pointer arrays (`*mut u64`, MAX_TLS_IMAGES entries) so a
/// later-loaded image can fill its slot in every existing thread.
static THREAD_ARRAYS: OnceLock<Mutex<Vec<usize>>> = OnceLock::new();
fn thread_arrays() -> &'static Mutex<Vec<usize>> {
    THREAD_ARRAYS.get_or_init(|| Mutex::new(Vec::new()))
}

unsafe fn rd16(p: *const u8) -> u16 { *(p as *const u16) }
unsafe fn rd32(p: *const u8) -> u32 { *(p as *const u32) }
unsafe fn rd64(p: *const u8) -> u64 { *(p as *const u64) }

fn alloc_block(img: &TlsImage) -> u64 {
    let raw = img.raw_end.saturating_sub(img.raw_start) as usize;
    let total = (raw + img.zero_fill as usize).max(1);
    let layout = std::alloc::Layout::from_size_align(total, 16).unwrap();
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    if block.is_null() { return 0; }
    if raw > 0 && img.raw_start != 0 {
        unsafe { std::ptr::copy_nonoverlapping(img.raw_start as *const u8, block, raw); }
    }
    block as u64
}

/// Parse the mapped image's TLS directory, register it, assign a slot index
/// and populate that slot in every existing thread's TLS pointer array.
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
        // The TLS directory lives in the mapped image, so its VA fields have
        // already been relocated by the loader when the image was slid.
        let d = b.add(tls_rva as usize);
        let img = TlsImage {
            base,
            index_ptr: rd64(d.add(16)),
            callbacks: rd64(d.add(24)),
            raw_start: rd64(d),
            raw_end: rd64(d.add(8)),
            zero_fill: rd32(d.add(32)),
        };
        let slot = {
            let mut g = images().lock().unwrap();
            if g.len() >= MAX_TLS_IMAGES { return None; }
            let slot = g.len() as u32;
            if img.index_ptr != 0 { *(img.index_ptr as *mut u32) = slot; }
            // Fill this slot in every thread that already has a TLS array.
            let block = alloc_block(&img);
            let mut ta = thread_arrays().lock().unwrap();
            ta.retain(|&a| a != 0);
            for &arr in ta.iter() {
                let p = arr as *mut u64;
                if block != 0 { *p.add(slot as usize) = block; }
            }
            g.push(img);
            slot
        };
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
    invoke_callback_list(&list, reason);
}

fn invoke_callback_list(list: &[(u64, u64)], reason: u32) {
    for &(base, cb) in list {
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

/// Invoke TLS callbacks of a single image (called when a DLL is loaded after
/// process startup, mirroring the loader's per-module callback invocation).
pub fn run_image_callbacks(base: u64, reason: u32) {
    let list: Vec<(u64, u64)> = {
        let g = images().lock().unwrap();
        g.iter().filter(|i| i.base == base && i.callbacks != 0).map(|i| (i.base, i.callbacks)).collect()
    };
    invoke_callback_list(&list, reason);
}

/// TEB->ThreadLocalStoragePointer (+0x58) points at an array of per-image TLS
/// block pointers.  Called when a thread's TEB is created.
pub fn install_thread_tls(teb: u64) {
    if teb == 0 { return; }
    let arr = unsafe {
        let layout = std::alloc::Layout::from_size_align(MAX_TLS_IMAGES * 8, 16).unwrap();
        std::alloc::alloc_zeroed(layout) as *mut u64
    };
    if arr.is_null() { return; }
    {
        let g = images().lock().unwrap();
        for (i, img) in g.iter().enumerate() {
            let block = alloc_block(img);
            if block != 0 { unsafe { *arr.add(i) = block; } }
        }
    }
    thread_arrays().lock().unwrap().push(arr as usize);
    unsafe { *((teb + 0x58) as *mut u64) = arr as u64; }
}
