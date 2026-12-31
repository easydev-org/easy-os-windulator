//! MSVC C++ runtime ABI surface (`msvcp140.dll`, `concrt140.dll`).
//!
//! Rust implementations of the C++ standard library runtime exports used by
//! MSVC `/MD` binaries: `std::ios_base` / `basic_ios` / `basic_ostream` /
//! `basic_istream` / `basic_iostream` / `basic_streambuf` (char), the
//! `_Mtx_*` / `_Cnd_*` / `_Thrd_*` C thread ABI, the standard stream objects
//! `cout`/`cerr`/`clog`/`cin`, and a table covering the recorded real export
//! names where not-yet-implemented entries map to a generic stub.

#![allow(non_snake_case)]
#![allow(static_mut_refs)]

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::{Condvar, Mutex, OnceLock};

use windulator_sys::libc::{write, read, gettid};
// P1: MSVC C++ runtime objects are freed by guest code through the CRT's
// free() (ucrtbase/api-ms-win-crt-heap), which is windulator-msvcrt's
// crt_free (16-byte header allocator).  Allocate through the same allocator
// so the two sides agree on the block layout (declared in the extern "C"
// block above).
#[inline] unsafe fn malloc(n: usize) -> *mut u8 { __windulator_crt_malloc(n) }
#[inline] unsafe fn calloc(n: usize, sz: usize) -> *mut u8 { __windulator_crt_calloc(n, sz) }
#[inline] unsafe fn free(p: *mut u8) { __windulator_crt_free(p) }

#[inline]
unsafe fn r64(p: *const u8, off: usize) -> u64 { *(p.add(off) as *const u64) }
#[inline]
unsafe fn w64(p: *mut u8, off: usize, v: u64) { *(p.add(off) as *mut u64) = v; }
#[inline]
unsafe fn r32(p: *const u8, off: usize) -> u32 { *(p.add(off) as *const u32) }
#[inline]
unsafe fn w32(p: *mut u8, off: usize, v: u32) { *(p.add(off) as *mut u32) = v; }

unsafe fn cstr(p: *const u8) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize;
    while *p.add(n) != 0 { n += 1; }
    String::from_utf8_lossy(core::slice::from_raw_parts(p, n)).into_owned()
}

extern "C" {
    fn __windulator_cpp_spawn(start: usize, param: usize) -> u32;
    fn __windulator_cpp_exit_thread(code: u32) -> !;
    fn __windulator_cpp_thread_done(tid: u32) -> i32;
    fn __windulator_crt_stdout_write(p: *const u8, n: usize) -> usize;
    fn __windulator_crt_stderr_write(p: *const u8, n: usize) -> usize;
    fn __windulator_crt_abort_msg(p: *const u8) -> !;
    fn __windulator_crt_fopen(name: *const u8, mode: *const u8) -> *mut c_void;
    fn __windulator_crt_malloc(n: usize) -> *mut u8;
    fn __windulator_crt_calloc(n: usize, sz: usize) -> *mut u8;
    fn __windulator_crt_free(p: *mut u8);
    fn __windulator_crt_realloc(p: *mut u8, n: usize) -> *mut u8;
}

pub(crate) unsafe fn fatal(msg: &str) -> ! {
    let mut b = msg.as_bytes().to_vec();
    b.push(0);
    __windulator_crt_abort_msg(b.as_ptr());
}

// ---- MSVC C thread ABI (_Mtx_* / _Cnd_* / _Thrd_*) --------------------------

#[derive(Default)]
struct MtxRec { owner: u32, count: u32, kind: i32 }
#[derive(Default)]
struct CndRec { gen: u64 }
struct SyncState { mtx: HashMap<usize, MtxRec>, cnd: HashMap<usize, CndRec> }
fn sync_state() -> &'static (Mutex<SyncState>, Condvar) {
    static S: OnceLock<(Mutex<SyncState>, Condvar)> = OnceLock::new();
    S.get_or_init(|| (Mutex::new(SyncState { mtx: HashMap::new(), cnd: HashMap::new() }), Condvar::new()))
}
fn tid() -> u32 { unsafe { gettid() as u32 } }
const MTX_PLAIN: i32 = 1;

extern "win64" fn mtx_init_in_situ(mtx: *mut u8, kind: i32) {
    if mtx.is_null() { return; }
    unsafe { core::ptr::write_bytes(mtx, 0, 80); w32(mtx, 0, kind as u32); }
    let (m, _) = sync_state();
    m.lock().unwrap().mtx.insert(mtx as usize, MtxRec { owner: 0, count: 0, kind });
}
extern "win64" fn mtx_destroy_in_situ(mtx: *mut u8) {
    if mtx.is_null() { return; }
    let (m, _) = sync_state();
    m.lock().unwrap().mtx.remove(&(mtx as usize));
}
extern "win64" fn mtx_lock(mtx: *mut u8) -> i32 {
    if mtx.is_null() { return 4; }
    let (m, cv) = sync_state();
    let me = tid();
    let mut g = m.lock().unwrap();
    g.mtx.entry(mtx as usize).or_insert(MtxRec { owner: 0, count: 0, kind: MTX_PLAIN });
    loop {
        let rec = g.mtx.get_mut(&(mtx as usize)).unwrap();
        if rec.owner == 0 || rec.owner == me {
            rec.owner = me;
            rec.count = rec.count.saturating_add(1);
            return 0;
        }
        g = cv.wait(g).unwrap();
    }
}
extern "win64" fn mtx_trylock(mtx: *mut u8) -> i32 {
    if mtx.is_null() { return 4; }
    let (m, _) = sync_state();
    let me = tid();
    let mut g = m.lock().unwrap();
    let rec = g.mtx.entry(mtx as usize).or_insert(MtxRec { owner: 0, count: 0, kind: MTX_PLAIN });
    if rec.owner == 0 || rec.owner == me { rec.owner = me; rec.count += 1; 0 } else { 3 }
}
extern "win64" fn mtx_unlock(mtx: *mut u8) -> i32 {
    if mtx.is_null() { return 4; }
    let (m, cv) = sync_state();
    let mut g = m.lock().unwrap();
    if let Some(rec) = g.mtx.get_mut(&(mtx as usize)) {
        if rec.count > 0 { rec.count -= 1; }
        if rec.count == 0 { rec.owner = 0; }
        drop(g);
        cv.notify_all();
        return 0;
    }
    3
}
extern "win64" fn mtx_current_owns(mtx: *mut u8) -> i32 {
    if mtx.is_null() { return 0; }
    let (m, _) = sync_state();
    let g = m.lock().unwrap();
    match g.mtx.get(&(mtx as usize)) {
        Some(r) if r.count > 0 && r.owner == tid() => 1,
        _ => 0,
    }
}
extern "win64" fn mtx_getconcrtcs(mtx: *mut u8) -> *mut u8 { mtx }

extern "win64" fn cnd_init_in_situ(cnd: *mut u8) {
    if cnd.is_null() { return; }
    unsafe { core::ptr::write_bytes(cnd, 0, 72); }
    let (m, _) = sync_state();
    m.lock().unwrap().cnd.entry(cnd as usize).or_insert(CndRec { gen: 0 });
}
extern "win64" fn cnd_destroy_in_situ(cnd: *mut u8) {
    if cnd.is_null() { return; }
    let (m, _) = sync_state();
    m.lock().unwrap().cnd.remove(&(cnd as usize));
}
extern "win64" fn cnd_signal(cnd: *mut u8) -> i32 {
    if cnd.is_null() { return 1; }
    let (m, cv) = sync_state();
    { let mut g = m.lock().unwrap(); g.cnd.entry(cnd as usize).or_insert(CndRec { gen: 0 }).gen += 1; }
    cv.notify_one();
    0
}
extern "win64" fn cnd_broadcast(cnd: *mut u8) -> i32 {
    if cnd.is_null() { return 1; }
    let (m, cv) = sync_state();
    { let mut g = m.lock().unwrap(); g.cnd.entry(cnd as usize).or_insert(CndRec { gen: 0 }).gen += 1; }
    cv.notify_all();
    0
}
extern "win64" fn cnd_wait(cnd: *mut u8, mtx: *mut u8) -> i32 {
    if cnd.is_null() || mtx.is_null() { return 1; }
    let (m, cv) = sync_state();
    let me = tid();
    let mut g = m.lock().unwrap();
    let saved = g.mtx.get(&(mtx as usize)).map(|r| r.count).unwrap_or(0);
    let gen0 = g.cnd.entry(cnd as usize).or_insert(CndRec { gen: 0 }).gen;
    if let Some(rec) = g.mtx.get_mut(&(mtx as usize)) { rec.count = 0; rec.owner = 0; }
    cv.notify_all();
    loop {
        let cur = g.cnd.get(&(cnd as usize)).map(|r| r.gen).unwrap_or(0);
        if cur != gen0 { break; }
        g = cv.wait(g).unwrap();
    }
    loop {
        let rec = g.mtx.entry(mtx as usize).or_insert(MtxRec { owner: 0, count: 0, kind: MTX_PLAIN });
        if rec.owner == 0 || rec.owner == me { rec.owner = me; rec.count = saved.max(1); break; }
        g = cv.wait(g).unwrap();
    }
    0
}
extern "win64" fn cnd_do_broadcast_at_thread_exit() {
    let (m, cv) = sync_state();
    { let mut g = m.lock().unwrap(); for v in g.cnd.values_mut() { v.gen += 1; } }
    cv.notify_all();
}
extern "win64" fn thrd_id() -> u32 { tid() }
#[repr(C)]
struct ThrdT { hnd: *mut c_void, id: u32, _pad: u32 }

extern "win64" fn thrd_join(thr: *const ThrdT, code: *mut i32) -> i32 {
    extern "C" { fn __windulator_m16_wait(h: *mut c_void, ms: u32) -> u32; fn __windulator_m16_close(h: *mut c_void) -> i32; }
    if thr.is_null() { return 4; }
    let t = unsafe { &*thr };
    if t.hnd.is_null() { return 4; }
    unsafe {
        let r = __windulator_m16_wait(t.hnd, 0xffff_ffff);
        if r != 0 { return 4; }
        if !code.is_null() { *code = 0; }
        if __windulator_m16_close(t.hnd) == 0 { return 4; }
    }
    0
}
extern "win64" fn thrd_abort(msg: *const u8) -> ! { let s = unsafe { cstr(msg) }; unsafe { fatal(&s) } }
#[repr(C)] struct Xtime { sec: i64, nsec: i32, _pad: i32 }
extern "win64" fn query_perf_counter() -> i64 {
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0)
}
extern "win64" fn query_perf_frequency() -> i64 { 1_000_000_000 }
extern "win64" fn xtime_get(t: *mut Xtime, _kind: i32) -> i32 {
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    if t.is_null() { return 0; }
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    unsafe { (*t).sec = d.as_secs() as i64; (*t).nsec = d.subsec_nanos() as i32; }
    1
}
extern "win64" fn xtime_diff_to_millis(t: *const Xtime) -> i32 {
    if t.is_null() { return 0; }
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    unsafe { let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default(); let target = (*t).sec * 1000 + (*t).nsec as i64 / 1_000_000; (target - (d.as_secs() as i64 * 1000 + d.subsec_millis() as i64)) as i32 }
}
extern "win64" fn thrd_sleep(t: *const Xtime) {
    if t.is_null() { return; }
    use windulator_sys::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    unsafe {
        let target = (*t).sec * 1_000_000_000 + (*t).nsec as i64;
        let now = d.as_nanos() as i64;
        match target.checked_sub(now) {
            Some(ns) if ns > 0 => windulator_sys::thread::sleep(windulator_sys::time::Duration::from_nanos(ns as u64)),
            Some(_) => windulator_sys::thread::yield_now(),
            None => {}
        }
    }
}
extern "win64" fn thrd_yield() { windulator_sys::thread::yield_now(); }
extern "win64" fn thrd_hardware_concurrency() -> u32 { windulator_sys::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1) }
extern "win64" fn thrd_current() -> ThrdT { ThrdT { hnd: 0xfffffffffffffffeu64 as *mut c_void, id: tid(), _pad: 0 } }
extern "win64" fn thrd_equal(a: ThrdT, b: ThrdT) -> i32 { if a.id == b.id { 1 } else { 0 } }
extern "win64" fn thrd_exit(code: i32) -> ! {
    extern "C" { fn __windulator_exit_thread(code: u32) -> !; }
    unsafe { __windulator_exit_thread(code as u32) }
}
extern "win64" fn thrd_detach(thr: ThrdT) -> i32 {
    extern "C" { fn __windulator_m16_close(h: *mut c_void) -> i32; }
    if thr.hnd.is_null() { return 4; }
    let _ = unsafe { __windulator_m16_close(thr.hnd) };
    0
}
extern "win64" fn thrd_create(thr: *mut ThrdT, start: usize, arg: *mut c_void) -> i32 {
    extern "C" {
        #[link_name = "beginthreadex_impl"]
        fn _beginthreadex_impl(sa: *mut c_void, stack: usize, start: usize, arg: *mut c_void, flags: u32, tid: *mut u32) -> usize;
    }
    if thr.is_null() { return 4; }
    let mut tid: u32 = 0;
    let h = unsafe { _beginthreadex_impl(core::ptr::null_mut(), 0, start, arg, 0, &mut tid) };
    if h == 0 { return 1; }
    unsafe { (*thr).hnd = h as *mut c_void; (*thr).id = tid; }
    0
}
extern "win64" fn mtx_init(mtx: *mut *mut u8, kind: i32) -> i32 {
    let p = unsafe { calloc(1, 80) };
    if p.is_null() { return 1; }
    mtx_init_in_situ(p, kind);
    if !mtx.is_null() { unsafe { *mtx = p; } }
    0
}
extern "win64" fn mtx_destroy(mtx: *mut u8) {
    if mtx.is_null() { return; }
    mtx_destroy_in_situ(mtx);
    unsafe { free(mtx); }
}
extern "win64" fn cnd_init(cnd: *mut *mut u8) -> i32 {
    let p = unsafe { calloc(1, 72) };
    if p.is_null() { return 1; }
    cnd_init_in_situ(p);
    if !cnd.is_null() { unsafe { *cnd = p; } }
    0
}
extern "win64" fn cnd_destroy(cnd: *mut u8) { if cnd.is_null() { return; } cnd_destroy_in_situ(cnd); unsafe { free(cnd); } }

extern "win64" fn throw_c_error(code: i32) -> ! { unsafe { fatal(&format!("CRT error {code}")) } }
extern "win64" fn throw_cpp_error(code: i32) -> ! { unsafe { fatal(&format!("std::system_error {code}")) } }

// ---- ios_base / basic_ios --------------------------------------------------

const FMT_SKIPWS: u32 = 0x0001;
const FMT_UNITBUF: u32 = 0x0002;
const FMT_UPPERCASE: u32 = 0x0004;
const FMT_SHOWBASE: u32 = 0x0008;
const FMT_SHOWPOS: u32 = 0x0020;
const FMT_LEFT: u32 = 0x0040;
const FMT_INTERNAL: u32 = 0x0100;
const FMT_DEC: u32 = 0x0200;
const FMT_OCT: u32 = 0x0400;
const FMT_HEX: u32 = 0x0800;
const FMT_BOOLALPHA: u32 = 0x4000;
const FMT_BASEFIELD: u32 = 0x0e00;

const ST_BADBIT: u32 = 0x4;
const ST_EOF: u32 = 0x1;
const ST_FAILBIT: u32 = 0x2;

static XALLOC_NEXT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0x100);

extern "win64" fn ios_base_dtor(this: *mut u8) {
    if this.is_null() { return; }
    unsafe {
        let loc = r64(this, 64);
        if loc != 0 { free(loc as *mut u8); w64(this, 64, 0); }
    }
}
extern "win64" fn ios_deleting_dtor(this: *mut u8, flags: u32) {
    ios_base_dtor(this);
    if flags & 1 != 0 && !this.is_null() { unsafe { free(this); } }
}
static mut IOS_VTABLE: [usize; 1] = [0; 1];

