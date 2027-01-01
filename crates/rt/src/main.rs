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
    fn pthread_self() -> usize;
    fn pthread_getattr_np(thread: usize, attr: *mut u8) -> i32;
    fn pthread_attr_getstack(attr: *const u8, stackaddr: *mut *mut u8, stacksize: *mut usize) -> i32;
    fn pthread_attr_destroy(attr: *mut u8) -> i32;
}

const SYS_ARCH_PRCTL: i64 = 158;
const ARCH_SET_GS: i64 = 0x1001;

// ---- M8: host signal -> Win32 hardware exception dispatch -------------------
//
// On base-linux, CPU faults (access violation, divide by zero, illegal
// instruction, int3) arrive as POSIX signals.  We install a SA_SIGINFO handler
// for each, read the guest register state from the Linux ucontext and dispatch
// the corresponding NT exception through windulator_win32::seh (vectored
// handlers first, then the x64 unwind table walk).  A handler that catches the
// exception continues in the guest via restore_context, abandoning the signal
// frame.

#[repr(C)]
struct SigAction {
    handler: usize,
    mask: [u64; 16],
    flags: i32,
    _pad: i32,
    restorer: usize,
}
extern "C" {
    fn sigaction(sig: i32, act: *const SigAction, old: *mut SigAction) -> i32;
}

const SIGILL: i32 = 4;
const SIGTRAP: i32 = 5;
const SIGBUS: i32 = 7;
const SIGFPE: i32 = 8;
const SIGSEGV: i32 = 11;
const SA_SIGINFO: i32 = 4;
const SA_NODEFER: i32 = 0x4000_0000;

extern "C" fn hw_signal_handler(sig: i32, info: *const u8, uctx: *mut u8) {
    unsafe {
        // Linux x86_64 ucontext_t: uc_mcontext at +40; gregset_t:
        // R8=0,R9=1,R10=2,R11=3,R12=4,R13=5,R14=6,R15=7,RDI=8,RSI=9,RBP=10,
        // RBX=11,RDX=12,RAX=13,RCX=14,RSP=15,RIP=16,EFL=17,CSGSFS=18,ERR=19.
        let gregs = uctx.add(40) as *const u64;
        let g = |i: usize| *gregs.add(i);
        let rip = g(16);
        let rsp = g(15);
        // First 10: rip,rsp,rbx,rbp,rsi,rdi,r12,r13,r14,r15
        // Extra 3: rax,rcx,rdx (used by SEH_DEBUG diagnostics).
        let regs: [u64; 13] = [
            rip, rsp, g(11), g(10), g(9), g(8), g(4), g(5), g(6), g(7),
            g(13), g(14), g(12),
        ];
        let si_code = if info.is_null() { 0 } else { *(info.add(8) as *const i32) };
        let si_addr = if info.is_null() { 0 } else { *(info.add(16) as *const u64) };
        let mut params: [u64; 2] = [0, 0];
        let (code, nargs): (u32, u32) = match sig {
            SIGSEGV | SIGBUS => {
                // ExceptionInformation[0]: 0 = read, 1 = write; [1] = address.
                params = [0, si_addr];
                (0xC000_0005, 2)
            }
            SIGFPE => {
                if si_code == 2 /* FPE_INTOVF */ { (0xC000_0095, 0) } else { (0xC000_0094, 0) }
            }
            SIGILL => (0xC000_001D, 0),
            SIGTRAP => (0x8000_0003, 0),
            _ => (0xC000_0005, 2),
        };
        if std::env::var_os("WINDULATOR_SEH_DEBUG").is_some() {
            eprintln!("[windulator] signal {sig} si_code={si_code} addr={si_addr:#x} -> NT {code:#x} rip={rip:#x} rsp={rsp:#x}");
        }
        windulator_win32::seh::crt_seh_raise_hw(code, 0, nargs, params.as_ptr(), regs.as_ptr());
    }
}

