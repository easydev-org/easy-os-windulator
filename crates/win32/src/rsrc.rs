//! PE resource directory parser and Win32 resource APIs.
//!
//! `FindResource*` / `LoadResource` / `LockResource` / `SizeofResource` and the
//! `LoadString*` / `LoadIcon*` / `LoadCursor*` / `LoadBitmap*` / `LoadMenu*` /
//! `LoadImage*` wrappers resolve resources from the mapped image at its load
//! address (the PE headers remain mapped read-only, so the resource tree is
//! walked in place).

use core::ffi::c_void;
use std::collections::HashMap;

type HMODULE = u64;
type HANDLE = *mut c_void;

pub const RT_ICON: u32 = 3;
pub const RT_CURSOR: u32 = 1;
pub const RT_BITMAP: u32 = 2;
pub const RT_MENU: u32 = 4;
pub const RT_STRING: u32 = 6;
pub const RT_GROUP_CURSOR: u32 = 12;
pub const RT_GROUP_ICON: u32 = 14;

unsafe fn rd16(p: *const u8) -> u16 { *(p as *const u16) }
unsafe fn rd32(p: *const u8) -> u32 { *(p as *const u32) }

fn main_base() -> u64 { crate::dllmgr::main_base() }

/// Resolve a module handle (NULL = main image; low 32-bit data pointer from
/// `LoadString`-style APIs is also accepted) to the mapped image base.
fn module_base(h: HMODULE) -> u64 {
    if h == 0 { return main_base(); }
    if crate::dllmgr::find_module_by_base(h).is_some() { return h; }
    // Synthetic kernel32/user32 bases map to the main image for resources.
    main_base()
}

/// Resource directory root RVA from the mapped PE headers.
unsafe fn resource_root(base: u64) -> Option<(u64, u64)> {
    if base == 0 { return None; }
    let b = base as *const u8;
    if rd16(b) != 0x5a4d { return None; }
    let e_lfanew = rd32(b.add(0x3c)) as usize;
    if rd32(b.add(e_lfanew)) != 0x0000_4550 { return None; }
    let opt = e_lfanew + 24;
    let num_dirs = rd32(b.add(opt + 108)) as usize;
    if num_dirs <= 2 { return None; }
    let rsrc_rva = rd32(b.add(opt + 112 + 2 * 8));
    let rsrc_size = rd32(b.add(opt + 112 + 2 * 8 + 4));
    if rsrc_rva == 0 { None } else { Some((base + rsrc_rva as u64, rsrc_size as u64)) }
}

#[derive(Clone, Copy)]
struct DirEntry { name_or_id: u32, is_name: bool, offset: u32, is_dir: bool }

unsafe fn dir_entries(dir: u64) -> Vec<DirEntry> {
    let mut out = Vec::new();
    let d = dir as *const u8;
    let n_named = rd16(d.add(12)) as usize;
    let n_id = rd16(d.add(14)) as usize;
    for i in 0..(n_named + n_id) {
        let e = d.add(16 + i * 8);
        let name = rd32(e);
        let off = rd32(e.add(4));
        out.push(DirEntry {
            name_or_id: name,
            is_name: name & 0x8000_0000 != 0,
            offset: off & 0x7fff_ffff,
            is_dir: off & 0x8000_0000 != 0,
        });
    }
    out
}

/// Compare a directory entry's name with `want` (case-insensitive).
unsafe fn entry_matches_name(root: u64, name_field: u32, want: &str) -> bool {
    let p = (root + (name_field & 0x7fff_ffff) as u64) as *const u8;
    let len = rd16(p) as usize;
    let chars = p.add(2) as *const u16;
    let s = String::from_utf16_lossy(core::slice::from_raw_parts(chars, len));
    s.eq_ignore_ascii_case(want)
}

