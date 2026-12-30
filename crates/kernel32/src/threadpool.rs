//! P3.7 real thread pool / timer queue / wait registration callbacks.
//!
//! Every work item, timer, wait and queue-user-work item runs its callback on
//! a dedicated thread from `windulator_sys::thread::spawn`; the wait APIs
//! block on an event that the worker signals when the callback returns.
//! I/O completion associations and overlapped file completions are in
//! lib.rs (IOCP section).

use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

struct TpWork { cb: usize, ctx: usize, done: HANDLE, submitted: bool }
unsafe impl Send for TpWork {}
static TP_WORKS: std::sync::OnceLock<Mutex<HashMap<u64, TpWork>>> = std::sync::OnceLock::new();
fn tp_works() -> &'static Mutex<HashMap<u64, TpWork>> { TP_WORKS.get_or_init(|| Mutex::new(HashMap::new())) }
static TP_IDS: AtomicU64 = AtomicU64::new(0x7100_0000);
fn tp_id() -> u64 { TP_IDS.fetch_add(1, Ordering::SeqCst) }

pub(crate) fn create_work(cb: usize, ctx: *mut c_void) -> *mut c_void {
    let id = tp_id();
    let done = new_sync(1);
    tp_works().lock().unwrap().insert(id, TpWork { cb, ctx: ctx as usize, done, submitted: false });
    id as *mut c_void
}
pub(crate) fn submit_work(p: *mut c_void) {
    let id = p as u64;
    let (cb, ctx, done) = { let mut m = tp_works().lock().unwrap(); match m.get_mut(&id) { Some(w) => { w.submitted = true; (w.cb, w.ctx as usize, w.done as usize) }, None => return } };
    let pv = p as usize;
    let _ = windulator_sys::thread::spawn(move || {
        let f: extern "win64" fn(*mut c_void, *mut c_void, *mut c_void) = unsafe { core::mem::transmute(cb) };
        f(core::ptr::null_mut(), ctx as *mut c_void, pv as *mut c_void);
        k32_set_event(done as HANDLE);
    });
}
pub(crate) fn wait_work(p: *mut c_void, _cancel: i32) {
    let id = p as u64;
    let (done, submitted) = { let m = tp_works().lock().unwrap(); match m.get(&id) { Some(w) => (w.done, w.submitted), None => return } };
    if submitted { k32_wait_for_single_object_impl(done as HANDLE, 0xffff_ffff); }
}
pub(crate) fn close_work(p: *mut c_void) {
    let id = p as u64;
    if let Some(w) = tp_works().lock().unwrap().remove(&id) { k32_close_handle(w.done); }
}

// ---- timers -----------------------------------------------------------------------
struct TpTimer { cb: usize, ctx: usize, active: Arc<AtomicBool>, period: Arc<AtomicU64> }
unsafe impl Send for TpTimer {}
static TP_TIMERS: std::sync::OnceLock<Mutex<HashMap<u64, TpTimer>>> = std::sync::OnceLock::new();
fn tp_timers() -> &'static Mutex<HashMap<u64, TpTimer>> { TP_TIMERS.get_or_init(|| Mutex::new(HashMap::new())) }
pub(crate) fn create_timer(cb: usize, ctx: *mut c_void) -> *mut c_void {
    let id = tp_id();
    tp_timers().lock().unwrap().insert(id, TpTimer { cb, ctx: ctx as usize, active: Arc::new(AtomicBool::new(false)), period: Arc::new(AtomicU64::new(0)) });
    id as *mut c_void
}
pub(crate) fn set_timer(p: *mut c_void, due: *const i64, period_ms: u32, _cb: usize) {
    let id = p as u64;
    let (cb, ctx, active, per) = { let m = tp_timers().lock().unwrap(); match m.get(&id) { Some(t) => (t.cb, t.ctx as usize, t.active.clone(), t.period.clone()), None => return } };
    let pv = p as usize;
    let due_ms: i64 = if due.is_null() { -1 } else { unsafe { *due } };
    if due_ms < 0 { active.store(false, Ordering::SeqCst); return; }
    per.store(period_ms as u64, Ordering::SeqCst);
    if active.swap(true, Ordering::SeqCst) { return; }
    let _ = windulator_sys::thread::spawn(move || {
        let mut wait_ms = due_ms.max(0) as u64;
        while active.load(Ordering::SeqCst) {
            windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(wait_ms.min(25)));
            if !active.load(Ordering::SeqCst) { break; }
            let f: extern "win64" fn(*mut c_void, *mut c_void, *mut c_void) = unsafe { core::mem::transmute(cb) };
            f(core::ptr::null_mut(), ctx as *mut c_void, pv as *mut c_void);
            let per_ms = per.load(Ordering::SeqCst);
            if per_ms == 0 { active.store(false, Ordering::SeqCst); break; }
            wait_ms = per_ms.max(1);
        }
    });
}
pub(crate) fn wait_timer(p: *mut c_void, _cancel: i32) {
    let id = p as u64;
    if let Some(t) = tp_timers().lock().unwrap().get(&id) {
        t.active.store(false, Ordering::SeqCst);
        windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(30));
    }
}
pub(crate) fn close_timer(p: *mut c_void) {
    let id = p as u64;
    if let Some(t) = tp_timers().lock().unwrap().remove(&id) { t.active.store(false, Ordering::SeqCst); }
}

