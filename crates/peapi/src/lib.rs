//! windulator-peapi — shared Win64 ABI types and helpers (phase 0).
//!
//! Defines the handful of Win32 typedefs/structures used by the kernel32 /
//! user32 reimplementation, matching the Microsoft x64 ABI:
//!   * `HANDLE`/`DWORD`/`WORD`/`BYTE`/`BOOL`/`LPVOID`/`LPCVOID`/`SIZE_T`
//!   * `LARGE_INTEGER`, `FILETIME`, `SYSTEMTIME`, `OVERLAPPED` (minimal),
//!   * standard handle values (STD_INPUT/OUTPUT/ERROR_HANDLE),
//!   * error codes (ERROR_SUCCESS, ERROR_FILE_NOT_FOUND, ...).

pub type BOOL = i32;
pub type BYTE = u8;
pub type WORD = u16;
pub type DWORD = u32;
pub type QWORD = u64;
pub type LONG = i32;
pub type ULONG = u32;
pub type HANDLE = *mut core::ffi::c_void;
pub type HMODULE = *mut core::ffi::c_void;
pub type HWND = *mut core::ffi::c_void;
pub type LPVOID = *mut core::ffi::c_void;
pub type LPCVOID = *const core::ffi::c_void;
pub type LPSTR = *mut u8;
pub type LPCSTR = *const u8;
pub type LPWSTR = *mut u16;
pub type LPCWSTR = *const u16;
pub type SIZE_T = usize;
pub type INT = i32;
pub type UINT = u32;

pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;

pub const STD_INPUT_HANDLE: DWORD = -10i32 as u32;
pub const STD_OUTPUT_HANDLE: DWORD = -11i32 as u32;
pub const STD_ERROR_HANDLE: DWORD = -12i32 as u32;

pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;
pub const INVALID_HANDLE_VALUE_U64: u64 = u64::MAX;

pub const ERROR_SUCCESS: DWORD = 0;
pub const ERROR_FILE_NOT_FOUND: DWORD = 2;
pub const ERROR_PATH_NOT_FOUND: DWORD = 3;
pub const ERROR_ACCESS_DENIED: DWORD = 5;
pub const ERROR_INVALID_HANDLE: DWORD = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: DWORD = 8;
pub const ERROR_INVALID_PARAMETER: DWORD = 87;
pub const ERROR_INSUFFICIENT_BUFFER: DWORD = 122;
pub const ERROR_MOD_NOT_FOUND: DWORD = 126;
pub const ERROR_PROC_NOT_FOUND: DWORD = 127;

pub const GENERIC_READ: DWORD = 0x8000_0000;
pub const GENERIC_WRITE: DWORD = 0x4000_0000;

pub const CREATE_NEW: DWORD = 1;
pub const CREATE_ALWAYS: DWORD = 2;
pub const OPEN_EXISTING: DWORD = 3;
pub const OPEN_ALWAYS: DWORD = 4;
pub const TRUNCATE_EXISTING: DWORD = 5;

pub const FILE_ATTRIBUTE_NORMAL: DWORD = 0x80;

pub const MEM_COMMIT: DWORD = 0x1000;
pub const MEM_RESERVE: DWORD = 0x2000;
pub const MEM_RELEASE: DWORD = 0x8000;
pub const MEM_FREE: DWORD = 0x10000;
pub const PAGE_NOACCESS: DWORD = 0x01;
pub const PAGE_READONLY: DWORD = 0x02;
pub const PAGE_READWRITE: DWORD = 0x04;
pub const PAGE_EXECUTE_READ: DWORD = 0x20;
pub const PAGE_EXECUTE_READWRITE: DWORD = 0x40;

/// Win32 `SYSTEMTIME` (16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct SYSTEMTIME {
    pub wYear: WORD,
    pub wMonth: WORD,
    pub wDayOfWeek: WORD,
    pub wDay: WORD,
    pub wHour: WORD,
    pub wMinute: WORD,
    pub wSecond: WORD,
    pub wMilliseconds: WORD,
}

/// Win32 `FILETIME` (100-ns intervals since 1601-01-01).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct FILETIME {
    pub dwLowDateTime: DWORD,
    pub dwHighDateTime: DWORD,
}

impl FILETIME {
    pub fn from_unix_ms(ms: u64) -> Self {
        // 1601-01-01 to 1970-01-01 = 11644473600 seconds
        let ticks = ms.saturating_add(11_644_473_600_000).saturating_mul(10_000);
        FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }
    }
    pub fn to_u64(&self) -> u64 {
        ((self.dwHighDateTime as u64) << 32) | self.dwLowDateTime as u64
    }
}

/// Helper: decode a UTF-16 NUL-terminated string from a raw pointer.
pub unsafe fn wstr_to_string(p: LPCWSTR) -> String {
    if p.is_null() { return String::new(); }
    let mut len = 0usize;
    while *p.add(len) != 0 { len += 1; }
    let slice = core::slice::from_raw_parts(p, len);
    String::from_utf16_lossy(slice)
}

pub unsafe fn cstr_to_string(p: LPCSTR) -> String {
    if p.is_null() { return String::new(); }
    let mut len = 0usize;
    while *p.add(len) != 0 { len += 1; }
    let slice = core::slice::from_raw_parts(p, len);
    String::from_utf8_lossy(slice).into_owned()
}
