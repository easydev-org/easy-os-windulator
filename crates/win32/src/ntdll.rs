//! Minimal real `ntdll.dll` surface: NT system services and RTL helpers used
//! by modern Win64 binaries (direct ntdll imports and api-ms-win-rtcore-*).
//!
//! File handles use a small fd-backed table; memory services map to host
//! `mmap`; process/thread query returns real values from the host.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub _pad: u32,
    pub buffer: *mut u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectAttributes {
    pub length: u32,
    pub _pad: u32,
    pub root_directory: *mut c_void,
    pub object_name: *mut UnicodeString,
    pub attributes: u32,
    pub _pad2: u32,
    pub security_descriptor: *mut c_void,
    pub security_quality_of_service: *mut c_void,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct IoStatusBlock {
    pub status: usize,
    pub information: usize,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClientId {
    pub unique_process: usize,
    pub unique_thread: usize,
}

pub const STATUS_SUCCESS: u32 = 0;
pub const STATUS_BUFFER_OVERFLOW: u32 = 0x8000_0005;
pub const STATUS_NO_MORE_FILES: u32 = 0x8000_0012;
pub const STATUS_INFO_LENGTH_MISMATCH: u32 = 0xC000_0004;
pub const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
pub const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
pub const STATUS_NO_MEMORY: u32 = 0xC000_0017;
pub const STATUS_OBJECT_NAME_NOT_FOUND: u32 = 0xC000_0034;
pub const STATUS_OBJECT_PATH_NOT_FOUND: u32 = 0xC000_003A;
pub const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;

// Raw x86_64 Linux syscalls for memory services (avoids redeclaring libc
// runtime symbols like `mmap`, which newer rustc rejects).
unsafe fn raw_syscall6(n: i64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64) -> i64 {
    let ret: i64;
    core::arch::asm!(
        "syscall",
        inlateout("rax") n => ret,
        in("rdi") a1, in("rsi") a2, in("rdx") a3,
        in("r10") a4, in("r8") a5, in("r9") a6,
        lateout("rcx") _, lateout("r11") _,
        options(nostack),
    );
    ret
}
const SYS_MMAP: i64 = 9;
const SYS_MPROTECT: i64 = 10;
const SYS_MUNMAP: i64 = 11;
fn sys_mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8 {
    let r = unsafe { raw_syscall6(SYS_MMAP, addr as u64, len as u64, prot as u64, flags as u64, fd as i64 as u64, off as u64) };
    if r < 0 && r > -4096 { !0usize as *mut u8 } else { r as *mut u8 }
}
fn sys_munmap(addr: *mut u8, len: usize) -> i32 {
    let r = unsafe { raw_syscall6(SYS_MUNMAP, addr as u64, len as u64, 0, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}
fn sys_mprotect(addr: *mut u8, len: usize, prot: i32) -> i32 {
    let r = unsafe { raw_syscall6(SYS_MPROTECT, addr as u64, len as u64, prot as u64, 0, 0, 0) };
    if r < 0 { -1 } else { 0 }
}
fn host_errno() -> i32 { std::io::Error::last_os_error().raw_os_error().unwrap_or(0) }

static NTDLL_FILES: OnceLock<Mutex<HashMap<usize, std::fs::File>>> = OnceLock::new();
fn files() -> &'static Mutex<HashMap<usize, std::fs::File>> {
    NTDLL_FILES.get_or_init(|| Mutex::new(HashMap::new()))
}
static NTDLL_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x1000_0000);

unsafe fn read_unicode(us: *const UnicodeString) -> String {
    if us.is_null() { return String::new(); }
    let u = &*us;
    if u.buffer.is_null() || u.length == 0 { return String::new(); }
    let n = (u.length / 2) as usize;
    String::from_utf16_lossy(core::slice::from_raw_parts(u.buffer, n))
}

fn win_to_host(p: &str) -> String { windulator_msvcrt_win_path(p) }
/// Minimal Windows path normalization (kept local; same rules as msvcrt).
fn windulator_msvcrt_win_path(p: &str) -> String {
    let p = p.replace('\\', "/");
    if let Some(rest) = p.strip_prefix("C:/").or_else(|| p.strip_prefix("c:/")) {
        return rest.to_string();
    }
    if let Some(rest) = p.strip_prefix("//?/") { return rest.replace('\\', "/"); }
    p
}

fn ntstatus_from_errno(e: i32) -> u32 {
    match e {
        2 => STATUS_OBJECT_NAME_NOT_FOUND,
        20 => STATUS_OBJECT_PATH_NOT_FOUND,
        13 | 1 => 0xC000_0022, // STATUS_ACCESS_DENIED
        9 => STATUS_INVALID_HANDLE,
        22 => STATUS_INVALID_PARAMETER,
        12 => STATUS_NO_MEMORY,
        _ => 0xC000_0001, // STATUS_UNSUCCESSFUL
    }
}

/// NtCreateFile / NtOpenFile.
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_create_file(
    file_handle: *mut *mut c_void,
    desired_access: u32,
    object_attributes: *mut ObjectAttributes,
    io_status_block: *mut IoStatusBlock,
    _allocation_size: *mut i64,
    _file_attributes: u32,
    share_access: u32,
    create_disposition: u32,
    create_options: u32,
    _ea_buffer: *mut c_void,
    _ea_length: u32,
) -> u32 {
    let _ = (share_access, create_options);
    if file_handle.is_null() || object_attributes.is_null() { return STATUS_INVALID_PARAMETER; }
    let oa = &*object_attributes;
    let name = read_unicode(oa.object_name);
    let path = win_to_host(&name);
    let mut flags = 0i32;
    let read_access = desired_access & 0x8000_0000 != 0 || desired_access & 0x1 != 0;
    let write_access = desired_access & 0x4000_0000 != 0 || desired_access & 0x2 != 0;
    if read_access && write_access { flags |= 2; } else if write_access { flags |= 1; }
    // FILE_SUPERSEDE=0, FILE_OPEN=1, FILE_CREATE=2, FILE_OPEN_IF=3,
    // FILE_OVERWRITE=4, FILE_OVERWRITE_IF=5.
    let disp = create_disposition & 0xff;
    match disp {
        0 => { flags |= 0o100 | 0o1000; }       // SUPERSEDE: create + truncate
        1 => {}                                  // OPEN: existing only
        2 => { flags |= 0o100 | 0o200; }         // CREATE: create + excl
        3 => { flags |= 0o100; }                 // OPEN_IF
        4 => { flags |= 0o1000; }                // OVERWRITE
        5 => { flags |= 0o100 | 0o1000; }        // OVERWRITE_IF
        _ => {}
    }
    let _ = flags;
    let disp = create_disposition & 0xff;
    let mut o = std::fs::OpenOptions::new();
    o.read(read_access || disp == 1);
    o.write(write_access || disp == 0 || disp == 4 || disp == 5);
    match disp {
        0 => { o.write(true).create(true).truncate(true); }      // SUPERSEDE
        1 => {}                                                    // OPEN
        2 => { o.write(true).create_new(true); }                  // CREATE
        3 => { o.write(true).create(true); }                      // OPEN_IF
        4 => { o.write(true).truncate(true); }                    // OVERWRITE
        5 => { o.write(true).create(true).truncate(true); }       // OVERWRITE_IF
        _ => {}
    }
    let file = match o.open(&path) {
        Ok(f) => f,
        Err(e) => {
            let st = ntstatus_from_errno(e.raw_os_error().unwrap_or(0));
            if !io_status_block.is_null() { (*io_status_block).status = st as usize; (*io_status_block).information = 0; }
            return st;
        }
    };
    let h = NTDLL_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    files().lock().unwrap().insert(h, file);
    *file_handle = h as *mut c_void;
    if !io_status_block.is_null() {
        let created = disp == 0 || disp == 2 || disp == 5;
        (*io_status_block).status = 0;
        (*io_status_block).information = if created { 2 /* FILE_CREATED */ } else { 1 /* FILE_OPENED */ };
    }
    STATUS_SUCCESS
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_open_file(
    fh: *mut *mut c_void, access: u32, oa: *mut ObjectAttributes, iosb: *mut IoStatusBlock,
    share: u32, options: u32,
) -> u32 {
    crt_nt_create_file(fh, access, oa, iosb, core::ptr::null_mut(), 0, share, 1 /* FILE_OPEN */, options,
        core::ptr::null_mut(), 0)
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_read_file(
    handle: *mut c_void, event: *mut c_void, apc_routine: *mut c_void, apc_context: *mut c_void,
    io_status_block: *mut IoStatusBlock, buffer: *mut c_void, length: u32,
    byte_offset: *mut i64, key: *mut u32,
) -> u32 {
    let _ = (event, apc_routine, apc_context, key);
    if (0x100..=0x102).contains(&(handle as usize)) {
        use std::io::Read;
        let fd = handle as usize - 0x100;
        let dst = core::slice::from_raw_parts_mut(buffer as *mut u8, length as usize);
        let r = if fd == 0 { std::io::stdin().read(dst) } else { Ok(0) };
        match r {
            Ok(n) => { if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = n; } STATUS_SUCCESS }
            Err(_) => STATUS_INVALID_HANDLE,
        }
    } else if !files().lock().unwrap().contains_key(&(handle as usize)) {
        // Handle created by kernel32 (CreateFileW): delegate through the
        // kernel32 C bridge so NtReadFile works on normal Win32 handles.
        extern "C" { fn __windulator_nt_read(h: *mut c_void, buf: *mut c_void, n: u32, out: *mut u32, off: i64) -> i32; }
        let mut got = 0u32;
        let off = if byte_offset.is_null() { -1 } else { *byte_offset };
        let ok = unsafe { __windulator_nt_read(handle, buffer, length, &mut got as *mut u32, off) };
        if ok == 0 { return ntstatus_from_errno(host_errno()); }
        if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = got as usize; }
        if got == 0 && !byte_offset.is_null() { return 0x8000_0003; }
        STATUS_SUCCESS
    } else {
    let mut g = files().lock().unwrap();
    let Some(f) = g.get_mut(&(handle as usize)) else { return STATUS_INVALID_HANDLE; };
    use std::io::{Read, Seek, SeekFrom};
    if !byte_offset.is_null() && *byte_offset >= 0 {
        if f.seek(SeekFrom::Start(*byte_offset as u64)).is_err() {
            return ntstatus_from_errno(host_errno());
        }
    }
    let dst = core::slice::from_raw_parts_mut(buffer as *mut u8, length as usize);
    match f.read(dst) {
        Ok(r) => {
            if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = r; }
            if r == 0 && !byte_offset.is_null() { return 0x8000_0003 /* STATUS_END_OF_FILE */; }
            STATUS_SUCCESS
        }
        Err(e) => {
            let st = ntstatus_from_errno(e.raw_os_error().unwrap_or(0));
            if !io_status_block.is_null() { (*io_status_block).status = st as usize; (*io_status_block).information = 0; }
            st
        }
    }
    }
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_write_file(
    handle: *mut c_void, event: *mut c_void, apc_routine: *mut c_void, apc_context: *mut c_void,
    io_status_block: *mut IoStatusBlock, buffer: *const c_void, length: u32,
    byte_offset: *mut i64, key: *mut u32,
) -> u32 {
    let _ = (event, apc_routine, apc_context, key);
    if (0x100..=0x102).contains(&(handle as usize)) {
        use std::io::Write;
        let fd = handle as usize - 0x100;
        let src = core::slice::from_raw_parts(buffer as *const u8, length as usize);
        let r = if fd == 2 { std::io::stderr().write(src) } else { std::io::stdout().write(src) };
        match r {
            Ok(n) => { if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = n; } STATUS_SUCCESS }
            Err(_) => STATUS_INVALID_HANDLE,
        }
    } else if !files().lock().unwrap().contains_key(&(handle as usize)) {
        extern "C" { fn __windulator_nt_write(h: *mut c_void, buf: *const c_void, n: u32, out: *mut u32, off: i64) -> i32; }
        let mut got = 0u32;
        let off = if byte_offset.is_null() { -1 } else { *byte_offset };
        let ok = unsafe { __windulator_nt_write(handle, buffer, length, &mut got as *mut u32, off) };
        if ok == 0 { return ntstatus_from_errno(host_errno()); }
        if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = got as usize; }
        STATUS_SUCCESS
    } else {
    let mut g = files().lock().unwrap();
    let Some(f) = g.get_mut(&(handle as usize)) else { return STATUS_INVALID_HANDLE; };
    use std::io::{Seek, SeekFrom, Write};
    if !byte_offset.is_null() && *byte_offset >= 0 {
        if f.seek(SeekFrom::Start(*byte_offset as u64)).is_err() {
            return ntstatus_from_errno(host_errno());
        }
    }
    let src = core::slice::from_raw_parts(buffer as *const u8, length as usize);
    match f.write(src) {
        Ok(r) => {
            if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = r; }
            STATUS_SUCCESS
        }
        Err(e) => {
            let st = ntstatus_from_errno(e.raw_os_error().unwrap_or(0));
            if !io_status_block.is_null() { (*io_status_block).status = st as usize; (*io_status_block).information = 0; }
            st
        }
    }
    }
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_close(handle: *mut c_void) -> u32 {
    files().lock().unwrap().remove(&(handle as usize));
    STATUS_SUCCESS
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_information_file(
    handle: *mut c_void, iosb: *mut IoStatusBlock, info: *mut c_void, length: u32, class: u32,
) -> u32 {
    let mut g = files().lock().unwrap();
    let Some(f) = g.get_mut(&(handle as usize)) else { return STATUS_INVALID_HANDLE; };
    use std::io::{Seek, SeekFrom};
    let cur = f.stream_position().unwrap_or(0) as i64;
    let end = f.seek(SeekFrom::End(0)).unwrap_or(0) as i64;
    let _ = f.seek(SeekFrom::Start(cur as u64));
    if class == 5 /* FileStandardInformation */ {
        if length < 24 { return STATUS_INFO_LENGTH_MISMATCH; }
        let p = info as *mut u8;
        *(p as *mut i64) = end;
        *(p.add(8) as *mut i64) = end;
        *(p.add(16) as *mut u32) = 1;
        *(p.add(20) as *mut u8) = 0;
        if !iosb.is_null() { (*iosb).status = 0; (*iosb).information = 24; }
        return STATUS_SUCCESS;
    }
    if class == 14 /* FilePositionInformation */ {
        if length < 8 { return STATUS_INFO_LENGTH_MISMATCH; }
        *(info as *mut i64) = cur;
        if !iosb.is_null() { (*iosb).status = 0; (*iosb).information = 8; }
        return STATUS_SUCCESS;
    }
    STATUS_NOT_IMPLEMENTED
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_set_information_file(
    handle: *mut c_void, iosb: *mut IoStatusBlock, info: *mut c_void, length: u32, class: u32,
) -> u32 {
    let mut g = files().lock().unwrap();
    let Some(f) = g.get_mut(&(handle as usize)) else { return STATUS_INVALID_HANDLE; };
    if class == 14 && length >= 8 {
        use std::io::{Seek, SeekFrom};
        let _ = f.seek(SeekFrom::Start(*(info as *const i64) as u64));
        if !iosb.is_null() { (*iosb).status = 0; (*iosb).information = 0; }
        return STATUS_SUCCESS;
    }
    STATUS_NOT_IMPLEMENTED
}

// ---- shared NT virtual-memory state machine ------------------------------
//
// Single implementation of the NT/Win32 virtual-memory model used by both the
// ntdll Nt*VirtualMemory entry points and the kernel32 Virtual* wrappers.
// kernel32 stays a thin argument/error-code layer over these functions.
//
// The host mapping strategy preserves the behaviour CoreCLR's GC relies on:
//  - reservations are 64KB aligned; large (>1GB) reservations stay lazy
//    (recorded only, pages mapped on demand at commit);
//  - commit at a fixed address maps only missing holes and never replaces
//    existing pages (existing data is preserved);
//  - commit honours execute protection;
//  - decommit discards the backing pages (re-commit yields zeroes) while
//    keeping the reservation.
use core::sync::atomic::{AtomicUsize, Ordering as AOrd};

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_DECOMMIT: u32 = 0x4000;
const MEM_RELEASE: u32 = 0x8000;
const MEM_RESET: u32 = 0x80000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VmState { Reserved, Committed }

#[derive(Clone, Copy)]
struct VmRange {
    base: usize,      // page aligned
    end: usize,
    alloc_base: usize, // reservation base (== base for untracked fixed commits)
    state: VmState,
    protect: u32,
}

static VM_TABLE: OnceLock<Mutex<Vec<VmRange>>> = OnceLock::new();
fn vm_table() -> &'static Mutex<Vec<VmRange>> { VM_TABLE.get_or_init(|| Mutex::new(Vec::new())) }
static NEXT_HUGE: AtomicUsize = AtomicUsize::new(0x1000_0000_0000);

fn raw_mmap(addr: usize, len: usize, prot: i32, flags: i32) -> *mut u8 {
    sys_mmap(addr as *mut u8, len, prot, flags, -1, 0)
}
fn raw_mprotect(addr: usize, len: usize, prot: i32) -> i32 { sys_mprotect(addr as *mut u8, len, prot) }
fn raw_munmap(addr: usize, len: usize) -> i32 { sys_munmap(addr as *mut u8, len) }
fn raw_madvise(addr: usize, len: usize, adv: i32) -> i64 {
    unsafe { raw_syscall6(28, addr as u64, len as u64, adv as u64, 0, 0, 0) }
}
fn align_down(v: usize, a: usize) -> usize { v & !(a - 1) }
fn align_up(v: usize, a: usize) -> usize { (v + a - 1) & !(a - 1) }
fn win_prot_to_host(prot: u32) -> i32 {
    match prot & 0xff {
        0x01 => 0, 0x02 => 1, 0x04 | 0x08 => 3,
        0x10 | 0x20 => 5, 0x40 | 0x80 => 7,
        _ => 3,
    }
}
/// Execute pages need host W as well for some codepaths (matches historical
/// host behaviour); read-only/execute protection still faults on write only
/// when PAGE_READONLY (0x02) is requested.
fn host_prot_for_write(prot: u32) -> i32 { win_prot_to_host(prot) }

fn mmap_aligned_zero(sz: usize, prot: i32, map_prot: i32) -> *mut u8 {
    let total = sz + 0x10000;
    let raw = unsafe { sys_mmap(core::ptr::null_mut(), total, map_prot, 0x22, -1, 0) };
    if raw == !0usize as *mut u8 || raw.is_null() { return core::ptr::null_mut(); }
    let base = (raw as usize + 0xffff) & !0xffffusize;
    let head = base - raw as usize;
    let tail = total - head - sz;
    if head > 0 { raw_munmap(raw as usize, head); }
    if tail > 0 { raw_munmap(base + sz, tail); }
    if prot != 3 { raw_mprotect(base, sz, prot); }
    base as *mut u8
}

/// Rebuild/merge the range table after changing [base,end): remove/trim
/// overlapping pieces then insert `piece` if Some.
fn vm_replace(base: usize, end: usize, piece: Option<VmRange>) {
    let mut g = vm_table().lock().unwrap();
    let mut out: Vec<VmRange> = Vec::with_capacity(g.len() + 4);
    for r in g.drain(..) {
        if r.end <= base || r.base >= end { out.push(r); continue; }
        if r.base < base { out.push(VmRange { end: base, ..r }); }
        if r.end > end { out.push(VmRange { base: end, ..r }); }
    }
    if let Some(p) = piece { out.push(p); }
    // keep sorted by base for predictable lookups
    out.sort_by_key(|r| r.base);
    *g = out;
}

/// Record committed pages without disturbing existing entries (used for
/// fixed-address commits outside tracked reservations).
fn vm_mark_committed(base: usize, end: usize, protect: u32) {
    let mut g = vm_table().lock().unwrap();
    // avoid duplicate exact entries
    g.retain(|r| !(r.base >= base && r.end <= end && r.state == VmState::Committed));
    g.push(VmRange { base, end, alloc_base: base, state: VmState::Committed, protect });
    g.sort_by_key(|r| r.base);
}

/// Core Windows VirtualAlloc / NtAllocateVirtualMemory semantics.
/// Returns (base, size) or NTSTATUS.
pub fn nt_allocate(addr_in: usize, size_in: usize, alloc_type: u32, protect: u32) -> Result<(usize, usize), u32> {
    if std::env::var_os("WINDULATOR_VMLOG2").is_some() { eprintln!("[vma] addr={:#x} size={:#x} type={:#x} prot={:#x}", addr_in, size_in, alloc_type, protect); }
    if size_in == 0 { return Err(STATUS_INVALID_PARAMETER); }
    let sz = align_up(size_in, 0x1000);
    if alloc_type & MEM_RESET != 0 && addr_in != 0 {
        // MEM_RESET: pages stay committed and mapped; data is no longer of
        // interest but must NOT be unmapped/zeroed synchronously (a GC may
        // still be reading them).
        let base = align_down(addr_in, 0x1000);
        let end = align_up(addr_in + sz, 0x1000);
        let mut g = vm_table().lock().unwrap();
        for r in g.iter_mut() {
            if r.base >= base && r.end <= end && r.state == VmState::Committed {
                r.protect = protect;
            }
        }
        return Ok((base, end - base));
    }
    let want_reserve = alloc_type & MEM_RESERVE != 0;
    let want_commit = alloc_type & MEM_COMMIT != 0;
    let want_release = alloc_type & MEM_RELEASE != 0;
    let host_prot = win_prot_to_host(protect);
    if want_release {
        if addr_in == 0 { return Err(STATUS_INVALID_PARAMETER); }
        return nt_free(addr_in, 0, MEM_RELEASE).map(|_| (addr_in, 0));
    }
    if want_reserve {
        const HUGE_RESERVE: usize = 0x4000_0000; // 1GB
        // Windows rounds the allocation size to page granularity; the
        // reservation *base* is what must be 64KB aligned.
        let len = align_up(size_in, 0x1000);
        let base = if len > HUGE_RESERVE && addr_in == 0 {
            align_up(NEXT_HUGE.fetch_add(len, AOrd::SeqCst), 0x10000)
        } else if addr_in != 0 {
            let aligned = align_down(addr_in, 0x10000);
            let p = unsafe { sys_mmap(aligned as *mut u8, len, 3, 0x22 | 0x4000 | 0x100000, -1, 0) };
            if p == !0usize as *mut u8 { return Err(0xC000_0018); }
            if p as usize != aligned { return Err(0xC000_0018); }
            aligned
        } else {
            let p = mmap_aligned_zero(len, if want_commit { host_prot } else { 3 }, 0x22 | 0x4000);
            if p.is_null() { return Err(STATUS_NO_MEMORY); }
            p as usize
        };
        // For small reservations mapped above we already have backing pages
        // (host RW when reserve-only, host_prot when reserve+commit); for huge
        // lazy reservations nothing is mapped yet.
        let lazy_huge = len > HUGE_RESERVE && base >= 0x1000_0000_0000 && addr_in == 0;
        vm_replace(base, base + len, Some(VmRange {
            base, end: base + len, alloc_base: base,
            state: if want_commit && !lazy_huge { VmState::Committed } else { VmState::Reserved },
            protect: if want_commit { protect } else { protect },
        }));
        if want_commit && !lazy_huge {
            let _ = raw_mprotect(base, len, host_prot);
        }
        return Ok((base, len));
    }
    if want_commit {
        if addr_in == 0 {
            let p = mmap_aligned_zero(sz, host_prot, 0x22);
            if p.is_null() { return Err(STATUS_NO_MEMORY); }
            let base = p as usize;
            vm_replace(base, base + sz, Some(VmRange { base, end: base + sz, alloc_base: base, state: VmState::Committed, protect }));
            return Ok((base, sz));
        }
        let req = addr_in;
        let in_res = {
            let g = vm_table().lock().unwrap();
            g.iter().any(|r| req >= r.base && req + sz <= r.end && r.alloc_base != req)
                || g.iter().any(|r| r.alloc_base <= req && req + sz <= r.end && r.alloc_base != 0 && r.state == VmState::Reserved)
        };
        let _ = in_res;
        // Map only holes page by page (never replace committed pages);
        // this matches the historical implementation and preserves GC heaps.
        let hostp = if (protect & 0xff) >= 0x10 { 7 } else { host_prot };
        let mut a = align_down(req, 0x1000);
        let end = align_up(req + sz, 0x1000);
        while a < end {
            let mp = unsafe { sys_mmap(a as *mut u8, 0x1000, hostp, 0x22 | 0x4000 | 0x100000, -1, 0) };
            if mp == !0usize as *mut u8 {
                let _ = raw_mprotect(a, 0x1000, hostp);
            }
            a += 0x1000;
        }
        if hostp != 3 { let _ = raw_mprotect(align_down(req, 0x1000), end - align_down(req, 0x1000), hostp); }
        // Mark the committed subrange in the table, splitting a covering
        // reservation if present so VirtualQuery reports MEM_COMMIT.
        let alloc_base = {
            let g = vm_table().lock().unwrap();
            g.iter().find(|r| req >= r.base && req < r.end).map(|r| r.alloc_base).unwrap_or(align_down(req, 0x1000))
        };
        let cbase = align_down(req, 0x1000);
        vm_replace(cbase, end, Some(VmRange { base: cbase, end, alloc_base, state: VmState::Committed, protect }));
        // For a reservation tracked as Reserved that was split, the split
        // helper above trimmed the original entry; merge adjacent same-state
        // entries later if needed (query handles multiple pieces).
        return Ok((align_down(req, 0x1000), sz));
    }
    Ok((align_down(addr_in, 0x1000), sz))
}


/// Core Windows VirtualFree / NtFreeVirtualMemory semantics.
pub fn nt_free(addr_in: usize, size_in: usize, free_type: u32) -> Result<usize, u32> {
    if addr_in == 0 { return Err(STATUS_INVALID_PARAMETER); }
    if free_type & MEM_RELEASE != 0 {
        return release_region(addr_in, size_in);
    }
    if free_type & MEM_DECOMMIT != 0 {
        let l = if size_in > 0 { align_up(size_in, 0x1000) } else { 0x1000 };
        let req = align_down(addr_in, 0x1000);
        let end = align_up(req + l, 0x1000);
        let _ = raw_madvise(req, end - req, 4);
        let _ = raw_mprotect(req, end - req, 0);
        let mut g = vm_table().lock().unwrap();
        let mut out = Vec::with_capacity(g.len() + 2);
        for r in g.drain(..) {
            if r.end <= req || r.base >= end { out.push(r); continue; }
            if r.base < req { out.push(VmRange { end: req, ..r }); }
            let a = r.base.max(req); let b = r.end.min(end);
            if a < b { out.push(VmRange { base: a, end: b, alloc_base: r.alloc_base, state: VmState::Reserved, protect: protect_none() }); }
            if r.end > end { out.push(VmRange { base: end, ..r }); }
        }
        out.sort_by_key(|r| r.base);
        *g = out;
        return Ok(0);
    }
    Ok(0)
}
fn protect_none() -> u32 { 0x01 }

fn release_region(addr_in: usize, size_in: usize) -> Result<usize, u32> {
    let g = vm_table().lock().unwrap();
    let found = g.iter().find(|r| r.base == addr_in || r.alloc_base == addr_in).copied();
    drop(g);
    if let Some(r) = found {
        let ab = r.alloc_base;
        let mut g = vm_table().lock().unwrap();
        // remove all entries belonging to this allocation and find extent
        let mut lo = usize::MAX; let mut hi = 0usize;
        g.retain(|x| {
            if x.alloc_base == ab {
                lo = lo.min(x.base); hi = hi.max(x.end); false
            } else { true }
        });
        drop(g);
        if lo < hi { let _ = raw_munmap(lo, hi - lo); }
        return Ok(0);
    }
    let l = if size_in > 0 { align_up(size_in, 0x1000) } else { 0x1000 };
    let _ = raw_munmap(align_down(addr_in, 0x1000), l);
    Ok(0)
}

/// Core Windows VirtualProtect / NtProtectVirtualMemory semantics.
pub fn nt_protect(addr_in: usize, size_in: usize, new_protect: u32, old_out: *mut u32) -> Result<(), u32> {
    if size_in == 0 { return Err(STATUS_INVALID_PARAMETER); }
    let base = align_down(addr_in, 0x1000);
    let end = align_up(addr_in + size_in, 0x1000);
    if base == 0 { return Err(STATUS_INVALID_PARAMETER); }
    let mut g = vm_table().lock().unwrap();
    let mut old = 0u32;
    let mut found = false;
    for r in g.iter_mut() {
        if r.end <= base || r.base >= end { continue; }
        old = r.protect;
        found = true;
        r.protect = new_protect;
    }
    let committed = g.iter().any(|r| r.base < end && r.end > base && r.state == VmState::Committed);
    // apply host protection even when not tracked (loader/image pages use
    // VirtualProtect too), but only for the requested range
    let hp = win_prot_to_host(new_protect);
    drop(g);
    let _ = raw_mprotect(base, end - base, hp);
    if !old_out.is_null() { if found { unsafe { *old_out = old; } } else { unsafe { *old_out = 0x04; } } }
    Ok(())
}

/// Core Windows VirtualQuery / NtQueryVirtualMemory (MemoryBasicInformation = 0).
pub fn nt_query(addr_in: usize) -> MemoryBasicInformation {
    let addr = align_down(addr_in, 0x1000);
    let g = vm_table().lock().unwrap();
    if let Some(r) = g.iter().find(|r| addr >= r.base && addr < r.end) {
        return MemoryBasicInformation {
            base_address: addr,
            allocation_base: r.alloc_base,
            allocation_protect: 0x04,
            _pad: 0,
            region_size: r.end - addr,
            state: if r.state == VmState::Committed { MEM_COMMIT } else { MEM_RESERVE },
            protect: r.protect,
            kind: 0x20000,
            _pad2: 0,
        };
    }
    drop(g);
    // Untracked address: consult the host process map so stack/image/heap
    // pages report MEM_COMMIT (and genuinely unmapped ranges report MEM_FREE).
    if let Some((b, e, prot)) = host_map_for(addr) {
        return MemoryBasicInformation {
            base_address: addr,
            allocation_base: b,
            allocation_protect: 0x04,
            _pad: 0,
            region_size: e - addr,
            state: MEM_COMMIT,
            protect: prot,
            kind: 0x20000,
            _pad2: 0,
        };
    }
    MemoryBasicInformation {
        base_address: addr, allocation_base: 0, allocation_protect: 0, _pad: 0,
        region_size: 0x10000, state: 0x10000, protect: 0x01, kind: 0, _pad2: 0,
    }
}

/// Look up `addr` in /proc/self/maps and return (start, end, win_protect).
fn host_map_for(addr: usize) -> Option<(usize, usize, u32)> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let mut it = line.split_whitespace();
        let range = it.next()?;
        let perms = it.next()?;
        let (a, b) = range.split_once('-')?;
        let a = usize::from_str_radix(a, 16).ok()?;
        let b = usize::from_str_radix(b, 16).ok()?;
        if addr >= a && addr < b {
            let p = if perms.starts_with("---") { 0x01 }
                else if perms.starts_with("rwx") { 0x40 }
                else if perms.starts_with("r-x") { 0x20 }
                else if perms.starts_with("rw-") { 0x04 }
                else if perms.starts_with("r--") { 0x02 }
                else { 0x04 };
            return Some((a, b, p));
        }
    }
    None
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryBasicInformation {
    pub base_address: usize,
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub _pad: u32,
    pub region_size: usize,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
    pub _pad2: u32,
}

pub fn vm_protect(addr: usize, size: usize, newprot: u32) -> Result<u32, u32> {
    let mut old = 0u32;
    nt_protect(addr, size, newprot, &mut old as *mut u32)?;
    Ok(old)
}
pub fn vm_alloc(addr: usize, size: usize, alloc_type: u32, protect: u32) -> Result<(usize, usize), u32> {
    nt_allocate(addr, size, alloc_type, protect)
}
pub fn vm_free(addr: usize, size: usize, free_type: u32) -> Result<(), u32> {
    nt_free(addr, size, free_type).map(|_| ())
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_allocate_virtual_memory(
    _process: *mut c_void, base: *mut *mut c_void, _zero_bits: usize, size: *mut usize,
    alloc_type: u32, protect: u32,
) -> u32 {
    if base.is_null() || size.is_null() { return STATUS_INVALID_PARAMETER; }
    if std::env::var_os("WINDULATOR_TRACE_API").is_some() { eprintln!("[ntA] base={:#x} size={:#x} type={:#x} prot={:#x}", *base as u64, *size, alloc_type, protect); }
    match nt_allocate(*base as usize, *size, alloc_type, protect) {
        Ok((b, l)) => { *base = b as *mut c_void; *size = l; STATUS_SUCCESS }
        Err(st) => st,
    }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_free_virtual_memory(
    _process: *mut c_void, base: *mut *mut c_void, size: *mut usize, free_type: u32,
) -> u32 {
    if base.is_null() { return STATUS_INVALID_PARAMETER; }
    let sz = if size.is_null() { 0 } else { *size };
    match nt_free(*base as usize, sz, free_type) {
        Ok(_) => STATUS_SUCCESS,
        Err(st) => st,
    }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_protect_virtual_memory(
    _process: *mut c_void, base: *mut *mut c_void, size: *mut usize, new_protect: u32,
    old_protect: *mut u32,
) -> u32 {
    if base.is_null() || size.is_null() { return STATUS_INVALID_PARAMETER; }
    match nt_protect(*base as usize, *size, new_protect, old_protect) {
        Ok(_) => STATUS_SUCCESS,
        Err(st) => st,
    }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_virtual_memory(
    _process: *mut c_void, base: *mut c_void, class: u32, info: *mut c_void, length: usize, ret_len: *mut usize,
) -> u32 {
    let n = core::mem::size_of::<MemoryBasicInformation>();
    if class != 0 || info.is_null() || length < n {
        if !ret_len.is_null() { *ret_len = n; }
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    let mbi = nt_query(base as usize);
    *(info as *mut MemoryBasicInformation) = mbi;
    if !ret_len.is_null() { *ret_len = n; }
    STATUS_SUCCESS
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_information_process(
    process: *mut c_void, class: u32, info: *mut c_void, length: u32, ret_len: *mut u32,
) -> u32 {
    let _ = process;
    let p = info as *mut u8;
    let need = match class {
        0 => 48, // ProcessBasicInformation
        7 => 8,  // ProcessDebugPort
        30 => 8, // ProcessDebugObjectHandle
        31 => 4, // ProcessDebugFlags
        26 => 4, // ProcessWow64Information
        _ => return STATUS_NOT_IMPLEMENTED,
    };
    if length < need { if !ret_len.is_null() { *ret_len = need; } return STATUS_INFO_LENGTH_MISMATCH; }
    for i in 0..need as usize { *p.add(i) = 0; }
    match class {
        0 => {
            *(p.add(8) as *mut u64) = 0x7ff6_0000_0000; // PebBaseAddress placeholder
            *(p.add(16) as *mut u64) = 0xffff_ffff_ffff_ffff;
            *(p.add(24) as *mut u64) = 0xffff_ffff_ffff_ffff;
            *(p.add(32) as *mut u64) = std::process::id() as u64;
            *(p.add(40) as *mut u64) = 1;
        }
        7 => { *(p as *mut u64) = 0; }
        30 => { *(p as *mut u64) = 0; }
        31 => { *(p as *mut u32) = 1; } // NoDebugInherit
        _ => {}
    }
    if !ret_len.is_null() { *ret_len = need; }
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_information_thread(
    thread: *mut c_void, class: u32, info: *mut c_void, length: u32, ret_len: *mut u32,
) -> u32 {
    let _ = thread;
    if class == 0 /* ThreadBasicInformation */ {
        if length < 48 { return STATUS_INFO_LENGTH_MISMATCH; }
        let p = info as *mut u8;
        for i in 0..48 { *p.add(i) = 0; }
        *(p as *mut u64) = 0xffff_ffff_ffff_ffff;
        *(p.add(8) as *mut u64) = 0;
        *(p.add(16) as *mut u64) = 0;
        *(p.add(24) as *mut u64) = 0;
        *(p.add(32) as *mut u32) = 0;
        *(p.add(40) as *mut u64) = 0;
        if !ret_len.is_null() { *ret_len = 48; }
        return STATUS_SUCCESS;
    }
    STATUS_NOT_IMPLEMENTED
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_system_time(out: *mut i64) -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    if out.is_null() { return STATUS_INVALID_PARAMETER; }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    // FILETIME epoch 1601: offset 11644473600 seconds.
    *out = (now.as_secs() as i64 + 11_644_473_600) * 10_000_000 + now.subsec_nanos() as i64 / 100;
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_performance_counter(counter: *mut i64, freq: *mut i64) -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let us = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros() as i64).unwrap_or(0);
    if !counter.is_null() { *counter = us * 10; }
    if !freq.is_null() { *freq = 10_000_000; }
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_delay_execution(alertable: u8, interval: *const i64) -> u32 {
    let _ = alertable;
    let ms = if interval.is_null() { 0 } else { (*interval / 10_000).max(0) as u64 };
    std::thread::sleep(std::time::Duration::from_millis(ms.min(60_000)));
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_yield_execution() -> u32 {
    std::thread::yield_now();
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_terminate_process(process: *mut c_void, code: u32) -> u32 {
    let _ = process;
    std::process::exit((code & 0xff) as i32);
}

// ---- RTL helpers -----------------------------------------------------------

#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_init_unicode_string(dst: *mut UnicodeString, src: *const u16) {
    if dst.is_null() { return; }
    let mut n = 0usize;
    if !src.is_null() {
        while *src.add(n) != 0 && n < 32767 { n += 1; }
    }
    (*dst).buffer = src as *mut u16;
    (*dst).length = (n * 2) as u16;
    (*dst).maximum_length = ((n + 1) * 2) as u16;
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_init_ansi_string(dst: *mut UnicodeString, src: *const u8) {
    if dst.is_null() { return; }
    let mut n = 0usize;
    if !src.is_null() {
        while *src.add(n) != 0 && n < 32767 { n += 1; }
    }
    (*dst).buffer = src as *mut u16;
    (*dst).length = n as u16;
    (*dst).maximum_length = (n + 1) as u16;
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_ansi_string_to_unicode_string(
    dst: *mut UnicodeString, src: *const UnicodeString, _allocate: u8,
) -> u32 {
    if dst.is_null() || src.is_null() { return STATUS_INVALID_PARAMETER; }
    let len = (*src).length as usize;
    let bytes = core::slice::from_raw_parts((*src).buffer as *const u8, len);
    let s = String::from_utf8_lossy(bytes);
    let w: Vec<u16> = s.encode_utf16().collect();
    let alloc = std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align((w.len() + 1) * 2, 2).unwrap()) as *mut u16;
    for (i, ch) in w.iter().enumerate() { *alloc.add(i) = *ch; }
    *alloc.add(w.len()) = 0;
    (*dst).buffer = alloc;
    (*dst).length = (w.len() * 2) as u16;
    (*dst).maximum_length = ((w.len() + 1) * 2) as u16;
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_unicode_string_to_ansi_string(
    dst: *mut UnicodeString, src: *const UnicodeString, _allocate: u8,
) -> u32 {
    if dst.is_null() || src.is_null() { return STATUS_INVALID_PARAMETER; }
    let n = ((*src).length / 2) as usize;
    let w = core::slice::from_raw_parts((*src).buffer, n);
    let s = String::from_utf16_lossy(w);
    let b = s.as_bytes();
    let alloc = std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(b.len() + 1, 1).unwrap());
    core::ptr::copy_nonoverlapping(b.as_ptr(), alloc, b.len());
    *alloc.add(b.len()) = 0;
    (*dst).buffer = alloc as *mut u16;
    (*dst).length = b.len() as u16;
    (*dst).maximum_length = (b.len() + 1) as u16;
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_free_unicode_string(s: *mut UnicodeString) {
    if s.is_null() { return; }
    if !(*s).buffer.is_null() && (*s).maximum_length > 0 {
        let size = (*s).maximum_length as usize;
        std::alloc::dealloc((*s).buffer as *mut u8, std::alloc::Layout::from_size_align(size, 2).unwrap());
    }
    (*s).buffer = core::ptr::null_mut();
    (*s).length = 0;
    (*s).maximum_length = 0;
}
#[no_mangle]
/// NTSTATUS -> Win32 error code for kernel32 thin wrappers.
// ---- M16: ntdll thin thread/event/wait entry points ---------------------
// The host scheduler lives in kernel32; ntdll exposes the NT-shaped entry
// points (arguments, NTSTATUS, CONTEXT layout) as thin adapters.
extern "C" {
    fn __windulator_m16_suspend(h: *mut c_void) -> u32;
    fn __windulator_m16_resume(h: *mut c_void) -> u32;
    fn __windulator_m16_wait(h: *mut c_void, ms: u32) -> u32;
    fn __windulator_m16_wait_multiple(count: u32, handles: *const *mut c_void, wait_all: i32, ms: u32) -> u32;
    fn __windulator_m16_create_event(manual: i32, initial: i32) -> *mut c_void;
    fn __windulator_m16_set_event(h: *mut c_void) -> i32;
    fn __windulator_m16_reset_event(h: *mut c_void) -> i32;
    fn __windulator_m16_close(h: *mut c_void) -> i32;
    fn __windulator_m16_get_context(h: *mut c_void, ctx: *mut c_void) -> i32;
    fn __windulator_m16_set_context(h: *mut c_void, ctx: *const c_void) -> i32;
}
const STATUS_SUCCESS_NT: u32 = 0;
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_suspend_thread(h: *mut c_void, prev: *mut u32) -> u32 {
    let r = __windulator_m16_suspend(h);
    if r == 0xffff_ffff { return 0xC000_0008; }
    if !prev.is_null() { *prev = r; }
    STATUS_SUCCESS_NT
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_resume_thread(h: *mut c_void, prev: *mut u32) -> u32 {
    let r = __windulator_m16_resume(h);
    if r == 0xffff_ffff { return 0xC000_0008; }
    if !prev.is_null() { *prev = r; }
    STATUS_SUCCESS_NT
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_get_context_thread(h: *mut c_void, ctx: *mut c_void) -> u32 {
    if __windulator_m16_get_context(h, ctx) != 0 { STATUS_SUCCESS_NT } else { 0xC000_0005 }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_set_context_thread(h: *mut c_void, ctx: *const c_void) -> u32 {
    if __windulator_m16_set_context(h, ctx) != 0 { STATUS_SUCCESS_NT } else { 0xC000_0005 }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_wait_for_multiple_objects(
    count: u32, handles: *const *mut c_void, wait_type: u32, _alert: u8, timeout: *const i64,
) -> u32 {
    if count == 0 || handles.is_null() { return 0xC000_000D; /* STATUS_INVALID_PARAMETER */ }
    let ms = if timeout.is_null() { 0xffff_ffffu32 } else {
        let t = *timeout;
        if t >= 0 { 0 } else { ((-t) / 10_000).min(0xffff_fffe) as u32 }
    };
    let wait_all = if wait_type == 0 /* WaitAll */ { 1 } else { 0 };
    match __windulator_m16_wait_multiple(count, handles, wait_all, ms) {
        r if r < count => r, // STATUS_WAIT_0 + index
        0x102 => 0x102,     // STATUS_TIMEOUT
        _ => 0xC000_0008,
    }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_continue(ctx: *mut c_void, _alertable: u8) -> u32 {
    if ctx.is_null() { return 0xC000_000D; }
    extern "win64" { fn k32_rtl_restore_context(ctx: *mut c_void, rec: *mut c_void) -> !; }
    k32_rtl_restore_context(ctx, core::ptr::null_mut());
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_wait_for_single_object(h: *mut c_void, _alert: u8, timeout: *const i64) -> u32 {
    let ms = if timeout.is_null() { 0xffff_ffffu32 } else {
        let t = *timeout;
        if t >= 0 { 0 } else { ((-t) / 10_000).min(0xffff_fffe) as u32 }
    };
    match __windulator_m16_wait(h, ms) {
        0 => 0,          // STATUS_WAIT_0
        0x102 => 0x102,  // STATUS_TIMEOUT
        _ => 0xC000_0008,
    }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_create_event(
    out: *mut *mut c_void, _desired: u32, _oa: *mut c_void, typ: u32, _initial: u8,
) -> u32 {
    if out.is_null() { return STATUS_INVALID_PARAMETER; }
    let manual = if typ == 1 /* NotificationEvent */ { 1 } else { 0 };
    let initial = if (_initial & 1) != 0 { 1 } else { 0 };
    let h = __windulator_m16_create_event(manual, initial);
    if h.is_null() { return STATUS_NO_MEMORY; }
    *out = h;
    STATUS_SUCCESS_NT
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_set_event(h: *mut c_void, _inc: i32, _prev: *mut i32) -> u32 {
    if __windulator_m16_set_event(h) != 0 { STATUS_SUCCESS_NT } else { 0xC000_0008 }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_reset_event(h: *mut c_void, _prev: *mut i32) -> u32 {
    if __windulator_m16_reset_event(h) != 0 { STATUS_SUCCESS_NT } else { 0xC000_0008 }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_close_handle(h: *mut c_void) -> u32 {
    let _ = __windulator_m16_close(h);
    STATUS_SUCCESS_NT
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_read_virtual_memory(
    _process: *mut c_void, base: *mut c_void, buf: *mut c_void, len: usize, read: *mut usize,
) -> u32 {
    if buf.is_null() || base.is_null() { return STATUS_INVALID_PARAMETER; }
    core::ptr::copy_nonoverlapping(base as *const u8, buf as *mut u8, len);
    if !read.is_null() { *read = len; }
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_write_virtual_memory(
    _process: *mut c_void, base: *mut c_void, buf: *const c_void, len: usize, written: *mut usize,
) -> u32 {
    if buf.is_null() || base.is_null() { return STATUS_INVALID_PARAMETER; }
    core::ptr::copy_nonoverlapping(buf as *const u8, base as *mut u8, len);
    if !written.is_null() { *written = len; }
    STATUS_SUCCESS
}
pub fn rtl_ntstatus_to_dos(status: u32) -> u32 {
    match status {
        0 => 0,
        0xC000_0005 => 5,
        0xC000_0008 => 6,
        0xC000_000D => 87,
        0xC000_0017 => 8,
        0xC000_0018 => 487,
        0xC000_0034 => 2,
        0xC000_003A => 3,
        _ => 1,
    }
}
pub extern "win64" fn crt_rtl_nt_status_to_dos_error(status: u32) -> u32 {
    match status {
        0 => 0,
        STATUS_OBJECT_NAME_NOT_FOUND => 2,
        STATUS_OBJECT_PATH_NOT_FOUND => 3,
        STATUS_INVALID_HANDLE => 6,
        0xC000_0022 => 5,
        STATUS_INVALID_PARAMETER => 87,
        STATUS_NO_MEMORY => 8,
        0xC000_0001 => 1,
        0xC000_0004 => 122,
        _ => 317,
    }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_get_version(info: *mut u8) -> u32 {
    if info.is_null() { return STATUS_INVALID_PARAMETER; }
    for i in 0..276 { *info.add(i) = 0; }
    *(info as *mut u32) = 276;
    *(info.add(4) as *mut u32) = 10;      // major
    *(info.add(8) as *mut u32) = 0;       // minor
    *(info.add(12) as *mut u32) = 19045;  // build
    *(info.add(16) as *mut u32) = 2;      // platform
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_zero_memory(dst: *mut c_void, len: usize) -> *mut c_void {
    if !dst.is_null() { core::ptr::write_bytes(dst as *mut u8, 0, len); }
    dst
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_copy_memory(dst: *mut c_void, src: *const c_void, len: usize) -> *mut c_void {
    if !dst.is_null() && !src.is_null() { core::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, len); }
    dst
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_move_memory(dst: *mut c_void, src: *const c_void, len: usize) -> *mut c_void {
    if !dst.is_null() && !src.is_null() { core::ptr::copy(src as *const u8, dst as *mut u8, len); }
    dst
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_equal_memory(a: *const c_void, b: *const c_void, len: usize) -> u32 {
    if a.is_null() || b.is_null() { return if a == b { 1 } else { 0 }; }
    let sa = core::slice::from_raw_parts(a as *const u8, len);
    let sb = core::slice::from_raw_parts(b as *const u8, len);
    if sa == sb { 1 } else { 0 }
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_compare_memory(a: *const c_void, b: *const c_void, len: usize) -> i32 {
    if a.is_null() || b.is_null() { return 0; }
    let sa = core::slice::from_raw_parts(a as *const u8, len);
    let sb = core::slice::from_raw_parts(b as *const u8, len);
    for i in 0..len { if sa[i] != sb[i] { return sa[i] as i32 - sb[i] as i32; } }
    0
}

/// RtlCaptureStackBackTrace / RtlGetCurrentPeb / NtCurrentTeb stubs.
#[no_mangle]
pub extern "win64" fn crt_rtl_capture_stack_back_trace(frames_to_skip: u32, frames_to_capture: u32, back_trace: *mut *mut c_void, back_trace_hash: *mut u32) -> u16 {
    let _ = (frames_to_skip, frames_to_capture, back_trace, back_trace_hash);
    0
}
#[no_mangle]
pub extern "win64" fn crt_nt_current_teb() -> *mut c_void {
    // gs:[0x30] is the TEB self pointer on Windows x64.
    let p: u64;
    unsafe { core::arch::asm!("mov {}, gs:[0x30]", out(reg) p); }
    p as *mut c_void
}
#[no_mangle]
pub extern "win64" fn crt_rtl_get_current_peb() -> *mut c_void {
    let p: u64;
    unsafe { core::arch::asm!("mov {}, gs:[0x60]", out(reg) p); }
    p as *mut c_void
}

extern "win64" fn crt_nt_query_system_information(class: u32, info: *mut c_void, length: u32, ret_len: *mut u32) -> u32 {
    // CoreCLR queries SystemLeapSecondInformation (206) at DateTime init and
    // SystemKernelDebuggerInformation (35) during startup.
    match class {
        206 => { // SystemLeapSecondInformation { BOOLEAN Enabled; ULONG Flags; }
            if length < 8 { if !ret_len.is_null() { unsafe { *ret_len = 8; } } return 0xc000_0004; }
            if !info.is_null() {
                unsafe { core::ptr::write_bytes(info as *mut u8, 0, 8); }
            }
            if !ret_len.is_null() { unsafe { *ret_len = 8; } }
            0
        }
        35 => { // SystemKernelDebuggerInformation
            if length < 2 { if !ret_len.is_null() { unsafe { *ret_len = 2; } } return 0xc000_0004; }
            if !info.is_null() {
                unsafe { let p = info as *mut u8; *p = 0; *p.add(1) = 1; } // debugger off, enabled allowed
            }
            if !ret_len.is_null() { unsafe { *ret_len = 2; } }
            0
        }
        _ => 0xc000_0003, // STATUS_NOT_IMPLEMENTED
    }
}

pub fn symbol_table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("NtCreateFile", crt_nt_create_file as usize),
        ("NtOpenFile", crt_nt_open_file as usize),
        ("NtReadFile", crt_nt_read_file as usize),
        ("NtWriteFile", crt_nt_write_file as usize),
        ("NtClose", crt_nt_close as usize),
        ("NtQueryInformationFile", crt_nt_query_information_file as usize),
        ("NtSetInformationFile", crt_nt_set_information_file as usize),
        ("NtAllocateVirtualMemory", crt_nt_allocate_virtual_memory as usize),
        ("NtFreeVirtualMemory", crt_nt_free_virtual_memory as usize),
        ("NtProtectVirtualMemory", crt_nt_protect_virtual_memory as usize),
        ("NtQueryVirtualMemory", crt_nt_query_virtual_memory as usize),
        ("NtReadVirtualMemory", crt_nt_read_virtual_memory as usize),
        ("NtWriteVirtualMemory", crt_nt_write_virtual_memory as usize),
        ("NtQueryInformationProcess", crt_nt_query_information_process as usize),
        ("NtQueryInformationThread", crt_nt_query_information_thread as usize),
        ("NtQuerySystemTime", crt_nt_query_system_time as usize),
        ("NtQuerySystemInformation", crt_nt_query_system_information as usize),
        ("NtQueryPerformanceCounter", crt_nt_query_performance_counter as usize),
        ("NtDelayExecution", crt_nt_delay_execution as usize),
        ("NtYieldExecution", crt_nt_yield_execution as usize),
        ("NtTerminateProcess", crt_nt_terminate_process as usize),
        ("RtlInitUnicodeString", crt_rtl_init_unicode_string as usize),
        ("RtlInitAnsiString", crt_rtl_init_ansi_string as usize),
        ("RtlAnsiStringToUnicodeString", crt_rtl_ansi_string_to_unicode_string as usize),
        ("RtlUnicodeStringToAnsiString", crt_rtl_unicode_string_to_ansi_string as usize),
        ("RtlFreeUnicodeString", crt_rtl_free_unicode_string as usize),
        ("RtlFreeAnsiString", crt_rtl_free_unicode_string as usize),
        ("RtlNtStatusToDosError", crt_rtl_nt_status_to_dos_error as usize),
        ("RtlGetVersion", crt_rtl_get_version as usize),
        ("RtlZeroMemory", crt_rtl_zero_memory as usize),
        ("RtlCopyMemory", crt_rtl_copy_memory as usize),
        ("RtlMoveMemory", crt_rtl_move_memory as usize),
        ("RtlEqualMemory", crt_rtl_equal_memory as usize),
        ("RtlCompareMemory", crt_rtl_compare_memory as usize),
        ("RtlCaptureStackBackTrace", crt_rtl_capture_stack_back_trace as usize),
        ("NtCurrentTeb", crt_nt_current_teb as usize),
        ("RtlGetCurrentPeb", crt_rtl_get_current_peb as usize),
        ("NtSuspendThread", crt_nt_suspend_thread as usize),
        ("NtResumeThread", crt_nt_resume_thread as usize),
        ("NtGetContextThread", crt_nt_get_context_thread as usize),
        ("NtSetContextThread", crt_nt_set_context_thread as usize),
        ("NtWaitForSingleObject", crt_nt_wait_for_single_object as usize),
        ("NtWaitForMultipleObjects", crt_nt_wait_for_multiple_objects as usize),
        ("NtContinue", crt_nt_continue as usize),
        ("NtCreateEvent", crt_nt_create_event as usize),
        ("NtSetEvent", crt_nt_set_event as usize),
        ("NtResetEvent", crt_nt_reset_event as usize),
        ("NtClose", crt_nt_close as usize),
        ("NtRaiseException", crate::seh::crt_raise_exception as usize),
        ("RtlRaiseException", crate::seh::crt_rtl_raise_exception as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