/// Walk the resource tree for (type, name, language).  `typ`/`name` are either
/// integer ids or string names.  Returns the IMAGE_RESOURCE_DATA_ENTRY address.
unsafe fn find_entry(root: u64, typ: &ResId, name: &ResId, lang: u32) -> Option<u64> {
    let level1 = dir_entries(root);
    let mut e1 = None;
    for e in &level1 {
        let ok = match typ {
            ResId::Id(id) => !e.is_name && e.name_or_id == *id,
            ResId::Name(s) => e.is_name && entry_matches_name(root, e.name_or_id, s),
        };
        if ok { e1 = Some(*e); break; }
    }
    let e1 = e1?;
    if !e1.is_dir { return None; }
    let dir2 = root + e1.offset as u64;
    let level2 = dir_entries(dir2);
    let mut e2 = None;
    for e in &level2 {
        let ok = match name {
            ResId::Id(id) => !e.is_name && e.name_or_id == *id,
            ResId::Name(s) => e.is_name && entry_matches_name(root, e.name_or_id, s),
        };
        if ok { e2 = Some(*e); break; }
    }
    let e2 = e2?;
    if !e2.is_dir { return None; }
    let dir3 = root + e2.offset as u64;
    let level3 = dir_entries(dir3);
    let mut e3 = None;
    for e in &level3 {
        if !e.is_name && (lang == 0 || e.name_or_id == lang) { e3 = Some(*e); break; }
    }
    let e3 = e3.or_else(|| level3.first().copied())?;
    if e3.is_dir { return None; }
    Some(root + e3.offset as u64)
}

#[derive(Clone)]
pub enum ResId { Id(u32), Name(String) }

unsafe fn id_from_ptr_w(p: *const u16) -> ResId {
    if p.is_null() { return ResId::Id(0); }
    // Low word < 0x10000: integer resource id encoded in the pointer.
    if (p as usize) < 0x10000 { return ResId::Id(p as usize as u32); }
    let mut n = 0usize;
    while *p.add(n) != 0 && n < 512 { n += 1; }
    ResId::Name(String::from_utf16_lossy(core::slice::from_raw_parts(p, n)))
}
unsafe fn id_from_ptr_a(p: *const u8) -> ResId {
    if p.is_null() { return ResId::Id(0); }
    if (p as usize) < 0x10000 { return ResId::Id(p as usize as u32); }
    let mut n = 0usize;
    while *p.add(n) != 0 && n < 512 { n += 1; }
    ResId::Name(String::from_utf8_lossy(core::slice::from_raw_parts(p, n)).into_owned())
}

/// (data pointer, size) for a resource data entry.
unsafe fn data_entry(root: u64, base: u64, de: u64) -> (u64, u32) {
    let d = de as *const u8;
    let data_rva = rd32(d);
    let size = rd32(d.add(4));
    let _ = root;
    (base + data_rva as u64, size)
}

fn find_res(base: u64, typ: ResId, name: ResId) -> Option<(u64, u32)> {
    unsafe {
        let (root, _size) = resource_root(base)?;
        let de = find_entry(root, &typ, &name, 0)?;
        Some(data_entry(root, base, de))
    }
}