extern "win64" fn ios_base_ctor(this: *mut u8) {
    if this.is_null() { return; }
    unsafe {
        core::ptr::write_bytes(this, 0, 72);
        w64(this, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64);
    }
}
extern "win64" fn ios_base_dtor_entry(this: *mut u8, _flags: u32) { ios_base_dtor(this); }
extern "win64" fn ios_base_init(this: *mut u8) {
    if this.is_null() { return; }
    unsafe {
        w64(this, 8, 0);
        w32(this, 16, 0);
        w32(this, 20, 0);
        w32(this, 24, FMT_SKIPWS | FMT_DEC);
        w64(this, 32, 6);
        w64(this, 40, 0);
        w64(this, 48, 0);
        w64(this, 56, 0);
        init_locale();
        let loc = calloc(1, 16);
        w64(loc as *mut u8, 8, core::ptr::addr_of_mut!(LOCIMP_OBJ) as *mut u8 as u64);
        w64(this, 64, loc as u64);
    }
}
extern "win64" fn ios_base_clear_state(this: *mut u8, state: i32, _reraise: bool) {
    if this.is_null() { return; }
    unsafe {
        let mut st = state as u32;
        if st == 0 {
            let iosbase = basic_ios_of(this);
            if r64(iosbase, 72) == 0 { st |= ST_BADBIT; }
        }
        w32(this, 16, st);
        let except = r32(this, 20);
        if st & except != 0 { fatal("ios_base::clear: stream exception mask triggered"); }
    }
}
#[inline]
fn basic_ios_of(p: *mut u8) -> *mut u8 { p }
extern "win64" fn ios_base_clear1(this: *mut u8, state: i32) { ios_base_clear_state(this, state, false); }
extern "win64" fn ios_base_setstate(this: *mut u8, state: i32) {
    unsafe { let cur = r32(this, 16) as i32; ios_base_clear_state(this, cur | state, false); }
}
extern "win64" fn ios_base_good(this: *mut u8) -> bool { unsafe { this.is_null() || (r32(this, 16) & 0x17) == 0 } }
extern "win64" fn ios_base_eof(this: *mut u8) -> bool { unsafe { !this.is_null() && (r32(this, 16) & ST_EOF) != 0 } }
extern "win64" fn ios_base_fail(this: *mut u8) -> bool { unsafe { !this.is_null() && (r32(this, 16) & (ST_FAILBIT | ST_BADBIT)) != 0 } }
extern "win64" fn ios_base_bad(this: *mut u8) -> bool { unsafe { !this.is_null() && (r32(this, 16) & ST_BADBIT) != 0 } }
extern "win64" fn ios_base_rdstate(this: *mut u8) -> i32 { unsafe { if this.is_null() { 0 } else { r32(this, 16) as i32 } } }
extern "win64" fn ios_base_exceptions_get(this: *mut u8) -> i32 { unsafe { if this.is_null() { 0 } else { r32(this, 20) as i32 } } }
extern "win64" fn ios_base_exceptions_set(this: *mut u8, mask: i32) {
    unsafe { w32(this, 20, mask as u32); let st = r32(this, 16); if st & (mask as u32) != 0 { fatal("ios_base::exceptions"); } }
}
extern "win64" fn ios_base_flags_get(this: *mut u8) -> i32 { unsafe { if this.is_null() { 0 } else { r32(this, 24) as i32 } } }
extern "win64" fn ios_base_flags_set(this: *mut u8, f: i32) -> i32 {
    unsafe { let old = r32(this, 24) as i32; w32(this, 24, (f as u32) & 0xffff); old }
}
extern "win64" fn ios_base_setf(this: *mut u8, f: i32) -> i32 {
    unsafe { let old = r32(this, 24) as i32; w32(this, 24, old as u32 | (f as u32 & 0xffff)); old }
}
extern "win64" fn ios_base_setf2(this: *mut u8, f: i32, mask: i32) -> i32 {
    unsafe { let old = r32(this, 24); let nv = (old & !(mask as u32)) | (f as u32 & mask as u32 & 0xffff); w32(this, 24, nv); old as i32 }
}
extern "win64" fn ios_base_unsetf(this: *mut u8, mask: i32) {
    unsafe { let old = r32(this, 24); w32(this, 24, old & !(mask as u32)); }
}
extern "win64" fn ios_base_precision_get(this: *mut u8) -> i64 { unsafe { if this.is_null() { 0 } else { r64(this, 32) as i64 } } }
extern "win64" fn ios_base_precision_set(this: *mut u8, p: i64) -> i64 { unsafe { let old = r64(this, 32) as i64; w64(this, 32, p as u64); old } }
extern "win64" fn ios_base_width_get(this: *mut u8) -> i64 { unsafe { if this.is_null() { 0 } else { r64(this, 40) as i64 } } }
extern "win64" fn ios_base_width_set(this: *mut u8, w: i64) -> i64 { unsafe { let old = r64(this, 40) as i64; w64(this, 40, w as u64); old } }
extern "win64" fn ios_base_operand_bool(this: *mut u8) -> bool { ios_base_good(this) }
extern "win64" fn ios_base_operand_not(this: *mut u8) -> bool { ios_base_fail(this) }
extern "win64" fn ios_base_xalloc() -> i32 { XALLOC_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) }
extern "win64" fn ios_base_iword(_this: *mut u8, _idx: i32) -> *mut i64 { unsafe { calloc(1, 8) as *mut i64 } }
extern "win64" fn ios_base_pword(_this: *mut u8, _idx: i32) -> *mut *mut u8 { unsafe { calloc(1, 8) as *mut *mut u8 } }
extern "win64" fn ios_base_getloc(this: *mut u8, ret: *mut u8) {
    if ret.is_null() { return; }
    unsafe {
        core::ptr::write_bytes(ret, 0, 16);
        init_locale();
        let ploc = if this.is_null() { 0 } else { r64(this, 64) };
        if ploc != 0 { w64(ret, 8, r64(ploc as *const u8, 8)); }
        if r64(ret, 8) == 0 { w64(ret, 8, core::ptr::addr_of_mut!(LOCIMP_OBJ) as *mut u8 as u64); }
    }
}
extern "win64" fn ios_base_imbue(this: *mut u8, ret: *mut u8, _loc: *const u8) { ios_base_getloc(this, ret); }
extern "win64" fn ios_base_sync_with_stdio(_new: bool) -> bool { true }
extern "win64" fn ios_base_copyfmt(this: *mut u8, other: *const u8) -> *mut u8 {
    if !this.is_null() && !other.is_null() {
        unsafe { w32(this, 24, r32(other, 24)); w64(this, 32, r64(other, 32)); w64(this, 40, r64(other, 40)); w32(this, 20, r32(other, 20)); }
    }
    this
}
extern "win64" fn ios_base_swap(a: *mut u8, b: *mut u8) {
    if a.is_null() || b.is_null() { return; }
    unsafe { for off in [16usize, 20, 24, 32, 40, 48, 56, 64] { let len = if off >= 32 { 8 } else { 4 }; for i in 0..len { let t = *a.add(off + i); *a.add(off + i) = *b.add(off + i); *b.add(off + i) = t; } } }
}
extern "win64" fn ios_base_addstd(_this: *mut u8) {}
// std::ios_base::Init counter: static constructors/destructors in user modules
// touch it from any thread, so use an atomic (and expose its storage through
// _Init_cnt / ios_base::Init::_Init_cnt_func, which return an address).
static INIT_CNT_VAR: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
extern "win64" fn ios_init_ctor(_this: *mut u8) { INIT_CNT_VAR.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }
extern "win64" fn ios_init_dtor(_this: *mut u8) { INIT_CNT_VAR.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); }
extern "win64" fn ios_init_ctor_static(_this: *mut u8) { ios_init_ctor(_this); }
extern "win64" fn ios_init_dtor_static(_this: *mut u8) { ios_init_dtor(_this); }
extern "win64" fn ios_init_cnt_func() -> *mut i32 { INIT_CNT_VAR.as_ptr() }

// basic_ios members (pointer to basic_ios subobject, ios_base at same address).
extern "win64" fn basic_ios_init(this: *mut u8, strbuf: *mut u8, isstd: bool) {
    if this.is_null() { return; }
    ios_base_init(this);
    unsafe {
        w64(this, 72, strbuf as u64);
        w64(this, 80, 0);
        *this.add(88) = b' ';
        if strbuf.is_null() { let st = r32(this, 16) | ST_BADBIT; w32(this, 16, st); }
    }
    if isstd { ios_base_addstd(this); }
}
extern "win64" fn basic_ios_ctor(this: *mut u8) {
    if this.is_null() { return; }
    unsafe { core::ptr::write_bytes(this, 0, 96); w64(this, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64); }
    basic_ios_init(this, core::ptr::null_mut(), false);
}
extern "win64" fn basic_ios_ctor_buf(this: *mut u8, strbuf: *mut u8) {
    if this.is_null() { return; }
    unsafe { core::ptr::write_bytes(this, 0, 96); w64(this, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64); }
    basic_ios_init(this, strbuf, false);
}
extern "win64" fn basic_ios_clear(this: *mut u8, state: i32, reraise: bool) {
    if this.is_null() { return; }
    unsafe {
        let mut st = state as u32;
        if st == 0 && r64(this, 72) == 0 { st |= ST_BADBIT; }
        w32(this, 16, st);
        let except = r32(this, 20);
        if st & except != 0 && reraise { fatal("basic_ios::clear reraise"); }
    }
}
extern "win64" fn basic_ios_setstate(this: *mut u8, state: i32, reraise: bool) {
    unsafe { let cur = r32(this, 16) as i32; basic_ios_clear(this, cur | state, reraise); }
}
extern "win64" fn basic_ios_copyfmt(this: *mut u8, other: *const u8) -> *mut u8 {
    ios_base_copyfmt(this, other);
    if !this.is_null() && !other.is_null() { unsafe { w64(this, 80, r64(other, 80)); *this.add(88) = *other.add(88); } }
    this
}
extern "win64" fn basic_ios_fill_get(this: *mut u8) -> u8 { unsafe { if this.is_null() { b' ' } else { *this.add(88) } } }
extern "win64" fn basic_ios_fill_set(this: *mut u8, c: u8) -> u8 { unsafe { let o = *this.add(88); *this.add(88) = c; o } }
extern "win64" fn basic_ios_tie_get(this: *mut u8) -> *mut u8 { unsafe { if this.is_null() { core::ptr::null_mut() } else { r64(this, 80) as *mut u8 } } }
extern "win64" fn basic_ios_tie_set(this: *mut u8, t: *mut u8) -> *mut u8 { unsafe { let o = r64(this, 80) as *mut u8; w64(this, 80, t as u64); o } }
extern "win64" fn basic_ios_rdbuf_get(this: *mut u8) -> *mut u8 { unsafe { if this.is_null() { core::ptr::null_mut() } else { r64(this, 72) as *mut u8 } } }
extern "win64" fn basic_ios_rdbuf_set(this: *mut u8, b: *mut u8) -> *mut u8 {
    unsafe { let o = r64(this, 72) as *mut u8; w64(this, 72, b as u64); ios_base_clear_state(this, 0, false); o }
}
extern "win64" fn basic_ios_set_rdbuf(this: *mut u8, b: *mut u8) { unsafe { w64(this, 72, b as u64); } }
extern "win64" fn basic_ios_widen(_this: *mut u8, c: u8) -> u8 { c }
extern "win64" fn basic_ios_narrow(_this: *mut u8, c: u8, _d: u8) -> u8 { c }
extern "win64" fn basic_ios_move(this: *mut u8, other: *mut u8) {
    if this.is_null() || other.is_null() { return; }
    unsafe { for off in (8..72).step_by(8) { w64(this, off, r64(other, off)); } w64(this, 72, r64(other, 72)); w64(this, 80, r64(other, 80)); *this.add(88) = *other.add(88); }
}
extern "win64" fn basic_ios_swap(a: *mut u8, b: *mut u8) {
    ios_base_swap(a, b);
    if !a.is_null() && !b.is_null() { unsafe { for off in [72usize, 80] { for i in 0..8 { let t = *a.add(off + i); *a.add(off + i) = *b.add(off + i); *b.add(off + i) = t; } } let t = *a.add(88); *a.add(88) = *b.add(88); *b.add(88) = t; } }
}
extern "win64" fn basic_ios_dtor_entry(this: *mut u8, _flags: u32) { ios_base_dtor(this); }

// ---- basic_streambuf<char> (104 bytes) -------------------------------------
// vtable slots: [0] dtor, [1] _Lock, [2] _Unlock, [3] overflow, [4] pbackfail,
// [5] showmanyc, [6] underflow, [7] uflow, [8] xsgetn, [9] xsputn,
// [10] seekoff, [11] seekpos, [12] setbuf, [13] sync, [14] imbue.

extern "win64" fn sb_dtor_deleting(this: *mut u8, flags: u32) {
    if !this.is_null() {
        unsafe { let pl = r64(this, 96); if pl != 0 { free(pl as *mut u8); w64(this, 96, 0); } }
        if flags & 1 != 0 { unsafe { free(this); } }
    }
}
extern "win64" fn sb_lock(_this: *mut u8) {}
extern "win64" fn sb_unlock(_this: *mut u8) {}
extern "win64" fn sb_overflow(_this: *mut u8, _ch: i32) -> i32 { -1 }
extern "win64" fn sb_pbackfail(_this: *mut u8, _ch: i32) -> i32 { -1 }
extern "win64" fn sb_showmanyc(_this: *mut u8) -> i64 { 0 }
extern "win64" fn sb_underflow(_this: *mut u8) -> i32 { -1 }
extern "win64" fn sb_uflow(this: *mut u8) -> i32 {
    let r = sb_underflow(this);
    if r == -1 { return -1; }
    unsafe {
        let ign = r64(this, 56); let igc = r64(this, 80);
        if ign != 0 && igc != 0 {
            let p = *(ign as *const *mut u8);
            *(igc as *mut i32) -= 1;
            *(ign as *mut *mut u8) = p.add(1);
            return *p as i32;
        }
    }
    r
}
extern "win64" fn sb_xsgetn(this: *mut u8, dst: *mut u8, n: i64) -> i64 {
    if this.is_null() || dst.is_null() || n <= 0 { return 0; }
    unsafe {
        let mut got = 0i64;
        while got < n {
            let ignext = r64(this, 56); let igcount = r64(this, 80);
            let avail = if ignext != 0 && igcount != 0 { *(igcount as *const i32) } else { 0 };
            if avail > 0 {
                let take = (avail as i64).min(n - got) as usize;
                let p = *(ignext as *const *mut u8);
                core::ptr::copy_nonoverlapping(p, dst.add(got as usize), take);
                *(ignext as *mut *mut u8) = p.add(take);
                *(igcount as *mut i32) -= take as i32;
                got += take as i64;
            } else {
                let c = sb_uflow(this);
                if c == -1 { break; }
                *dst.add(got as usize) = c as u8;
                got += 1;
            }
        }
        got
    }
}
extern "win64" fn sb_xsputn(this: *mut u8, src: *const u8, n: i64) -> i64 {
    if this.is_null() || src.is_null() || n <= 0 { return 0; }
    unsafe {
        let mut put = 0i64;
        while put < n {
            let ipnext = r64(this, 64); let ipcount = r64(this, 88);
            let avail = if ipnext != 0 && ipcount != 0 { *(ipcount as *const i32) } else { 0 };
            if avail > 0 {
                let take = (avail as i64).min(n - put) as usize;
                let p = *(ipnext as *const *mut u8);
                core::ptr::copy_nonoverlapping(src.add(put as usize), p, take);
                *(ipnext as *mut *mut u8) = p.add(take);
                *(ipcount as *mut i32) -= take as i32;
                put += take as i64;
            } else {
                let c = *src.add(put as usize) as i32;
                if call_overflow(this, c) == -1 { break; }
                put += 1;
            }
        }
        put
    }
}
unsafe fn sb_vtable(this: *mut u8) -> *const usize { *(this as *const *const usize) }
unsafe fn call_overflow(this: *mut u8, ch: i32) -> i32 {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8, i32) -> i32 = core::mem::transmute(*vt.add(3));
    f(this, ch)
}
unsafe fn call_underflow(this: *mut u8) -> i32 {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8) -> i32 = core::mem::transmute(*vt.add(6));
    f(this)
}
unsafe fn call_uflow(this: *mut u8) -> i32 {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8) -> i32 = core::mem::transmute(*vt.add(7));
    f(this)
}
unsafe fn call_xsgetn(this: *mut u8, dst: *mut u8, n: i64) -> i64 {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8, *mut u8, i64) -> i64 = core::mem::transmute(*vt.add(8));
    f(this, dst, n)
}
unsafe fn call_xsputn(this: *mut u8, src: *const u8, n: i64) -> i64 {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8, *const u8, i64) -> i64 = core::mem::transmute(*vt.add(9));
    f(this, src, n)
}
unsafe fn call_setbuf(this: *mut u8, buf: *mut u8, n: i64) -> *mut u8 {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8, *mut u8, i64) -> *mut u8 = core::mem::transmute(*vt.add(12));
    f(this, buf, n)
}
unsafe fn call_sync(this: *mut u8) -> i32 {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8) -> i32 = core::mem::transmute(*vt.add(13));
    f(this)
}
unsafe fn call_imbue(this: *mut u8, loc: *const u8) {
    let vt = sb_vtable(this);
    let f: extern "win64" fn(*mut u8, *const u8) = core::mem::transmute(*vt.add(14));
    f(this, loc)
}
extern "win64" fn sb_seekoff_stub(_this: *mut u8, ret: *mut u8, _off: i64, _way: i32, _mode: i32) -> *mut u8 {
    if !ret.is_null() { unsafe { w64(ret, 0, u64::MAX); w64(ret, 8, 0); w64(ret, 16, 0); } }
    ret
}
extern "win64" fn sb_seekpos_stub(_this: *mut u8, ret: *mut u8, _pos: *const u8, _mode: i32) -> *mut u8 {
    if !ret.is_null() { unsafe { w64(ret, 0, u64::MAX); w64(ret, 8, 0); w64(ret, 16, 0); } }
    ret
}
extern "win64" fn sb_setbuf_stub(this: *mut u8, _buf: *mut u8, _n: i64) -> *mut u8 { this }
extern "win64" fn sb_sync_stub(_this: *mut u8) -> i32 { 0 }
extern "win64" fn sb_imbue_stub(_this: *mut u8, _loc: *const u8) {}

// ---- wide (wchar_t) streambuf helpers --------------------------------------
// P1: `basic_streambuf<wchar_t>` shares the layout with the char version but
// elements are 2-byte code units: pointers advance by 2 and each count is in
// elements.  The exported `@G@` functions must therefore not alias the char
// implementations (cl.exe wrote 0x00 high bytes as '?').
extern "win64" fn sb_w_sputc(this: *mut u8, ch: u16) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        if sb_pnavail(this) > 0 { let p = sb_w_pninc(this); if !p.is_null() { *(p as *mut u16) = ch; return ch as i32; } }
        call_overflow(this, ch as i32)
    }
}
extern "win64" fn sb_w_sputn(this: *mut u8, src: *const u16, n: i64) -> i64 {
    if this.is_null() { return 0; }
    unsafe { call_xsputn(this, src as *const u8, n) }
}
extern "win64" fn sb_w_xsputn(this: *mut u8, src: *const u16, n: i64) -> i64 {
    if this.is_null() || src.is_null() || n <= 0 { return 0; }
    unsafe {
        let mut put = 0i64;
        while put < n {
            let ipnext = r64(this, 64); let ipcount = r64(this, 88);
            let avail = if ipnext != 0 && ipcount != 0 { *(ipcount as *const i32) } else { 0 };
            if avail > 0 {
                let take = (avail as i64).min(n - put) as usize;
                let p = *(ipnext as *const *mut u8) as *mut u16;
                core::ptr::copy_nonoverlapping(src.add(put as usize), p, take);
                *(ipnext as *mut *mut u8) = (p as *mut u8).add(take * 2);
                *(ipcount as *mut i32) -= take as i32;
                put += take as i64;
            } else {
                let c = *src.add(put as usize) as i32;
                if call_overflow(this, c) == -1 { break; }
                put += 1;
            }
        }
        put
    }
}
extern "win64" fn sb_w_sgetc(this: *mut u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        if sb_gnavail(this) > 0 { let p = sb_gptr(this); if !p.is_null() { return *(p as *const u16) as i32; } }
        call_underflow(this)
    }
}
extern "win64" fn sb_w_sbumpc(this: *mut u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        if sb_gnavail(this) > 0 { let p = sb_w_gninc(this); if !p.is_null() { return *(p as *const u16) as i32; } }
        call_uflow(this)
    }
}
extern "win64" fn sb_w_snextc(this: *mut u8) -> i32 { let _ = sb_w_sbumpc(this); sb_w_sgetc(this) }
extern "win64" fn sb_w_xsgetn(this: *mut u8, dst: *mut u16, n: i64) -> i64 {
    if this.is_null() || dst.is_null() || n <= 0 { return 0; }
    unsafe {
        let mut got = 0i64;
        while got < n {
            let ignext = r64(this, 56); let igcount = r64(this, 80);
            let avail = if ignext != 0 && igcount != 0 { *(igcount as *const i32) } else { 0 };
            if avail > 0 {
                let take = (avail as i64).min(n - got) as usize;
                let p = *(ignext as *const *mut u8) as *const u16;
                core::ptr::copy_nonoverlapping(p, dst.add(got as usize), take);
                *(ignext as *mut *mut u8) = (p as *mut u8).add(take * 2);
                *(igcount as *mut i32) -= take as i32;
                got += take as i64;
            } else {
                let c = sb_w_uflow(this);
                if c == -1 { break; }
                *dst.add(got as usize) = c as u16;
                got += 1;
            }
        }
        got
    }
}
extern "win64" fn sb_w_uflow(this: *mut u8) -> i32 {
    let r = sb_underflow(this);
    if r == -1 { return -1; }
    unsafe {
        let ign = r64(this, 56); let igc = r64(this, 80);
        if ign != 0 && igc != 0 {
            let p = *(ign as *const *mut u8) as *const u16;
            *(igc as *mut i32) -= 1;
            *(ign as *mut *mut u8) = (p as *mut u8).add(2);
            return *p as i32;
        }
    }
    r
}
extern "win64" fn sb_w_gbump(this: *mut u8, off: i32) {
    unsafe { let (g, c) = (r64(this, 56), r64(this, 80)); if g != 0 && c != 0 { *(c as *mut i32) -= off; *(g as *mut *mut u8) = (*(g as *const *mut u8)).offset(off as isize * 2); } }
}
extern "win64" fn sb_w_pbump(this: *mut u8, off: i32) {
    unsafe { let (g, c) = (r64(this, 64), r64(this, 88)); if g != 0 && c != 0 { *(c as *mut i32) -= off; *(g as *mut *mut u8) = (*(g as *const *mut u8)).offset(off as isize * 2); } }
}
extern "win64" fn sb_w_gninc(this: *mut u8) -> *mut u8 {
    unsafe { let (g, c) = (r64(this, 56), r64(this, 80)); if g == 0 || c == 0 { return core::ptr::null_mut(); } *(c as *mut i32) -= 1; let p = *(g as *const *mut u8); *(g as *mut *mut u8) = p.add(2); p }
}
extern "win64" fn sb_w_pninc(this: *mut u8) -> *mut u8 {
    unsafe { let (g, c) = (r64(this, 64), r64(this, 88)); if g == 0 || c == 0 { return core::ptr::null_mut(); } *(c as *mut i32) -= 1; let p = *(g as *const *mut u8); *(g as *mut *mut u8) = p.add(2); p }
}
extern "win64" fn sb_w_egptr(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 56); let c = r64(this, 80); if g == 0 || c == 0 { core::ptr::null_mut() } else { (*(g as *const *mut u8)).add((*(c as *const i32)).max(0) as usize * 2) } } }
extern "win64" fn sb_w_epptr(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 64); let c = r64(this, 88); if g == 0 || c == 0 { core::ptr::null_mut() } else { (*(g as *const *mut u8)).add((*(c as *const i32)).max(0) as usize * 2) } } }
extern "win64" fn sb_w_setg(this: *mut u8, first: *mut u8, next: *mut u8, last: *mut u8) {
    unsafe {
        let (gf, gn, gc) = (r64(this, 24), r64(this, 56), r64(this, 80));
        if gf != 0 { *(gf as *mut *mut u8) = first; }
        if gn != 0 { *(gn as *mut *mut u8) = next; }
        if gc != 0 { *(gc as *mut i32) = ((last as isize - next as isize) / 2) as i32; }
    }
}
extern "win64" fn sb_w_setp3(this: *mut u8, first: *mut u8, next: *mut u8, last: *mut u8) {
    // P1: setp(first, next, last): _Pfirst=first, _Pnext=next, _Pcount=last-next
    // (in wchar_t elements).  (The char sb_setp3 uses 32/64/88 like the real
    // layout: _Pfirst@32 _IPfirst@40 _Pnext@64 _IPnext@72 _Pcount@88.)
    unsafe {
        let (pf, pn, pc) = (r64(this, 32), r64(this, 64), r64(this, 88));
        if pf != 0 { *(pf as *mut *mut u8) = first; }
        if pn != 0 { *(pn as *mut *mut u8) = next; }
        if pc != 0 { *(pc as *mut i32) = ((last as isize - next as isize) / 2) as i32; }
    }
}
extern "win64" fn sb_w_setp2(this: *mut u8, first: *mut u8, last: *mut u8) { sb_w_setp3(this, first, first, last); }