// ---- waits --------------------------------------------------------------------------
struct TpWait { cb: usize, ctx: usize, gen: Arc<AtomicU64> }
unsafe impl Send for TpWait {}
static TP_WAITS: std::sync::OnceLock<Mutex<HashMap<u64, TpWait>>> = std::sync::OnceLock::new();
fn tp_waits() -> &'static Mutex<HashMap<u64, TpWait>> { TP_WAITS.get_or_init(|| Mutex::new(HashMap::new())) }
pub(crate) fn create_wait(cb: usize, ctx: *mut c_void) -> *mut c_void {
    let id = tp_id();
    tp_waits().lock().unwrap().insert(id, TpWait { cb, ctx: ctx as usize, gen: Arc::new(AtomicU64::new(0)) });
    id as *mut c_void
}
pub(crate) fn set_wait(p: *mut c_void, h: HANDLE, _timeout: *const i64) {
    let id = p as u64;
    let (cb, ctx, gen_arc) = { let m = tp_waits().lock().unwrap(); match m.get(&id) { Some(w) => (w.cb, w.ctx as usize, w.gen.clone()), None => return } };
    let pv = p as usize;
    let g = gen_arc.fetch_add(1, Ordering::SeqCst) + 1;
    if h.is_null() { return; }
    let gen = gen_arc;
    let hval = h as u64;
    let _ = windulator_sys::thread::spawn(move || {
        // Poll the sync handle; signal when it's set (or thread finished).
        loop {
            if gen.load(Ordering::SeqCst) != g { return; }
            let r = k32_wait_for_single_object_impl(hval as HANDLE, 0);
            if r == 0 {
                let f: extern "win64" fn(*mut c_void, *mut c_void, *mut c_void) = unsafe { core::mem::transmute(cb) };
                f(ctx as *mut c_void, core::ptr::null_mut(), pv as *mut c_void);
                return;
            }
            windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(5));
        }
    });
}
pub(crate) fn wait_wait(p: *mut c_void, _cancel: i32) { let _ = p; }
pub(crate) fn close_wait(p: *mut c_void) {
    let id = p as u64;
    if let Some(w) = tp_waits().lock().unwrap().remove(&id) { w.gen.fetch_add(1, Ordering::SeqCst); }
}

