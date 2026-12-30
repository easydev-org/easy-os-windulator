//! Observable automatic stubs for the metadata-driven Win32 export surface.
//!
//! `tools/abi/win32_surface.txt` lists every export in the mingw-w64 import
//! libraries for the DLLs windulator serves.  Real implementations take
//! precedence; every remaining name gets a unique thunk that records the
//! `dll!name` on first use, returns 0, and (with
//! `WINDULATOR_AUTOSTUB_STRICT=1`) aborts so a gate can flag a call to a
//! not-yet-implemented API.

#![allow(non_snake_case)]
#![allow(static_mut_refs)]

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::OnceLock;

extern "C" {
    fn __windulator_auto_stub_entry() -> u64;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}

struct StubState {
    labels: Vec<String>,
    seen: HashSet<usize>,
    hits: u64,
}

fn state() -> &'static Mutex<StubState> {
    static S: OnceLock<Mutex<StubState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(StubState { labels: Vec::new(), seen: HashSet::new(), hits: 0 }))
}

struct Page {
    base: usize,
    next: usize,
}
// SAFETY: the page address is an immutable allocation base and `next` is only
// touched under the PageLock mutex.
unsafe impl Send for Page {}
// Protected by PageLock: thunk allocation happens once per (dll, name) from
// any thread that first builds a symbol table.
static PAGE: OnceLock<Mutex<Page>> = OnceLock::new();
fn page_lock() -> &'static Mutex<Page> {
    // The base page is mapped on first use; `base` starts as null and is
    // filled in once.
    PAGE.get_or_init(|| Mutex::new(Page { base: 0, next: 0 }))
}

#[no_mangle]
pub extern "win64" fn __windulator_auto_stub() -> u64 {
    // The thunk sets r10d = index before jumping here (volatile register not
    // used for Win64 arguments).  Capture it via a tiny asm shim below.
    0
}

core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl __windulator_auto_stub_entry",
    "__windulator_auto_stub_entry:",
    "mov ecx, r10d",
    "sub rsp, 0x28",
    "call __windulator_auto_stub_dispatch",
    "add rsp, 0x28",
    "ret",
);

#[no_mangle]
pub extern "win64" fn __windulator_auto_stub_dispatch(index: u32) -> u64 {
    let idx = index as usize;
    let strict = std::env::var_os("WINDULATOR_AUTOSTUB_STRICT").is_some();
    let verbose = std::env::var_os("WINDULATOR_VERBOSE").is_some();
    let mut report = None;
    let label = {
        let mut g = state().lock().unwrap();
        g.hits += 1;
        let lab = g.labels.get(idx).cloned();
        if let Some(l) = &lab {
            if g.seen.insert(idx) || verbose { report = Some(l.clone()); }
        }
        lab
    };
    if let Some(label) = &report { eprintln!("[windulator] AUTO-STUB {label}"); }
    let _ = label;
    if strict {
        if let Some(l) = &report {
            eprintln!("[windulator] AUTO-STUB strict failure: {l}");
        }
        extern "C" { fn _exit(code: i32) -> !; }
        unsafe { _exit(86) }
    }
    0
}

/// Return a unique callable stub address for `dll!name`.
///
/// The symbol tables are rebuilt on demand (e.g. every `GetProcAddress` call),
/// so thunks are memoised per `dll!name`: the same symbol always resolves to
/// the same code address and the 1 MiB thunk page is never exhausted by
/// repeated table construction.
pub fn autostub_thunk(dll: &str, name: &str) -> u64 {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<String, u64>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    let key = format!("{dll}!{name}");
    if let Some(a) = cache.lock().unwrap().get(&key).copied() { return a; }
    let addr = unsafe {
        let mut page = page_lock().lock().unwrap();
        if page.base == 0 {
            let base = mmap(core::ptr::null_mut(), 0x100000, 7, 0x22, -1, 0);
            if base == !0usize as *mut u8 || base.is_null() { return 0; }
            page.base = base as usize;
        }
        if page.next >= (0x100000 / 32) - 1 { return 0; }
        let mut g = state().lock().unwrap();
        let idx = g.labels.len();
        g.labels.push(key.clone());
        let code = (page.base as *mut u8).add(page.next * 32);
        page.next += 1;
        // mov r10d, idx ; mov rax, entry ; jmp rax
        // 41 ba <imm32> ; 48 b8 <imm64> ; ff e0
        code.write(0x41); code.add(1).write(0xba);
        core::ptr::write_unaligned(code.add(2) as *mut u32, idx as u32);
        code.add(6).write(0x48); code.add(7).write(0xb8);
        core::ptr::write_unaligned(code.add(8) as *mut u64, __windulator_auto_stub_entry as usize as u64);
        code.add(16).write(0xff); code.add(17).write(0xe0);
        code as usize as u64
    };
    if addr != 0 { cache.lock().unwrap().insert(key, addr); }
    addr
}

/// Range [start, end) of the mmap'd thunk page: any address inside is an
/// auto-stub, anything else in a DLL table is a real implementation.
pub fn thunk_range() -> (usize, usize) {
    let page = page_lock().lock().unwrap();
    if page.base == 0 { return (0, 0); }
    (page.base, page.base + page.next * 32)
}
/// True when `addr` is an auto-stub thunk.
pub fn is_autostub(addr: usize) -> bool {
    let (s, e) = thunk_range();
    s != 0 && addr >= s && addr < e
}

pub fn total_hits() -> u64 {
    state().lock().map(|g| g.hits).unwrap_or(0)
}

pub fn seen_names() -> Vec<String> {
    state().lock().map(|g| g.seen.iter().filter_map(|&i| g.labels.get(i).cloned()).collect()).unwrap_or_default()
}

/// Print `AUTOSTUB_REPORT total_hits=... distinct=... names=...` on stderr when
/// `WINDULATOR_AUTOSTUB_REPORT` is set.  Called from ExitProcess and the runner.
pub fn emit_report_if_enabled() {
    if std::env::var_os("WINDULATOR_AUTOSTUB_REPORT").is_none() { return; }
    let hits = total_hits();
    let names = seen_names();
    eprintln!("[windulator] AUTOSTUB_REPORT total_hits={} distinct={} names={}", hits, names.len(), names.join(","));
}

#[no_mangle]
pub extern "C" fn __windulator_autostub_report() { crate::win32k::dump_windows(); emit_report_if_enabled(); }