static mut SB_VTABLE: [usize; 15] = [0; 15];
fn init_vtables() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        IOS_VTABLE[0] = ios_deleting_dtor as usize;
        SB_VTABLE = [sb_dtor_deleting as usize, sb_lock as usize, sb_unlock as usize, sb_overflow as usize, sb_pbackfail as usize, sb_showmanyc as usize, sb_underflow as usize, sb_uflow as usize, sb_xsgetn as usize, sb_xsputn as usize, sb_seekoff_stub as usize, sb_seekpos_stub as usize, sb_setbuf_stub as usize, sb_sync_stub as usize, sb_imbue_stub as usize];
    });
}

extern "win64" fn sb_ctor(this: *mut u8) {
    if this.is_null() { return; }
    unsafe {
        core::ptr::write_bytes(this, 0, 104);
        w64(this, 0, core::ptr::addr_of_mut!(SB_VTABLE) as usize as u64);
        w64(this, 24, this.add(8) as usize as u64);
        w64(this, 32, this.add(16) as usize as u64);
        w64(this, 56, this.add(40) as usize as u64);
        w64(this, 64, this.add(48) as usize as u64);
        w64(this, 80, this.add(72) as usize as u64);
        w64(this, 88, this.add(76) as usize as u64);
        init_locale();
        let loc = calloc(1, 16);
        w64(loc as *mut u8, 8, core::ptr::addr_of_mut!(LOCIMP_OBJ) as *mut u8 as u64);
        w64(this, 96, loc as u64);
    }
}
extern "win64" fn sb_ctor_uninit(_this: *mut u8) {}
extern "win64" fn sb_ctor_copy(this: *mut u8) { sb_ctor(this); }
extern "win64" fn sb_assign(this: *mut u8, _other: *const u8) -> *mut u8 { this }
extern "win64" fn sb_dtor_entry(this: *mut u8, _flags: u32) {
    if !this.is_null() { unsafe { let pl = r64(this, 96); if pl != 0 { free(pl as *mut u8); w64(this, 96, 0); } } }
}
extern "win64" fn sb_init_ptrs(this: *mut u8, gf: *mut *mut u8, gn: *mut *mut u8, gc: *mut i32, pf: *mut *mut u8, pn: *mut *mut u8, pc: *mut i32) {
    if this.is_null() { return; }
    unsafe {
        w64(this, 24, gf as u64); w64(this, 56, gn as u64); w64(this, 80, gc as u64);
        w64(this, 32, pf as u64); w64(this, 64, pn as u64); w64(this, 88, pc as u64);
        if !gc.is_null() { *gc = 0; } if !pc.is_null() { *pc = 0; }
        if !gn.is_null() { *gn = core::ptr::null_mut(); } if !pn.is_null() { *pn = core::ptr::null_mut(); }
        if !gf.is_null() { *gf = core::ptr::null_mut(); } if !pf.is_null() { *pf = core::ptr::null_mut(); }
    }
}
extern "win64" fn sb_init_std(this: *mut u8) { sb_ctor(this); }
extern "win64" fn sb_eback(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 24); if g == 0 { core::ptr::null_mut() } else { *(g as *const *mut u8) } } }
extern "win64" fn sb_gptr(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 56); if g == 0 { core::ptr::null_mut() } else { *(g as *const *mut u8) } } }
extern "win64" fn sb_egptr(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 56); let c = r64(this, 80); if g == 0 || c == 0 { core::ptr::null_mut() } else { (*(g as *const *mut u8)).add((*(c as *const i32)).max(0) as usize) } } }
extern "win64" fn sb_pbase(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 32); if g == 0 { core::ptr::null_mut() } else { *(g as *const *mut u8) } } }
extern "win64" fn sb_pptr(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 64); if g == 0 { core::ptr::null_mut() } else { *(g as *const *mut u8) } } }
extern "win64" fn sb_epptr(this: *mut u8) -> *mut u8 { unsafe { let g = r64(this, 64); let c = r64(this, 88); if g == 0 || c == 0 { core::ptr::null_mut() } else { (*(g as *const *mut u8)).add((*(c as *const i32)).max(0) as usize) } } }
extern "win64" fn sb_gbump(this: *mut u8, off: i32) {
    unsafe { let (g, c) = (r64(this, 56), r64(this, 80)); if g != 0 && c != 0 { *(c as *mut i32) -= off; *(g as *mut *mut u8) = (*(g as *const *mut u8)).offset(off as isize); } }
}
extern "win64" fn sb_pbump(this: *mut u8, off: i32) {
    unsafe { let (g, c) = (r64(this, 64), r64(this, 88)); if g != 0 && c != 0 { *(c as *mut i32) -= off; *(g as *mut *mut u8) = (*(g as *const *mut u8)).offset(off as isize); } }
}
extern "win64" fn sb_setg(this: *mut u8, first: *mut u8, next: *mut u8, last: *mut u8) {
    unsafe {
        let (gf, gn, gc) = (r64(this, 24), r64(this, 56), r64(this, 80));
        if gf != 0 { *(gf as *mut *mut u8) = first; }
        if gn != 0 { *(gn as *mut *mut u8) = next; }
        if gc != 0 { *(gc as *mut i32) = (last as isize - next as isize) as i32; }
    }
}
extern "win64" fn sb_setp3(this: *mut u8, first: *mut u8, next: *mut u8, last: *mut u8) {
    unsafe {
        let (pf, pn, pc) = (r64(this, 32), r64(this, 64), r64(this, 88));
        if pf != 0 { *(pf as *mut *mut u8) = first; }
        if pn != 0 { *(pn as *mut *mut u8) = next; }
        if pc != 0 { *(pc as *mut i32) = (last as isize - next as isize) as i32; }
    }
}
extern "win64" fn sb_setp2(this: *mut u8, first: *mut u8, last: *mut u8) { sb_setp3(this, first, first, last); }
extern "win64" fn sb_gnavail(this: *mut u8) -> i64 {
    unsafe { let g = r64(this, 56); let c = r64(this, 80); if g == 0 || c == 0 { return 0; } if (*(g as *const *mut u8)).is_null() { 0 } else { *(c as *const i32) as i64 } }
}
extern "win64" fn sb_pnavail(this: *mut u8) -> i64 {
    unsafe { let g = r64(this, 64); let c = r64(this, 88); if g == 0 || c == 0 { return 0; } if (*(g as *const *mut u8)).is_null() { 0 } else { *(c as *const i32) as i64 } }
}
extern "win64" fn sb_gninc(this: *mut u8) -> *mut u8 {
    unsafe { let (g, c) = (r64(this, 56), r64(this, 80)); if g == 0 || c == 0 { return core::ptr::null_mut(); } *(c as *mut i32) -= 1; let p = *(g as *const *mut u8); *(g as *mut *mut u8) = p.add(1); p }
}
extern "win64" fn sb_gnpreinc(this: *mut u8) -> *mut u8 {
    unsafe { let (g, c) = (r64(this, 56), r64(this, 80)); if g == 0 || c == 0 { return core::ptr::null_mut(); } *(c as *mut i32) -= 1; let p = (*(g as *const *mut u8)).add(1); *(g as *mut *mut u8) = p; p }
}
extern "win64" fn sb_gndec(this: *mut u8) -> *mut u8 {
    unsafe { let (g, c) = (r64(this, 56), r64(this, 80)); if g == 0 || c == 0 { return core::ptr::null_mut(); } *(c as *mut i32) += 1; let p = (*(g as *const *mut u8)).sub(1); *(g as *mut *mut u8) = p; p }
}
extern "win64" fn sb_pninc(this: *mut u8) -> *mut u8 {
    unsafe { let (g, c) = (r64(this, 64), r64(this, 88)); if g == 0 || c == 0 { return core::ptr::null_mut(); } *(c as *mut i32) -= 1; let p = *(g as *const *mut u8); *(g as *mut *mut u8) = p.add(1); p }
}
extern "win64" fn sb_sputc(this: *mut u8, ch: u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        if sb_pnavail(this) > 0 { let p = sb_pninc(this); if !p.is_null() { *p = ch; return ch as i32; } }
        call_overflow(this, ch as i32)
    }
}
extern "win64" fn sb_sputn(this: *mut u8, src: *const u8, n: i64) -> i64 { unsafe { if this.is_null() { 0 } else { call_xsputn(this, src, n) } } }
extern "win64" fn sb_sgetc(this: *mut u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        if sb_gnavail(this) > 0 { let p = sb_gptr(this); if !p.is_null() { return *p as i32; } }
        call_underflow(this)
    }
}
extern "win64" fn sb_sbumpc(this: *mut u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        if sb_gnavail(this) > 0 { let p = sb_gninc(this); if !p.is_null() { return *p as i32; } }
        call_uflow(this)
    }
}
extern "win64" fn sb_sgetn(this: *mut u8, dst: *mut u8, n: i64) -> i64 { unsafe { if this.is_null() { 0 } else { call_xsgetn(this, dst, n) } } }
extern "win64" fn sb_snextc(this: *mut u8) -> i32 {
    unsafe {
        if sb_gnavail(this) > 1 { let p = sb_gnpreinc(this); if !p.is_null() { return *p as i32; } }
        if sb_sbumpc(this) == -1 { return -1; }
        sb_sgetc(this)
    }
}
extern "win64" fn sb_sputbackc(this: *mut u8, ch: u8) -> i32 {
    unsafe {
        let g = sb_gptr(this); let e = sb_eback(this);
        if !g.is_null() && e < g && *g.sub(1) == ch { let p = sb_gndec(this); return *p as i32; }
        let vt = sb_vtable(this);
        let f: extern "win64" fn(*mut u8, i32) -> i32 = core::mem::transmute(*vt.add(4));
        f(this, ch as i32)
    }
}
extern "win64" fn sb_sungetc(this: *mut u8) -> i32 {
    unsafe {
        let g = sb_gptr(this); let e = sb_eback(this);
        if !g.is_null() && e < g { let p = sb_gndec(this); return *p as i32; }
        let vt = sb_vtable(this);
        let f: extern "win64" fn(*mut u8, i32) -> i32 = core::mem::transmute(*vt.add(4));
        f(this, -1)
    }
}
extern "win64" fn sb_in_avail(this: *mut u8) -> i64 {
    let n = sb_gnavail(this);
    if n > 0 { n } else { unsafe { let vt = sb_vtable(this); let f: extern "win64" fn(*mut u8) -> i64 = core::mem::transmute(*vt.add(5)); f(this) } }
}
extern "win64" fn sb_pubsync(this: *mut u8) -> i32 { unsafe { if this.is_null() { -1 } else { call_sync(this) } } }
extern "win64" fn sb_pubsetbuf(this: *mut u8, buf: *mut u8, n: i64) -> *mut u8 { unsafe { if this.is_null() { core::ptr::null_mut() } else { call_setbuf(this, buf, n) } } }
extern "win64" fn sb_pubimbue(this: *mut u8, ret: *mut u8, loc: *const u8) {
    if ret.is_null() { return; }
    unsafe {
        let pl = if this.is_null() { 0 } else { r64(this, 96) };
        if pl != 0 { core::ptr::copy_nonoverlapping(pl as *const u8, ret, 16); } else { core::ptr::write_bytes(ret, 0, 16); }
        if this.is_null() || loc.is_null() { return; }
        if pl != 0 { core::ptr::copy_nonoverlapping(loc, pl as *mut u8, 16); }
        call_imbue(this, loc);
    }
}
extern "win64" fn sb_getloc(this: *mut u8, ret: *mut u8) {
    if ret.is_null() { return; }
    unsafe {
        let pl = if this.is_null() { 0 } else { r64(this, 96) };
        if pl != 0 { core::ptr::copy_nonoverlapping(pl as *const u8, ret, 16); } else { core::ptr::write_bytes(ret, 0, 16); }
    }
}
extern "win64" fn sb_swap(this: *mut u8, other: *mut u8) {
    if this.is_null() || other.is_null() { return; }
    unsafe { for off in (8..104).step_by(8) { if off == 96 { continue; } for i in 0..8 { let t = *this.add(off + i); *this.add(off + i) = *other.add(off + i); *other.add(off + i) = t; } } }
}

// ---- ostream / istream -----------------------------------------------------

unsafe fn ostream_base(this: *mut u8) -> *mut u8 {
    let vbt = *(this as *const *const i32);
    let off = if vbt.is_null() { 16 } else { *vbt.add(1) };
    this.offset(off as isize)
}
unsafe fn istream_base(this: *mut u8) -> *mut u8 {
    let vbt = *(this as *const *const i32);
    let off = if vbt.is_null() { 24 } else { *vbt.add(1) };
    this.offset(off as isize)
}
extern "win64" fn ostream_ctor_vbt(this: *mut u8, vbtable: *const i32, buf: *mut u8, isstd: bool) {
    if this.is_null() { return; }
    // The caller may already have placed a derived-class vbtable at [this]
    // (basic_ostringstream/stringstream emit the vbase offset for their own
    // layout).  Only install our default vbtable when none is present.
    unsafe { if r64(this, 0) == 0 || isstd { w64(this, 0, vbtable as usize as u64); } }
    let ios = unsafe { ostream_base(this) };
    unsafe { w64(ios, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64); }
    basic_ios_init(ios, buf, isstd);
}
static mut OSTREAM_VBT: [i32; 2] = [0, 16];
static mut ISTREAM_VBT: [i32; 2] = [0, 24];
static mut IO_VBT_ISTREAM: [i32; 2] = [0, 32];
static mut IO_VBT_OSTREAM: [i32; 2] = [0, 16];

extern "win64" fn ostream_ctor(this: *mut u8, buf: *mut u8, isstd: bool) {
    ostream_ctor_vbt(this, core::ptr::addr_of!(OSTREAM_VBT) as *const i32, buf, isstd)
}
extern "win64" fn ostream_ctor_uninit(this: *mut u8, _isstd: bool) {
    ostream_ctor_vbt(this, core::ptr::addr_of!(OSTREAM_VBT) as *const i32, core::ptr::null_mut(), false)
}
extern "win64" fn ostream_dtor(this: *mut u8, _flags: u32) {
    if this.is_null() { return; }
    unsafe { let ios = ostream_base(this); if !ios.is_null() { ios_base_dtor(ios); } }
}
extern "win64" fn ostream_dtor_thunk(this: *mut u8) -> *mut u8 { this }
extern "win64" fn istream_ctor_vbt(this: *mut u8, vbtable: *const i32, buf: *mut u8, isstd: bool) {
    if this.is_null() { return; }
    unsafe { if r64(this, 0) == 0 || isstd { w64(this, 0, vbtable as usize as u64); } w64(this, 8, 0); }
    let ios = unsafe { istream_base(this) };
    unsafe { w64(ios, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64); }
    basic_ios_init(ios, buf, isstd);
}
extern "win64" fn istream_ctor(this: *mut u8, buf: *mut u8, isstd: bool) {
    istream_ctor_vbt(this, core::ptr::addr_of!(ISTREAM_VBT) as *const i32, buf, isstd)
}
extern "win64" fn istream_ctor4(this: *mut u8, buf: *mut u8, isstd: bool, _extra: bool) { istream_ctor(this, buf, isstd); }
extern "win64" fn istream_ctor_uninit(this: *mut u8) {
    istream_ctor_vbt(this, core::ptr::addr_of!(ISTREAM_VBT) as *const i32, core::ptr::null_mut(), false)
}
extern "win64" fn istream_dtor(this: *mut u8, _flags: u32) {
    if this.is_null() { return; }
    unsafe { let ios = istream_base(this); if !ios.is_null() { ios_base_dtor(ios); } }
}
extern "win64" fn iostream_ctor(this: *mut u8, buf: *mut u8) {
    if this.is_null() { return; }
    unsafe {
        // Callers (e.g. basic_stringstream) may have already placed their
        // derived vbtables at [this] and [this+16] describing where the
        // virtual basic_ios base lives (e.g. +152).  Keep those.
        if r64(this, 0) == 0 { w64(this, 0, core::ptr::addr_of!(IO_VBT_ISTREAM) as *const i32 as usize as u64); }
        if r64(this, 16) == 0 { w64(this, 16, core::ptr::addr_of!(IO_VBT_OSTREAM) as *const i32 as usize as u64); }
    }
    let ios = unsafe { istream_base(this) };
    unsafe { w64(ios, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64); }
    basic_ios_init(ios, buf, false);
}
extern "win64" fn iostream_dtor(this: *mut u8, _flags: u32) {
    if this.is_null() { return; }
    unsafe { ios_base_dtor(istream_base(this)); }
}
unsafe fn ostream_ios(this: *mut u8) -> *mut u8 { ostream_base(this) }
unsafe fn istream_ios(this: *mut u8) -> *mut u8 { istream_base(this) }