fn install_hw_exception_handlers() {
    for sig in [SIGSEGV, SIGFPE, SIGILL, SIGTRAP, SIGBUS] {
        let act = SigAction {
            handler: hw_signal_handler as usize,
            mask: [0; 16],
            flags: SA_SIGINFO | SA_NODEFER,
            _pad: 0,
            restorer: 0,
        };
        unsafe { sigaction(sig, &act, core::ptr::null_mut()); }
    }
}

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
        // Windows 11 TEB is 0x1878 bytes (ReservedForOle at +0x1758), so map
        // a full 0x2000 page for the TEB and put the PEB in the next page.
        let teb = mmap(std::ptr::null_mut(), 0x4000, 3 /* RW */, 0x22 /* PRIVATE|ANON */, -1, 0);
        if teb == !0usize as *mut u8 || teb.is_null() {
            panic!("windulator: failed to map TEB");
        }
        let peb = teb.add(0x2000);
        let teb_addr = teb as u64;
        let peb_addr = peb as u64;
        // TEB: NT_TIB (self at +0x30, stack base/limit), PEB pointer at +0x60,
        // ClientId at +0x40 (UniqueProcess) / +0x48 (UniqueThread).
        *(teb.add(0x08) as *mut u64) = stack_base;
        *(teb.add(0x10) as *mut u64) = stack_limit;
        *(teb.add(0x30) as *mut u64) = teb_addr;
        *(teb.add(0x40) as *mut u64) = windulator_sys::process::id() as u64;
        *(teb.add(0x48) as *mut u64) = windulator_sys::thread_id() as u64;
        *(teb.add(0x60) as *mut u64) = peb_addr;
        // PEB minimal: ImageBaseAddress at +0x10, BeingDebugged (+2) = 0.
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
    let mut k32 = windulator_kernel32::symbol_table();
    for (n, a) in windulator_win32::kernel32_extra_table() { k32.entry(n).or_insert(a); }
    dlls.insert("kernel32.dll".into(), k32.clone());
    // Common Windows aliases.
    dlls.insert("kernelbase.dll".into(), k32.clone());
    dlls.insert("api-ms-win-core-kernel32-legacy-l1-1-0.dll".into(), k32);
    // msvcrt.dll / ucrtbase.dll: the CRT table plus the ntdll SEH/Rtl
    // surface (mingw binaries import __C_specific_handler from msvcrt.dll,
    // modern MSVC ones from vcruntime/ucrtbase).
    let mut crt = windulator_msvcrt::symbol_table();
    for (n, a) in windulator_win32::seh::symbol_table() {
        // The win32 SEH/RTTI implementations are authoritative over the
        // msvcrt placeholders (e.g. __RTDynamicCast).
        if n == "__RTDynamicCast" { crt.insert(n, a); } else { crt.entry(n).or_insert(a); }
    }
    dlls.insert("msvcrt.dll".into(), crt.clone());
    dlls.insert("vcruntime140.dll".into(), crt.clone());
    dlls.insert("vcruntime140_1.dll".into(), crt.clone());
    dlls.insert("vcruntime140_threads.dll".into(), crt.clone());
    dlls.insert("api-ms-win-crt-runtime-l1-1-0.dll".into(), crt.clone());
    // Modern MSVC C runtime aliases (phase 1: same table).
    dlls.insert("ucrtbase.dll".into(), crt);
    for (k, v) in windulator_win32::symbol_tables() {
        let e = dlls.entry(k.clone()).or_insert_with(HashMap::new);
        for (n, a) in v { e.entry(n.clone()).or_insert(*a); }
    }
    // Modern MSVC /MD runtimes split the C++ standard library across several
    // DLLs; all of them are served from the same msvcp140 table (real impls
    // or the generic fallback).
    if let Some(mp) = dlls.get("msvcp140.dll").cloned() {
        for extra in ["msvcp140_1.dll", "msvcp140_2.dll", "msvcp140_atomic_wait.dll", "msvcp140_codecvt_ids.dll"] {
            dlls.insert(extra.into(), mp.clone());
        }
    }
    if let Some(c) = dlls.get("concrt140.dll").cloned() {
        dlls.insert("vcomp140.dll".into(), c);
    }
    dlls
}

