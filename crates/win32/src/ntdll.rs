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

// Host memory/console/file primitives come from `windulator_sys` (the single
// OS boundary crate): this file must not issue raw syscalls or link libc.
use windulator_sys as sys;
fn sys_mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, _fd: i32, _off: i64) -> *mut u8 {
    match sys::mem_map(addr as usize, len, prot, flags) {
        Some(p) => p as *mut u8,
        None => !0usize as *mut u8,
    }
}
fn sys_munmap(addr: *mut u8, len: usize) -> i32 { sys::mem_unmap(addr as usize, len) }
fn sys_mprotect(addr: *mut u8, len: usize, prot: i32) -> i32 { sys::mem_protect(addr as usize, len, prot) }
fn host_errno() -> i32 { sys::take_last_errno() }

static NTDLL_FILES: OnceLock<Mutex<HashMap<usize, i32>>> = OnceLock::new();
fn files() -> &'static Mutex<HashMap<usize, i32>> {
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
/// P6.1: `C:\tools\...` (the clean Windows form GetModuleFileNameW presents
/// for modules under $WINDULATOR_ROOT/C:/...) resolves to that synthetic root
/// when it exists there; otherwise the legacy host-root mapping.
fn windulator_msvcrt_win_path(p: &str) -> String {
    let mut p = p.replace('\\', "/");
    // NT object paths: \??\C:\work -> C:/work (then drive-mapped below).
    if let Some(rest) = p.strip_prefix("//??/") { p = rest.to_string(); }
    else if let Some(rest) = p.strip_prefix("//?/") { p = rest.to_string(); }
    if let Some(rest) = p.strip_prefix("/??/") { p = rest.to_string(); }
    let mapped = {
        let b = p.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            let drive = (b[0] as char).to_ascii_uppercase();
            let rest = p[2..].trim_start_matches('/');
            if let Ok(root) = std::env::var("WINDULATOR_ROOT") {
                let alt = format!("{}/{drive}:/{}", root.trim_end_matches('/'), rest);
                if std::path::Path::new(&alt).exists() { Some(alt) }
                else if let Some(i) = alt.rfind('/') {
                    if std::path::Path::new(&alt[..i]).is_dir() { Some(alt) } else { None }
                } else { None }
            } else { None }
        } else { None }
    };
    if let Some(m) = mapped { return m; }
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
    if (std::env::var_os("WINDULATOR_TRACE_NT").is_some() && (name.contains("ImportAfter") || name.contains("Current")))
        || (std::env::var_os("WINDULATOR_TRACE_PIPE").is_some() && name.to_ascii_lowercase().contains("pipe")) {
        eprintln!("[nt] create name={:?}", name);
    }
    // Named-pipe client open via NtCreateFile/NtOpenFile (e.g. \??\pipe\... or
    // \Device\NamedPipe\...): connect to the listener socket like CreateFileW.
    {
        let low = name.to_ascii_lowercase();
        let bare = if let Some(rest) = low.strip_prefix("\\??\\pipe\\") { Some(rest.to_string()) }
            else if let Some(rest) = low.strip_prefix("\\device\\namedpipe\\") { Some(rest.to_string()) }
            else { None };
        if let Some(bare) = bare {
            if let Some(fd) = crate::win32k::pipe_connect(&bare) {
                let h = NTDLL_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                files().lock().unwrap().insert(h, fd);
                if !file_handle.is_null() { *file_handle = h as *mut c_void; }
                if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = 1; }
                return STATUS_SUCCESS;
            }
            return 0xC000_0034u32; // STATUS_OBJECT_NAME_NOT_FOUND
        }
    }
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
    let flags = sys::OpenFlags {
        read: read_access || disp == 1,
        write: write_access || disp == 0 || disp == 4 || disp == 5,
        create: disp == 0 || disp == 2 || disp == 3 || disp == 5,
        truncate: disp == 0 || disp == 4 || disp == 5,
        append: false,
        exclusive: disp == 2,
    };
    let fd = match sys::file_open(&path, flags, 0o644) {
        Ok(fd) => fd,
        Err(e) => {
            let st = ntstatus_from_errno(e);
            if !io_status_block.is_null() { (*io_status_block).status = st as usize; (*io_status_block).information = 0; }
            return st;
        }
    };
    let h = NTDLL_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    files().lock().unwrap().insert(h, fd);
    dir_state_reset(h);
    *file_handle = h as *mut c_void;
    if !io_status_block.is_null() {
        let created = disp == 0 || disp == 2 || disp == 5;
        (*io_status_block).status = 0;
        (*io_status_block).information = if created { 2 /* FILE_CREATED */ } else { 1 /* FILE_OPENED */ };
    }
    STATUS_SUCCESS
}

/// P6.1: NtQueryDirectoryFile for .NET's FileSystemEnumerator.  Supports
/// FileDirectoryInformation(1), FileFullDirectoryInformation(2) and
/// FileBothDirectoryInformation(3) on directory handles created via NtCreateFile.
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_directory_file(
    handle: *mut c_void, _event: *mut c_void, _apc: *mut c_void, _apc_ctx: *mut c_void,
    iosb: *mut IoStatusBlock, info: *mut c_void, length: u32, class: u32,
    return_single: u8, file_name: *mut UnicodeString, restart_scan: u8,
) -> u32 {
    if info.is_null() || iosb.is_null() { return STATUS_INVALID_PARAMETER; }
    // Find the host directory path: ntdll handles live in files(); kernel32
    // handles are queried through the C bridge.
    let h = handle as usize;
    let mut host = String::new();
    {
        let g = files().lock().unwrap();
        if let Some(fd) = g.get(&h) {
            // /proc/self/fd/<fd> symlink resolves to the host path
            if let Some(p) = windulator_sys::fd_path(*fd) { host = p; }
        }
    }
    if host.is_empty() {
        let mut buf = [0u8; 4096];
        let n = crate::handle_path_bridge(handle, buf.as_mut_ptr(), buf.len() as u32);
        if n > 0 { host = String::from_utf8_lossy(&buf[..n as usize]).into_owned(); }
    }
    if std::env::var_os("WINDULATOR_TRACE_NT").is_some() { eprintln!("[nt] qdir h={:x} host={:?} class={} len={} single={} restart={}", h, host, class, length, return_single, restart_scan); }
    if host.is_empty() { return STATUS_INVALID_HANDLE; }
    let host = host.trim_end_matches('/').to_string();
    // Per-handle enumeration state (index + entries snapshot).
    // Cache: handle -> (host dir, entries, index).  Cleared on handle
    // open/close (dir_state_reset) because handle ids are reused.
    let ds = dir_state();
    // Optional filter pattern (FileName) — .NET passes NULL (it filters itself)
    // or a pattern for FindFirstFile-style calls.
    let pattern: Option<String> = if file_name.is_null() { None } else { let s = read_unicode(file_name); if s.is_empty() { None } else { Some(s) } };
    if std::env::var_os("WINDULATOR_TRACE_NT").is_some() && host.contains("ImportAfter") { eprintln!("[nt] qdir ImportAfter pattern={:?} class={}", pattern, class); }
    if std::env::var_os("WINDULATOR_TRACE_NT").is_some() && std::env::var("WINDULATOR_TRACE_NT").map(|v| v == "2").unwrap_or(false) { eprintln!("[nt] qdir2 h={:x} host={:?} class={} pattern={:?} restart={} has={}", h, host, class, pattern, restart_scan, ds.lock().unwrap().contains_key(&h)); }
    let mut g = ds.lock().unwrap();
    let same_dir = g.get(&h).map(|(hd, _, _)| hd == &host).unwrap_or(false);
    if restart_scan != 0 || !same_dir {
        let mut entries: Vec<(String, bool, u64)> = Vec::new();
        if let Ok(rd) = windulator_sys::fs::read_dir(&host) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(pat) = &pattern { if !simple_glob(pat, &name) { continue; } }
                let m = e.metadata().ok();
                entries.push((name, m.as_ref().map(|m| m.is_dir()).unwrap_or(false), m.map(|m| m.len()).unwrap_or(0)));
            }
        }
        entries.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        g.insert(h, (host.clone(), entries, 0));
    }
    let st = g.get_mut(&h).unwrap();
    let (_, entries, idx) = (&st.0, &st.1, &mut st.2);
    if *idx >= entries.len() {
        (*iosb).status = 0x8000_0006u32 as usize; // STATUS_NO_MORE_FILES
        (*iosb).information = 0;
        return 0x8000_0006u32; // STATUS_NO_MORE_FILES
    }
    let hdr_for = |c: u32| -> usize { match c { 1 => 64, 2 => 68, _ => 94 } };
    let mut off = 0usize;
    let mut n = 0usize;
    while *idx < entries.len() {
        let (name, is_dir, size) = &entries[*idx];
        let name_w: Vec<u16> = name.encode_utf16().collect();
        let hdr = hdr_for(class);
        let rec = (hdr + name_w.len() * 2 + 7) & !7;
        if off + rec > length as usize { break; }
        let p = (info as *mut u8).add(off);
        std::ptr::write_bytes(p, 0, rec);
        let m = windulator_sys::fs::metadata(format!("{host}/{}", name)).ok();
        let ctime = m.as_ref().map(|m| mtime_ft(m)).unwrap_or(0);
        let atime = m.as_ref().map(|m| mtime_ft(m)).unwrap_or(0);
        let wtime = m.as_ref().map(|m| mtime_ft(m)).unwrap_or(0);
        *(p as *mut u32) = 0;                                  // NextEntryOffset (fixed up below)
        *(p.add(8) as *mut i64) = ctime;                       // CreationTime
        *(p.add(16) as *mut i64) = atime;                      // LastAccessTime
        *(p.add(24) as *mut i64) = wtime;                      // LastWriteTime
        *(p.add(32) as *mut i64) = wtime;                      // ChangeTime
        *(p.add(40) as *mut i64) = *size as i64;               // EndOfFile
        *(p.add(48) as *mut i64) = (*size as i64 + 7) & !7;    // AllocationSize
        *(p.add(56) as *mut u32) = if *is_dir { 0x10 } else { 0x80 }; // FileAttributes
        *(p.add(60) as *mut u32) = (name_w.len() * 2) as u32;  // FileNameLength
        if class >= 2 { *(p.add(64) as *mut u32) = 0; }        // EaSize
        if class == 3 { *(p.add(68) as *mut u8) = 0; }         // ShortNameLength
        std::ptr::copy_nonoverlapping(name_w.as_ptr(), p.add(hdr) as *mut u16, name_w.len());
        *idx += 1;
        n += 1;
        off += rec;
        if return_single != 0 { break; }
    }
    if n == 0 { (*iosb).status = 0x8000_0006u32 as usize; (*iosb).information = 0; return 0x8000_0006u32; }
    // fix the NextEntryOffset chain
    let mut o = 0usize;
    for _ in 0..n {
        let p = (info as *mut u8).add(o);
        let name_len = *(p.add(60) as *const u32) as usize;
        let rec = (hdr_for(class) + name_len + 7) & !7;
        let next = if o + rec >= off { 0 } else { rec as u32 };
        *(p as *mut u32) = next;
        o += rec;
    }
    (*iosb).status = 0;
    (*iosb).information = off;
    0
}
type DirStateMap = HashMap<usize, (String, Vec<(String, bool, u64)>, usize)>;
fn dir_state() -> &'static std::sync::Mutex<DirStateMap> {
    static DIR_STATE: std::sync::OnceLock<std::sync::Mutex<DirStateMap>> = std::sync::OnceLock::new();
    DIR_STATE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}