unsafe fn format_int_and_write(this: *mut u8, neg: bool, mag: u64, is_unsigned: bool) {
    let ios = ostream_ios(this);
    let flags = r32(ios, 24);
    let width = r64(ios, 40) as i64;
    let fill = *ios.add(88);
    w64(ios, 40, 0);
    let base = flags & FMT_BASEFIELD;
    let digits = if base == FMT_HEX {
        if flags & FMT_UPPERCASE != 0 { format!("{:X}", mag) } else { format!("{:x}", mag) }
    } else if base == FMT_OCT { format!("{:o}", mag) } else { format!("{}", mag) };
    let mut prefix = String::new();
    if neg && !is_unsigned { prefix.push('-'); }
    else if !is_unsigned && flags & FMT_SHOWPOS != 0 { prefix.push('+'); }
    if flags & FMT_SHOWBASE != 0 {
        if base == FMT_HEX { if flags & FMT_UPPERCASE != 0 { prefix.push_str("0X"); } else { prefix.push_str("0x"); } }
        else if base == FMT_OCT && !digits.starts_with('0') { prefix.push('0'); }
    }
    let total = prefix.len() + digits.len();
    let pad = if width > total as i64 { (width - total as i64) as usize } else { 0 };
    let mut out = String::new();
    if flags & FMT_LEFT != 0 {
        out.push_str(&prefix); out.push_str(&digits);
        for _ in 0..pad { out.push(fill as char); }
    } else if flags & FMT_INTERNAL != 0 {
        out.push_str(&prefix);
        for _ in 0..pad { out.push(fill as char); }
        out.push_str(&digits);
    } else {
        for _ in 0..pad { out.push(fill as char); }
        out.push_str(&prefix); out.push_str(&digits);
    }
    write_ostream_bytes(this, out.as_bytes());
}
unsafe fn write_ostream_bytes(this: *mut u8, data: &[u8]) {
    let ios = ostream_ios(this);
    let rdbuf = r64(ios, 72) as *mut u8;
    if rdbuf.is_null() { w32(ios, 16, r32(ios, 16) | ST_BADBIT); return; }
    for &b in data {
        if sb_sputc(rdbuf, b) == -1 { w32(ios, 16, r32(ios, 16) | ST_BADBIT); break; }
    }
}
// ---- wide (wchar_t) ostream operators ---------------------------------------
// P1: the @G@ stream operators were aliased to the char versions, which write
// single bytes through the *char* sb_sputc into a wchar_t buffer.  cl.exe's
// message formatter builds its output with std::basic_ostream<wchar_t> << int
// and << const wchar_t*, so the wide operators must emit 2-byte code units.
unsafe fn write_ostream_wbytes(this: *mut u8, data: &[u16]) {
    let ios = ostream_ios(this);
    let rdbuf = r64(ios, 72) as *mut u8;
    if rdbuf.is_null() { w32(ios, 16, r32(ios, 16) | ST_BADBIT); return; }
    for &c in data {
        if sb_w_sputc(rdbuf, c) == -1 { w32(ios, 16, r32(ios, 16) | ST_BADBIT); break; }
    }
}
unsafe fn format_wint_and_write(this: *mut u8, neg: bool, mag: u64, is_unsigned: bool) {
    let ios = ostream_ios(this);
    let flags = r32(ios, 24);
    let width = r64(ios, 40) as i64;
    let fill = *ios.add(88) as u16;
    w64(ios, 40, 0);
    let base = flags & FMT_BASEFIELD;
    let digits = if base == FMT_HEX {
        if flags & FMT_UPPERCASE != 0 { format!("{:X}", mag) } else { format!("{:x}", mag) }
    } else if base == FMT_OCT { format!("{:o}", mag) } else { format!("{}", mag) };
    let mut prefix = String::new();
    if neg && !is_unsigned { prefix.push('-'); }
    else if !is_unsigned && flags & FMT_SHOWPOS != 0 { prefix.push('+'); }
    if flags & FMT_SHOWBASE != 0 {
        if base == FMT_HEX { if flags & FMT_UPPERCASE != 0 { prefix.push_str("0X"); } else { prefix.push_str("0x"); } }
        else if base == FMT_OCT && !digits.starts_with('0') { prefix.push('0'); }
    }
    let total = prefix.len() + digits.len();
    let pad = if width > total as i64 { (width - total as i64) as usize } else { 0 };
    let mut out: Vec<u16> = Vec::new();
    let push = |out: &mut Vec<u16>, s: &str| { for c in s.encode_utf16() { out.push(c); } };
    if flags & FMT_LEFT != 0 {
        push(&mut out, &prefix); push(&mut out, &digits);
        for _ in 0..pad { out.push(fill); }
    } else if flags & FMT_INTERNAL != 0 {
        push(&mut out, &prefix);
        for _ in 0..pad { out.push(fill); }
        push(&mut out, &digits);
    } else {
        for _ in 0..pad { out.push(fill); }
        push(&mut out, &prefix); push(&mut out, &digits);
    }
    write_ostream_wbytes(this, &out);
}
extern "win64" fn ostream_w_operator_i64(this: *mut u8, v: i64) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let base = r32(ios, 24) & FMT_BASEFIELD;
        let (neg, mag) = if base == FMT_HEX || base == FMT_OCT {
            (false, (v as u64) & if base == FMT_HEX { u32::MAX as u64 } else { u64::MAX })
        } else if v < 0 { (true, v.unsigned_abs()) } else { (false, v as u64) };
        format_wint_and_write(this, neg, mag, false);
    }
    this
}
extern "win64" fn ostream_w_operator_i32(this: *mut u8, v: i32) -> *mut u8 { ostream_w_operator_i64(this, v as i64) }
extern "win64" fn ostream_w_operator_u64(this: *mut u8, v: u64) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe { format_wint_and_write(this, false, v, true); }
    this
}
extern "win64" fn ostream_w_operator_u32(this: *mut u8, v: u32) -> *mut u8 { ostream_w_operator_u64(this, v as u64) }
extern "win64" fn ostream_w_operator_i16(this: *mut u8, v: i16) -> *mut u8 { ostream_w_operator_i64(this, v as i64) }
extern "win64" fn ostream_w_operator_u16(this: *mut u8, v: u16) -> *mut u8 { ostream_w_operator_u64(this, v as u64) }
extern "win64" fn ostream_w_operator_bool(this: *mut u8, v: bool) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let s: &str = if r32(ios, 24) & FMT_BOOLALPHA != 0 { if v { "true" } else { "false" } } else { if v { "1" } else { "0" } };
        let w: Vec<u16> = s.encode_utf16().collect();
        write_ostream_wbytes(this, &w);
    }
    this
}
extern "win64" fn ostream_w_operator_f64(this: *mut u8, v: f64) -> *mut u8 {
    if this.is_null() { return this; }
    let mut s = format!("{}", v);
    if v.is_nan() { s = "nan".into(); }
    if v.is_infinite() { s = if v > 0.0 { "inf".into() } else { "-inf".into() }; }
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe { write_ostream_wbytes(this, &w); }
    this
}
extern "win64" fn ostream_w_operator_ptr(this: *mut u8, p: *const c_void) -> *mut u8 {
    if this.is_null() { return this; }
    let s = if p.is_null() { "0000000000000000".to_string() } else { format!("{:016X}", p as usize) };
    let w: Vec<u16> = s.encode_utf16().collect();
    unsafe { write_ostream_wbytes(this, &w); }
    this
}
extern "win64" fn ostream_w_put(this: *mut u8, ch: u16) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let rdbuf = r64(ios, 72) as *mut u8;
        if rdbuf.is_null() || sb_w_sputc(rdbuf, ch) == -1 { w32(ios, 16, r32(ios, 16) | ST_BADBIT); }
    }
    this
}
extern "win64" fn ostream_w_write(this: *mut u8, src: *const u16, n: i64) -> *mut u8 {
    if this.is_null() || src.is_null() || n <= 0 { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let rdbuf = r64(ios, 72) as *mut u8;
        if rdbuf.is_null() { w32(ios, 16, r32(ios, 16) | ST_BADBIT); return this; }
        let got = sb_w_sputn(rdbuf, src, n);
        if got != n { w32(ios, 16, r32(ios, 16) | ST_BADBIT); }
    }
    this
}
extern "win64" fn ostream_w_operator_sb(this: *mut u8, sb: *mut u8) -> *mut u8 {
    if this.is_null() || sb.is_null() { return this; }
    unsafe {
        let ob = r64(ostream_ios(this), 72) as *mut u8;
        loop {
            let c = sb_w_sgetc(sb);
            if c == -1 { break; }
            if sb_w_sputc(ob, c as u16) == -1 { break; }
        }
    }
    this
}

extern "win64" fn ostream_put(this: *mut u8, ch: u8) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let rdbuf = r64(ios, 72) as *mut u8;
        if rdbuf.is_null() || sb_sputc(rdbuf, ch) == -1 { w32(ios, 16, r32(ios, 16) | ST_BADBIT); }
    }
    this
}
extern "win64" fn ostream_write(this: *mut u8, src: *const u8, n: i64) -> *mut u8 {
    if this.is_null() || src.is_null() || n <= 0 { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let rdbuf = r64(ios, 72) as *mut u8;
        if rdbuf.is_null() { w32(ios, 16, r32(ios, 16) | ST_BADBIT); return this; }
        let got = sb_sputn(rdbuf, src, n);
        if got != n { w32(ios, 16, r32(ios, 16) | ST_BADBIT); }
    }
    this
}
extern "win64" fn ostream_osfx(this: *mut u8) {
    if this.is_null() { return; }
    unsafe {
        let ios = ostream_ios(this);
        if ios_base_good(ios) && r32(ios, 24) & FMT_UNITBUF != 0 {
            let rdbuf = r64(ios, 72) as *mut u8;
            if !rdbuf.is_null() && sb_pubsync(rdbuf) == -1 { w32(ios, 16, r32(ios, 16) | ST_BADBIT); }
        }
    }
}
extern "win64" fn ostream_flush(this: *mut u8) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let rdbuf = r64(ios, 72) as *mut u8;
        if rdbuf.is_null() { w32(ios, 16, r32(ios, 16) | ST_BADBIT); return this; }
        if sb_pubsync(rdbuf) == -1 { w32(ios, 16, r32(ios, 16) | ST_BADBIT); }
    }
    this
}
extern "win64" fn ostream_opfx(this: *mut u8) -> bool { if this.is_null() { false } else { unsafe { ios_base_good(ostream_ios(this)) } } }
extern "win64" fn ostream_operator_bool(this: *mut u8, v: bool) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let ios = ostream_ios(this);
        if r32(ios, 24) & FMT_BOOLALPHA != 0 {
            let s: &[u8] = if v { b"true" } else { b"false" };
            write_ostream_bytes(this, s);
        } else {
            let s: &[u8] = if v { b"1" } else { b"0" };
            write_ostream_bytes(this, s);
        }
    }
    this
}
extern "win64" fn ostream_operator_i64(this: *mut u8, v: i64) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let ios = ostream_ios(this);
        let base = r32(ios, 24) & FMT_BASEFIELD;
        let (neg, mag) = if base == FMT_HEX || base == FMT_OCT {
            (false, (v as u64) & if base == FMT_HEX { u32::MAX as u64 } else { u64::MAX })
        } else if v < 0 { (true, v.unsigned_abs()) } else { (false, v as u64) };
        format_int_and_write(this, neg, mag, false);
    }
    this
}
extern "win64" fn ostream_operator_i32(this: *mut u8, v: i32) -> *mut u8 { ostream_operator_i64(this, v as i64) }
extern "win64" fn ostream_operator_u32(this: *mut u8, v: u32) -> *mut u8 { ostream_operator_u64(this, v as u64) }
extern "win64" fn ostream_operator_i16(this: *mut u8, v: i16) -> *mut u8 { ostream_operator_i64(this, v as i64) }
extern "win64" fn ostream_operator_u16(this: *mut u8, v: u16) -> *mut u8 { ostream_operator_u64(this, v as u64) }
extern "win64" fn ostream_operator_u64(this: *mut u8, v: u64) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe { format_int_and_write(this, false, v, true); }
    this
}
extern "win64" fn ostream_operator_f64(this: *mut u8, v: f64) -> *mut u8 {
    if this.is_null() { return this; }
    let mut s = format!("{}", v);
    if v.is_nan() { s = "nan".into(); }
    if v.is_infinite() { s = if v > 0.0 { "inf".into() } else { "-inf".into() }; }
    unsafe { write_ostream_bytes(this, s.as_bytes()); }
    this
}
extern "win64" fn ostream_operator_ptr(this: *mut u8, p: *const c_void) -> *mut u8 {
    if this.is_null() { return this; }
    let s = if p.is_null() { "0000000000000000".to_string() } else { format!("{:016X}", p as usize) };
    unsafe { write_ostream_bytes(this, s.as_bytes()); }
    this
}
extern "win64" fn ostream_operator_sb(this: *mut u8, sb: *mut u8) -> *mut u8 {
    if this.is_null() || sb.is_null() { return this; }
    unsafe {
        let ob = r64(ostream_ios(this), 72) as *mut u8;
        loop {
            let c = sb_sgetc(sb);
            if c == -1 { break; }
            if sb_sputc(ob, c as u8) == -1 { break; }
        }
    }
    this
}
extern "win64" fn ostream_operator_manip(this: *mut u8, f: usize) -> *mut u8 {
    if this.is_null() || f == 0 { return this; }
    let func: extern "win64" fn(*mut u8) -> *mut u8 = unsafe { core::mem::transmute(f) };
    func(this)
}
extern "win64" fn ostream_operator_manip_ios(this: *mut u8, f: usize) -> *mut u8 {
    if this.is_null() || f == 0 { return this; }
    let func: extern "win64" fn(*mut u8) -> *mut u8 = unsafe { core::mem::transmute(f) };
    func(this);
    this
}
extern "win64" fn ostream_seekp(this: *mut u8) -> *mut u8 { this }