/// FindResourceW(hModule, lpName, lpType) -> HRSRC (pointer to the data entry).
#[no_mangle]
pub extern "win64" fn crt_find_resource_w(hmodule: HMODULE, name: *const u16, typ: *const u16) -> u64 {
    unsafe {
        let base = module_base(hmodule);
        let (root, _) = match resource_root(base) { Some(x) => x, None => return 0 };
        let t = id_from_ptr_w(typ);
        let n = id_from_ptr_w(name);
        match find_entry(root, &t, &n, 0) { Some(de) => de, None => 0 }
    }
}
#[no_mangle]
pub extern "win64" fn crt_find_resource_a(hmodule: HMODULE, name: *const u8, typ: *const u8) -> u64 {
    unsafe {
        let base = module_base(hmodule);
        let (root, _) = match resource_root(base) { Some(x) => x, None => return 0 };
        let t = id_from_ptr_a(typ);
        let n = id_from_ptr_a(name);
        match find_entry(root, &t, &n, 0) { Some(de) => de, None => 0 }
    }
}
#[no_mangle]
pub extern "win64" fn crt_find_resource_ex_w(hmodule: HMODULE, name: *const u16, typ: *const u16, lang: u16) -> u64 {
    unsafe {
        let base = module_base(hmodule);
        let (root, _) = match resource_root(base) { Some(x) => x, None => return 0 };
        let t = id_from_ptr_w(typ);
        let n = id_from_ptr_w(name);
        match find_entry(root, &t, &n, lang as u32) { Some(de) => de, None => 0 }
    }
}
#[no_mangle]
pub extern "win64" fn crt_find_resource_ex_a(hmodule: HMODULE, name: *const u8, typ: *const u8, lang: u16) -> u64 {
    unsafe {
        let base = module_base(hmodule);
        let (root, _) = match resource_root(base) { Some(x) => x, None => return 0 };
        let t = id_from_ptr_a(typ);
        let n = id_from_ptr_a(name);
        match find_entry(root, &t, &n, lang as u32) { Some(de) => de, None => 0 }
    }
}
#[no_mangle]
pub extern "win64" fn crt_load_resource(hmodule: HMODULE, hrsrc: u64) -> HANDLE {
    // P1: on Windows LoadResource returns the resource data pointer itself for
    // image resources (LockResource is a no-op returning the handle).  MSVC
    // tools (cl.exe) call LoadResource and dereference the result directly;
    // returning the IMAGE_RESOURCE_DATA_ENTRY pointer instead made them read
    // the entry struct as string data.
    let _ = hmodule;
    if hrsrc == 0 { return core::ptr::null_mut(); }
    unsafe {
        let de = hrsrc;
        let data_rva = rd32(de as *const u8) as u64;
        let mut img = main_base();
        for m in crate::dllmgr::list_modules() {
            if de >= m.base && de < m.base + m.size { img = m.base; break; }
        }
        (img + data_rva) as HANDLE
    }
}
#[no_mangle]
pub extern "win64" fn crt_lock_resource(hres: HANDLE) -> *mut c_void {
    if hres.is_null() { return core::ptr::null_mut(); }
    unsafe {
        let de = hres as u64;
        let data_rva = rd32(de as *const u8) as u64;
        let base = main_base();
        // Resource RVAs are relative to the image that owns the resource; find
        // the module whose headers contain the data entry pointer.
        let mut img = base;
        for m in crate::dllmgr::list_modules() {
            if de >= m.base && de < m.base + m.size { img = m.base; break; }
        }
        (img + data_rva) as *mut c_void
    }
}
#[no_mangle]
pub extern "win64" fn crt_sizeof_resource(hmodule: HMODULE, hrsrc: u64) -> u32 {
    let _ = hmodule;
    if hrsrc == 0 { return 0; }
    unsafe { rd32((hrsrc as *const u8).add(4)) }
}