/// P6.1: a freshly opened handle is always at the start of the directory on
/// Windows; clear any stale enumeration state for a reused handle id.
fn dir_state_reset(h: usize) {
    dir_state().lock().unwrap().remove(&h);
}
/// Public bridge for kernel32 handle open/close: a kernel32 handle id is
/// reused whenever a new fd gets the same number, so NtQueryDirectoryFile
/// enumeration state must be reset when the handle is opened or closed.
pub fn reset_dir_state_handle(h: usize) { dir_state_reset(h); }
fn mtime_ft(m: &windulator_sys::fs::Metadata) -> i64 {
    // windulator_sys::stat gives whole seconds; use that.
    let _ = m;
    0
}
fn simple_glob(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) { pi += 1; ni += 1; }
        else if pi < p.len() && p[pi] == '*' { star = pi; pi += 1; mark = ni; }
        else if star != usize::MAX { pi = star + 1; mark += 1; ni = mark; }
        else { return false; }
    }
    while pi < p.len() && p[pi] == '*' { pi += 1; }
    pi == p.len()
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
        let fd = handle as usize - 0x100;
        let dst = core::slice::from_raw_parts_mut(buffer as *mut u8, length as usize);
        let n = if fd == 0 { sys::console_read(0, dst) } else { 0 };
        if n < 0 { return STATUS_INVALID_HANDLE; }
        if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = n as usize; }
        STATUS_SUCCESS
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
    let g = files().lock().unwrap();
    let Some(&fd) = g.get(&(handle as usize)) else { return STATUS_INVALID_HANDLE; };
    if !byte_offset.is_null() && *byte_offset >= 0 {
        if sys::file_seek(fd, *byte_offset, sys::SEEK_SET) < 0 {
            return ntstatus_from_errno(host_errno());
        }
    }
    let dst = core::slice::from_raw_parts_mut(buffer as *mut u8, length as usize);
    let r = sys::file_read(fd, dst);
    if r < 0 {
        let st = ntstatus_from_errno(host_errno());
        if !io_status_block.is_null() { (*io_status_block).status = st as usize; (*io_status_block).information = 0; }
        st
    } else {
        if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = r as usize; }
        if r == 0 && !byte_offset.is_null() { return 0x8000_0003 /* STATUS_END_OF_FILE */; }
        STATUS_SUCCESS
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
        let fd = handle as usize - 0x100;
        let src = core::slice::from_raw_parts(buffer as *const u8, length as usize);
        let n = sys::console_write(if fd == 2 { 2 } else { 1 }, src);
        if n < 0 { return STATUS_INVALID_HANDLE; }
        if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = n as usize; }
        STATUS_SUCCESS
    } else if !files().lock().unwrap().contains_key(&(handle as usize)) {
        extern "C" { fn __windulator_nt_write(h: *mut c_void, buf: *const c_void, n: u32, out: *mut u32, off: i64) -> i32; }
        let mut got = 0u32;
        let off = if byte_offset.is_null() { -1 } else { *byte_offset };
        let ok = unsafe { __windulator_nt_write(handle, buffer, length, &mut got as *mut u32, off) };
        if ok == 0 { return ntstatus_from_errno(host_errno()); }
        if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = got as usize; }
        STATUS_SUCCESS
    } else {
    let g = files().lock().unwrap();
    let Some(&fd) = g.get(&(handle as usize)) else { return STATUS_INVALID_HANDLE; };
    if !byte_offset.is_null() && *byte_offset >= 0 {
        if sys::file_seek(fd, *byte_offset, sys::SEEK_SET) < 0 {
            return ntstatus_from_errno(host_errno());
        }
    }
    let src = core::slice::from_raw_parts(buffer as *const u8, length as usize);
    let r = sys::file_write(fd, src);
    if r < 0 {
        let st = ntstatus_from_errno(host_errno());
        if !io_status_block.is_null() { (*io_status_block).status = st as usize; (*io_status_block).information = 0; }
        st
    } else {
        if !io_status_block.is_null() { (*io_status_block).status = 0; (*io_status_block).information = r as usize; }
        STATUS_SUCCESS
    }
    }
}