unsafe fn istream_rdbuf(this: *mut u8) -> *mut u8 { r64(istream_ios(this), 72) as *mut u8 }
extern "win64" fn istream_getc(this: *mut u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        let sb = istream_rdbuf(this);
        if sb.is_null() { return -1; }
        let c = sb_sbumpc(sb);
        if c == -1 { w32(istream_ios(this), 16, r32(istream_ios(this), 16) | (ST_EOF | ST_FAILBIT)); } else { w64(this, 8, 1); }
        c
    }
}
extern "win64" fn istream_ipfx(this: *mut u8, noskip: bool) -> bool {
    if this.is_null() { return false; }
    unsafe {
        let ios = istream_ios(this);
        if !ios_base_good(ios) { return false; }
        let tie = r64(ios, 80) as *mut u8;
        if !tie.is_null() && tie != this as *mut u8 {
            let _ = ostream_flush(tie);
            if !ios_base_good(ios) { return false; }
        }
        if !noskip && (r32(ios, 24) & FMT_SKIPWS != 0) {
            let sb = istream_rdbuf(this);
            loop {
                let c = sb_sgetc(sb);
                if c == -1 { w32(ios, 16, r32(ios, 16) | (ST_EOF | ST_FAILBIT)); return true; }
                let ch = c as u8;
                if ch != b' ' && ch != b'\t' && ch != b'\n' && ch != b'\r' && ch != 0x0b && ch != 0x0c { break; }
                sb_sbumpc(sb);
            }
        }
        true
    }
}
extern "win64" fn istream_isfx(_this: *mut u8) {}
extern "win64" fn istream_ipfx_pub(this: *mut u8, noskip: bool) -> bool { istream_ipfx(this, noskip) }
extern "win64" fn istream_operator_i64(this: *mut u8, out: *mut i64) -> *mut u8 {
    if this.is_null() || out.is_null() { return this; }
    unsafe {
        let ios = istream_ios(this);
        if !istream_ipfx(this, false) { return this; }
        let sb = istream_rdbuf(this);
        let mut buf = String::new();
        let mut c = sb_sgetc(sb);
        if c == -1 { w32(ios, 16, r32(ios, 16) | (ST_EOF | ST_FAILBIT)); return this; }
        let mut ch = c as u8;
        if ch == b'+' || ch == b'-' { buf.push(ch as char); sb_sbumpc(sb); c = sb_sgetc(sb); ch = if c == -1 { 0 } else { c as u8 }; }
        while c != -1 && ch.is_ascii_digit() { buf.push(ch as char); sb_sbumpc(sb); c = sb_sgetc(sb); ch = if c == -1 { 0 } else { c as u8 }; }
        if buf.is_empty() || buf == "+" || buf == "-" { w32(ios, 16, r32(ios, 16) | ST_FAILBIT); return this; }
        let base = if r32(ios, 24) & FMT_BASEFIELD == FMT_HEX { 16 } else if r32(ios, 24) & FMT_BASEFIELD == FMT_OCT { 8 } else { 10 };
        match i64::from_str_radix(&buf, base) {
            Ok(v) => { *out = v; }
            Err(_) => { w32(ios, 16, r32(ios, 16) | ST_FAILBIT); }
        }
        let _ = c;
    }
    this
}
extern "win64" fn istream_operator_u64(this: *mut u8, out: *mut u64) -> *mut u8 {
    let mut v: i64 = 0; istream_operator_i64(this, &mut v);
    if !out.is_null() { unsafe { *out = v as u64; } }
    this
}
extern "win64" fn istream_operator_i32(this: *mut u8, out: *mut i32) -> *mut u8 {
    let mut v: i64 = 0; istream_operator_i64(this, &mut v);
    if !out.is_null() { unsafe { *out = v as i32; } }
    this
}
extern "win64" fn istream_operator_u32(this: *mut u8, out: *mut u32) -> *mut u8 {
    let mut v: i64 = 0; istream_operator_i64(this, &mut v);
    if !out.is_null() { unsafe { *out = v as u32; } }
    this
}
extern "win64" fn istream_operator_i16(this: *mut u8, out: *mut i16) -> *mut u8 {
    let mut v: i64 = 0; istream_operator_i64(this, &mut v);
    if !out.is_null() { unsafe { *out = v as i16; } }
    this
}
extern "win64" fn istream_operator_u16(this: *mut u8, out: *mut u16) -> *mut u8 {
    let mut v: i64 = 0; istream_operator_i64(this, &mut v);
    if !out.is_null() { unsafe { *out = v as u16; } }
    this
}
extern "win64" fn istream_operator_f64(this: *mut u8, out: *mut f64) -> *mut u8 {
    if this.is_null() || out.is_null() { return this; }
    unsafe {
        let ios = istream_ios(this);
        if !istream_ipfx(this, false) { return this; }
        let sb = istream_rdbuf(this);
        let mut buf = String::new();
        let mut c = sb_sgetc(sb);
        if c == -1 { w32(ios, 16, r32(ios, 16) | (ST_EOF | ST_FAILBIT)); return this; }
        loop {
            let ch = c as u8;
            if ch.is_ascii_digit() || ch == b'.' || ch == b'-' || ch == b'+' || ch == b'e' || ch == b'E' {
                buf.push(ch as char); sb_sbumpc(sb); c = sb_sgetc(sb);
            } else { break; }
        }
        match buf.parse::<f64>() { Ok(v) => *out = v, Err(_) => { w32(ios, 16, r32(ios, 16) | ST_FAILBIT); } }
    }
    this
}
extern "win64" fn istream_operator_bool(this: *mut u8, out: *mut u8) -> *mut u8 {
    let mut v: i64 = 0; istream_operator_i64(this, &mut v);
    if !out.is_null() { unsafe { *out = if v != 0 { 1 } else { 0 }; } }
    this
}
extern "win64" fn istream_getline(this: *mut u8, buf: *mut u8, n: i64, delim: u8) -> *mut u8 {
    if this.is_null() || buf.is_null() || n <= 0 { return this; }
    unsafe {
        let ios = istream_ios(this);
        let sb = istream_rdbuf(this);
        let mut i = 0i64;
        while i + 1 < n {
            let c = sb_sbumpc(sb);
            if c == -1 { w32(ios, 16, r32(ios, 16) | (ST_EOF | ST_FAILBIT)); break; }
            if c as u8 == delim { break; }
            *buf.add(i as usize) = c as u8;
            i += 1;
        }
        *buf.add(i as usize) = 0;
    }
    this
}
extern "win64" fn istream_getline_n(this: *mut u8, buf: *mut u8, n: i64) -> *mut u8 { istream_getline(this, buf, n, b'\n') }
extern "win64" fn istream_read(this: *mut u8, buf: *mut u8, n: i64) -> *mut u8 {
    if this.is_null() || buf.is_null() || n <= 0 { return this; }
    unsafe {
        let ios = istream_ios(this);
        let sb = istream_rdbuf(this);
        let got = sb_sgetn(sb, buf, n);
        w64(this, 8, got as u64);
        if got != n { w32(ios, 16, r32(ios, 16) | (ST_EOF | ST_FAILBIT)); }
    }
    this
}
extern "win64" fn istream_gcount(this: *mut u8) -> i64 { unsafe { if this.is_null() { 0 } else { r64(this, 8) as i64 } } }
extern "win64" fn istream_peek(this: *mut u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe { let sb = istream_rdbuf(this); if sb.is_null() { return -1; } let c = sb_sgetc(sb); if c == -1 { w32(istream_ios(this), 16, r32(istream_ios(this), 16) | ST_EOF); } c }
}
extern "win64" fn istream_unget(this: *mut u8) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe { let sb = istream_rdbuf(this); if sb.is_null() { return this; } if sb_sungetc(sb) == -1 { w32(istream_ios(this), 16, r32(istream_ios(this), 16) | ST_FAILBIT); } }
    this
}
extern "win64" fn istream_sync(this: *mut u8) -> i32 {
    if this.is_null() { return 0; }
    unsafe { let sb = istream_rdbuf(this); if sb.is_null() { 0 } else { sb_pubsync(sb) } }
}
extern "win64" fn istream_readsome(this: *mut u8, buf: *mut u8, n: i64) -> i64 {
    if this.is_null() || buf.is_null() || n <= 0 { return 0; }
    unsafe {
        let sb = istream_rdbuf(this);
        let avail = sb_in_avail(sb);
        let take = avail.min(n);
        if take > 0 { sb_xsgetn(sb, buf, take) } else { 0 }
    }
}

// _Smanip<streamsize> `setw` and friends.
extern "win64" fn std_setw(ret: *mut u8, n: i64) {
    if !ret.is_null() { unsafe { w64(ret, 0, setw_fn as usize as u64); w64(ret, 8, n as u64); } }
}
extern "win64" fn setw_fn(ios: *mut u8, n: i64) -> *mut u8 { unsafe { w64(ios, 40, n as u64); } ios }
extern "win64" fn std_setprecision(ret: *mut u8, n: i64) {
    if !ret.is_null() { unsafe { w64(ret, 0, setprecision_fn as usize as u64); w64(ret, 8, n as u64); } }
}
extern "win64" fn setprecision_fn(ios: *mut u8, n: i64) -> *mut u8 { unsafe { w64(ios, 32, n as u64); } ios }
extern "win64" fn std_setbase(ret: *mut u8, n: i32) {
    if !ret.is_null() { unsafe { w64(ret, 0, setbase_fn as usize as u64); w64(ret, 8, n as u64); } }
}
extern "win64" fn setbase_fn(ios: *mut u8, b: i32) -> *mut u8 {
    unsafe {
        let old = r32(ios, 24);
        let mut nv = old & !FMT_BASEFIELD;
        match b { 8 => nv |= FMT_OCT, 16 => nv |= FMT_HEX, 10 => nv |= FMT_DEC, _ => nv = old & !FMT_BASEFIELD }
        w32(ios, 24, nv);
    }
    ios
}
extern "win64" fn std_setiosflags(ret: *mut u8, f: i32) {
    if !ret.is_null() { unsafe { w64(ret, 0, setiosflags_fn as usize as u64); w64(ret, 8, f as i64 as u64); } }
}
extern "win64" fn setiosflags_fn(ios: *mut u8, f: i32) -> *mut u8 { unsafe { let old = r32(ios, 24); w32(ios, 24, old | (f as u32 & 0xffff)); } ios }
extern "win64" fn std_resetiosflags(ret: *mut u8, f: i32) {
    if !ret.is_null() { unsafe { w64(ret, 0, resetiosflags_fn as usize as u64); w64(ret, 8, f as i64 as u64); } }
}
extern "win64" fn resetiosflags_fn(ios: *mut u8, f: i32) -> *mut u8 { unsafe { let old = r32(ios, 24); w32(ios, 24, old & !(f as u32)); } ios }

// ---- standard streams ------------------------------------------------------
static mut CONSOLE_OUT_VT: [usize; 15] = [0; 15];
static mut CONSOLE_IN_VT: [usize; 15] = [0; 15];

extern "win64" fn co_overflow(this: *mut u8, ch: i32) -> i32 {
    unsafe {
        let fd = *(this.add(104) as *const i32);
        if ch == -1 { return 0; }
        let b = [ch as u8];
        if fd == 2 { let _ = __windulator_crt_stderr_write(b.as_ptr(), 1); } else { let _ = __windulator_crt_stdout_write(b.as_ptr(), 1); }
        ch
    }
}
extern "win64" fn co_xsputn(this: *mut u8, src: *const u8, n: i64) -> i64 {
    if this.is_null() || src.is_null() || n <= 0 { return 0; }
    unsafe {
        let fd = *(this.add(104) as *const i32);
        let data = core::slice::from_raw_parts(src, n as usize);
        if fd == 2 { __windulator_crt_stderr_write(data.as_ptr(), data.len()) as i64 } else { __windulator_crt_stdout_write(data.as_ptr(), data.len()) as i64 }
    }
}
extern "win64" fn co_sync(_this: *mut u8) -> i32 { 0 }
extern "win64" fn ci_underflow(this: *mut u8) -> i32 {
    if this.is_null() { return -1; }
    unsafe {
        let fd = *(this.add(104) as *const i32);
        let mut b = 0u8;
        let n = read(fd, &mut b as *mut u8, 1);
        if n == 1 {
            let slot = this.add(112) as *mut u8;
            *slot = b;
            sb_setg(this, slot, slot, slot.add(1));
            b as i32
        } else { -1 }
    }
}
extern "win64" fn ci_uflow(this: *mut u8) -> i32 {
    let c = ci_underflow(this);
    if c == -1 { return -1; }
    unsafe { sb_setg(this, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()); }
    c
}

static mut COUT_OBJ: [u8; 112] = [0; 112];
static mut CERR_OBJ: [u8; 112] = [0; 112];
static mut CLOG_OBJ: [u8; 112] = [0; 112];
static mut CIN_OBJ: [u8; 120] = [0; 120];
static mut COUT_SB: [u8; 128] = [0; 128];
static mut CERR_SB: [u8; 128] = [0; 128];
static mut CLOG_SB: [u8; 128] = [0; 128];
static mut CIN_SB: [u8; 128] = [0; 128];
static mut PTR_COUT: u64 = 0;
static mut PTR_CERR: u64 = 0;
static mut PTR_CLOG: u64 = 0;
static mut PTR_CIN: u64 = 0;

fn init_streams() {
    init_vtables();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        CONSOLE_OUT_VT = *core::ptr::addr_of!(SB_VTABLE);
        CONSOLE_OUT_VT[3] = co_overflow as usize;
        CONSOLE_OUT_VT[4] = sb_pbackfail as usize;
        CONSOLE_OUT_VT[5] = sb_showmanyc as usize;
        CONSOLE_OUT_VT[6] = sb_underflow as usize;
        CONSOLE_OUT_VT[7] = sb_uflow as usize;
        CONSOLE_OUT_VT[8] = sb_xsgetn as usize;
        CONSOLE_OUT_VT[9] = co_xsputn as usize;
        CONSOLE_OUT_VT[13] = co_sync as usize;
        CONSOLE_IN_VT = *core::ptr::addr_of!(SB_VTABLE);
        CONSOLE_IN_VT[3] = sb_overflow as usize;
        CONSOLE_IN_VT[6] = ci_underflow as usize;
        CONSOLE_IN_VT[7] = ci_uflow as usize;
        let setup_out = |buf: *mut u8, sb: *mut u8, fd: i32| {
            core::ptr::write_bytes(sb, 0, 128);
            w64(sb, 0, core::ptr::addr_of_mut!(CONSOLE_OUT_VT) as usize as u64);
            w64(sb, 24, sb.add(8) as usize as u64);
            w64(sb, 32, sb.add(16) as usize as u64);
            w64(sb, 56, sb.add(40) as usize as u64);
            w64(sb, 64, sb.add(48) as usize as u64);
            w64(sb, 80, sb.add(72) as usize as u64);
            w64(sb, 88, sb.add(76) as usize as u64);
            let loc = calloc(1, 16);
            w64(sb, 96, loc as u64);
            *(sb.add(104) as *mut i32) = fd;
            core::ptr::write_bytes(buf, 0, 112);
            w64(buf, 0, core::ptr::addr_of!(OSTREAM_VBT) as *const i32 as usize as u64);
            let ios = buf.add(16);
            w64(ios, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64);
            ios_base_init(ios);
            w64(ios, 72, sb as u64);
            w64(ios, 80, 0);
            *ios.add(88) = b' ';
        };
        let setup_in = |buf: *mut u8, sb: *mut u8, fd: i32| {
            core::ptr::write_bytes(sb, 0, 128);
            w64(sb, 0, core::ptr::addr_of_mut!(CONSOLE_IN_VT) as usize as u64);
            w64(sb, 24, sb.add(8) as usize as u64);
            w64(sb, 32, sb.add(16) as usize as u64);
            w64(sb, 56, sb.add(40) as usize as u64);
            w64(sb, 64, sb.add(48) as usize as u64);
            w64(sb, 80, sb.add(72) as usize as u64);
            w64(sb, 88, sb.add(76) as usize as u64);
            let loc = calloc(1, 16);
            w64(sb, 96, loc as u64);
            *(sb.add(104) as *mut i32) = fd;
            core::ptr::write_bytes(buf, 0, 120);
            w64(buf, 0, core::ptr::addr_of!(ISTREAM_VBT) as *const i32 as usize as u64);
            let ios = buf.add(24);
            w64(ios, 0, core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64);
            ios_base_init(ios);
            w64(ios, 72, sb as u64);
            w64(ios, 80, 0);
            *ios.add(88) = b' ';
        };
        setup_out(core::ptr::addr_of_mut!(COUT_OBJ) as *mut u8, core::ptr::addr_of_mut!(COUT_SB) as *mut u8, 1);
        setup_out(core::ptr::addr_of_mut!(CERR_OBJ) as *mut u8, core::ptr::addr_of_mut!(CERR_SB) as *mut u8, 2);
        setup_out(core::ptr::addr_of_mut!(CLOG_OBJ) as *mut u8, core::ptr::addr_of_mut!(CLOG_SB) as *mut u8, 2);
        setup_in(core::ptr::addr_of_mut!(CIN_OBJ) as *mut u8, core::ptr::addr_of_mut!(CIN_SB) as *mut u8, 0);
        w64(core::ptr::addr_of_mut!(CIN_OBJ) as *mut u8, 24 + 80, core::ptr::addr_of_mut!(COUT_OBJ) as *mut u8 as u64);
        PTR_COUT = core::ptr::addr_of_mut!(COUT_OBJ) as *mut u8 as u64;
        PTR_CERR = core::ptr::addr_of_mut!(CERR_OBJ) as *mut u8 as u64;
        PTR_CLOG = core::ptr::addr_of_mut!(CLOG_OBJ) as *mut u8 as u64;
        PTR_CIN = core::ptr::addr_of_mut!(CIN_OBJ) as *mut u8 as u64;
    });
}

pub fn init() { init_streams(); }

// ---- locale / exception helpers -------------------------------------------
// Facet base object with a permissive vtable: the guest's inline locale code
// looks up facets by id in _Locimp::_Facetvec and calls a few virtuals
// (Decref/Incref, codecvt hooks).  Returning objects unchanged / zero is
// enough for the char-based streams we implement.
static mut FACET_VTABLE: [usize; 8] = [0; 8];
static mut LOCIMP_OBJ: [u8; 64] = [0; 64];
static mut FACET_OBJ: [u8; 64] = [0; 64];
static mut FACETVEC: [*mut u8; 256] = [core::ptr::null_mut(); 256];
static mut NEXT_FACET_ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Fallback facet virtual: return codecvt_base::noconv (3).  The inline
/// basic_filebuf code calls _Pcvt->out(...) / in(...) and switches on the
/// result; returning ok(0) without writing the out-parameter made it compute
/// a garbage write length (uninitialized _Dest).  noconv makes it fall back
/// to fputc/fgetc directly.
extern "win64" fn generic_facet_stub(_a: u64, _b: u64, _c: u64, _d: u64, _e: u64, _f: u64) -> u64 { 3 }
extern "win64" fn facet_decref(this: *mut u8) -> *mut u8 { this }
extern "win64" fn facet_incref(this: *mut u8) -> *mut u8 { this }
fn init_locale() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        FACET_VTABLE = [generic_facet_stub as usize, facet_decref as usize, facet_incref as usize,
                        generic_facet_stub as usize, generic_facet_stub as usize, generic_facet_stub as usize,
                        generic_facet_stub as usize, generic_facet_stub as usize];
        w64(core::ptr::addr_of_mut!(FACET_OBJ) as *mut u8, 0, core::ptr::addr_of_mut!(FACET_VTABLE) as usize as u64);
        for i in 0..256 { FACETVEC[i] = core::ptr::addr_of_mut!(FACET_OBJ) as *mut u8; }
        let loc = core::ptr::addr_of_mut!(LOCIMP_OBJ) as *mut u8;
        w64(loc, 0, core::ptr::addr_of_mut!(FACET_VTABLE) as usize as u64);
        w64(loc, 8, 0x4000_0000); // _Myrefs
        w64(loc, 16, core::ptr::addr_of_mut!(FACETVEC) as usize as u64);
        w64(loc, 24, 256);
        w32(loc, 32, 0xffff);
        *loc.add(36) = 0;
        w64(loc, 40, 0);
        *loc.add(48) = 0;
        // The guest's inline locale code reads _Locimp::_Facetvec (offset 16)
        // and _Facetcount (offset 24) and indexes the vector by the facet id.
        // Facet ids come from locale::id counters and can exceed 256, so
        // provide a large vector of valid facet objects instead of a 256-slot
        // array (and make the count match).
        let big = 4096usize;
        let v = unsafe { calloc(big, core::mem::size_of::<*mut u8>()) } as *mut *mut u8;
        for i in 0..big { unsafe { *v.add(i) = core::ptr::addr_of_mut!(FACET_OBJ) as *mut u8; } }
        w64(loc, 16, v as usize as u64);
        w64(loc, 24, big as u64);
    });
}
extern "win64" fn locale_ctor_default(this: *mut u8) {
    init_locale();
    if !this.is_null() { unsafe { core::ptr::write_bytes(this, 0, 16); w64(this, 8, core::ptr::addr_of_mut!(LOCIMP_OBJ) as *mut u8 as u64); } }
}
extern "win64" fn locale_dtor(_this: *mut u8) {}
extern "win64" fn locale_getgloballocale() -> *mut u8 { init_locale(); unsafe { core::ptr::addr_of_mut!(LOCIMP_OBJ) as *mut u8 } }
/// locale::_Init(bool) -> _Locimp*: the inline default/copy locale
/// constructors in MSVC headers call this and store the result as the
/// locale's _Ptr, then _Getfacet() reads _Facetcount/_Facetvec from it.
extern "win64" fn locale_init(_global: bool) -> *mut u8 { init_locale(); unsafe { core::ptr::addr_of_mut!(LOCIMP_OBJ) as *mut u8 } }
extern "win64" fn locale_id_operator(id: *mut u8) -> u64 {
    if id.is_null() { return 0; }
    unsafe {
        let v = r64(id, 0);
        if v != 0 { return v - 1; }
        let n = NEXT_FACET_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst) as u64;
        w64(id, 0, n + 1);
        n
    }
}
extern "win64" fn facet_ctor(_this: *mut u8, _refs: u64) {}
extern "win64" fn facet_dtor(_this: *mut u8, _flags: u32) {}
extern "win64" fn facet_getcat_ret(_f: *mut *const u8, _loc: *const u8) -> u64 { 0 }
extern "win64" fn std_uncaught_exception() -> bool { false }
extern "win64" fn std_uncaught_exceptions() -> i32 { 0 }
extern "win64" fn x_length_error(msg: *const u8) -> ! { let s = unsafe { cstr(msg) }; unsafe { fatal(&format!("std::length_error: {s}")) } }
extern "win64" fn x_out_of_range(msg: *const u8) -> ! { let s = unsafe { cstr(msg) }; unsafe { fatal(&format!("std::out_of_range: {s}")) } }
extern "win64" fn x_bad_alloc() -> ! { unsafe { fatal("std::bad_alloc") } }
extern "win64" fn x_bad_function_call() -> ! { unsafe { fatal("std::bad_function_call") } }
extern "win64" fn x_invalid_argument(msg: *const u8) -> ! { let s = unsafe { cstr(msg) }; unsafe { fatal(&format!("std::invalid_argument: {s}")) } }
extern "win64" fn x_runtime_error(msg: *const u8) -> ! { let s = unsafe { cstr(msg) }; unsafe { fatal(&format!("std::runtime_error: {s}")) } }
extern "win64" fn x_overflow_error(msg: *const u8) -> ! { let s = unsafe { cstr(msg) }; unsafe { fatal(&format!("std::overflow_error: {s}")) } }
extern "win64" fn syserror_map(err: i32) -> *const u8 {
    let s: &'static [u8] = match err { 2 => b"file not found\0", 13 => b"permission denied\0", _ => b"error\0" };
    s.as_ptr()
}
extern "win64" fn winerror_map(err: i32) -> i32 { match err { 2 => 2, 3 => 13, 5 => 1, 87 => 22, _ => 22 } }
extern "win64" fn lockit_ctor(_this: *mut u8, _kind: i32) {}
extern "win64" fn lockit_dtor(_this: *mut u8) {}
extern "win64" fn init_locks_ctor(_this: *mut u8) {}
extern "win64" fn init_locks_dtor(_this: *mut u8) {}
extern "win64" fn generic_stub(_a: u64, _b: u64, _c: u64, _d: u64, _e: u64, _f: u64) -> u64 { 0 }
extern "win64" fn fiopen_char(name: *const u8, mode: i32, _prot: i32) -> *mut c_void {
    let n = unsafe { cstr(name) };
    let mut m = String::new();
    if mode & 1 != 0 || mode & 2 == 0 { m.push('r'); } else { m.push('w'); }
    if mode & 2 != 0 && mode & 1 != 0 { m = "r+".into(); }
    if mode & 0x10 != 0 && mode & 1 == 0 { m = "w".into(); }
    if mode & 8 != 0 { m = "a".into(); }
    if mode & 0x20 != 0 && !m.contains('b') { m.push('b'); }
    let mut nb = n.into_bytes(); nb.push(0);
    let mut mb = m.into_bytes(); mb.push(0);
    unsafe { __windulator_crt_fopen(nb.as_ptr(), mb.as_ptr()) }
}
extern "win64" fn fiopen_w(_name: *const u16, _mode: i32, _prot: i32) -> *mut c_void { core::ptr::null_mut() }
extern "win64" fn execute_once(flag: *mut u8, init: usize, ctx: *mut u8, _arg: *mut c_void) -> bool {
    if flag.is_null() { return false; }
    unsafe { if *flag == 2 { return true; } *flag = 2; }
    let f: extern "win64" fn(*mut u8, *mut u8) -> i32 = unsafe { core::mem::transmute(init) };
    let _ = f(ctx, core::ptr::null_mut());
    true
}

