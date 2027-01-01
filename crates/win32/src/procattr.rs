//! P3.12 depth: STARTUPINFOEXW attribute lists (InitializeProcThreadAttributeList
//! / UpdateProcThreadAttribute / DeleteProcThreadAttributeList).  Attributes
//! are stored per list pointer so CreateProcessW can honour
//! PROC_THREAD_ATTRIBUTE_HANDLE_LIST (0x20002) and
//! PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES etc.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone)]
pub(crate) struct Attr { pub attr: usize, pub flags: u32, pub value: Vec<u8> }
static LISTS: std::sync::OnceLock<Mutex<HashMap<usize, Vec<Attr>>>> = std::sync::OnceLock::new();
fn lists() -> &'static Mutex<HashMap<usize, Vec<Attr>>> { LISTS.get_or_init(|| Mutex::new(HashMap::new())) }

/// InitializeProcThreadAttributeList(p, count, flags, size): first call with
/// p == NULL returns the required size; the second call initializes the list.
extern "win64" fn init_list(p: *mut c_void, count: u32, _flags: u32, size: *mut usize) -> i32 {
    let need = 0x40 + 0x30 * count as usize;
    if size.is_null() {
        crate::set_last_error_win(87 /* ERROR_INVALID_PARAMETER */);
        return 0;
    }
    if p.is_null() {
        // Size query: Windows returns FALSE with ERROR_INSUFFICIENT_BUFFER and
        // writes the required size (callers check GetLastError()).
        unsafe { *size = need; }
        crate::set_last_error_win(122 /* ERROR_INSUFFICIENT_BUFFER */);
        return 0;
    }
    if unsafe { *size } < need {
        unsafe { *size = need; }
        crate::set_last_error_win(122);
        return 0;
    }
    lists().lock().unwrap().insert(p as usize, Vec::new());
    1
}
extern "win64" fn update_attr(p: *mut c_void, flags: u32, attr: usize, val: *mut c_void, size: usize, prev: *mut c_void, retsize: *mut usize) -> i32 {
    if p.is_null() {
        crate::set_last_error_win(87);
        return 0;
    }
    let mut g = lists().lock().unwrap();
    let Some(v) = g.get_mut(&(p as usize)) else { crate::set_last_error_win(87); return 0; };
    if !prev.is_null() {
        if let Some(old) = v.iter().find(|a| a.attr == attr) { unsafe { core::ptr::copy_nonoverlapping(old.value.as_ptr(), prev as *mut u8, old.value.len().min(size)); } }
    }
    if !retsize.is_null() { unsafe { *retsize = v.iter().find(|a| a.attr == attr).map(|a| a.value.len()).unwrap_or(0); } }
    if attr == 0 { // PROC_THREAD_ATTRIBUTE_NUMBER mask: attribute 0 clears
        v.retain(|a| a.attr != 0);
        return 1;
    }
    let data = if val.is_null() || size == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(val as *const u8, size).to_vec() } };
    if let Some(a) = v.iter_mut().find(|a| a.attr == attr) { a.flags = flags; a.value = data; } else { v.push(Attr { attr, flags, value: data }); }
    1
}
extern "win64" fn delete_list(p: *mut c_void) { if !p.is_null() { lists().lock().unwrap().remove(&(p as usize)); } }

pub fn table() -> Vec<(&'static str, usize)> {
    vec![
        ("InitializeProcThreadAttributeList", init_list as usize),
        ("UpdateProcThreadAttribute", update_attr as usize),
        ("DeleteProcThreadAttributeList", delete_list as usize),
    ]
}
/// PROC_THREAD_ATTRIBUTE_HANDLE_LIST (0x20002): list of handles to inherit.
pub fn handle_list(list: usize) -> Option<Vec<u64>> {
    let g = lists().lock().unwrap();
    let v = g.get(&list)?;
    let a = v.iter().find(|a| a.attr == 0x20002)?;
    let mut out = Vec::new();
    for c in a.value.chunks_exact(8) { out.push(u64::from_le_bytes(c.try_into().unwrap())); }
    Some(out)
}
/// True if the attribute list has any attribute set.
pub fn has_attr(list: usize, attr: usize) -> bool {
    lists().lock().unwrap().get(&list).map(|v| v.iter().any(|a| a.attr == attr)).unwrap_or(false)
}