/// Map an API-set contract name (`api-ms-win-crt-stdio-l1-1-0.dll`,
/// `api-set-...`) to the host DLL that implements its exports.  On Windows
/// these are virtual contracts resolved through the API set schema; here we
/// use the same grouping (all `api-ms-win-crt-*` contracts are served by the
/// UCRT/msvcrt table, core contracts by kernel32, etc.).
/// Explicit API-set contract prefixes -> implementing DLL.  These are the
/// Windows 10/11 API-set schema groups we serve today; unknown contracts fall
/// back to the contract name itself (and are reported as unresolved).
pub const API_SET_MAP: &[(&str, &str)] = &[
    ("api-ms-win-crt-", "ucrtbase.dll"),
    ("api-set-ms-win-crt-", "ucrtbase.dll"),
    ("api-ms-win-core-", "kernel32.dll"),
    ("api-set-ms-win-core-", "kernel32.dll"),
    ("api-ms-win-security-", "advapi32.dll"),
    ("api-ms-win-service-", "advapi32.dll"),
    ("api-ms-win-shcore-", "shcore.dll"),
    ("api-ms-win-rtcore-", "ntdll.dll"),
    // Win10/11 contract groups used by modern apps.
    ("api-ms-win-core-winrt-", "combase.dll"),
    ("api-ms-win-core-winrt-string-", "combase.dll"),
    ("api-ms-win-core-winrt-l1-1-0", "combase.dll"),
    ("api-ms-win-core-com-", "combase.dll"),
    ("api-ms-win-core-synch-", "kernel32.dll"),
    ("api-ms-win-core-threadpool-", "kernel32.dll"),
    ("api-ms-win-core-io-", "kernel32.dll"),
    ("api-ms-win-core-file-", "kernel32.dll"),
    ("api-ms-win-core-handle-", "kernel32.dll"),
    ("api-ms-win-core-registry-", "advapi32.dll"),
    ("api-ms-win-core-libraryloader-", "kernel32.dll"),
    ("api-ms-win-core-processenvironment-", "kernel32.dll"),
    ("api-ms-win-core-processthreads-", "kernel32.dll"),
    ("api-ms-win-core-sysinfo-", "kernel32.dll"),
    ("api-ms-win-core-timezone-", "kernel32.dll"),
    ("api-ms-win-core-localization-", "kernel32.dll"),
    ("api-ms-win-core-console-", "kernel32.dll"),
    ("api-ms-win-core-debug-", "kernel32.dll"),
    ("api-ms-win-core-errorhandling-", "kernel32.dll"),
    ("api-ms-win-core-interlocked-", "kernel32.dll"),
    ("api-ms-win-core-heap-", "kernel32.dll"),
    ("api-ms-win-core-util-", "kernel32.dll"),
    ("api-ms-win-core-rtlsupport-", "ntdll.dll"),
    ("api-ms-win-core-namedpipe-", "kernel32.dll"),
    ("api-ms-win-core-memory-", "kernel32.dll"),
    ("api-ms-win-core-profile-", "kernel32.dll"),
    ("api-ms-win-core-psapi-", "kernel32.dll"),
    ("api-ms-win-core-realtime-", "kernel32.dll"),
    ("api-ms-win-core-synch-l1-", "kernel32.dll"),
    ("api-ms-win-core-threadpool-l1-", "kernel32.dll"),
    ("api-ms-win-core-file-l1-", "kernel32.dll"),
    ("api-ms-win-core-handle-l1-", "kernel32.dll"),
    ("api-ms-win-core-registry-l1-", "advapi32.dll"),
    ("api-ms-win-core-com-l1-", "combase.dll"),
    ("api-ms-win-core-winrt-string-l1-", "combase.dll"),
    ("api-ms-win-core-winrt-l1-", "combase.dll"),
    ("api-ms-win-core-appmodel-", "kernel32.dll"),
    ("api-ms-win-core-eventing-", "advapi32.dll"),
    ("api-ms-win-devices-", "kernel32.dll"),
    ("api-ms-win-eventing-", "advapi32.dll"),
    ("api-ms-win-security-", "advapi32.dll"),
    ("api-ms-win-service-", "advapi32.dll"),
    ("api-ms-win-networking-", "ws2_32.dll"),
    ("api-ms-win-appmodel-", "kernel32.dll"),
];

fn map_api_set(dll: &str) -> String {
    let lower = dll.to_ascii_lowercase();
    for (prefix, target) in API_SET_MAP {
        if lower.starts_with(prefix) {
            return (*target).into();
        }
    }
    lower
}