/// LoadStringW(hInst, uID, lpBuffer, cchBufferMax): RT_STRING block
/// `id/16 + 1`, entry `id%16`; each entry is a length-prefixed UTF-16 string.
#[no_mangle]
pub extern "win64" fn crt_load_string_w(hinst: HMODULE, id: u32, buf: *mut u16, max: i32) -> i32 {
    if buf.is_null() || max <= 0 { return 0; }
    let block = id / 16 + 1;
    let idx = (id % 16) as usize;
    let base = module_base(hinst);
    let (data, size) = match find_res(base, ResId::Id(RT_STRING), ResId::Id(block)) {
        Some(x) => x,
        None => { unsafe { *buf = 0; } return 0; }
    };
    unsafe {
        let p = data as *const u8;
        let mut off = 0usize;
        for i in 0..16 {
            if off + 2 > size as usize { break; }
            let len = rd16(p.add(off)) as usize;
            let start = off + 2;
            if i == idx {
                if start + len * 2 > size as usize { break; }
                let n = len.min(max as usize - 1);
                core::ptr::copy_nonoverlapping(p.add(start) as *const u16, buf, n);
                *buf.add(n) = 0;
                return n as i32;
            }
            off = start + len * 2;
        }
        *buf = 0;
    }
    0
}
#[no_mangle]
pub extern "win64" fn crt_load_string_a(hinst: HMODULE, id: u32, buf: *mut u8, max: i32) -> i32 {
    if buf.is_null() || max <= 0 { return 0; }
    let mut w = vec![0u16; 1024];
    let n = crt_load_string_w(hinst, id, w.as_mut_ptr(), w.len() as i32);
    if n <= 0 { unsafe { *buf = 0; } return 0; }
    let s = String::from_utf16_lossy(&w[..n as usize]);
    let b = s.as_bytes();
    let m = b.len().min(max as usize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(b.as_ptr(), buf, m);
        *buf.add(m) = 0;
    }
    m as i32
}

fn load_resource_ptr(hmodule: HMODULE, name: *const u16, typ: *const u16) -> u64 {
    let h = crt_find_resource_w(hmodule, name, typ);
    if h == 0 { return 0; }
    let de = unsafe { crt_lock_resource(h as HANDLE) };
    de as u64
}
#[no_mangle]
pub extern "win64" fn crt_load_icon_w(hmodule: HMODULE, name: *const u16) -> u64 {
    load_resource_ptr(hmodule, name, RT_GROUP_ICON as *const u16)
}
#[no_mangle]
pub extern "win64" fn crt_load_icon_a(hmodule: HMODULE, name: *const u8) -> u64 {
    let h = crt_find_resource_a(hmodule, name, RT_GROUP_ICON as *const u8);
    if h == 0 { return 0; }
    unsafe { crt_lock_resource(h as HANDLE) as u64 }
}
#[no_mangle]
pub extern "win64" fn crt_load_cursor_w(hmodule: HMODULE, name: *const u16) -> u64 {
    load_resource_ptr(hmodule, name, RT_GROUP_CURSOR as *const u16)
}
#[no_mangle]
pub extern "win64" fn crt_load_cursor_a(hmodule: HMODULE, name: *const u8) -> u64 {
    let h = crt_find_resource_a(hmodule, name, RT_GROUP_CURSOR as *const u8);
    if h == 0 { return 0; }
    unsafe { crt_lock_resource(h as HANDLE) as u64 }
}
#[no_mangle]
pub extern "win64" fn crt_load_bitmap_w(hmodule: HMODULE, name: *const u16) -> u64 {
    load_resource_ptr(hmodule, name, RT_BITMAP as *const u16)
}
#[no_mangle]
pub extern "win64" fn crt_load_bitmap_a(hmodule: HMODULE, name: *const u8) -> u64 {
    let h = crt_find_resource_a(hmodule, name, RT_BITMAP as *const u8);
    if h == 0 { return 0; }
    unsafe { crt_lock_resource(h as HANDLE) as u64 }
}
#[no_mangle]
pub extern "win64" fn crt_load_menu_w(hmodule: HMODULE, name: *const u16) -> u64 {
    load_resource_ptr(hmodule, name, RT_MENU as *const u16)
}
#[no_mangle]
pub extern "win64" fn crt_load_menu_a(hmodule: HMODULE, name: *const u8) -> u64 {
    let h = crt_find_resource_a(hmodule, name, RT_MENU as *const u8);
    if h == 0 { return 0; }
    unsafe { crt_lock_resource(h as HANDLE) as u64 }
}
/// LoadImageW(hInst, name, type, cx, cy, fuLoad): for RT_ICON/RT_CURSOR/
/// RT_BITMAP returns a pointer to the raw resource; LR_LOADFROMFILE is not
/// needed for resource-backed images.
#[no_mangle]
pub extern "win64" fn crt_load_image_w(hinst: HMODULE, name: *const u16, typ: u32, _cx: i32, _cy: i32, _flags: u32) -> u64 {
    load_resource_ptr(hinst, name, typ as *const u16)
}
#[no_mangle]
pub extern "win64" fn crt_load_image_a(hinst: HMODULE, name: *const u8, typ: u32, _cx: i32, _cy: i32, _flags: u32) -> u64 {
    let h = crt_find_resource_a(hinst, name, typ as *const u8);
    if h == 0 { return 0; }
    unsafe { crt_lock_resource(h as HANDLE) as u64 }
}