static mut BADOFF: i64 = -1;

// ---- export table ----------------------------------------------------------

// ---- std::thread (C++ ABI) ------------------------------------------------------------
// MSVC std::thread stores { _Thrd_t _Thr; _Thrd_id_t _Id } where _Thrd_t is
// { void* _Hnd; unsigned int _Id } (x64).  We map the handle slot to a Win32
// thread id; join() reads _Thrd_t._Hnd and calls _Thrd_join.
#[repr(C)]
struct CppThread { hnd: u64, id: u32, pad: u32 }
#[repr(C)]
struct ThrdStart { func: usize, arg: usize }
extern "win64" fn cpp_thrd_tramp(p: *mut c_void) -> u32 {
    let a = unsafe { Box::from_raw(p as *mut ThrdStart) };
    let f: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(a.func) };
    let rc = f(a.arg as *mut c_void);
    rc
}
/// ?_Thrd_start@std@@YAHPEAU_Thrd_t@1@P6AHPEAX@Z1@Z (thrd*, start, arg)
extern "win64" fn cpp_thrd_start(thrd: *mut u8, start: usize, arg: usize) -> i32 {
    if thrd.is_null() || start == 0 { return 1; }
    let b = Box::into_raw(Box::new(ThrdStart { func: start, arg }));
    let tid = unsafe { __windulator_cpp_spawn(cpp_thrd_tramp as usize, b as usize) };
    if tid == 0 { unsafe { drop(Box::from_raw(b)); } return 1; }
    unsafe { *(thrd as *mut u64) = tid as u64; *(thrd.add(8) as *mut u32) = tid; }
    0
}
/// ?_Thrd_join@std@@YAHU_Thrd_t@1@PEAH@Z (thrd, *code) — wait for the thread.
extern "win64" fn cpp_thrd_join(thrd: u64, code: *mut i32) -> i32 {
    let tid = (thrd & 0xffff_ffff) as u32;
    if tid == 0 { if !code.is_null() { unsafe { *code = 0; } } return 0; }
    // Wait until the thread's ctl is finished (poll the registry).
    loop {
        let done = unsafe { __windulator_cpp_thread_done(tid) != 0 };
        if done { break; }
        windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(1));
    }
    if !code.is_null() { unsafe { *code = 0; } }
    0
}
extern "win64" fn cpp_thrd_id(thrd: u64) -> u32 { (thrd & 0xffff_ffff) as u32 }
extern "win64" fn cpp_thrd_current_id() -> u32 { unsafe { gettid() as u32 } }
extern "win64" fn cpp_thrd_detach(_thrd: u64) -> i32 { 0 }
extern "win64" fn cpp_thrd_hardware_concurrency() -> u32 { 4 }
extern "win64" fn cpp_thrd_sleep_for(ns: i64) { windulator_sys::thread::sleep(windulator_sys::time::Duration::from_nanos(ns.max(0) as u64)); }
extern "win64" fn cpp_thrd_yield() -> i32 { windulator_sys::thread::yield_now(); 0 }
/// ?_Cnd_register_at_thread_exit / unregister / do_broadcast: no-op for now.
extern "win64" fn cpp_noop(_a: usize, _b: usize, _c: usize) -> i32 { 0 }
extern "win64" fn cpp_noop2(_a: usize) -> i32 { 0 }
extern "win64" fn cpp_noop0() -> i32 { 0 }
// ---- locale facets: _New_Locimp / _Locimp_Addfac / _Incref / _Decref / codecvt ----
/// _Locimp object layout (MSVC x64): vfptr@0, _Myrefs@8, _Facetvec@16,
/// _Facetcount@24, _Catmask@32, _Xparent@36, _Name (_Yarn: char*@40, size_t@48).
/// _New_Locimp(const _Locimp&): allocate a new _Locimp (heap) copying the facet
/// vector, refcounts and name of the source.
extern "win64" fn cpp_new_locimp_copy(src: *const u8) -> *mut u8 {
    init_locale();
    if src.is_null() { return locale_init(false); }
    unsafe {
        let n = calloc(1, 64) as *mut u8;
        w64(n, 0, r64(src, 0));
        w64(n, 8, 1); // _Myrefs = 1
        let cnt = r64(src, 24) as usize;
        let sv = r64(src, 16) as *const *mut u8;
        let v = calloc(cnt.max(1), 8) as *mut *mut u8;
        if !sv.is_null() { for i in 0..cnt { *v.add(i) = *sv.add(i); } }
        w64(n, 16, v as usize as u64);
        w64(n, 24, cnt as u64);
        w32(n, 32, r32(src, 32));
        *n.add(36) = *src.add(36);
        w64(n, 40, r64(src, 40));
        w64(n, 48, r64(src, 48));
        n
    }
}
/// _Locimp::_Locimp(bool transparent): new empty _Locimp.
extern "win64" fn cpp_new_locimp(transparent: bool) -> *mut u8 {
    init_locale();
    unsafe {
        let n = calloc(1, 64) as *mut u8;
        w64(n, 0, r64(core::ptr::addr_of_mut!(LOCIMP_OBJ) as *const u8, 0));
        w64(n, 8, 1);
        let big = 4096usize;
        let v = calloc(big, 8) as *mut *mut u8;
        for i in 0..big { *v.add(i) = core::ptr::addr_of_mut!(FACET_OBJ) as *mut u8; }
        w64(n, 16, v as usize as u64); w64(n, 24, big as u64);
        *n.add(36) = transparent as u8;
        n
    }
}
/// _Locimp::_Locimp(const _Locimp&) (in-place copy ctor used by locale::_Init).
extern "win64" fn cpp_locimp_ctor_copy(this: *mut u8, right: *const u8) {
    if this.is_null() || right.is_null() { return; }
    unsafe {
        let n = cpp_new_locimp_copy(right);
        core::ptr::copy_nonoverlapping(n, this, 64);
        core::ptr::write_bytes(n, 0, 64);
        let _ = free(n);
    }
}
/// _Locimp_Addfac(_Locimp*, facet*, size_t id): put the facet in the vector at
/// `id` (growing the vector when needed) and incref it.
extern "win64" fn cpp_locimp_addfac(loc: *mut u8, facet: *mut u8, id: u64) {
    if loc.is_null() || facet.is_null() { return; }
    unsafe {
        let cnt = r64(loc, 24) as usize;
        let mut v = r64(loc, 16) as *mut *mut u8;
        let need = id as usize + 1;
        if need > cnt || v.is_null() {
            let ncnt = need.max(cnt).max(64);
            let nv = calloc(ncnt, 8) as *mut *mut u8;
            for i in 0..ncnt { *nv.add(i) = core::ptr::addr_of_mut!(FACET_OBJ) as *mut u8; }
            if !v.is_null() { for i in 0..cnt { *nv.add(i) = *v.add(i); } }
            v = nv;
            w64(loc, 16, v as usize as u64); w64(loc, 24, ncnt as u64);
        }
        *v.add(id as usize) = facet;
        // facet::_Incref (vtable slot 1)
        let vt = *(facet as *const *const usize);
        if !vt.is_null() { let inc: extern "win64" fn(*mut u8) = core::mem::transmute(*vt.add(1)); inc(facet); }
    }
}
extern "win64" fn cpp_facet_incref(this: *mut u8) {
    if this.is_null() { return; }
    unsafe { let r = r64(this, 8); w64(this, 8, r.wrapping_add(1)); }
}
extern "win64" fn cpp_facet_decref(this: *mut u8) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe { let r = r64(this, 8); if r > 0 { w64(this, 8, r - 1); } }
    this
}
/// codecvt<wchar_t, char, mbstate_t> vtable: 0 dtor, 1 _Incref, 2 _Decref,
/// 3 do_out, 4 do_in, 5 do_unshift, 6 do_encoding, 7 do_always_noconv,
/// 8 do_length, 9 do_max_length.
static mut CODECVT_VT: [usize; 10] = [0; 10];
static mut CODECVT_INIT: std::sync::Once = std::sync::Once::new();
fn codecvt_vt() -> *const usize {
    unsafe {
        CODECVT_INIT.call_once(|| {
            CODECVT_VT = [codecvt_dtor as usize, cpp_facet_incref as usize, cpp_facet_decref as usize,
                codecvt_out as usize, codecvt_in as usize, codecvt_unshift as usize,
                codecvt_encoding as usize, codecvt_always_noconv as usize, codecvt_length as usize, codecvt_max_length as usize];
        });
        core::ptr::addr_of!(CODECVT_VT) as *const usize
    }
}
extern "win64" fn codecvt_dtor(_this: *mut u8, _flags: u32) {}
extern "win64" fn codecvt_unshift(_this: *mut u8, _st: *mut u8, _f2: *mut u8, _l2: *mut u8, mid2: *mut *mut u8) -> i32 { if !mid2.is_null() { unsafe { *mid2 = _f2; } } 0 }
extern "win64" fn codecvt_encoding(_this: *mut u8) -> i32 { 0 }
extern "win64" fn codecvt_always_noconv(_this: *mut u8) -> i32 { 0 }
extern "win64" fn codecvt_max_length(_this: *mut u8) -> i32 { 6 }
/// do_out(state, f1, l1, mid1, f2, l2, mid2): UTF-16 (wchar_t) -> UTF-8.
extern "win64" fn codecvt_out(_this: *mut u8, _st: *mut u8, f1: *const u16, l1: *const u16, mid1: *mut *const u16, f2: *mut u8, l2: *mut u8, mid2: *mut *mut u8) -> i32 {
    unsafe {
        let mut p = f1; let mut q = f2;
        while p < l1 {
            let c = *p as u32;
            let cp = if (0xD800..0xDC00).contains(&c) && (p.add(1) as *const u16) < l1 {
                let c2 = *p.add(1) as u32;
                if (0xDC00..0xE000).contains(&c2) { p = p.add(1); 0x10000 + ((c - 0xD800) << 10) + (c2 - 0xDC00) } else { c }
            } else { c };
            let need = if cp < 0x80 { 1 } else if cp < 0x800 { 2 } else if cp < 0x10000 { 3 } else { 4 };
            if (l2 as usize) - (q as usize) < need { if !mid1.is_null() { *mid1 = p; } if !mid2.is_null() { *mid2 = q; } return 1; /* partial */ }
            if cp < 0x80 { *q = cp as u8; q = q.add(1); }
            else if cp < 0x800 { *q = (0xC0 | (cp >> 6)) as u8; *q.add(1) = (0x80 | (cp & 0x3F)) as u8; q = q.add(2); }
            else if cp < 0x10000 { *q = (0xE0 | (cp >> 12)) as u8; *q.add(1) = (0x80 | ((cp >> 6) & 0x3F)) as u8; *q.add(2) = (0x80 | (cp & 0x3F)) as u8; q = q.add(3); }
            else { *q = (0xF0 | (cp >> 18)) as u8; *q.add(1) = (0x80 | ((cp >> 12) & 0x3F)) as u8; *q.add(2) = (0x80 | ((cp >> 6) & 0x3F)) as u8; *q.add(3) = (0x80 | (cp & 0x3F)) as u8; q = q.add(4); }
            p = p.add(1);
        }
        if !mid1.is_null() { *mid1 = p; } if !mid2.is_null() { *mid2 = q; }
        0
    }
}
/// do_in(state, f1, l1, mid1, f2, l2, mid2): UTF-8 -> UTF-16 (wchar_t).
extern "win64" fn codecvt_in(_this: *mut u8, _st: *mut u8, f1: *const u8, l1: *const u8, mid1: *mut *const u8, f2: *mut u16, l2: *mut u16, mid2: *mut *mut u16) -> i32 {
    unsafe {
        let mut p = f1; let mut q = f2;
        while p < l1 {
            let b0 = *p as u32;
            let (cp, need) = if b0 < 0x80 { (b0, 1usize) } else if b0 & 0xE0 == 0xC0 { (b0 & 0x1F, 2) } else if b0 & 0xF0 == 0xE0 { (b0 & 0x0F, 3) } else if b0 & 0xF8 == 0xF0 { (b0 & 0x07, 4) } else { return 2 /* error */ };
            if (l1 as usize) - (p as usize) < need { if !mid1.is_null() { *mid1 = p; } if !mid2.is_null() { *mid2 = q; } return 1; }
            let mut cp = cp;
            for i in 1..need { cp = (cp << 6) | ((*p.add(i) as u32) & 0x3F); }
            if cp < 0x10000 {
                if (l2 as usize) - (q as usize) < 2 { if !mid1.is_null() { *mid1 = p; } if !mid2.is_null() { *mid2 = q; } return 1; }
                *q = cp as u16; q = q.add(1);
            } else {
                if (l2 as usize) - (q as usize) < 4 { if !mid1.is_null() { *mid1 = p; } if !mid2.is_null() { *mid2 = q; } return 1; }
                let v = cp - 0x10000; *q = (0xD800 + (v >> 10)) as u16; *q.add(1) = (0xDC00 + (v & 0x3FF)) as u16; q = q.add(2);
            }
            p = p.add(need);
        }
        if !mid1.is_null() { *mid1 = p; } if !mid2.is_null() { *mid2 = q; }
        0
    }
}
extern "win64" fn codecvt_length(_this: *mut u8, _st: *mut u8, f1: *const u8, l1: *const u8, count: u64) -> i32 {
    // Count bytes consumed for at most `count` output characters.
    let mut p = f1; let mut n = 0u64;
    unsafe {
        while p < l1 && n < count {
            let b0 = *p as u32;
            let need = if b0 < 0x80 { 1 } else if b0 & 0xE0 == 0xC0 { 2 } else if b0 & 0xF0 == 0xE0 { 3 } else if b0 & 0xF8 == 0xF0 { 4 } else { break };
            if (l1 as usize) - (p as usize) < need { break; }
            p = p.add(need); n += 1;
        }
    }
    (p as usize - f1 as usize) as i32
}
/// ?_Yarn<char>::operator=(const char*): _Yarn { char* _Myptr@0; char _Nul@8 }.
extern "win64" fn cpp_yarn_assign(this: *mut u8, right: *const u8) -> *mut u8 {
    if this.is_null() { return this; }
    unsafe {
        let old = r64(this, 0) as *mut u8;
        if old as *const u8 != right {
            if !old.is_null() { free(old); }
            if right.is_null() { w64(this, 0, 0); }
            else {
                let mut n = 0usize; while *right.add(n) != 0 { n += 1; }
                let p = malloc(n + 1);
                if !p.is_null() { core::ptr::copy_nonoverlapping(right, p, n); *p.add(n) = 0; }
                w64(this, 0, p as usize as u64);
            }
        }
    }
    this
}
/// ??0?$codecvt@_WDU_Mbstatet@@@std@@QEAA@_K@Z (this, refs): set the vtable
/// and base facet refcount.
extern "win64" fn cpp_codecvt_ctor_wchar(this: *mut u8, refs: u64) {
    if this.is_null() { return; }
    unsafe { w64(this, 0, codecvt_vt() as usize as u64); w64(this, 8, refs); }
}
extern "win64" fn cpp_codecvt_dtor_wchar(this: *mut u8, _flags: u32) { let _ = this; }
/// ?_Xregex_error@std@@YAXW4error_type@regex_constants@1@@Z
extern "win64" fn cpp_xregex_error(_e: u32) { unsafe { fatal("regex_error"); } }
/// Concurrency::details::_Threadpool_chore { void* _M_work@0; callback@8; data@16 }.
/// _Schedule_chore(chore*): run callback(data) on a new thread (this is how
/// std::async(std::launch::async) and parallel algorithms dispatch work).
#[repr(C)]
struct Chore { work: usize, callback: usize, data: usize }
extern "win64" fn cpp_chore_tramp(p: *mut c_void) -> u32 {
    let a = unsafe { Box::from_raw(p as *mut ThrdStart) };
    let f: extern "win64" fn(*mut c_void) = unsafe { core::mem::transmute(a.func) };
    f(a.arg as *mut c_void);
    0
}
extern "win64" fn cpp_schedule_chore(chore: *mut u8) -> i32 {
    if chore.is_null() { return 1; }
    let c = unsafe { &*(chore as *const Chore) };
    if c.callback == 0 { return 1; }
    let b = Box::into_raw(Box::new(ThrdStart { func: c.callback, arg: c.data }));
    let tid = unsafe { __windulator_cpp_spawn(cpp_chore_tramp as usize, b as usize) };
    if tid == 0 { unsafe { drop(Box::from_raw(b)); } return 1; }
    0
}
extern "win64" fn cpp_release_chore(_chore: *mut u8) -> i32 { 0 }
extern "win64" fn cpp_reschedule_chore(chore: *mut u8) -> i32 { cpp_schedule_chore(chore) }
/// ?__ExceptionPtr* helpers are implemented in seh (exception_ptr_symbols).