/// Resolver callable from the DLL manager (builds the tables fresh, cheap).
fn resolve_import_static(dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> Option<u64> {
    let tables = build_symbol_tables();
    resolve_import(&tables, dll, name, ordinal, by_ordinal)
}

fn resolve_import(
    tables: &HashMap<String, HashMap<String, u64>>,
    dll: &str,
    name: Option<&str>,
    ordinal: u16,
    by_ordinal: bool,
) -> Option<u64> {
    let mapped = map_api_set(dll);
    // P6.2: if the guest ships a real GPU DLL (DXVK d3d11.dll/dxgi.dll,
    // vkd3d-proton d3d12.dll, real d3dcompiler_47.dll), prefer its exports
    // over the built-in software implementation.
    if windulator_win32::dllmgr::prefer_disk_gpu_dll(&mapped) {
        if let Some(a) = windulator_win32::dllmgr::resolve_disk_export(&mapped, name.unwrap_or(""), ordinal, by_ordinal) {
            return Some(a);
        }
    }
    let t = tables.get(&mapped).or_else(|| tables.get(&dll.to_ascii_lowercase()))?;
    if by_ordinal {
        if let Some(a) = t.get(&format!("#{ordinal}")) { return Some(*a); }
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

// ---- missing-import stubs ---------------------------------------------------
//
// While a Win32 surface is still being filled in, calls to unimplemented
// imports should produce a precise diagnostic instead of jumping to address 0.
// Each unresolved import gets a tiny trampoline on an executable page:
//     mov r11d, <index>; mov rax, <dispatch>; jmp rax
// `missing_dispatch` reports the DLL!symbol once and returns 0.

// Missing-import stubs are allocated from any thread that loads a DLL, so the
// index table and bump allocator live behind a mutex.
struct StubTable {
    names: Vec<String>,
    page: *mut u8,
    next: usize,
}
unsafe impl Send for StubTable {}
fn stub_table() -> &'static std::sync::Mutex<StubTable> {
    static T: std::sync::OnceLock<std::sync::Mutex<StubTable>> = std::sync::OnceLock::new();
    T.get_or_init(|| std::sync::Mutex::new(StubTable { names: Vec::new(), page: core::ptr::null_mut(), next: 0 }))
}

extern "win64" fn missing_dispatch(index: u32) -> u64 {
    let name = {
        let t = stub_table().lock().unwrap();
        t.names.get(index as usize).cloned().unwrap_or_else(|| "?".into())
    };
    if std::env::var_os("WINDULATOR_VERBOSE").is_some() {
        eprintln!("[windulator] MISSING import called: {name}");
    }
    0
}

unsafe fn alloc_missing_stub(name: String) -> u64 {
    let mut t = stub_table().lock().unwrap();
    if t.page.is_null() {
        let p = mmap(core::ptr::null_mut(), 0x10000, 7 /* RWX */, 0x22 /* PRIVATE|ANON */, -1, 0);
        if p == !0usize as *mut u8 || p.is_null() { return 0; }
        t.page = p;
    }
    let idx = t.names.len();
    t.names.push(name);
    if t.next >= 2048 { return 0; }
    let code = t.page.add(t.next * 32);
    t.next += 1;
    // mov ecx, imm32  (Win64 first argument)
    *code.add(0) = 0xb9;
    core::ptr::write_unaligned(code.add(1) as *mut u32, idx as u32);
    // mov rax, imm64 (dispatch)
    *code.add(5) = 0x48; *code.add(6) = 0xb8;
    let dispatch = missing_dispatch as usize as u64;
    core::ptr::write_unaligned(code.add(7) as *mut u64, dispatch);
    // jmp rax
    *code.add(15) = 0xff; *code.add(16) = 0xe0;
    code as u64
}

fn dump_exports(filter: Option<&str>) {
    let tables = build_symbol_tables();
    let mut dlls: Vec<&String> = tables.keys().collect();
    dlls.sort();
    for dll in dlls {
        if let Some(f) = filter {
            if !dll.eq_ignore_ascii_case(f) { continue; }
        }
        let mut names: Vec<&String> = tables[dll].keys().collect();
        names.sort();
        for n in names {
            println!("{} {}", dll, n);
        }
    }
}


/// Minimal RTL_USER_PROCESS_PARAMETERS for PEB->ProcessParameters (+0x20).
/// x64 offsets: MaximumLength@0, Length@4, Flags@8, ... ConsoleHandle@0x10,
/// StandardInput@0x20, StandardOutput@0x28, StandardError@0x30,
/// CurrentDirectory.DosPath@0x38 (UNICODE_STRING: 0x38 len/max, 0x40 buffer),
/// DllPath@0x50, ImagePathName@0x60, CommandLine@0x70, Environment@0x80.
fn build_process_parameters(_image_base: u64, args: &[String]) -> u64 {
    unsafe {
        // P6.1: the parameter block must hold ImagePathName + CommandLine as
        // UTF-16.  A fixed 16 KB block overflowed once the command line got
        // long (Roslyn's csc command line is >30k chars = ~61 KB UTF-16),
        // corrupting the heap in the child process.
        let img = args.first().cloned().unwrap_or_else(|| "app.exe".into());
        let cmd = args.iter().map(|a| {
            if a.contains(' ') || a.contains('\t') { format!("\"{a}\"") } else { a.clone() }
        }).collect::<Vec<_>>().join(" ");
        let img_w: Vec<u16> = img.encode_utf16().collect();
        let cmd_w: Vec<u16> = cmd.encode_utf16().collect();
        let head = 0x100usize;
        let body = (img_w.len() + 1 + cmd_w.len() + 1) * 2;
        let total = (head + body + 0xfff) & !0xfff;
        let base = std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(total.max(0x4000), 16).unwrap());
        let p = base as *mut u8;
        let total = total.max(0x4000);
        let used = (head + body) as u32;
        *(p as *mut u32) = total as u32;       // MaximumLength
        *(p.add(4) as *mut u32) = used;        // Length
        *(p.add(0x08) as *mut u32) = 0x1;      // Flags (normalized)
        let mut w = p.add(head) as *mut u16;
        let img_start = w as u64;
        for ch in &img_w { *w = *ch; w = w.add(1); }
        *w = 0; w = w.add(1);
        let cmd_start = w as u64;
        for ch in &cmd_w { *w = *ch; w = w.add(1); }
        *w = 0;
        *(p.add(0x60) as *mut u16) = (img_w.len() * 2) as u16;
        *(p.add(0x62) as *mut u16) = ((img_w.len() + 1) * 2) as u16;
        *(p.add(0x68) as *mut u64) = img_start;
        *(p.add(0x70) as *mut u16) = (cmd_w.len() * 2) as u16;
        *(p.add(0x72) as *mut u16) = ((cmd_w.len() + 1) * 2) as u16;
        *(p.add(0x78) as *mut u64) = cmd_start;
        p as u64
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--dump-exports" {
        dump_exports(args.get(2).map(|s| s.as_str()));
        return;
    }
    if args.len() >= 2 && args[1] == "--export-stats" {
        let tables = build_symbol_tables();
        let mut dlls: Vec<&String> = tables.keys().collect();
        dlls.sort();
        let (mut tr, mut ts, mut tt) = (0usize, 0usize, 0usize);
        for dll in dlls {
            let (mut real, mut stub) = (0usize, 0usize);
            for (_n, a) in &tables[dll] {
                if windulator_win32::autostub::is_autostub(*a as usize) { stub += 1; } else { real += 1; }
            }
            tr += real; ts += stub; tt += real + stub;
            println!("{dll} real={real} stub={stub} total={}", real + stub);
        }
        println!("TOTAL real={tr} stub={ts} total={tt}");
        return;
    }
    if args.len() >= 2 && args[1] == "--api-set-map" {
        // Print the API-set contract -> implementing DLL map used at bind time.
        for (contract, target) in API_SET_MAP {
            println!("{contract} {target}");
        }
        return;
    }
    if args.len() < 2 {
        eprintln!("usage: windulator-rt <app.exe> [args...] | --dump-exports [dll] | --api-set-map");
        windulator_sys::process::exit(2);
    }
    let path = &args[1];
    let file = match windulator_sys::fs::read(path) {
        Ok(f) => f,
        Err(e) => { eprintln!("windulator: cannot read {path}: {e}"); windulator_sys::process::exit(1); }
    };

    let pe = match loader::parse(&file) {
        Ok(pe) => pe,
        Err(e) => { eprintln!("windulator: parse {path}: {e}"); windulator_sys::process::exit(1); }
    };
    let verbose = std::env::var_os("WINDULATOR_VERBOSE").is_some();
    if verbose {
        eprintln!(
            "[windulator] image base={:#x} entry_rva={:#x} size={:#x} sections={} imports={} relocs={}",
            pe.image_base, pe.entry_rva, pe.size_of_image, pe.sections.len(),
            pe.imports.iter().map(|l| l.functions.len()).sum::<usize>(), pe.relocs.len()
        );
    }

    // Register the main image and install the import resolver so real PE DLLs
    // can be loaded on demand by LoadLibrary / the loader.
    windulator_win32::dllmgr::register_main_image(path, pe.image_base, pe.size_of_image as u64, pe.image_base + pe.entry_rva as u64, pe.subsystem != 2);
    // P1: the CRT reads PATH through getenv/_wgetenv_s to locate sibling
    // compiler passes (c1.dll).  Publish the guest exe's directory so the CRT
    // can present it as C:\... in the synthesized Windows PATH.
    if let Some(m) = windulator_win32::dllmgr::find_module_by_base(pe.image_base) {
        if let Some(i) = m.path.rfind(['/', '\\']) { std::env::set_var("WINDULATOR_MAIN_EXEDIR", &m.path[..i]); }
    }
    windulator_win32::dllmgr::set_resolver(resolve_import_static);
    if let Ok(libpath) = std::env::var("WINDULATOR_LIBPATH") {
        for d in libpath.split(':').filter(|s| !s.is_empty()) {
            windulator_win32::dllmgr::add_search_dir(d);
        }
    }

    // Report the main thread's real stack bounds in the TEB (NT_TIB
    // StackBase/StackLimit); CoreCLR uses them for stack-overflow and GC
    // stack scanning bounds.
    let (mut sb, mut sl) = (0u64, 0u64);
    unsafe {
        #[repr(C)] struct Attr([u8; 128]);
        let mut attr = Attr([0u8; 128]);
        if pthread_getattr_np(pthread_self(), attr.0.as_mut_ptr()) == 0 {
            let mut addr: *mut u8 = core::ptr::null_mut();
            let mut size: usize = 0;
            if pthread_attr_getstack(attr.0.as_ptr(), &mut addr, &mut size) == 0 && size > 0 {
                sl = addr as u64;
                sb = addr as u64 + size as u64;
            }
            pthread_attr_destroy(attr.0.as_mut_ptr());
        }
    }
    if sb == 0 {
        let sp: u64;
        unsafe { core::arch::asm!("mov {}, rsp", out(reg) sp); }
        sb = (sp + 0xfff) & !0xfff;
        sl = sb.saturating_sub(0x100000);
    }
    let teb = install_teb(sb, sl);
    windulator_win32::dllmgr::set_peb(teb.peb_addr);
    windulator_win32::tls::install_thread_tls(teb.teb_addr);
    install_hw_exception_handlers();
    let tables = build_symbol_tables();
    let mut unresolved: Vec<String> = Vec::new();
    let mut bound = 0usize;
    let img = match loader::map_image(&file, &pe, |dll, name, ord, by_ord| {
        match resolve_import(&tables, dll, name, ord, by_ord) {
            Some(a) => { bound += 1; Some(a) }
            None => {
                // P1: the guest may ship the real DLL (e.g. link.exe's
                // tbbmalloc.dll); bind its exports instead of a missing stub.
                if let Some(a) = windulator_win32::dllmgr::resolve_disk_export(dll, name.unwrap_or(""), ord, by_ord) {
                    bound += 1;
                    return Some(a);
                }
                let label = format!("{}!{}", dll, name.map(|s| s.to_string()).unwrap_or_else(|| format!("#{ord}")));
                unresolved.push(label.clone());
                let stub = unsafe { alloc_missing_stub(label) };
                if stub != 0 { Some(stub) } else { None }
            }
        }
    }) {
        Ok(img) => img,
        Err(e) => { eprintln!("windulator: map {path}: {e}"); windulator_sys::process::exit(1); }
    };
    if verbose {
        eprintln!("[windulator] mapped base={:#x} entry={:#x} bound_imports={} unresolved={}",
            img.base, img.entry, bound, unresolved.len());
        for u in unresolved.iter().take(40) {
            eprintln!("[windulator] UNRESOLVED import: {u}");
        }
    }

    // Install GS/TEB before entering Windows code. Stack limits: use the
    // current process's stack bounds (best-effort; placeholders are sufficient
    // for phase 0).
    windulator_win32::seh::register_pe_tables(img.base, img.size as u64);
    let tls_slot = windulator_win32::tls::register_image(img.base, img.size as u64);
    if verbose {
        eprintln!("[windulator] TLS directory slot={:?}", tls_slot);
    }

    if verbose {
        eprintln!("[windulator] TEB gs base={:#x} PEB={:#x}", teb.teb_addr, teb.peb_addr);
    }

    // PEB (from the just-installed TEB): ImageBaseAddress at +0x10, Ldr at
    // +0x18 (InMemoryOrderModuleList with the main image).
    unsafe { *(teb.peb_addr as *mut u64).add(0x10 / 8) = img.base; }
    let (ldr_ptr, _list) = windulator_win32::dllmgr::build_peb_ldr();
    unsafe { *(teb.peb_addr as *mut u64).add(0x18 / 8) = ldr_ptr; }
    // PEB->ProcessParameters at +0x20: minimal RTL_USER_PROCESS_PARAMETERS with
    // ImagePathName (0x60) and CommandLine (0x70) UNICODE_STRINGs.
    let pp = build_process_parameters(img.base, &args[1..]);
    unsafe { *(teb.peb_addr as *mut u64).add(0x20 / 8) = pp; }
    // PEB+0x110 = LoaderLock: a zeroed RTL_CRITICAL_SECTION (OwningThread=0,
    // i.e. not held).  Chromium's loader-lock check (msedge_elf.dll RVA
    // 0x29d48c) dereferences peb->LoaderLock->OwningThread and compares it
    // with TEB->ClientId.UniqueThread; a NULL LoaderLock crashed it.
    unsafe {
        let cs = mmap(std::ptr::null_mut(), 0x1000, 3 /* RW */, 0x22 /* PRIVATE|ANON */, -1, 0);
        if cs != !0usize as *mut u8 && !cs.is_null() {
            *(teb.peb_addr as *mut u64).add(0x110 / 8) = cs as u64;
        }
        // PEB OS version fields (Win11-class): OSMajorVersion@0x118,
        // OSMinorVersion@0x11c, OSBuildNumber@0x120 (USHORT), OSCSD@0x122,
        // OSPlatformId@0x124 (VER_PLATFORM_WIN32_NT=2), ImageSubsystem@0x128.
        let peb = teb.peb_addr as *mut u8;
        *(peb.add(0x118) as *mut u32) = 10;
        *(peb.add(0x11c) as *mut u32) = 0;
        *(peb.add(0x120) as *mut u16) = 22631;
        *(peb.add(0x122) as *mut u16) = 0;
        *(peb.add(0x124) as *mut u32) = 2;
        *(peb.add(0x128) as *mut u32) = 2;
    }

    // Initialize the CRT locale tables (localeconv pointers) and argv/env
    // before any guest code (including TLS callbacks) can call into the CRT.
    windulator_msvcrt::init();
    windulator_win32::msvcp::init();
    windulator_kernel32::import_inherited();
    // TLS callbacks run with DLL_PROCESS_ATTACH before the entry point.
    windulator_win32::tls::run_callbacks(1);
    if std::env::var_os("WINDULATOR_TRACE_PID").is_some() {
        let cmd = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
        eprintln!("[windulator] pid={} img={} cmd={}", windulator_sys::process::id(), img.base, cmd);
    }
    // Call the PE entry point once with the Microsoft x64 ABI (as Windows does
    // for an EXE image; CRT startup is part of the image's entry code).
    let entry: extern "win64" fn() -> i32 = unsafe { std::mem::transmute(img.entry) };
    let rc = entry();
    windulator_win32::win32k::dump_windows();
    windulator_win32::autostub::emit_report_if_enabled();
    windulator_win32::tls::run_callbacks(0);
    if verbose { eprintln!("[windulator] entry returned {rc}"); }
    if std::env::var_os("WINDULATOR_AUTOSTUB_REPORT").is_some() {
        let hits = windulator_win32::autostub::total_hits();
        let names = windulator_win32::autostub::seen_names();
        eprintln!("[windulator] AUTOSTUB_REPORT total_hits={} distinct={} names={}", hits, names.len(), names.join(","));
    }
    windulator_sys::process::exit(rc & 0xff);
}