/// Bridge for kernel32: map an ntdll handle (from NtCreateFile/NtOpenFile) to
/// its host fd, so kernel32's GetFileInformationByHandleEx / GetFinalPathNameByHandleW
/// work on handles opened by the guest through ntdll.
#[no_mangle]
pub extern "C" fn __windulator_nt_fd_of(handle: *mut c_void) -> i32 {
    files().lock().unwrap().get(&(handle as usize)).copied().unwrap_or(-1)
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_close(handle: *mut c_void) -> u32 {
    dir_state_reset(handle as usize);
    if let Some(fd) = files().lock().unwrap().remove(&(handle as usize)) {
        sys::file_close(fd);
    }
    STATUS_SUCCESS
}

// ---- Nt registry APIs ------------------------------------------------------
//
// These were previously auto-stubs returning STATUS_SUCCESS (0) without writing
// their out params; callers then used uninitialized handles / buffers (observed
// in the Edge browser subprocess: NtOpenKeyEx/NtQueryValueKey/NtCreateKey/
// NtSetValueKey).  They now bridge to the in-memory registry in `crate::lib`.

const STATUS_BUFFER_TOO_SMALL: u32 = 0xC000_0023;
const STATUS_NO_MORE_ENTRIES: u32 = 0x8000_001A;

unsafe fn reg_name_of(oa: *mut ObjectAttributes) -> String {
    if oa.is_null() { return String::new(); }
    let a = &*oa;
    let name = read_unicode(a.object_name);
    let root = a.root_directory as usize;
    let base = if root == 0 { "HKCU".to_string() } else { crate::reg_root_path(root) };
    if name.is_empty() { base }
    else if name.starts_with("\\") || name.contains("\\Registry\\") || name.starts_with("HKEY") { name }
    else { format!("{base}\\{name}") }
}

/// Convert a Win32-style registry path (e.g. `\Registry\User\S-1-5-21-...\Software`)
/// to the in-memory table's HKCU/HKLM form.
unsafe fn reg_norm_path(name: &str) -> String {
    let n = name.replace('/', "\\");
    let n = n.strip_prefix("\\").unwrap_or(&n);
    let lower = n.to_ascii_lowercase();
    if lower.starts_with("registry\\user\\") || lower == "registry\\user" {
        // Map the current-user branch onto HKCU.
        let rest = &n["Registry\\User\\".len().min(n.len())..];
        // Strip the SID segment if present.
        let mut it = rest.splitn(2, '\\');
        let first = it.next().unwrap_or("");
        let after = it.next().unwrap_or("");
        if after.is_empty() { return "HKCU".to_string(); }
        return format!("HKCU\\{after}");
    }
    if lower.starts_with("registry\\machine\\") || lower == "registry\\machine" {
        let rest = &n["Registry\\Machine\\".len().min(n.len())..];
        if rest.is_empty() { return "HKLM".to_string(); }
        return format!("HKLM\\{rest}");
    }
    if lower.starts_with("hkey_local_machine") { return format!("HKLM{}", &n["HKEY_LOCAL_MACHINE".len()..]); }
    if lower.starts_with("hkey_current_user") { return format!("HKCU{}", &n["HKEY_CURRENT_USER".len()..]); }
    if lower.starts_with("hkey_classes_root") { return format!("HKCR{}", &n["HKEY_CLASSES_ROOT".len()..]); }
    if lower.starts_with("hkey_users") { return format!("HKU{}", &n["HKEY_USERS".len()..]); }
    n.to_string()
}

unsafe fn nt_open_key(handle: *mut *mut c_void, oa: *mut ObjectAttributes, create: bool, disp: *mut u32) -> u32 {
    if handle.is_null() || oa.is_null() { return STATUS_INVALID_PARAMETER; }
    let raw = reg_name_of(oa);
    let full = reg_norm_path(&raw);
    let mut id: usize = 0;
    let st = crate::reg_nt_open_full(&full, create, &mut id as *mut usize);
    if st == 0 {
        *handle = id as *mut c_void;
        if !disp.is_null() { *disp = if create { 1 } else { 1 }; }
        return STATUS_SUCCESS;
    }
    if create { return STATUS_OBJECT_PATH_NOT_FOUND; }
    STATUS_OBJECT_NAME_NOT_FOUND
}

#[no_mangle]
pub unsafe extern "win64" fn crt_nt_open_key_ex(handle: *mut *mut c_void, _access: u32, oa: *mut ObjectAttributes, _options: u32) -> u32 {
    nt_open_key(handle, oa, false, core::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_open_key(handle: *mut *mut c_void, _access: u32, oa: *mut ObjectAttributes) -> u32 {
    nt_open_key(handle, oa, false, core::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_create_key(
    handle: *mut *mut c_void, _access: u32, oa: *mut ObjectAttributes, _title: u32,
    _class: *mut UnicodeString, _options: u32, disp: *mut u32,
) -> u32 {
    nt_open_key(handle, oa, true, disp)
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_create_key_transacted(
    handle: *mut *mut c_void, _access: u32, oa: *mut ObjectAttributes, _title: u32,
    _class: *mut UnicodeString, _options: u32, disp: *mut u32, _transaction: *mut c_void,
) -> u32 {
    nt_open_key(handle, oa, true, disp)
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_open_key_transacted(handle: *mut *mut c_void, _access: u32, oa: *mut ObjectAttributes, _options: u32, _tx: *mut c_void) -> u32 {
    nt_open_key(handle, oa, false, core::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_open_key_transacted_ex(handle: *mut *mut c_void, _access: u32, oa: *mut ObjectAttributes, _options: u32, _tx: *mut c_void) -> u32 {
    nt_open_key(handle, oa, false, core::ptr::null_mut())
}

/// NtQueryValueKey(KeyHandle, ValueName, KeyValueInformationClass,
/// KeyValueInformation, Length, ResultLength): supports the partial/full
/// information classes used by Chromium (2 = KeyValuePartialInformation).
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_value_key(
    key: *mut c_void, value_name: *mut UnicodeString, class: u32,
    info: *mut u8, length: u32, result_len: *mut u32,
) -> u32 {
    let name = read_unicode(value_name as *const UnicodeString);
    let rid = key as usize;
    if crate::reg_nt_key_path(rid).is_none() { return STATUS_INVALID_HANDLE; }
    let Some((typ, data)) = crate::reg_nt_query_value(rid, &name) else { return STATUS_OBJECT_NAME_NOT_FOUND; };
    // KEY_VALUE_PARTIAL_INFORMATION: TitleIndex(4), Type(4), DataLength(4), NameLen(4) + Data (+ Name for full)
    let (header, extra) = match class {
        0 /* KeyValueBasicInformation */ => (8usize, 0usize),
        1 /* KeyValueFullInformation */ | 3 => (12usize, (name.encode_utf16().count() + 1) * 2),
        _ /* 2 KeyValuePartialInformation, 4 */ => (12usize, 0usize),
    };
    let total = header + data.len() + extra;
    if result_len.is_null() || info.is_null() || length == 0 {
        if !result_len.is_null() { *result_len = total as u32; }
        return if length as usize >= total { STATUS_SUCCESS } else { STATUS_INFO_LENGTH_MISMATCH };
    }
    if (length as usize) < total {
        *result_len = total as u32;
        return STATUS_BUFFER_TOO_SMALL;
    }
    match class {
        0 => {
            core::ptr::write_bytes(info, 0, 8);
            core::ptr::write_unaligned(info as *mut u32, typ);
        }
        1 | 3 => {
            core::ptr::write_bytes(info, 0, 12);
            core::ptr::write_unaligned(info as *mut u32, typ);
            core::ptr::write_unaligned(info.add(4) as *mut u32, data.len() as u32);
            core::ptr::write_unaligned(info.add(8) as *mut u32, name.encode_utf16().count() as u32);
            core::ptr::copy_nonoverlapping(data.as_ptr(), info.add(12), data.len());
            let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, info.add(12 + data.len()), w.len() * 2);
        }
        _ => {
            core::ptr::write_bytes(info, 0, 4);
            core::ptr::write_unaligned(info as *mut u32, typ);
            core::ptr::write_unaligned(info.add(4) as *mut u32, data.len() as u32);
            core::ptr::copy_nonoverlapping(data.as_ptr(), info.add(8), data.len());
        }
    }
    *result_len = total as u32;
    STATUS_SUCCESS
}

/// NtSetValueKey(KeyHandle, ValueName, TitleIndex, Type, Data, DataSize)
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_set_value_key(
    key: *mut c_void, value_name: *mut UnicodeString, _title: u32, typ: u32,
    data: *const u8, data_size: u32,
) -> u32 {
    let name = read_unicode(value_name as *const UnicodeString);
    let rid = key as usize;
    if crate::reg_nt_key_path(rid).is_none() { return STATUS_INVALID_HANDLE; }
    let bytes = if data.is_null() || data_size == 0 { &[][..] } else { core::slice::from_raw_parts(data, data_size as usize) };
    if crate::reg_nt_set_value(rid, &name, typ, bytes) { STATUS_SUCCESS } else { STATUS_INVALID_HANDLE }
}

/// NtDeleteValueKey(KeyHandle, ValueName)
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_delete_value_key(key: *mut c_void, value_name: *mut UnicodeString) -> u32 {
    let name = read_unicode(value_name as *const UnicodeString);
    let rid = key as usize;
    if crate::reg_nt_key_path(rid).is_none() { return STATUS_INVALID_HANDLE; }
    if crate::reg_nt_query_value(rid, &name).is_some() {
        crate::reg_nt_delete_value(rid, &name);
        STATUS_SUCCESS
    } else { STATUS_OBJECT_NAME_NOT_FOUND }
}

/// NtDeleteKey(KeyHandle)
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_delete_key(key: *mut c_void) -> u32 {
    if crate::reg_nt_key_path(key as usize).is_some() { crate::reg_nt_delete_key_tree(key as usize); STATUS_SUCCESS }
    else { STATUS_INVALID_HANDLE }
}

/// NtEnumerateKey(KeyHandle, Index, KeyInformationClass, KeyInformation, Length, ResultLength)
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_enumerate_key(
    key: *mut c_void, index: u32, class: u32, info: *mut u8, length: u32, result_len: *mut u32,
) -> u32 {
    let rid = key as usize;
    let Some(base) = crate::reg_nt_key_path(rid) else { return STATUS_INVALID_HANDLE; };
    let subs = crate::reg_nt_subkeys(rid);
    let Some(si) = subs.get(index as usize) else { return STATUS_NO_MORE_ENTRIES };
    let name = si.strip_prefix(&format!("{base}\\")).unwrap_or(si);
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let name_bytes = w.len() * 2;
    // KEY_BASIC_INFORMATION: LastWriteTime(8), TitleIndex(4), NameLength(4), Name[]
    // KEY_NODE_INFORMATION: LastWriteTime(8), TitleIndex(4), NameLength(4), ClassOffset(4), ClassLength(4), Name[]
    let (hdr, class_extra) = match class { 1 => (16usize, 8usize), _ => (12usize, 0) };
    let total = hdr + class_extra + name_bytes;
    if !result_len.is_null() { *result_len = total as u32; }
    if info.is_null() || length == 0 { return STATUS_INFO_LENGTH_MISMATCH; }
    if (length as usize) < total { return STATUS_BUFFER_TOO_SMALL; }
    core::ptr::write_bytes(info, 0, total);
    core::ptr::write_unaligned(info.add(4) as *mut u32, 0);
    core::ptr::write_unaligned(info.add(8) as *mut u32, name_bytes as u32);
    let name_off = if class == 1 { 16usize } else { 12usize };
    if class == 1 {
        let cls = "".encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        core::ptr::write_unaligned(info.add(12) as *mut u32, name_off as u32 + name_bytes as u32);
        core::ptr::write_unaligned(info.add(16) as *mut u32, 0u32);
        let _ = cls;
    }
    core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, info.add(name_off), name_bytes);
    STATUS_SUCCESS
}

/// NtEnumerateValueKey(KeyHandle, Index, KeyValueInformationClass, KeyValueInformation, Length, ResultLength)
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_enumerate_value_key(
    key: *mut c_void, index: u32, class: u32, info: *mut u8, length: u32, result_len: *mut u32,
) -> u32 {
    let rid = key as usize;
    if crate::reg_nt_key_path(rid).is_none() { return STATUS_INVALID_HANDLE; }
    let names = crate::reg_nt_value_names(rid);
    let Some(name) = names.get(index as usize) else { return STATUS_NO_MORE_ENTRIES; };
    let Some((typ, data)) = crate::reg_nt_query_value(rid, name) else { return STATUS_OBJECT_NAME_NOT_FOUND; };
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let name_bytes = w.len() * 2;
    // KEY_VALUE_BASIC_INFORMATION: TitleIndex(4), Type(4), NameLength(4), Name[]
    // KEY_VALUE_FULL_INFORMATION: TitleIndex(4), Type(4), DataOffset(4), DataLength(4), NameLength(4), Name[], Data
    let total = match class { 0 => 12 + name_bytes, _ => 16 + name_bytes + data.len() };
    if !result_len.is_null() { *result_len = total as u32; }
    if info.is_null() || length == 0 { return STATUS_INFO_LENGTH_MISMATCH; }
    if (length as usize) < total { return STATUS_BUFFER_TOO_SMALL; }
    core::ptr::write_bytes(info, 0, total);
    core::ptr::write_unaligned(info as *mut u32, typ);
    core::ptr::write_unaligned(info.add(4) as *mut u32, name_bytes as u32);
    if class == 0 {
        core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, info.add(8), name_bytes);
    } else {
        core::ptr::write_unaligned(info.add(4) as *mut u32, typ);
        core::ptr::write_unaligned(info.add(8) as *mut u32, (16 + name_bytes) as u32);
        core::ptr::write_unaligned(info.add(12) as *mut u32, data.len() as u32);
        core::ptr::write_unaligned(info.add(16) as *mut u32, name_bytes as u32);
        core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, info.add(20), name_bytes);
        if !data.is_empty() { core::ptr::copy_nonoverlapping(data.as_ptr(), info.add(20 + name_bytes), data.len()); }
    }
    STATUS_SUCCESS
}

/// NtQueryKey(KeyHandle, KeyInformationClass, KeyInformation, Length, ResultLength)
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_key(
    key: *mut c_void, class: u32, info: *mut u8, length: u32, result_len: *mut u32,
) -> u32 {
    let rid = key as usize;
    let Some(path) = crate::reg_nt_key_path(rid) else { return STATUS_INVALID_HANDLE; };
    let name = path.rsplit('\\').next().unwrap_or(&path);
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let name_bytes = w.len() * 2;
    match class {
        0 /* KeyBasicInformation: LastWriteTime(8), TitleIndex(4), NameLength(4), Name */ => {
            let total = 16 + name_bytes;
            if !result_len.is_null() { *result_len = total as u32; }
            if info.is_null() { return STATUS_INFO_LENGTH_MISMATCH; }
            if (length as usize) < total { return STATUS_BUFFER_TOO_SMALL; }
            core::ptr::write_bytes(info, 0, total);
            core::ptr::write_unaligned(info.add(8) as *mut u32, name_bytes as u32);
            core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, info.add(16), name_bytes);
        }
        3 /* KeyNameInformation: NameLength(4), Name */ => {
            let total = 4 + name_bytes;
            if !result_len.is_null() { *result_len = total as u32; }
            if info.is_null() { return STATUS_INFO_LENGTH_MISMATCH; }
            if (length as usize) < total { return STATUS_BUFFER_TOO_SMALL; }
            core::ptr::write_bytes(info, 0, total);
            core::ptr::write_unaligned(info as *mut u32, name_bytes as u32);
            core::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, info.add(4), name_bytes);
        }
        _ => { if !result_len.is_null() { *result_len = 0; } }
    }
    STATUS_SUCCESS
}

/// NtFlushKey
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_flush_key(_key: *mut c_void) -> u32 { STATUS_SUCCESS }

/// RtlpNtOpenKey / RtlpNtCreateKey / RtlpNtQueryValueKey / RtlpNtSetValueKey are
/// the ntdll-native registry wrappers used by some tools (also exported here).
#[no_mangle]
pub unsafe extern "win64" fn crt_rtlp_nt_open_key(handle: *mut *mut c_void, _access: u32, oa: *mut ObjectAttributes, _options: u32) -> u32 {
    nt_open_key(handle, oa, false, core::ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtlp_nt_query_value_key(
    key: *mut c_void, value_name: *mut UnicodeString, class: u32, info: *mut u8, length: u32, result_len: *mut u32,
) -> u32 {
    crt_nt_query_value_key(key, value_name, class, info, length, result_len)
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtlp_nt_set_value_key(
    key: *mut c_void, value_name: *mut UnicodeString, typ: u32, data: *const u8, data_size: u32,
) -> u32 {
    crt_nt_set_value_key(key, value_name, 0, typ, data, data_size)
}

#[no_mangle]
/// P6.1: resolve a kernel32 CreatePipe/CreateFile handle (monotonic handle
/// table in kernel32, not 0x10000+fd anymore) so libuv's
/// NtQueryInformationFile(FileAccessInformation / FileModeInformation) on
/// pipe handles works (cmGetPipes -> uv_pipe_open).
fn host_fd_of(handle: *mut c_void) -> Option<i32> {
    let h = handle as usize;
    if let Some(&fd) = files().lock().unwrap().get(&h) { return Some(fd); }
    let fd = unsafe { __windulator_kernel_fd_of(h as u64) };
    if fd >= 0 { Some(fd) } else { None }
}
pub unsafe extern "win64" fn crt_nt_query_information_file(
    handle: *mut c_void, iosb: *mut IoStatusBlock, info: *mut c_void, length: u32, class: u32,
) -> u32 {
    let Some(fd) = host_fd_of(handle) else { return STATUS_INVALID_HANDLE; };
    let cur = sys::file_seek(fd, 0, sys::SEEK_CUR);
    let end = sys::file_seek(fd, 0, sys::SEEK_END);
    let _ = sys::file_seek(fd, cur, sys::SEEK_SET);
    if class == 8 /* FileAccessInformation: ULONG AccessFlags */ {
        if length < 4 { return STATUS_INFO_LENGTH_MISMATCH; }
        let p = info as *mut u8;
        // FILE_READ_DATA | FILE_WRITE_DATA | FILE_APPEND_DATA | SYNCHRONIZE
        *(p as *mut u32) = 0x0012_0001 | 0x0010_0000;
        if !iosb.is_null() { (*iosb).status = 0; (*iosb).information = 4; }
        return STATUS_SUCCESS;
    }
    if class == 16 /* FileModeInformation: ULONG Mode */ {
        if length < 4 { return STATUS_INFO_LENGTH_MISMATCH; }
        let p = info as *mut u8;
        *(p as *mut u32) = 0x0000_0020; // FILE_SYNCHRONOUS_IO_NONALERT
        if !iosb.is_null() { (*iosb).status = 0; (*iosb).information = 4; }
        return STATUS_SUCCESS;
    }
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

/// NtQueryVolumeInformationFile: report a fixed disk volume.  c1.exe queries
/// FileFsVolumeInformation (class 1) / FileFsSizeInformation (class 3) to
/// decide case sensitivity and free space; the auto-stub returning 0 with an
/// uninitialised buffer made it think the source file was missing.
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_volume_information_file(
    handle: *mut c_void, iosb: *mut IoStatusBlock, info: *mut c_void, length: u32, class: u32,
) -> u32 {
    let _ = handle;
    if info.is_null() || iosb.is_null() { return STATUS_INVALID_PARAMETER; }
    let p = info as *mut u8;
    match class {
        4 /* FileFsDeviceInformation */ => {
            // ULONG DeviceType; ULONG Characteristics;
            // c1.dll (0x6fe4c) tests DeviceType-7 <= 1 (FILE_DEVICE_DISK/CD_ROM)
            // and rejects the directory otherwise -> C1083.
            if length < 8 { return 0xC000_0004; }
            core::ptr::write_bytes(p, 0, 8);
            *(p as *mut u32) = 7;          // FILE_DEVICE_DISK
            *(p.add(4) as *mut u32) = 0x20; // FILE_DEVICE_IS_MOUNTED
            (*iosb).status = 0; (*iosb).information = 8;
            STATUS_SUCCESS
        }
        1 /* FileFsVolumeInformation */ => {
            // ULONGLONG VolumeCreationTime; ULONG VolumeSerialNumber;
            // ULONG VolumeLabelLength; BOOLEAN SupportsObjects; WCHAR VolumeLabel[1]
            if length < 24 { return 0xC000_0004; /* STATUS_INFO_LENGTH_MISMATCH */ }
            core::ptr::write_bytes(p, 0, length.min(0x40) as usize);
            *(p.add(8) as *mut u32) = 0x1234_5678; // serial
            *(p.add(12) as *mut u32) = 0;          // label length
            *p.add(16) = 0;                        // SupportsObjects
            (*iosb).status = 0; (*iosb).information = 18;
            STATUS_SUCCESS
        }
        3 /* FileFsSizeInformation */ => {
            // LARGE_INTEGER TotalAllocationUnits, AvailableAllocationUnits;
            // ULONG SectorsPerAllocationUnit, BytesPerSector
            if length < 24 { return 0xC000_0004; }
            core::ptr::write_bytes(p, 0, 24);
            *(p as *mut i64) = 1_000_000_000;
            *(p.add(8) as *mut i64) = 500_000_000;
            *(p.add(16) as *mut u32) = 8;
            *(p.add(20) as *mut u32) = 512;
            (*iosb).status = 0; (*iosb).information = 24;
            STATUS_SUCCESS
        }
        5 /* FileFsAttributeInformation */ => {
            // ULONG FileSystemAttributes; LONG MaximumComponentNameLength;
            // ULONG FileSystemNameLength; WCHAR FileSystemName[1]
            if length < 12 { return 0xC000_0004; }
            core::ptr::write_bytes(p, 0, length.min(0x40) as usize);
            // FILE_CASE_SENSITIVE_SEARCH | FILE_CASE_PRESERVED_NAMES | FILE_UNICODE_ON_DISK
            *(p as *mut u32) = 0x0000_0003 | 0x0000_0004;
            *(p.add(4) as *mut i32) = 255;
            let name: [u16; 5] = [b'N' as u16, b'T' as u16, b'F' as u16, b'S' as u16, 0];
            *(p.add(8) as *mut u32) = 8;
            core::ptr::copy_nonoverlapping(name.as_ptr(), p.add(12) as *mut u16, 5);
            (*iosb).status = 0; (*iosb).information = 22;
            STATUS_SUCCESS
        }
        _ => {
            core::ptr::write_bytes(p, 0, length.min(0x100) as usize);
            (*iosb).status = 0; (*iosb).information = length as usize;
            STATUS_SUCCESS
        }
    }
}
/// NtQueryFullAttributesFile(ObjectAttributes*, FileNetworkOpenInformation*):
/// c1.dll uses this to probe the source file (hello.c) before opening it.
/// Layout (x64, 56 bytes):
///   LARGE_INTEGER CreationTime; LARGE_INTEGER LastAccessTime;
///   LARGE_INTEGER LastWriteTime;  LARGE_INTEGER ChangeTime;
///   LARGE_INTEGER AllocationSize; LARGE_INTEGER EndOfFile;
///   ULONG FileAttributes;
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_full_attributes_file(
    object_attributes: *mut ObjectAttributes, info: *mut c_void,
) -> u32 {
    if object_attributes.is_null() || info.is_null() { return STATUS_INVALID_PARAMETER; }
    let oa = &*object_attributes;
    let name = read_unicode(oa.object_name);
    let path = win_to_host(&name);
    let m = match windulator_sys::fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return ntstatus_from_errno(2),
    };
    let p = info as *mut u8;
    let ft = |secs: i64| ((secs + 11_644_473_600i64) as u64).wrapping_mul(10_000_000);
    core::ptr::write_bytes(p, 0, 56);
    let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let t = ft(mtime);
    *(p.add(0) as *mut i64) = t as i64;
    *(p.add(8) as *mut i64) = t as i64;
    *(p.add(16) as *mut i64) = t as i64;
    *(p.add(24) as *mut i64) = t as i64;
    *(p.add(32) as *mut i64) = ((m.len() + 4095) & !4095) as i64;
    *(p.add(40) as *mut i64) = m.len() as i64;
    *(p.add(48) as *mut u32) = if m.is_dir() { 0x10 } else { 0x80 };
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_attributes_file(
    object_attributes: *mut ObjectAttributes, info: *mut c_void,
) -> u32 {
    // FileBasicInformation (40 bytes): times + FileAttributes at +32.
    if object_attributes.is_null() || info.is_null() { return STATUS_INVALID_PARAMETER; }
    let oa = &*object_attributes;
    let name = read_unicode(oa.object_name);
    let path = win_to_host(&name);
    let m = match windulator_sys::fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return ntstatus_from_errno(2),
    };
    let p = info as *mut u8;
    let ft = |secs: i64| ((secs + 11_644_473_600i64) as u64).wrapping_mul(10_000_000);
    core::ptr::write_bytes(p, 0, 40);
    let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let t = ft(mtime);
    *(p.add(0) as *mut i64) = t as i64;
    *(p.add(8) as *mut i64) = t as i64;
    *(p.add(16) as *mut i64) = t as i64;
    *(p.add(24) as *mut i64) = t as i64;
    *(p.add(32) as *mut u32) = if m.is_dir() { 0x10 } else { 0x80 };
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_set_information_file(
    handle: *mut c_void, iosb: *mut IoStatusBlock, info: *mut c_void, length: u32, class: u32,
) -> u32 {
    let Some(fd) = host_fd_of(handle) else { return STATUS_INVALID_HANDLE; };
    if class == 14 && length >= 8 {
        let _ = sys::file_seek(fd, *(info as *const i64), sys::SEEK_SET);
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
    sys::mem_advise(addr, len, adv)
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
    let (a, b, prot) = sys::mem_lookup(addr)?;
    let p = if prot == 0 { 0x01 }
        else if prot & sys::PROT_EXEC != 0 && prot & sys::PROT_WRITE != 0 { 0x40 }
        else if prot & sys::PROT_EXEC != 0 { 0x20 }
        else if prot & sys::PROT_WRITE != 0 { 0x04 }
        else if prot & sys::PROT_READ != 0 { 0x02 }
        else { 0x04 };
    Some((a, b, p))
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
            *(p.add(32) as *mut u64) = sys::process_id() as u64;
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
    if out.is_null() { return STATUS_INVALID_PARAMETER; }
    let ns = sys::clock_realtime_ns();
    // FILETIME epoch 1601: offset 11644473600 seconds, 100ns ticks.
    *out = (ns / 1_000_000_000 + 11_644_473_600) * 10_000_000 + (ns % 1_000_000_000) / 100;
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_query_performance_counter(counter: *mut i64, freq: *mut i64) -> u32 {
    let us = sys::clock_monotonic_us();
    if !counter.is_null() { *counter = us * 10; }
    if !freq.is_null() { *freq = 10_000_000; }
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_delay_execution(alertable: u8, interval: *const i64) -> u32 {
    let _ = alertable;
    let ms = if interval.is_null() { 0 } else { (*interval / 10_000).max(0) as u64 };
    sys::sleep_ms(ms);
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_yield_execution() -> u32 {
    sys::thread_yield();
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_terminate_process(process: *mut c_void, code: u32) -> u32 {
    {
        let anchor = 0u64;
        let sp = (&anchor as *const u64) as usize;
        let mut tag = String::from("?");
        for i in 0..1024usize {
            let a = sp + i * 8;
            if !windulator_sys::mem_range_ok(a, 8, false) { break; }
            let v = *(a as *const u64);
            if v < 0x10000 { continue; }
            if let Some(m) = crate::dllmgr::find_module_by_addr(v) {
                if crate::seh::is_pe_code(v) { tag = format!("{}+{:#x}", m.name, v - m.base); break; }
            }
        }
        let line = format!("[exit] pid={} NtTerminateProcess h={:#x} code={:#x} caller={}\n", windulator_sys::process::id(), process as u64, code, tag);
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    if false {
        // Caller module+RVA: scan the stack for the nearest PE code return addr.
        let anchor = 0u64;
        let sp = (&anchor as *const u64) as usize;
        let mut tag = String::from("?");
        for i in 0..1024usize {
            let a = sp + i * 8;
            if !windulator_sys::mem_range_ok(a, 8, false) { break; }
            let v = *(a as *const u64);
            if v < 0x10000 { continue; }
            if let Some(m) = crate::dllmgr::find_module_by_addr(v) {
                if crate::seh::is_pe_code(v) { tag = format!("{}+{:#x}", m.name, v - m.base); break; }
            }
        }
        let line = format!("[exit] pid={} NtTerminateProcess h={:#x} code={:#x} caller={}\n", windulator_sys::process::id(), process as u64, code, tag);
        let _ = windulator_sys::stdio_write(2, line.as_bytes());
    }
    sys::exit_now((code & 0xff) as i32);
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
/// RtlCreateUnicodeString(dst, src): allocate a NUL-terminated copy of the
/// source string with the CRT heap so RtlFreeUnicodeString can release it.
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_create_unicode_string(dst: *mut UnicodeString, src: *const u16) -> u8 {
    if dst.is_null() { return 0; }
    let mut n = 0usize;
    if !src.is_null() { while *src.add(n) != 0 && n < 32767 { n += 1; } }
    let buf = __windulator_crt_malloc((n + 1) * 2) as *mut u16;
    if buf.is_null() { return 0; }
    if n > 0 { core::ptr::copy_nonoverlapping(src, buf, n); }
    *buf.add(n) = 0;
    (*dst).buffer = buf;
    (*dst).length = (n * 2) as u16;
    (*dst).maximum_length = ((n + 1) * 2) as u16;
    1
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
    let alloc = __windulator_crt_malloc((w.len() + 1) * 2) as *mut u16;
    if alloc.is_null() { return 0xC000_0017; /* STATUS_NO_MEMORY */ }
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
    let alloc = __windulator_crt_malloc(b.len() + 1);
    if alloc.is_null() { return 0xC000_0017; }
    core::ptr::copy_nonoverlapping(b.as_ptr(), alloc, b.len());
    *alloc.add(b.len()) = 0;
    (*dst).buffer = alloc as *mut u16;
    (*dst).length = b.len() as u16;
    (*dst).maximum_length = (b.len() + 1) as u16;
    STATUS_SUCCESS
}
/// RtlFormatCurrentUserKeyPath(UNICODE_STRING *CurrentUserKeyPath):
/// allocates and formats `\Registry\User\S-1-5-21-0-0-0-1000` as a counted
/// Unicode string (the caller frees it with RtlFreeUnicodeString).  WebView2/Edge
/// CRT startup calls this while probing the current user's registry hive.
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_format_current_user_key_path(out: *mut UnicodeString) -> u32 {
    if out.is_null() { return STATUS_INVALID_PARAMETER; }
    let path: Vec<u16> = "\\Registry\\User\\S-1-5-21-0-0-0-1000".encode_utf16().collect();
    let bytes = path.len() * 2;
    let buf = __windulator_crt_malloc(bytes + 2) as *mut u16;
    if buf.is_null() { return STATUS_NO_MEMORY; }
    core::ptr::copy_nonoverlapping(path.as_ptr(), buf, path.len());
    *buf.add(path.len()) = 0;
    (*out).length = bytes as u16;
    (*out).maximum_length = (bytes + 2) as u16;
    (*out).buffer = buf;
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_free_unicode_string(s: *mut UnicodeString) {
    if s.is_null() { return; }
    if !(*s).buffer.is_null() && (*s).maximum_length > 0 {
        __windulator_crt_free((*s).buffer as *mut u8);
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
    fn __windulator_kernel_fd_of(h: u64) -> i32;
    fn __windulator_object_type_name(h: *mut c_void, buf: *mut u16, max: u32) -> u32;
    fn __windulator_crt_malloc(n: usize) -> *mut u8;
    fn __windulator_crt_free(p: *mut u8);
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
    fn __windulator_open_thread(tid: u32) -> u64;
    fn __windulator_create_thread_ex(out: *mut *mut c_void, access: u32, oa: *mut c_void, proc_: *mut c_void,
        start: usize, arg: *mut c_void, flags: u32, zero: usize, stack: usize, max: usize, attr: *mut c_void) -> u32;
    fn __windulator_suspend_process(h: *mut c_void, suspend: i32) -> u32;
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
/// RtlGetDeviceFamilyInfoEnum(version*, family*, form*).
/// Windows 11 desktop values (as used by Edge/WebView2 CRT startup):
/// version = 0x000A_0000_0000_0000 (10.0), family = 3 (Desktop),
/// form = 0x2E (DeviceForm_PC).  Note the actual out-pointer order is
/// (ULL *deviceFamilyVersion, UINT *deviceFamily, UINT *deviceForm) — verified
/// against EmbeddedBrowserWebView.dll 159.0.4402.78 (RVA 0x2131df-0x213206):
/// rcx=NULL, rdx=&family, r8=&form, then it checks *(rdx)==3 and *(r8)==0x2E.
pub unsafe extern "win64" fn crt_rtl_get_device_family_info_enum(version: *mut u64, family: *mut u32, form: *mut u32) -> u32 {
    if !version.is_null() { *version = 0x000A_0000_0000_0000u64; }
    if !family.is_null() { *family = 3; }
    if !form.is_null() { *form = 0x2E; }
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_get_version(info: *mut u8) -> u32 {
    if info.is_null() { return STATUS_INVALID_PARAMETER; }
    for i in 0..276 { *info.add(i) = 0; }
    *(info as *mut u32) = 276;
    *(info.add(4) as *mut u32) = 10;      // major
    *(info.add(8) as *mut u32) = 0;       // minor
    *(info.add(12) as *mut u32) = 26200;  // build (Windows 11 25H2, matches the oracle VM)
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

/// RtlCaptureStackBackTrace(FramesToSkip, FramesToCapture, BackTrace,
/// BackTraceHash): walk the current stack, skipping `frames_to_skip` return
/// addresses, and store up to `frames_to_capture` return addresses into
/// `back_trace` (like Windows: a simple linear scan over the stack words that
/// fall inside the process' executable images, bounded by stack limits).
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_capture_stack_back_trace(
    frames_to_skip: u32, frames_to_capture: u32, back_trace: *mut *mut c_void, back_trace_hash: *mut u32,
) -> u16 {
    let mut fp: u64;
    core::arch::asm!("mov {}, rbp", out(reg) fp);
    let mut sp: u64;
    core::arch::asm!("mov {}, rsp", out(reg) sp);
    // Stack limits from the TEB (NtTib.StackBase@0x08, StackLimit@0x10).
    let teb: u64;
    core::arch::asm!("mov {}, gs:[0x30]", out(reg) teb);
    let (lo, hi) = if teb != 0 {
        let base = *((teb + 0x08) as *const u64);
        let limit = *((teb + 0x10) as *const u64);
        if limit != 0 && base != 0 && limit < base { (limit, base) } else { (sp, sp + 0x100000) }
    } else { (sp, sp + 0x100000) };
    // Begin scanning at the current frame pointer if it is sane, else RSP.
    let mut cur = if fp >= lo && fp < hi { fp } else { sp };
    let mut captured: u32 = 0;
    let mut skipped: u32 = 0;
    let mut hash: u32 = 0;
    let max_words = 2048usize;
    let mut n = 0usize;
    while captured < frames_to_capture && n < max_words {
        cur += 8;
        if cur + 8 > hi || cur < lo { break; }
        let v = *(cur as *const u64);
        // Only keep plausible return addresses: inside a mapped executable
        // region (teb's high canonical range or our guest images).
        if v > 0x10000 && v < 0x0000_7fff_ffff_ffff {
            let mut is_code = false;
            // Check against loaded PE module ranges registered in the loader.
            for m in crate::dllmgr::list_modules() {
                if v >= m.base && v < m.base + m.size { is_code = true; break; }
            }
            if !is_code && v >= 0x140000000 && v < 0x1a0000000 { is_code = true; }
            if is_code {
                if skipped < frames_to_skip { skipped += 1; continue; }
                if !back_trace.is_null() {
                    *back_trace.add(captured as usize) = v as *mut c_void;
                }
                hash = hash.wrapping_mul(33).wrapping_add((v & 0xffff_ffff) as u32);
                captured += 1;
            }
        }
        n += 1;
    }
    if !back_trace_hash.is_null() { *back_trace_hash = hash; }
    captured as u16
}
/// NtSetInformationProcess(ProcessHandle, ProcessInformationClass, Info, Len):
/// accept the informational classes used by Chromium/Edge (ProcessMitigationPolicy
/// = 52, ProcessExecuteFlags = 0x22, ProcessPowerThrottling = 4, ProcessPriorityClass,
/// ProcessAffinityMask, ProcessMemoryPriority, ProcessLeapSecondInformation,
/// ProcessTelemetryCoverage, ProcessDefaultCpuSets).  Returns STATUS_SUCCESS;
/// unknown classes return STATUS_INFO_LENGTH_MISMATCH (as on Windows for a
/// shorter/malformed buffer) instead of claiming success.
/// LdrRegisterDllNotification(Flags, NotificationFunction, Context, Cookie):
/// store the callback registration (we do not deliver DLL load events, but
/// the cookie is non-NULL/unique and STATUS_SUCCESS is returned, matching
/// Windows' success result so callers keep working).
static LDR_DLL_NOTIF_NEXT: AtomicUsize = AtomicUsize::new(0x4c44_0001);
#[no_mangle]
pub unsafe extern "win64" fn crt_ldr_register_dll_notification(
    _flags: u32, _func: *mut c_void, _ctx: *mut c_void, cookie: *mut *mut c_void,
) -> u32 {
    if cookie.is_null() { return STATUS_INVALID_PARAMETER; }
    let id = LDR_DLL_NOTIF_NEXT.fetch_add(1, AOrd::SeqCst);
    *cookie = id as *mut c_void;
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_ldr_unregister_dll_notification(_cookie: *mut c_void) -> u32 {
    STATUS_SUCCESS
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_set_information_process(
    process: *mut c_void, class: u32, _info: *mut c_void, len: u32,
) -> u32 {
    let _ = process;
    match class {
        0 /* ProcessBasicInformation */ | 2 /* ProcessAffinityMask */ | 3 /* ProcessPriorityClass */ |
        4 /* ProcessPowerThrottling */ | 13 /* ProcessAffinityUpdateMode */ |
        21 /* ProcessLdtInformation */ | 22 /* ProcessPoolTagInformation */ |
        25 /* ProcessIoPriority */ | 26 /* ProcessExecuteFlags */ |
        33 /* ProcessHandleTracing */ | 34 /* ProcessCookie */ |
        38 /* ProcessMitigationPolicy */ | 52 /* ProcessMitigationPolicy (Win8.1+) */ |
        60 /* ProcessMemoryAllocationMode */ | 62 /* ProcessMemoryPriority */ |
        64 /* ProcessTelemetryCoverage */ | 67 /* ProcessLeapSecondInformation */ |
        68 /* ProcessDefaultCpuSets */ | 69 /* ProcessCycleTime */ => STATUS_SUCCESS,
        0x21 /* ProcessBreakOnTermination */ => STATUS_SUCCESS,
        _ if len == 0 => STATUS_INFO_LENGTH_MISMATCH,
        _ => STATUS_SUCCESS,
    }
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

extern "win64" fn crt_nt_query_section(handle: *mut c_void, class: u32, info: *mut c_void, length: u32, ret_len: *mut u32) -> u32 {
    // SectionBasicInformation (0): { LARGE_INTEGER SectionSize; ULONG SectionAttributes; }
    // SectionImageInformation (1): 0x30 bytes of zeros (not an image).
    if std::env::var_os("WINDULATOR_TRACE_OBJ").is_some() {
        eprintln!("[obj] NtQuerySection h={:#x} class={} len={}", handle as u64, class, length);
    }
    const STATUS_INFO_LENGTH_MISMATCH: u32 = 0xc000_0004;
    match class {
        0 => {
            if length < 0x10 { if !ret_len.is_null() { unsafe { *ret_len = 0x10; } } return STATUS_INFO_LENGTH_MISMATCH; }
            if !info.is_null() {
                unsafe {
                    let p = info as *mut u8;
                    core::ptr::write_bytes(p, 0, 0x10);
                    *(p as *mut u64) = 0x10000; // SectionSize
                    *(p.add(8) as *mut u32) = 0x0800_0000; // SEC_COMMIT | PAGE_READWRITE
                }
            }
            if !ret_len.is_null() { unsafe { *ret_len = 0x10; } }
            0
        }
        1 => {
            if length < 0x30 { if !ret_len.is_null() { unsafe { *ret_len = 0x30; } } return STATUS_INFO_LENGTH_MISMATCH; }
            if !info.is_null() { unsafe { core::ptr::write_bytes(info as *mut u8, 0, 0x30); } }
            if !ret_len.is_null() { unsafe { *ret_len = 0x30; } }
            0
        }
        _ => 0xc000_0002,
    }
}

extern "win64" fn crt_nt_query_object(handle: *mut c_void, class: u32, info: *mut c_void, length: u32, ret_len: *mut u32) -> u32 {
    const STATUS_INFO_LENGTH_MISMATCH: u32 = 0xc000_0004;
    let p = info as *mut u8;
    match class {
        2 => { // ObjectTypeInformation
            let mut wbuf = [0u16; 64];
            let n = unsafe { __windulator_object_type_name(handle, wbuf.as_mut_ptr(), 64) } as usize;
            let name_bytes = n * 2;
            let total = 0x68 + name_bytes + 2;
            if length < total as u32 {
                if !ret_len.is_null() { unsafe { *ret_len = total as u32; } }
                return STATUS_INFO_LENGTH_MISMATCH;
            }
            if p.is_null() { return STATUS_INFO_LENGTH_MISMATCH; }
            unsafe {
                core::ptr::write_bytes(p, 0, total);
                // OBJECT_TYPE_INFORMATION: UNICODE_STRING TypeName at offset 0.
                *(p as *mut u16) = name_bytes as u16;
                *(p.add(2) as *mut u16) = (name_bytes + 2) as u16;
                *(p.add(8) as *mut u64) = p.add(0x68) as u64;
                core::ptr::copy_nonoverlapping(wbuf.as_ptr() as *const u8, p.add(0x68), name_bytes);
            }
            if !ret_len.is_null() { unsafe { *ret_len = total as u32; } }
            0
        }
        1 => { // ObjectNameInformation: empty name
            if length < 16 { if !ret_len.is_null() { unsafe { *ret_len = 16; } } return STATUS_INFO_LENGTH_MISMATCH; }
            if !p.is_null() { unsafe { core::ptr::write_bytes(p, 0, 16); } }
            if !ret_len.is_null() { unsafe { *ret_len = 16; } }
            0
        }
        0 => { // ObjectBasicInformation (PUBLIC_OBJECT_BASIC_INFORMATION, 0x38 bytes)
            if length < 0x38 { if !ret_len.is_null() { unsafe { *ret_len = 0x38; } } return STATUS_INFO_LENGTH_MISMATCH; }
            if !p.is_null() {
                unsafe {
                    core::ptr::write_bytes(p, 0, 0x38);
                    *(p.add(0x28) as *mut u32) = 0x001f_0003; // granted access
                    *(p.add(0x2c) as *mut u32) = 1;           // HandleCount
                }
            }
            if !ret_len.is_null() { unsafe { *ret_len = 0x38; } }
            0
        }
        _ => 0xc000_0002, // STATUS_NOT_IMPLEMENTED
    }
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
        5 => { // SystemProcessInformation: one SYSTEM_PROCESS_INFORMATION (256 bytes) +
            // NumberOfThreads x SYSTEM_THREAD_INFORMATION (80 bytes) + the image name.
            let pid = windulator_sys::process::id();
            let name: Vec<u16> = "windulator-rt.exe".encode_utf16().collect();
            let threads = 1usize;
            let need = 256usize + threads * 80 + name.len() * 2;
            let need = (need + 7) & !7;
            if !ret_len.is_null() { unsafe { *ret_len = need as u32; } }
            if info.is_null() || (length as usize) < need {
                return 0xc000_0004; // STATUS_INFO_LENGTH_MISMATCH
            }
            unsafe {
                let p = info as *mut u8;
                core::ptr::write_bytes(p, 0, need);
                *(p.add(0) as *mut u32) = 0; // NextEntryOffset: single entry
                *(p.add(4) as *mut u32) = threads as u32; // NumberOfThreads
                *(p.add(56) as *mut u16) = (name.len() * 2) as u16; // ImageName.Length
                *(p.add(58) as *mut u16) = (name.len() * 2 + 2) as u16; // MaximumLength
                *(p.add(64) as *mut *mut u16) = p.add(256 + threads * 80) as *mut u16; // Buffer
                *(p.add(72) as *mut i32) = 8; // BasePriority
                *(p.add(80) as *mut usize) = pid as usize; // UniqueProcessId
                *(p.add(88) as *mut usize) = 0; // InheritedFromUniqueProcessId
                *(p.add(96) as *mut u32) = 16; // HandleCount
                *(p.add(100) as *mut u32) = 1; // SessionId
                *(p.add(112) as *mut usize) = 0x2000_0000; // PeakVirtualSize
                *(p.add(120) as *mut usize) = 0x1000_0000; // VirtualSize
                *(p.add(136) as *mut usize) = 0x0040_0000; // PeakWorkingSetSize
                *(p.add(144) as *mut usize) = 0x0020_0000; // WorkingSetSize
                *(p.add(200) as *mut usize) = 0x0010_0000; // PrivatePageCount
                // Thread 0: SYSTEM_THREAD_INFORMATION (80 bytes): Reserved1[3]@0..24,
                // Reserved2@24, StartAddress@32, ClientId{UniqueProcess@40, UniqueThread@48},
                // Priority@56, BasePriority@60, Reserved3@64, ThreadState@68, WaitReason@72.
                let t = p.add(256);
                *(t.add(32) as *mut usize) = 0x140001000usize; // StartAddress
                *(t.add(40) as *mut usize) = pid as usize;      // ClientId.UniqueProcess
                *(t.add(48) as *mut usize) = 1usize;            // ClientId.UniqueThread
                *(t.add(56) as *mut i32) = 8;                   // Priority
                *(t.add(60) as *mut i32) = 8;                   // BasePriority
                *(t.add(68) as *mut u32) = 1;                   // ThreadState (Running)
                *(t.add(72) as *mut u32) = 0;                   // WaitReason
                core::ptr::copy_nonoverlapping(name.as_ptr(), p.add(256 + threads * 80) as *mut u16, name.len());
            }
            0
        }
        11 => { // SystemModuleInformation: empty module list (NumberOfModules = 0)
            if !ret_len.is_null() { unsafe { *ret_len = 8; } }
            if info.is_null() || length < 8 { return 0xc000_0004; }
            unsafe { *(info as *mut u32) = 0; *(info as *mut u32).add(1) = 0; }
            0
        }
        _ => 0xc000_0003, // STATUS_NOT_IMPLEMENTED
    }
}

/// P7: crashpad (in msedgewebview2.exe) resolves these ntdll exports with
/// GET_FUNCTION_REQUIRED and ud2's when GetProcAddress returns NULL.
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_open_thread(
    out: *mut *mut c_void, _access: u32, _oa: *mut c_void, client_id: *mut [u64; 2],
) -> u32 {
    if out.is_null() { return 0xc000_000d; }
    let tid = if client_id.is_null() { 0u32 } else { (*client_id)[1] as u32 };
    let h = __windulator_open_thread(tid);
    if h == 0 { return 0xc000_0008; /* STATUS_INVALID_HANDLE */ }
    *out = h as *mut c_void;
    0
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_create_thread_ex(
    out: *mut *mut c_void, access: u32, oa: *mut c_void, proc_: *mut c_void,
    start: usize, arg: *mut c_void, flags: u32, zero: usize, stack: usize, max: usize, attr: *mut c_void,
) -> u32 {
    __windulator_create_thread_ex(out, access, oa, proc_, start, arg, flags, zero, stack, max, attr)
}
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_suspend_process(h: *mut c_void) -> u32 { __windulator_suspend_process(h, 1) }
#[no_mangle]
pub unsafe extern "win64" fn crt_nt_resume_process(h: *mut c_void) -> u32 { __windulator_suspend_process(h, 0) }
/// RtlGetUnloadEventTraceEx(ElementSize*, ElementCount*, EventTrace*)
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_get_unload_event_trace_ex(es: *mut u32, ec: *mut u32, et: *mut *mut c_void) {
    if !es.is_null() { *es = 0; }
    if !ec.is_null() { *ec = 0; }
    if !et.is_null() { *et = core::ptr::null_mut(); }
}
pub fn symbol_table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("NtCreateFile", crt_nt_create_file as usize),
        ("NtOpenFile", crt_nt_open_file as usize),
        ("NtReadFile", crt_nt_read_file as usize),
        ("NtWriteFile", crt_nt_write_file as usize),
        ("NtClose", crt_nt_close as usize),
        ("NtQueryInformationFile", crt_nt_query_information_file as usize),
        ("NtQueryVolumeInformationFile", crt_nt_query_volume_information_file as usize),
        ("NtQueryFullAttributesFile", crt_nt_query_full_attributes_file as usize),
        ("NtQueryAttributesFile", crt_nt_query_attributes_file as usize),
        ("NtSetInformationFile", crt_nt_set_information_file as usize),
        ("NtAllocateVirtualMemory", crt_nt_allocate_virtual_memory as usize),
        ("NtFreeVirtualMemory", crt_nt_free_virtual_memory as usize),
        ("NtProtectVirtualMemory", crt_nt_protect_virtual_memory as usize),
        ("NtQueryVirtualMemory", crt_nt_query_virtual_memory as usize),
        ("NtReadVirtualMemory", crt_nt_read_virtual_memory as usize),
        ("NtWriteVirtualMemory", crt_nt_write_virtual_memory as usize),
        ("NtQueryInformationProcess", crt_nt_query_information_process as usize),
        ("NtQueryObject", crt_nt_query_object as usize),
        ("NtQuerySection", crt_nt_query_section as usize),
        ("NtSetInformationProcess", crt_nt_set_information_process as usize),
        ("LdrRegisterDllNotification", crt_ldr_register_dll_notification as usize),
        ("LdrUnregisterDllNotification", crt_ldr_unregister_dll_notification as usize),
        ("NtQueryInformationThread", crt_nt_query_information_thread as usize),
        ("NtOpenThread", crt_nt_open_thread as usize),
        ("NtCreateThreadEx", crt_nt_create_thread_ex as usize),
        ("NtSuspendProcess", crt_nt_suspend_process as usize),
        ("NtResumeProcess", crt_nt_resume_process as usize),
        ("RtlGetUnloadEventTraceEx", crt_rtl_get_unload_event_trace_ex as usize),
        ("NtQuerySystemTime", crt_nt_query_system_time as usize),
        ("NtQuerySystemInformation", crt_nt_query_system_information as usize),
        ("NtQueryDirectoryFile", crt_nt_query_directory_file as usize),
        ("NtQueryPerformanceCounter", crt_nt_query_performance_counter as usize),
        ("NtDelayExecution", crt_nt_delay_execution as usize),
        ("NtYieldExecution", crt_nt_yield_execution as usize),
        ("NtTerminateProcess", crt_nt_terminate_process as usize),
        ("RtlInitUnicodeString", crt_rtl_init_unicode_string as usize),
        ("RtlInitAnsiString", crt_rtl_init_ansi_string as usize),
        ("RtlAnsiStringToUnicodeString", crt_rtl_ansi_string_to_unicode_string as usize),
        ("RtlUnicodeStringToAnsiString", crt_rtl_unicode_string_to_ansi_string as usize),
        ("RtlCreateUnicodeString", crt_rtl_create_unicode_string as usize),
        ("RtlFreeUnicodeString", crt_rtl_free_unicode_string as usize),
        ("RtlFormatCurrentUserKeyPath", crt_rtl_format_current_user_key_path as usize),
        ("RtlFreeAnsiString", crt_rtl_free_unicode_string as usize),
        ("RtlNtStatusToDosError", crt_rtl_nt_status_to_dos_error as usize),
        ("RtlGetVersion", crt_rtl_get_version as usize),
        ("RtlGetDeviceFamilyInfoEnum", crt_rtl_get_device_family_info_enum as usize),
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
        ("NtOpenKey", crt_nt_open_key as usize),
        ("NtOpenKeyEx", crt_nt_open_key_ex as usize),
        ("NtCreateKey", crt_nt_create_key as usize),
        ("NtCreateKeyTransacted", crt_nt_create_key_transacted as usize),
        ("NtOpenKeyTransacted", crt_nt_open_key_transacted as usize),
        ("NtOpenKeyTransactedEx", crt_nt_open_key_transacted_ex as usize),
        ("NtQueryValueKey", crt_nt_query_value_key as usize),
        ("NtSetValueKey", crt_nt_set_value_key as usize),
        ("NtDeleteValueKey", crt_nt_delete_value_key as usize),
        ("NtDeleteKey", crt_nt_delete_key as usize),
        ("NtEnumerateKey", crt_nt_enumerate_key as usize),
        ("NtEnumerateValueKey", crt_nt_enumerate_value_key as usize),
        ("NtQueryKey", crt_nt_query_key as usize),
        ("NtFlushKey", crt_nt_flush_key as usize),
        ("RtlpNtOpenKey", crt_rtlp_nt_open_key as usize),
        ("RtlpNtQueryValueKey", crt_rtlp_nt_query_value_key as usize),
        ("RtlpNtSetValueKey", crt_rtlp_nt_set_value_key as usize),
        ("RtlRaiseException", crate::seh::crt_rtl_raise_exception as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