pub fn msvcp140_table() -> HashMap<String, u64> {
    init_streams();
    let mut t: HashMap<String, u64> = HashMap::new();
    let data: Vec<(&str, u64)> = unsafe {
        vec![
            ("?cout@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A", core::ptr::addr_of_mut!(COUT_OBJ) as usize as u64),
            ("?cerr@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A", core::ptr::addr_of_mut!(CERR_OBJ) as usize as u64),
            ("?clog@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A", core::ptr::addr_of_mut!(CLOG_OBJ) as usize as u64),
            ("?cin@std@@3V?$basic_istream@DU?$char_traits@D@std@@@1@A", core::ptr::addr_of_mut!(CIN_OBJ) as usize as u64),
            ("?_Ptr_cout@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA", core::ptr::addr_of_mut!(PTR_COUT) as usize as u64),
            ("?_Ptr_cerr@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA", core::ptr::addr_of_mut!(PTR_CERR) as usize as u64),
            ("?_Ptr_clog@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA", core::ptr::addr_of_mut!(PTR_CLOG) as usize as u64),
            ("?_Ptr_cin@std@@3PEAV?$basic_istream@DU?$char_traits@D@std@@@1@EA", core::ptr::addr_of_mut!(PTR_CIN) as usize as u64),
            ("?_Init_cnt@Init@ios_base@std@@0HA", INIT_CNT_VAR.as_ptr() as usize as u64),
            ("?_BADOFF@std@@3_JB", core::ptr::addr_of_mut!(BADOFF) as usize as u64),
            ("??_7ios_base@std@@6B@", core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64),
            ("??_7?$basic_ios@DU?$char_traits@D@std@@@std@@6B@", core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64),
            ("??_7?$basic_ios@GU?$char_traits@G@std@@@std@@6B@", core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64),
            ("??_7?$basic_ios@_WU?$char_traits@_W@std@@@std@@6B@", core::ptr::addr_of_mut!(IOS_VTABLE) as usize as u64),
            ("??_7?$basic_streambuf@DU?$char_traits@D@std@@@std@@6B@", core::ptr::addr_of_mut!(SB_VTABLE) as usize as u64),
            ("??_7?$basic_streambuf@GU?$char_traits@G@std@@@std@@6B@", core::ptr::addr_of_mut!(SB_VTABLE) as usize as u64),
            ("??_7?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@6B@", core::ptr::addr_of_mut!(SB_VTABLE) as usize as u64),
            ("??_8?$basic_ostream@DU?$char_traits@D@std@@@std@@7B@", core::ptr::addr_of!(OSTREAM_VBT) as usize as u64),
            ("??_8?$basic_ostream@GU?$char_traits@G@std@@@std@@7B@", core::ptr::addr_of!(OSTREAM_VBT) as usize as u64),
            ("??_8?$basic_ostream@_WU?$char_traits@_W@std@@@std@@7B@", core::ptr::addr_of!(OSTREAM_VBT) as usize as u64),
            ("??_8?$basic_istream@DU?$char_traits@D@std@@@std@@7B@", core::ptr::addr_of!(ISTREAM_VBT) as usize as u64),
            ("??_8?$basic_istream@GU?$char_traits@G@std@@@std@@7B@", core::ptr::addr_of!(ISTREAM_VBT) as usize as u64),
            ("??_8?$basic_istream@_WU?$char_traits@_W@std@@@std@@7B@", core::ptr::addr_of!(ISTREAM_VBT) as usize as u64),
            ("??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_istream@DU?$char_traits@D@std@@@1@@", core::ptr::addr_of!(IO_VBT_ISTREAM) as usize as u64),
            ("??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_ostream@DU?$char_traits@D@std@@@1@@", core::ptr::addr_of!(IO_VBT_OSTREAM) as usize as u64),
        ]
    };
    for (n, a) in data { t.insert(n.into(), a); }

    let funcs: Vec<(&str, usize)> = vec![
        ("_Mtx_init_in_situ", mtx_init_in_situ as usize),
        ("_Mtx_destroy_in_situ", mtx_destroy_in_situ as usize),
        ("_Mtx_lock", mtx_lock as usize), ("_Mtx_unlock", mtx_unlock as usize),
        ("_Mtx_trylock", mtx_trylock as usize), ("_Mtx_current_owns", mtx_current_owns as usize),
        ("_Mtx_getconcrtcs", mtx_getconcrtcs as usize),
        ("_Query_perf_counter", query_perf_counter as usize),
        ("_Query_perf_frequency", query_perf_frequency as usize),
        ("xtime_get", xtime_get as usize),
        ("_Xtime_diff_to_millis", xtime_diff_to_millis as usize),
        ("_Xtime_get_ticks", query_perf_counter as usize),
        ("_Thrd_sleep", thrd_sleep as usize),
        ("_Thrd_yield", thrd_yield as usize),
        ("_Thrd_hardware_concurrency", thrd_hardware_concurrency as usize),
        ("_Thrd_current", thrd_current as usize),
        ("_Thrd_equal", thrd_equal as usize),
        ("_Thrd_exit", thrd_exit as usize),
        ("_Thrd_detach", thrd_detach as usize),
        ("_Thrd_create", thrd_create as usize),
        ("_Mtx_init", mtx_init as usize),
        ("_Mtx_destroy", mtx_destroy as usize),
        ("_Cnd_init", cnd_init as usize),
        ("_Cnd_destroy", cnd_destroy as usize),
        ("_Cnd_init_in_situ", cnd_init_in_situ as usize), ("_Cnd_destroy_in_situ", cnd_destroy_in_situ as usize),
        ("_Cnd_signal", cnd_signal as usize), ("_Cnd_broadcast", cnd_broadcast as usize),
        ("_Cnd_wait", cnd_wait as usize), ("_Cnd_do_broadcast_at_thread_exit", cnd_do_broadcast_at_thread_exit as usize),
        ("_Thrd_id", thrd_id as usize), ("_Thrd_join", thrd_join as usize), ("_Thrd_abort", thrd_abort as usize),
        ("_Throw_C_error", throw_c_error as usize), ("_Throw_Cpp_error", throw_cpp_error as usize),
        ("??0ios_base@std@@IEAA@XZ", ios_base_ctor as usize),
        ("??1ios_base@std@@UEAA@XZ", ios_base_dtor_entry as usize),
        ("?_Init@ios_base@std@@IEAAXXZ", ios_base_init as usize),
        ("?clear@ios_base@std@@QEAAXH@Z", ios_base_clear1 as usize),
        ("?clear@ios_base@std@@QEAAXH_N@Z", ios_base_clear_state as usize),
        ("?clear@ios_base@std@@QEAAXI@Z", ios_base_clear1 as usize),
        ("?setstate@ios_base@std@@QEAAXH@Z", ios_base_setstate as usize),
        ("?setstate@ios_base@std@@QEAAXH_N@Z", ios_base_setstate as usize),
        ("?setstate@ios_base@std@@QEAAXI@Z", ios_base_setstate as usize),
        ("?good@ios_base@std@@QEBA_NXZ", ios_base_good as usize),
        ("?eof@ios_base@std@@QEBA_NXZ", ios_base_eof as usize),
        ("?fail@ios_base@std@@QEBA_NXZ", ios_base_fail as usize),
        ("?bad@ios_base@std@@QEBA_NXZ", ios_base_bad as usize),
        ("?rdstate@ios_base@std@@QEBAHXZ", ios_base_rdstate as usize),
        ("?exceptions@ios_base@std@@QEAAXH@Z", ios_base_exceptions_set as usize),
        ("?exceptions@ios_base@std@@QEAAXI@Z", ios_base_exceptions_set as usize),
        ("?exceptions@ios_base@std@@QEBAHXZ", ios_base_exceptions_get as usize),
        ("?flags@ios_base@std@@QEAAHH@Z", ios_base_flags_set as usize),
        ("?flags@ios_base@std@@QEBAHXZ", ios_base_flags_get as usize),
        ("?setf@ios_base@std@@QEAAHH@Z", ios_base_setf as usize),
        ("?setf@ios_base@std@@QEAAHHH@Z", ios_base_setf2 as usize),
        ("?unsetf@ios_base@std@@QEAAXH@Z", ios_base_unsetf as usize),
        ("?precision@ios_base@std@@QEAA_J_J@Z", ios_base_precision_set as usize),
        ("?precision@ios_base@std@@QEBA_JXZ", ios_base_precision_get as usize),
        ("?width@ios_base@std@@QEAA_J_J@Z", ios_base_width_set as usize),
        ("?width@ios_base@std@@QEBA_JXZ", ios_base_width_get as usize),
        ("??7ios_base@std@@QEBA_NXZ", ios_base_operand_not as usize),
        ("??Bios_base@std@@QEBA_NXZ", ios_base_operand_bool as usize),
        ("?xalloc@ios_base@std@@SAHXZ", ios_base_xalloc as usize),
        ("?iword@ios_base@std@@QEAAAEAJH@Z", ios_base_iword as usize),
        ("?pword@ios_base@std@@QEAAAEAPEAXH@Z", ios_base_pword as usize),
        ("?getloc@ios_base@std@@QEBA?AVlocale@2@XZ", ios_base_getloc as usize),
        ("?imbue@ios_base@std@@QEAA?AVlocale@2@AEBV32@@Z", ios_base_imbue as usize),
        ("?sync_with_stdio@ios_base@std@@SA_N_N@Z", ios_base_sync_with_stdio as usize),
        ("?copyfmt@ios_base@std@@QEAAAEAV12@AEBV12@@Z", ios_base_copyfmt as usize),
        ("?swap@ios_base@std@@QEAAXAEAV12@@Z", ios_base_swap as usize),
        ("?_Addstd@ios_base@std@@SAXPEAV12@@Z", ios_base_addstd as usize),
        ("?_Init_ctor@Init@ios_base@std@@CAXPEAV123@@Z", ios_init_ctor_static as usize),
        ("?_Init_dtor@Init@ios_base@std@@CAXPEAV123@@Z", ios_init_dtor_static as usize),
        ("??0Init@ios_base@std@@QEAA@XZ", ios_init_ctor as usize),
        ("??1Init@ios_base@std@@QEAA@XZ", ios_init_dtor as usize),
        ("?_Init_cnt_func@Init@ios_base@std@@CAAEAHXZ", ios_init_cnt_func as usize),
        ("??0?$basic_ios@DU?$char_traits@D@std@@@std@@IEAA@XZ", basic_ios_ctor as usize),
        ("??0?$basic_ios@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@@Z", basic_ios_ctor_buf as usize),
        ("??1?$basic_ios@DU?$char_traits@D@std@@@std@@UEAA@XZ", basic_ios_dtor_entry as usize),
        ("?init@?$basic_ios@DU?$char_traits@D@std@@@std@@IEAAXPEAV?$basic_streambuf@DU?$char_traits@D@std@@@2@_N@Z", basic_ios_init as usize),
        ("?clear@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXH_N@Z", basic_ios_clear as usize),
        ("?clear@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXI@Z", basic_ios_clear as usize),
        ("?setstate@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXH_N@Z", basic_ios_setstate as usize),
        ("?copyfmt@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAAEAV12@AEBV12@@Z", basic_ios_copyfmt as usize),
        ("?fill@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAADD@Z", basic_ios_fill_set as usize),
        ("?fill@?$basic_ios@DU?$char_traits@D@std@@@std@@QEBADXZ", basic_ios_fill_get as usize),
        ("?tie@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAPEAV?$basic_ostream@DU?$char_traits@D@std@@@2@PEAV32@@Z", basic_ios_tie_set as usize),
        ("?tie@?$basic_ios@DU?$char_traits@D@std@@@std@@QEBAPEAV?$basic_ostream@DU?$char_traits@D@std@@@2@XZ", basic_ios_tie_get as usize),
        ("?rdbuf@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAPEAV?$basic_streambuf@DU?$char_traits@D@std@@@2@PEAV32@@Z", basic_ios_rdbuf_set as usize),
        ("?rdbuf@?$basic_ios@DU?$char_traits@D@std@@@std@@QEBAPEAV?$basic_streambuf@DU?$char_traits@D@std@@@2@XZ", basic_ios_rdbuf_get as usize),
        ("?set_rdbuf@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXPEAV?$basic_streambuf@DU?$char_traits@D@std@@@2@@Z", basic_ios_set_rdbuf as usize),
        ("?widen@?$basic_ios@DU?$char_traits@D@std@@@std@@QEBADD@Z", basic_ios_widen as usize),
        ("?narrow@?$basic_ios@DU?$char_traits@D@std@@@std@@QEBADDD@Z", basic_ios_narrow as usize),
        ("?move@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAX$$QEAV12@@Z", basic_ios_move as usize),
        ("?move@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXAEAV12@@Z", basic_ios_move as usize),
        ("?swap@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAAXAEAV12@@Z", basic_ios_swap as usize),
        ("?imbue@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAA?AVlocale@2@AEBV32@@Z", ios_base_imbue as usize),
        ("??0?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAA@XZ", sb_ctor as usize),
        ("??0?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAA@AEBV01@@Z", sb_ctor_copy as usize),
        ("??0?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAA@W4_Uninitialized@1@@Z", sb_ctor_uninit as usize),
        ("??1?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAA@XZ", sb_dtor_entry as usize),
        ("??4?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAAEAV01@AEBV01@@Z", sb_assign as usize),
        ("?_Lock@?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAAXXZ", sb_lock as usize),
        ("?_Unlock@?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAAXXZ", sb_unlock as usize),
        ("?overflow@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHH@Z", sb_overflow as usize),
        ("?pbackfail@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHH@Z", sb_pbackfail as usize),
        ("?showmanyc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JXZ", sb_showmanyc as usize),
        ("?underflow@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ", sb_underflow as usize),
        ("?uflow@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ", sb_uflow as usize),
        ("?xsgetn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JPEAD_J@Z", sb_xsgetn as usize),
        ("?xsputn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JPEBD_J@Z", sb_xsputn as usize),
        ("?seekoff@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@_JHH@Z", sb_seekoff_stub as usize),
        ("?seekpos@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@V32@H@Z", sb_seekpos_stub as usize),
        ("?setbuf@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAPEAV12@PEAD_J@Z", sb_setbuf_stub as usize),
        ("?sync@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ", sb_sync_stub as usize),
        ("?imbue@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAXAEBVlocale@2@@Z", sb_imbue_stub as usize),
        ("?_Init@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXXZ", sb_init_std as usize),
        ("?_Init@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXPEAPEAD0PEAH001@Z", sb_init_ptrs as usize),
        ("?eback@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBAPEADXZ", sb_eback as usize),
        ("?gptr@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBAPEADXZ", sb_gptr as usize),
        ("?egptr@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBAPEADXZ", sb_egptr as usize),
        ("?pbase@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBAPEADXZ", sb_pbase as usize),
        ("?pptr@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBAPEADXZ", sb_pptr as usize),
        ("?epptr@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBAPEADXZ", sb_epptr as usize),
        ("?gbump@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXH@Z", sb_gbump as usize),
        ("?pbump@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXH@Z", sb_pbump as usize),
        ("?setg@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXPEAD00@Z", sb_setg as usize),
        ("?setp@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXPEAD00@Z", sb_setp3 as usize),
        ("?setp@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXPEAD0@Z", sb_setp2 as usize),
        ("?_Gnavail@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBA_JXZ", sb_gnavail as usize),
        ("?_Pnavail@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEBA_JXZ", sb_pnavail as usize),
        ("?_Gninc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAPEADXZ", sb_gninc as usize),
        ("?_Gnpreinc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAPEADXZ", sb_gnpreinc as usize),
        ("?_Gndec@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAPEADXZ", sb_gndec as usize),
        ("?_Pninc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAPEADXZ", sb_pninc as usize),
        ("?_Pninc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAPEAGXZ", sb_w_pninc as usize),
        ("?sputc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHD@Z", sb_sputc as usize),
        ("?sputn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAA_JPEBD_J@Z", sb_sputn as usize),
        ("?sgetc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHXZ", sb_sgetc as usize),
        ("?sbumpc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHXZ", sb_sbumpc as usize),
        ("?sgetn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAA_JPEAD_J@Z", sb_sgetn as usize),
        ("?snextc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHXZ", sb_snextc as usize),
        ("?sputbackc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHD@Z", sb_sputbackc as usize),
        ("?sungetc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHXZ", sb_sungetc as usize),
        ("?stossc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAXXZ", sb_sbumpc as usize),
        ("?in_avail@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAA_JXZ", sb_in_avail as usize),
        ("?pubsync@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAHXZ", sb_pubsync as usize),
        ("?pubsetbuf@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAAPEAV12@PEAD_J@Z", sb_pubsetbuf as usize),
        ("?pubimbue@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEAA?AVlocale@2@AEBV32@@Z", sb_pubimbue as usize),
        ("?getloc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@QEBA?AVlocale@2@XZ", sb_getloc as usize),
        ("?swap@?$basic_streambuf@DU?$char_traits@D@std@@@std@@IEAAXAEAV12@@Z", sb_swap as usize),
        ("??0?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@_N@Z", ostream_ctor as usize),
        ("??0?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAA@W4_Uninitialized@1@_N@Z", ostream_ctor_uninit as usize),
        ("??1?$basic_ostream@DU?$char_traits@D@std@@@std@@UEAA@XZ", ostream_dtor as usize),
        ("??_D?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAXXZ", ostream_dtor_thunk as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@H@Z", ostream_operator_i32 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@J@Z", ostream_operator_i32 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@_J@Z", ostream_operator_i64 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@F@Z", ostream_operator_i16 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@I@Z", ostream_operator_u32 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@K@Z", ostream_operator_u32 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@G@Z", ostream_operator_u16 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@_K@Z", ostream_operator_u64 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@_N@Z", ostream_operator_bool as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@M@Z", ostream_operator_f64 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@N@Z", ostream_operator_f64 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@O@Z", ostream_operator_f64 as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@PEBX@Z", ostream_operator_ptr as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@@Z", ostream_operator_sb as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@P6AAEAV01@AEAV01@@Z@Z", ostream_operator_manip as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@P6AAEAV?$basic_ios@DU?$char_traits@D@std@@@1@AEAV21@@Z@Z", ostream_operator_manip_ios as usize),
        ("??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@P6AAEAVios_base@1@AEAV21@@Z@Z", ostream_operator_manip_ios as usize),
        ("?put@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@D@Z", ostream_put as usize),
        ("?write@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@PEBD_J@Z", ostream_write as usize),
        ("?flush@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@XZ", ostream_flush as usize),
        ("?_Osfx@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAXXZ", ostream_osfx as usize),
        ("?opfx@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAA_NXZ", ostream_opfx as usize),
        ("?osfx@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAXXZ", ostream_osfx as usize),
        ("?seekp@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@_JH@Z", ostream_seekp as usize),
        ("??0?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@_N@Z", istream_ctor as usize),
        ("??0?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@_N1@Z", istream_ctor4 as usize),
        ("??0?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA@W4_Uninitialized@1@@Z", istream_ctor_uninit as usize),
        ("??1?$basic_istream@DU?$char_traits@D@std@@@std@@UEAA@XZ", istream_dtor as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAH@Z", istream_operator_i32 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAJ@Z", istream_operator_i32 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEA_J@Z", istream_operator_i64 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAF@Z", istream_operator_i16 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAG@Z", istream_operator_u16 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAI@Z", istream_operator_u32 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAK@Z", istream_operator_u32 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEA_K@Z", istream_operator_u64 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAN@Z", istream_operator_f64 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEAM@Z", istream_operator_f64 as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@AEA_N@Z", istream_operator_bool as usize),
        ("??5?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@@Z", istream_sync as usize),
        ("?getline@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@PEAD_J@Z", istream_getline_n as usize),
        ("?getline@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@PEAD_JD@Z", istream_getline as usize),
        ("?read@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@PEAD_J@Z", istream_read as usize),
        ("?readsome@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA_JPEAD_J@Z", istream_readsome as usize),
        ("?gcount@?$basic_istream@DU?$char_traits@D@std@@@std@@QEBA_JXZ", istream_gcount as usize),
        ("?peek@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAHXZ", istream_peek as usize),
        ("?unget@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@XZ", istream_unget as usize),
        ("?sync@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAHXZ", istream_sync as usize),
        ("?_Ipfx@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA_N_N@Z", istream_ipfx_pub as usize),
        ("?ipfx@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAA_N_N@Z", istream_ipfx_pub as usize),
        ("?isfx@?$basic_istream@DU?$char_traits@D@std@@@std@@QEAAXXZ", istream_isfx as usize),
        ("??0?$basic_iostream@DU?$char_traits@D@std@@@std@@QEAA@PEAV?$basic_streambuf@DU?$char_traits@D@std@@@1@@Z", iostream_ctor as usize),
        ("??1?$basic_iostream@DU?$char_traits@D@std@@@std@@UEAA@XZ", iostream_dtor as usize),
        ("?setw@std@@YA?AU?$_Smanip@_J@1@_J@Z", std_setw as usize),
        ("?setprecision@std@@YA?AU?$_Smanip@_J@1@_J@Z", std_setprecision as usize),
        ("?setbase@std@@YA?AU?$_Smanip@H@1@H@Z", std_setbase as usize),
        ("?setiosflags@std@@YA?AU?$_Smanip@H@1@H@Z", std_setiosflags as usize),
        ("?resetiosflags@std@@YA?AU?$_Smanip@H@1@H@Z", std_resetiosflags as usize),
        ("?uncaught_exception@std@@YA_NXZ", std_uncaught_exception as usize),
        ("?uncaught_exceptions@std@@YAHXZ", std_uncaught_exceptions as usize),
        ("?_Xlength_error@std@@YAXPEBD@Z", x_length_error as usize),
        ("?_Xout_of_range@std@@YAXPEBD@Z", x_out_of_range as usize),
        ("?_Xbad_alloc@std@@YAXXZ", x_bad_alloc as usize),
        ("?_Xbad_function_call@std@@YAXXZ", x_bad_function_call as usize),
        ("?_Xinvalid_argument@std@@YAXPEBD@Z", x_invalid_argument as usize),
        ("?_Xruntime_error@std@@YAXPEBD@Z", x_runtime_error as usize),
        ("?_Xoverflow_error@std@@YAXPEBD@Z", x_overflow_error as usize),
        ("?_Syserror_map@std@@YAPEBDH@Z", syserror_map as usize),
        ("?_Winerror_map@std@@YAHH@Z", winerror_map as usize),
        ("??0_Lockit@std@@QEAA@XZ", lockit_ctor as usize),
        ("??0_Lockit@std@@QEAA@H@Z", lockit_ctor as usize),
        ("??1_Lockit@std@@QEAA@XZ", lockit_dtor as usize),
        ("?_Lockit_ctor@_Lockit@std@@CAXPEAV12@@Z", lockit_ctor as usize),
        ("?_Lockit_dtor@_Lockit@std@@CAXPEAV12@@Z", lockit_dtor as usize),
        ("?_Init_locks_ctor@_Init_locks@std@@CAXPEAV12@@Z", init_locks_ctor as usize),
        ("?_Init_locks_dtor@_Init_locks@std@@CAXPEAV12@@Z", init_locks_dtor as usize),
        ("?_Execute_once@std@@YAHAEAUonce_flag@1@P6AHPEAX1PEAPEAX@Z1@Z", execute_once as usize),
        ("?_Fiopen@std@@YAPEAU_iobuf@@PEBDHH@Z", fiopen_char as usize),
        ("?_Fiopen@std@@YAPEAU_iobuf@@PEBGHH@Z", fiopen_w as usize),
        ("?_Fiopen@std@@YAPEAU_iobuf@@PEB_WHH@Z", fiopen_w as usize),
        ("??0locale@std@@QEAA@XZ", locale_ctor_default as usize),
        ("??0locale@std@@QEAA@AEBV01@@Z", locale_ctor_default as usize),
        ("??1locale@std@@QEAA@XZ", locale_dtor as usize),
        ("?_Getgloballocale@locale@std@@CAPEAV_Locimp@12@XZ", locale_getgloballocale as usize),
        ("?_Init@locale@std@@CAPEAV_Locimp@12@_N@Z", locale_init as usize),
        ("??Bid@locale@std@@QEAA_KXZ", locale_id_operator as usize),
        ("??0facet@locale@std@@IEAA@_K@Z", facet_ctor as usize),
        ("??1facet@locale@std@@MEAA@XZ", facet_dtor as usize),
        // std::thread ABI
        ("?_Thrd_start@std@@YAHPEAU_Thrd_t@1@P6AHPEAX@Z1@Z", cpp_thrd_start as usize),
        ("?_Thrd_join@std@@YAHU_Thrd_t@1@PEAH@Z", cpp_thrd_join as usize),
        ("?_Thrd_id@std@@YAHU_Thrd_t@1@@Z", cpp_thrd_id as usize),
        ("?_Thrd_detach@std@@YAHU_Thrd_t@1@@Z", cpp_thrd_detach as usize),
        ("?_Thrd_hardware_concurrency@std@@YAHXZ", cpp_thrd_hardware_concurrency as usize),
        ("?_Thrd_sleep_for@std@@YAX_J@Z", cpp_thrd_sleep_for as usize),
        ("?_Thrd_yield@std@@YAHXZ", cpp_thrd_yield as usize),
        ("?_Cnd_register_at_thread_exit@std@@YAHPEAU_Cnd_t@1@PEAU_Mtx_t@1@PEAX@Z", cpp_noop as usize),
        ("?_Cnd_unregister_at_thread_exit@std@@YAXPEAU_Mtx_t@1@@Z", cpp_noop2 as usize),
        ("?_Cnd_do_broadcast_at_thread_exit@std@@YAXXZ", cpp_noop0 as usize),
        ("?_Xregex_error@std@@YAXW4error_type@regex_constants@1@@Z", cpp_xregex_error as usize),
        ("??4?$_Yarn@D@std@@QEAAAEAV01@PEBD@Z", cpp_yarn_assign as usize),
        ("??0?$codecvt@_WDU_Mbstatet@@@std@@QEAA@_K@Z", cpp_codecvt_ctor_wchar as usize),
        ("??1?$codecvt@_WDU_Mbstatet@@@std@@MEAA@XZ", cpp_codecvt_dtor_wchar as usize),
        ("?_New_Locimp@_Locimp@locale@std@@CAPEAV123@AEBV123@@Z", cpp_new_locimp_copy as usize),
        ("??0_Locimp@locale@std@@AEAA@_N@Z", cpp_new_locimp as usize),
        ("??0_Locimp@locale@std@@AEAA@AEBV012@@Z", cpp_new_locimp as usize),
        ("?_Locimp_Addfac@_Locimp@locale@std@@CAXPEAV123@PEAVfacet@23@_K@Z", cpp_locimp_addfac as usize),
        ("?_Incref@facet@locale@std@@UEAAXXZ", cpp_facet_incref as usize),
        ("?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ", cpp_facet_decref as usize),
        // concurrency runtime (std::async) — no-op task plumbing
        ("??0task_continuation_context@Concurrency@@AEAA@XZ", cpp_noop2 as usize),
        ("?_LogScheduleTask@_TaskEventLogger@details@Concurrency@@QEAAX_N@Z", cpp_noop2 as usize),
        ("?_LogCancelTask@_TaskEventLogger@details@Concurrency@@QEAAXXZ", cpp_noop2 as usize),
        ("?_LogTaskCompleted@_TaskEventLogger@details@Concurrency@@QEAAXXZ", cpp_noop2 as usize),
        ("?_LogTaskExecutionCompleted@_TaskEventLogger@details@Concurrency@@QEAAXXZ", cpp_noop2 as usize),
        ("?_LogWorkItemCompleted@_TaskEventLogger@details@Concurrency@@QEAAXXZ", cpp_noop2 as usize),
        ("?_LogWorkItemStarted@_TaskEventLogger@details@Concurrency@@QEAAXXZ", cpp_noop2 as usize),
        ("?_Schedule_chore@details@Concurrency@@YAHPEAU_Threadpool_chore@12@@Z", cpp_schedule_chore as usize),
        ("?_Release_chore@details@Concurrency@@YAXPEAU_Threadpool_chore@12@@Z", cpp_release_chore as usize),
        ("?_Reschedule_chore@details@Concurrency@@YAHPEBU_Threadpool_chore@12@@Z", cpp_reschedule_chore as usize),
        ("?_Reset@_ContextCallback@details@Concurrency@@AEAAXXZ", cpp_noop2 as usize),
        ("?_Capture@_ContextCallback@details@Concurrency@@AEAAXXZ", cpp_noop2 as usize),
        ("?_CallInContext@_ContextCallback@details@Concurrency@@QEBAXV?$function@$$A6AXXZ@std@@_N@Z", cpp_noop as usize),
        ("?_ReportUnobservedException@details@Concurrency@@YAXXZ", cpp_noop0 as usize),
        ("?ReportUnhandledError@_ExceptionHolder@details@Concurrency@@AEAAXXZ", cpp_noop2 as usize),
        ("?GetCurrentThreadId@platform@details@Concurrency@@YAJXZ", cpp_thrd_current_id as usize),
    ];
    for (n, a) in funcs { t.insert(n.into(), a as u64); }
    // locale::id data symbols (each is an 8-byte object used as a facet index).
    // Allocate stable per-name storage lazily and return non-null pointers.
    for line in include_str!("../../../tools/abi/msvcp140_exports.txt").lines() {
        let name = line.trim();
        if name.starts_with("?id@") && name.ends_with("@A") {
            let p = unsafe { calloc(1, 16) };
            t.insert(name.to_string(), p as usize as u64);
        }
        // P1: `@@1` is not a data-symbol encoding — function names such as
        // `??0?$basic_iostream@GU?$char_traits@G@std@@@std@@QEAA@...` contain
        // `@@@1@@` (the template arg list) and were misclassified as data,
        // getting a calloc block instead of a function pointer (cl.exe called
        // it -> SIGSEGV).
        // P1: only *actual* data symbols get calloc storage.  Function names
        // ending in `Z` contain `@@2`/`@@1`/`@@0` as part of template
        // arguments (e.g. `...@std@@@2@XZ` = `std::`), so the old substring
        // test turned e.g. basic_ios<wchar_t>::rdbuf() into a data block.
        let is_data = name.starts_with("??_7") || name.starts_with("??_8") || name.starts_with("??_S") || name.starts_with("??_R")
            || (!name.ends_with('Z') && (name.contains("@@3") || name.contains("@@2") || name.contains("@@0") || name.contains("@@1")));
        if is_data {
            // Remaining data symbols (vtables/vbtables/locale facet statics):
            // give distinct writable storage instead of mapping to code.
            t.entry(name.to_string()).or_insert_with(|| unsafe { calloc(1, 64) } as usize as u64);
        }
    }


    for line in include_str!("../../../tools/abi/msvcp140_exports.txt").lines() {
        let name = line.trim();
        if name.is_empty() { continue; }
        // Exports not implemented above go through the observable auto-stub
        // thunk (WINDULATOR_AUTOSTUB_REPORT / STRICT / tests/abi/autostub_gate.py)
        // instead of a silent `return 0`: a missing C++ runtime entry must be
        // reported, not mis-typed as a successful value (codecvt::out ok,
        // null pointer, ...).
        if let std::collections::hash_map::Entry::Vacant(e) = t.entry(name.to_string()) {
            let a = crate::autostub::autostub_thunk("msvcp140.dll", name);
            if a != 0 { e.insert(a); }
        }
    }
    for (n, a) in crate::seh::exception_ptr_symbols() { t.insert(n.to_string(), a as u64); }
    // P1: wchar_t (`@G@`) stream/ios exports have the same ABI layout as the
    // char (`@D@`) implementations; alias them so real MSVC tools (cl.exe
    // constructs std::basic_iostream<wchar_t>) run instead of hitting the
    // uninitialised-object auto-stub.  Export names encode the character type
    // in several places (`@GU?$char_traits@G@std@@@std@@`, and parameter types
    // such as `PEAV?$basic_streambuf@GU?$char_traits@G@std@@@1@`).
    let all_keys: Vec<(String, u64)> = t.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let mut wide_fixed = 0usize;
    for (wide, v) in &all_keys {
        if !crate::autostub::is_autostub(*v as usize) { continue; }
        if !wide.contains("@GU?$char_traits@G@std@@@") { continue; }
        let mut narrow = wide.replace("@GU?$char_traits@G@std@@@", "@DU?$char_traits@D@std@@@");
        // char vs wchar_t argument/return types: narrow (char) variants use
        // `PEAD`/`D`/`HD` where wide uses `PEAG`/`G`/`HG`.
        narrow = narrow.replace("PEAG", "PEAD")
            .replace("QEAAGG@Z", "QEAAHD@Z")
            .replace("QEBAGXZ", "QEBADXZ")
            .replace("QEBAGD@Z", "QEBADD@Z")
            .replace("QEBADGD@Z", "QEBADDD@Z")
            .replace("QEAAGXZ", "QEAADXZ")
            .replace("QEAAGH@Z", "QEAAHH@Z")
            .replace("QEBAGH@Z", "QEBADH@Z")
            .replace("QEAAG_J@Z", "QEAAH_J@Z")
            .replace("QEBAG_J@Z", "QEBAD_J@Z")
            .replace("PEAG_J@Z", "PEAD_J@Z");
        if let Some(nv) = t.get(&narrow).copied() {
            if !crate::autostub::is_autostub(nv as usize) {
                t.insert(wide.clone(), nv);
                wide_fixed += 1;
            }
        }
    }
    // Wide ostream operator<< overloads (write 2-byte code units).
    for (wide, f) in [
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@H@Z", ostream_w_operator_i32 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@J@Z", ostream_w_operator_i32 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@_J@Z", ostream_w_operator_i64 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@F@Z", ostream_w_operator_i16 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@I@Z", ostream_w_operator_u32 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@K@Z", ostream_w_operator_u32 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@G@Z", ostream_w_operator_u16 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@_K@Z", ostream_w_operator_u64 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@_N@Z", ostream_w_operator_bool as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@M@Z", ostream_w_operator_f64 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@N@Z", ostream_w_operator_f64 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@O@Z", ostream_w_operator_f64 as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@PEBX@Z", ostream_w_operator_ptr as usize),
        ("??6?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV01@PEAV?$basic_streambuf@GU?$char_traits@G@std@@@1@@Z", ostream_w_operator_sb as usize),
        ("?put@?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV12@G@Z", ostream_w_put as usize),
        ("?write@?$basic_ostream@GU?$char_traits@G@std@@@std@@QEAAAEAV12@PEBG_J@Z", ostream_w_write as usize),
    ] {
        t.insert(wide.to_string(), f as u64);
    }
    // Wide streambuf members must step by 2-byte code units.
    for (wide, f) in [
        ("?sputc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@QEAAGG@Z", sb_w_sputc as usize),
        ("?sputn@?$basic_streambuf@GU?$char_traits@G@std@@@std@@QEAA_JPEBG_J@Z", sb_w_sputn as usize),
        ("?xsputn@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA_JPEBG_J@Z", sb_w_xsputn as usize),
        ("?xsgetn@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA_JPEAG_J@Z", sb_w_xsgetn as usize),
        ("?sgetc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@QEAAGXZ", sb_w_sgetc as usize),
        ("?sbumpc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@QEAAGXZ", sb_w_sbumpc as usize),
        ("?snextc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@QEAAGXZ", sb_w_snextc as usize),
        ("?uflow@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAGXZ", sb_w_uflow as usize),
        ("?gbump@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAXH@Z", sb_w_gbump as usize),
        ("?pbump@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAXH@Z", sb_w_pbump as usize),
        ("?gninc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAPEAGXZ", sb_w_gninc as usize),
        ("?pninc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAPEAGXZ", sb_w_pninc as usize),
        ("?egptr@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEBAPEAGXZ", sb_w_egptr as usize),
        ("?epptr@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEBAPEAGXZ", sb_w_epptr as usize),
        ("?setg@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAXPEAG00@Z", sb_w_setg as usize),
        ("?setp@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAXPEAG00@Z", sb_w_setp3 as usize),
        ("?setp@?$basic_streambuf@GU?$char_traits@G@std@@@std@@IEAAXPEAG0@Z", sb_w_setp2 as usize),
    ] {
        t.insert(wide.to_string(), f as u64);
    }
    t
}

pub fn concrt140_table() -> HashMap<String, u64> {
    let mut t = HashMap::new();
    for line in include_str!("../../../tools/abi/concrt140_exports.txt").lines() {
        let name = line.trim();
        if name.is_empty() { continue; }
        // Observable auto-stub (see msvcp140_table).
        let a = crate::autostub::autostub_thunk("concrt140.dll", name);
        t.insert(name.to_string(), if a != 0 { a } else { generic_stub as usize as u64 });
    }
    t.insert("_Mtx_lock".into(), mtx_lock as usize as u64);
    t.insert("_Mtx_unlock".into(), mtx_unlock as usize as u64);
    t.insert("_Cnd_wait".into(), cnd_wait as usize as u64);
    t.insert("_Cnd_broadcast".into(), cnd_broadcast as usize as u64);
    t.insert("?_Throw_Cpp_error@std@@YAXH@Z".into(), throw_cpp_error as usize as u64);
    t.insert("?_Xbad_alloc@std@@YAXXZ".into(), x_bad_alloc as usize as u64);
    t.insert("?_Xbad_function_call@std@@YAXXZ".into(), x_bad_function_call as usize as u64);
    t.insert("?_Xlength_error@std@@YAXPEBD@Z".into(), x_length_error as usize as u64);
    t.insert("?_Xout_of_range@std@@YAXPEBD@Z".into(), x_out_of_range as usize as u64);
    t
}