/// Enumerate resource names of a given type (for tests/diagnostics):
/// returns the number of ids written to `ids` (up to `max`).
#[no_mangle]
pub extern "win64" fn crt_enum_resource_ids(hmodule: HMODULE, typ: u32, ids: *mut u32, max: u32) -> u32 {
    unsafe {
        let base = module_base(hmodule);
        let (root, _) = match resource_root(base) { Some(x) => x, None => return 0 };
        let level1 = dir_entries(root);
        let mut dir2 = None;
        for e in &level1 {
            if !e.is_name && e.name_or_id == typ { dir2 = Some(root + e.offset as u64); break; }
        }
        let dir2 = match dir2 { Some(d) => d, None => return 0 };
        let level2 = dir_entries(dir2);
        let mut n = 0u32;
        for e in level2 {
            if e.is_name { continue; }
            if n < max && !ids.is_null() { *ids.add(n as usize) = e.name_or_id; }
            n += 1;
        }
        n
    }
}


/// Raw (pointer, size) for an RT_DIALOG template given a module handle and a
/// resource id or name pointer (low word < 0x10000 = integer id).  Used by the
/// dialog manager in win32k to build real dialog windows.
pub fn dialog_template(hmodule: HMODULE, name: *const u16) -> Option<(*const u8, u32)> {
    unsafe {
        let base = module_base(hmodule);
        let (root, _) = resource_root(base)?;
        let n = if name.is_null() { ResId::Id(0) }
                else if (name as usize) < 0x10000 { ResId::Id(name as usize as u32) }
                else { id_from_ptr_w(name) };
        let de = find_entry(root, &ResId::Id(5), &n, 0)?;
        let (ptr, size) = data_entry(root, base, de);
        Some((ptr as *const u8, size))
    }
}

/// Raw (pointer, size) for a resource of arbitrary type id (e.g. 9 =
/// RT_ACCELERATOR) given a module handle and a resource id or name pointer.
pub fn raw_resource(hmodule: HMODULE, typ_id: u32, name: *const u16) -> Option<(*const u8, u32)> {
    unsafe {
        let base = module_base(hmodule);
        let (root, _) = resource_root(base)?;
        let n = if name.is_null() { ResId::Id(0) }
                else if (name as usize) < 0x10000 { ResId::Id(name as usize as u32) }
                else { id_from_ptr_w(name) };
        let de = find_entry(root, &ResId::Id(typ_id), &n, 0)?;
        let (ptr, size) = data_entry(root, base, de);
        Some((ptr as *const u8, size))
    }
}

pub fn extra_kernel32() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for (n, a) in [
        ("FindResourceW", crt_find_resource_w as usize),
        ("FindResourceA", crt_find_resource_a as usize),
        ("FindResourceExW", crt_find_resource_ex_w as usize),
        ("FindResourceExA", crt_find_resource_ex_a as usize),
        ("LoadResource", crt_load_resource as usize),
        ("LockResource", crt_lock_resource as usize),
        ("SizeofResource", crt_sizeof_resource as usize),
    ] { m.insert(n.to_string(), a as u64); }
    m
}