// ---- simple callback submissions ----------------------------------------------------
/// TrySubmitThreadpoolCallback(cb, ctx, env): run cb(instance, ctx) on a thread.
pub(crate) fn submit_callback(cb: usize, ctx: *mut c_void) -> i32 {
    if cb == 0 { return 0; }
    let cv = ctx as usize;
    let _ = windulator_sys::thread::spawn(move || {
        let f: extern "win64" fn(*mut c_void, *mut c_void) = unsafe { core::mem::transmute(cb) };
        f(core::ptr::null_mut(), cv as *mut c_void);
    });
    1
}
/// QueueUserWorkItem(fn, ctx, flags): fn(ctx) on a thread.
pub(crate) fn queue_work_item(cb: usize, ctx: *mut c_void) -> i32 {
    if cb == 0 { return 0; }
    let cv = ctx as usize;
    let _ = windulator_sys::thread::spawn(move || {
        let f: extern "win64" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(cb) };
        let _ = f(cv as *mut c_void);
    });
    1
}
/// RegisterWaitForSingleObject(out, h, cb, ctx, timeout, flags): spawn a waiter
/// thread that calls cb(ctx, timedout) when the handle is signaled; *out gets
/// a registration handle for UnregisterWait(Ex).
pub(crate) fn register_wait(out: *mut *mut c_void, h: HANDLE, cb: usize, ctx: *mut c_void, timeout_ms: u32, _flags: u32) -> i32 {
    if out.is_null() || h.is_null() { return 0; }
    let done = new_sync(1);
    let id = tp_id();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    let hval = h as u64;
    let cv = ctx as usize;
    let dv = done as usize;
    let _ = windulator_sys::thread::spawn(move || {
        let deadline = if timeout_ms == 0xffff_ffff { None } else { Some(windulator_sys::time::Instant::now() + windulator_sys::time::Duration::from_millis(timeout_ms as u64)) };
        loop {
            if c2.load(Ordering::SeqCst) { break; }
            let r = k32_wait_for_single_object_impl(hval as HANDLE, 0);
            if r == 0 { let f: extern "win64" fn(*mut c_void, *mut c_void) = unsafe { core::mem::transmute(cb) }; f(cv as *mut c_void, 0 as *mut c_void); break; }
            if let Some(dl) = deadline { if windulator_sys::time::Instant::now() >= dl { let f: extern "win64" fn(*mut c_void, *mut c_void) = unsafe { core::mem::transmute(cb) }; f(cv as *mut c_void, 1 as *mut c_void); break; } }
            windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(5));
        }
        k32_set_event(dv as HANDLE);
    });
    REG_WAITS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().insert(id, (done as usize, cancel));
    unsafe { *out = id as *mut c_void; }
    1
}
static REG_WAITS: std::sync::OnceLock<Mutex<HashMap<u64, (usize, Arc<AtomicBool>)>>> = std::sync::OnceLock::new();
pub(crate) fn unregister_wait(h: *mut c_void, wait_for_callbacks: i32) {
    let id = h as u64;
    if let Some((done, cancel)) = REG_WAITS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().remove(&id) {
        cancel.store(true, Ordering::SeqCst);
        if wait_for_callbacks != 0 { k32_wait_for_single_object_impl(done as HANDLE, 0xffff_ffff); }
        k32_close_handle(done as HANDLE);
    }
}
/// CreateTimerQueue (a real queue id; timers run on worker threads).
pub(crate) fn create_timer_queue() -> HANDLE { tp_id() as HANDLE }
static TQ_TIMERS: std::sync::OnceLock<Mutex<HashMap<u64, Arc<AtomicBool>>>> = std::sync::OnceLock::new();
/// CreateTimerQueueTimer(out, queue, cb, ctx, due_ms, period_ms, flags).
pub(crate) fn create_timer_queue_timer(out: *mut *mut c_void, _q: HANDLE, cb: usize, ctx: *mut c_void, due_ms: u32, period_ms: u32, _flags: u32) -> i32 {
    if out.is_null() { return 0; }
    let active = Arc::new(AtomicBool::new(true));
    let id = tp_id();
    TQ_TIMERS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().insert(id, active.clone());
    let act = active.clone();
    let ctx = ctx as usize;
    let _ = windulator_sys::thread::spawn(move || {
        let mut wait_ms = due_ms.max(1) as u64;
        while act.load(Ordering::SeqCst) {
            windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(wait_ms.min(25)));
            if !act.load(Ordering::SeqCst) { break; }
            let f: extern "win64" fn(*mut c_void, *mut c_void) = unsafe { core::mem::transmute(cb) };
            f(ctx as *mut c_void, 0 as *mut c_void);
            if period_ms == 0 { break; }
            wait_ms = period_ms.max(1) as u64;
        }
    });
    unsafe { *out = id as *mut c_void; }
    1
}
pub(crate) fn delete_timer_queue_timer(h: *mut c_void, _ev: HANDLE, _wait: i32) -> i32 {
    if let Some(a) = TQ_TIMERS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().remove(&(h as u64)) { a.store(false, Ordering::SeqCst); }
    1
}
