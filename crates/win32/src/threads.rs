//! Cross-thread suspension and register-context capture for the base-linux
//! host backend.
//!
//! CoreCLR's GC suspends every other managed thread with `SuspendThread`,
//! captures its register context with `GetThreadContext`, scans its stack,
//! and resumes it with `ResumeThread`.  The host implements that with a
//! dedicated signal (SIGUSR1): `SuspendThread` sends the signal to the target
//! thread, whose handler records the interrupted register state from the
//! Linux ucontext and blocks on a futex until `ResumeThread` wakes it.

use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use crate::seh::{Context, CONTEXT_FULL};

// Host signal/futex/unwinder primitives come from `windulator_sys` (the
// single OS boundary).  On a microkernel backend these are replaced by TCB
// suspend/resume + register reads.
use windulator_sys as sys;
const SIGUSR1: i32 = 10;
const FUTEX_WAIT: i64 = sys::FUTEX_WAIT as i64;
const FUTEX_WAKE: i64 = sys::FUTEX_WAKE as i64;

/// Per-thread suspension/context state shared between the kernel32 thread
/// table and the signal handler.
pub struct ThreadCtl {
    pub finished: AtomicBool,
    pub tid: AtomicU32,
    /// Thread exit code (valid once `finished` is set).
    pub exit_code: AtomicU32,
    guest: UnsafeCell<GuestFrame>,
    ucontext: AtomicU64,
    pub suspend_count: AtomicU32,
    /// Suspend request sequence, incremented by suspend() on 0->1.
    req: AtomicU32,
    /// Last request sequence the signal handler captured; also the futex word
    /// used to wake both the suspend waiter and the parked handler.
    ack: AtomicU32,
    pub has_ctx: AtomicBool,
    /// True when the reported context was synthesized from the PE caller of a
    /// host blocking API (thread was blocked inside host code) rather than
    /// captured at a real PE instruction.  Such a context is valid for stack
    /// walking but must not be used to redirect/resume the thread (restoring
    /// it would skip the blocking call).
    synthetic: AtomicBool,
    ctx: core::cell::UnsafeCell<Context>,
}
unsafe impl Sync for ThreadCtl {}
unsafe impl Send for ThreadCtl {}

impl ThreadCtl {
    pub fn new() -> Self {
        ThreadCtl {
            finished: AtomicBool::new(false),
            tid: AtomicU32::new(0),
            exit_code: AtomicU32::new(0),
            guest: core::cell::UnsafeCell::new(GuestFrame { rip: 0, rsp: 0, rbp: 0, rbx: 0, rsi: 0, rdi: 0, r12: 0, r13: 0, r14: 0, r15: 0 }),
            ucontext: AtomicU64::new(0),
            suspend_count: AtomicU32::new(0),
            req: AtomicU32::new(0),
            ack: AtomicU32::new(0),
            has_ctx: AtomicBool::new(false),
            synthetic: AtomicBool::new(false),
            ctx: core::cell::UnsafeCell::new(unsafe { core::mem::zeroed() }),
        }
    }
}

thread_local! {
    static CURRENT_CTL: Cell<*const ThreadCtl> = const { Cell::new(core::ptr::null()) };
}

/// Bind the current host thread to its `ThreadCtl` (called when a Win32
/// thread starts and lazily for the main thread).
fn set_current_signal(ctl: *const ThreadCtl) {
    CURRENT_CTL.with(|c| c.set(ctl));
}

/// Called from the naked entry trampolines of blocking kernel32 Win64 APIs
/// with a pointer to a saved record:
///   [0]=rbx [1]=rbp [2]=rsi [3]=rdi [4]=r12 [5]=r13 [6]=r14 [7]=r15
///   [8]=return address (PE caller RIP) [9]=caller RSP after return
/// If the caller is PE code, remember that exact caller frame so a GC
/// suspension delivered while the thread is blocked inside host code can
/// present a real PE frame to CoreCLR's stack walker.
#[no_mangle]
pub extern "win64" fn capture_entry_win64(rec: *const u64) {
    unsafe {
        let rip = *rec.add(8);
        if !crate::seh::is_pe_code(rip) { return; }
        let p = CURRENT_CTL.with(|c| c.get());
        if p.is_null() { return; }
        let ctl = &*p;
        let g = &mut *ctl.guest.get();
        *g = GuestFrame {
            rip,
            rsp: *rec.add(9),
            rbp: *rec.add(1),
            rbx: *rec.add(0),
            rsi: *rec.add(2),
            rdi: *rec.add(3),
            r12: *rec.add(4),
            r13: *rec.add(5),
            r14: *rec.add(6),
            r15: *rec.add(7),
        };
    }
}

/// Clear the blocking-call guest snapshot after the blocking API returns, so
/// a later suspension in non-trampoline host code does not report a stale
/// caller frame that is no longer on the stack.
#[no_mangle]
pub extern "win64" fn clear_entry_win64() {
    let p = CURRENT_CTL.with(|c| c.get());
    if p.is_null() { return; }
    let ctl = unsafe { &*p };
    unsafe {
        let g = &mut *ctl.guest.get();
        *g = GuestFrame { rip: 0, rsp: 0, rbp: 0, rbx: 0, rsi: 0, rdi: 0, r12: 0, r13: 0, r14: 0, r15: 0 };
    }
}

/// Snapshot the current thread's register state into `ctl`.
fn capture_current_signal(ctl: &ThreadCtl) {
    unsafe {
        let ctx = &mut *ctl.ctx.get();
        crate::seh::crt_rtl_capture_context(ctx as *mut Context);
        ctx.context_flags = CONTEXT_FULL;
        ctl.has_ctx.store(true, Ordering::SeqCst);
    }
}
/// Copy the captured context into a Win64 `CONTEXT` buffer.
///
/// If the thread was suspended while blocked inside host (Rust) wait code,
/// its RIP/RSP point at frames with no Windows unwind metadata.  CoreCLR's
/// GC stack walker cannot unwind those, so report the context of the nearest
/// Windows caller instead: scan the captured stack for the first return
/// address that lies in a PE module (CoreCLR / managed code) and present that
/// frame's context (callee-saved registers are preserved by the host frames).
fn copy_ctx_signal(ctl: &ThreadCtl, out: *mut c_void) -> bool {
    if out.is_null() || !ctl.has_ctx.load(Ordering::SeqCst) { return false; }
    unsafe {
        let mut ctx = *ctl.ctx.get();
        // Windows reports trap-frame state when the caller asks with
        // CONTEXT_EXCEPTION_REQUEST; CoreCLR's IsContextSafeToRedirect requires
        // CONTEXT_EXCEPTION_REPORTING to be set (and no ACTIVE bits), otherwise
        // it refuses to redirect and GC suspension spins forever.
        let req = (out as *const Context).read().context_flags;
        if req & 0x4000_0000 != 0 && !ctl.synthetic.load(Ordering::SeqCst) {
            ctx.context_flags = (ctx.context_flags & !0x1800_0000) | 0x8000_0000;
        }
        core::ptr::copy_nonoverlapping(&ctx as *const Context as *const u8, out as *mut u8, core::mem::size_of::<Context>());
    }
    true
}

const URC_NORMAL_STOP: i32 = 4;
const URC_CONTINUE_UNWIND: i32 = 8;

#[derive(Clone, Copy)]
struct GuestFrame {
    rip: u64, rsp: u64, rbp: u64, rbx: u64, rsi: u64, rdi: u64,
    r12: u64, r13: u64, r14: u64, r15: u64,
}
struct WalkState {
    guest: GuestFrame,
    last: GuestFrame,
    have_last: bool,
}
unsafe fn read_frame_regs(ctx: *mut c_void, ip: u64, rsp: u64) -> GuestFrame {
    // DWARF x86_64 register numbers.
    GuestFrame {
        rip: ip,
        rsp,
        rbp: sys::unwind_gr(ctx, 6) as u64,
        rbx: sys::unwind_gr(ctx, 3) as u64,
        rsi: sys::unwind_gr(ctx, 4) as u64,
        rdi: sys::unwind_gr(ctx, 5) as u64,
        r12: sys::unwind_gr(ctx, 12) as u64,
        r13: sys::unwind_gr(ctx, 13) as u64,
        r14: sys::unwind_gr(ctx, 14) as u64,
        r15: sys::unwind_gr(ctx, 15) as u64,
    }
}
extern "C" fn find_guest_frame(ctx: *mut c_void, arg: *mut c_void) -> i32 {
    unsafe {
        let ip = sys::unwind_ip(ctx) as u64;
        let st = &mut *(arg as *mut WalkState);
        let cfa = sys::unwind_cfa(ctx) as u64;
        if ip != 0 && crate::seh::is_pe_code_async(ip) {
            st.guest = read_frame_regs(ctx, ip, sys::unwind_gr(ctx, 7) as u64);
            return URC_NORMAL_STOP;
        }
        // Boundary frame: this host (Rust/Win64-ABI) frame returns into PE
        // code (its return address sits at CFA-8).  libgcc cannot unwind past
        // this point (PE code has no DWARF FDE), so present the call site in
        // the PE caller directly: RIP = return address, RSP = CFA, and the
        // callee-saved registers as restored by this frame's CFI (which are
        // the values the PE caller had; the interrupted ucontext registers are
        // inside SysV host code and may already have been clobbered).
        if cfa >= 16 {
            let ret = *((cfa - 8) as *const u64);
            if ret != 0 && crate::seh::is_pe_code_async(ret) {
                st.guest = read_frame_regs(ctx, ip, cfa);
                st.guest.rip = ret;
                st.guest.rsp = cfa;
                return URC_NORMAL_STOP;
            }
            st.last = GuestFrame { rip: ip, rsp: cfa, rbp: 0, rbx: 0, rsi: 0, rdi: 0, r12: 0, r13: 0, r14: 0, r15: 0 };
            st.have_last = true;
        }
    }
    URC_CONTINUE_UNWIND
}

/// Public wrapper: the guest (PE) caller RIP of the current Win32 call, or 0.
pub fn guest_caller() -> u64 { discover_guest_frame().rip }
/// Walk this thread's stack with the host DWARF unwinder and return the
/// first PE (guest) caller frame, if any.
fn discover_guest_frame() -> GuestFrame {
    let mut st = WalkState {
        guest: GuestFrame { rip: 0, rsp: 0, rbp: 0, rbx: 0, rsi: 0, rdi: 0, r12: 0, r13: 0, r14: 0, r15: 0 },
        last: GuestFrame { rip: 0, rsp: 0, rbp: 0, rbx: 0, rsi: 0, rdi: 0, r12: 0, r13: 0, r14: 0, r15: 0 },
        have_last: false,
    };
    unsafe {
        sys::unwind_backtrace(find_guest_frame, &mut st as *mut WalkState as *mut c_void);
    }
    let mut gf = st.guest;
    if gf.rip == 0 && st.have_last && st.last.rsp >= 8 {
        let ret = unsafe { *((st.last.rsp - 8) as *const u64) };
        if ret != 0 && crate::seh::is_pe_code(ret) {
            gf = st.last;
            gf.rip = ret;
            gf.rsp = st.last.rsp;
        }
    }
    gf
}

extern "C" fn suspend_handler(_sig: i32, _info: *const u8, uctx: *mut u8) {
    let p = CURRENT_CTL.with(|c| c.get());
    if p.is_null() { return; }
    let ctl = unsafe { &*p };
    let mut sig_rip = 0u64;
    unsafe {
        // Linux x86_64 ucontext_t: uc_mcontext at +40; gregset order:
        // R8,R9,R10,R11,R12,R13,R14,R15,RDI,RSI,RBP,RBX,RDX,RAX,RCX,RSP,RIP,EFL.
        let gregs = uctx.add(40) as *const u64;
        let g = |i: usize| *gregs.add(i);
        let ctx = &mut *ctl.ctx.get();
        *ctx = core::mem::zeroed();
        ctx.context_flags = CONTEXT_FULL;
        ctx.rax = g(13); ctx.rcx = g(14); ctx.rdx = g(12); ctx.rbx = g(11);
        ctx.rsp = g(15); ctx.rbp = g(10); ctx.rsi = g(9); ctx.rdi = g(8);
        ctx.r8 = g(0); ctx.r9 = g(1); ctx.r10 = g(2); ctx.r11 = g(3);
        ctx.r12 = g(4); ctx.r13 = g(5); ctx.r14 = g(6); ctx.r15 = g(7);
        ctx.rip = g(16);
        sig_rip = ctx.rip;
        ctx.eflags = g(17) as u32;
        // CoreCLR copies the whole CONTEXT (incl. FLOATING_POINT) and later
        // restores it with RtlRestoreContext -> fxrstor.  A zeroed FXSAVE area
        // would load FCW/MXCSR = 0 (all SSE exceptions unmasked); initialize
        // an x87/SSE default environment.
        ctx.mx_csr = 0x1f80;
        let fx = (ctx as *mut Context as *mut u8).add(0x100);
        // Preserve the interrupted thread's x87/SSE state (FXSAVE layout) from
        // the Linux ucontext so restore_context / RtlRestoreContext (fxrstor)
        // do not clobber live XMM6-15 values.
        let fpregs = *(uctx.add(224) as *const *const u8);
        if !fpregs.is_null() {
            core::ptr::copy_nonoverlapping(fpregs, fx, 512);
            let mx = *(fpregs.add(24) as *const u32);
            if mx != 0 { ctx.mx_csr = mx; }
        } else {
            *(fx as *mut u16) = 0x037f;
            *(fx.add(24) as *mut u32) = 0x1f80;
        }
    }
    // Choose the frame to report to CoreCLR's stack walker:
    //  - if interrupted in PE code (managed/CoreCLR), the ucontext is exact;
    //  - otherwise the thread was blocked in host code: use the PE caller
    //    snapshot captured by the entry trampoline of the blocking API;
    //  - fall back to unwrapping the host frames with the DWARF unwinder.
    let mut synthetic = false;
    if !crate::seh::is_pe_code_async(sig_rip) {
        synthetic = true;
        let prev = unsafe { *ctl.guest.get() };
        if prev.rip != 0 && crate::seh::is_pe_code_async(prev.rip) {
            unsafe {
                let ctx = &mut *ctl.ctx.get();
                ctx.rip = prev.rip;
                ctx.rsp = prev.rsp;
                ctx.rbp = prev.rbp; ctx.rbx = prev.rbx; ctx.rsi = prev.rsi; ctx.rdi = prev.rdi;
                ctx.r12 = prev.r12; ctx.r13 = prev.r13; ctx.r14 = prev.r14; ctx.r15 = prev.r15;
                // The volatile registers in the interrupted ucontext belong to
                // host (Rust/libc) code, not to the PE call site.  The GC scans
                // this synthetic frame as the active frame and reports live
                // registers at the call site; clear the volatile ones so host
                // temporaries cannot be mistaken for managed object roots.
                ctx.rax = 0; ctx.rcx = 0; ctx.rdx = 0;
                ctx.r8 = 0; ctx.r9 = 0; ctx.r10 = 0; ctx.r11 = 0;
            }
        } else {
            // No trampoline snapshot: this thread was interrupted in arbitrary
            // host code (e.g. a Rust helper).  Unwrap the host stack (the
            // signal frame sits on top of the interrupted stack and is
            // walkable) and present the first PE caller frame.
            let gf = discover_guest_frame();
            if gf.rip != 0 {
                unsafe {
                    let ctx = &mut *ctl.ctx.get();
                    ctx.rip = gf.rip;
                    ctx.rsp = gf.rsp;
                    ctx.rbp = gf.rbp; ctx.rbx = gf.rbx; ctx.rsi = gf.rsi; ctx.rdi = gf.rdi;
                    ctx.r12 = gf.r12; ctx.r13 = gf.r13; ctx.r14 = gf.r14; ctx.r15 = gf.r15;
                    // Volatile registers belong to host code, not the PE caller.
                    ctx.rax = 0; ctx.rcx = 0; ctx.rdx = 0;
                    ctx.r8 = 0; ctx.r9 = 0; ctx.r10 = 0; ctx.r11 = 0;
                }
            }
        }
    }
    ctl.synthetic.store(synthetic, Ordering::SeqCst);
    ctl.ucontext.store(uctx as u64, Ordering::SeqCst);
    ctl.has_ctx.store(true, Ordering::SeqCst);
    // Acknowledge this suspend request and wake the suspend() waiter.
    let my = ctl.req.load(Ordering::SeqCst);
    ctl.ack.store(my, Ordering::SeqCst);
    unsafe {
        sys::futex(&ctl.ack, sys::FUTEX_WAKE, u32::MAX, 0);
    }
    // Park until resumed, or until a NEW suspend request supersedes this one
    // (resume() then suspend() while we are still in the handler).  If a new
    // request arrives we must return so the pending SIGUSR1 runs a fresh
    // capture instead of leaving that request unanswered.
    loop {
        let cur = ctl.ack.load(Ordering::SeqCst);
        if cur != my || ctl.req.load(Ordering::SeqCst) != my { break; }
        if ctl.suspend_count.load(Ordering::SeqCst) == 0 { break; }
        unsafe {
            sys::futex(&ctl.ack, sys::FUTEX_WAIT, cur, 0);
        }
    }
    ctl.ucontext.store(0, Ordering::SeqCst);
}

/// Apply a Win64 `CONTEXT` to the suspended thread's saved register state.
/// While the thread is stopped in the signal handler its Linux ucontext is
/// live; writing the registers there makes the kernel restore them when the
/// handler returns (this is how CoreCLR redirects threads to its
/// RedirectedHandledJITCase stub during GC suspension).
fn set_ctx_signal(ctl: &ThreadCtl, inp: *const c_void) -> bool {
    if inp.is_null() || !ctl.has_ctx.load(Ordering::SeqCst) { return false; }
    unsafe {
        let src = &*(inp as *const Context);
        let mut ctx = *src;
        // Keep the shadow copy in sync (GetThreadContext after SetThreadContext).
        *ctl.ctx.get() = ctx;
        let uc = ctl.ucontext.load(Ordering::SeqCst);
        if uc != 0 {
            let uctx = uc as *mut u8;
            let gregs = uctx.add(40) as *mut u64;
            let mut set = |i: usize, v: u64| *gregs.add(i) = v;
            set(0, ctx.r8); set(1, ctx.r9); set(2, ctx.r10); set(3, ctx.r11);
            set(4, ctx.r12); set(5, ctx.r13); set(6, ctx.r14); set(7, ctx.r15);
            set(8, ctx.rdi); set(9, ctx.rsi); set(10, ctx.rbp); set(11, ctx.rbx);
            set(12, ctx.rdx); set(13, ctx.rax); set(14, ctx.rcx); set(15, ctx.rsp);
            set(16, ctx.rip); set(17, ctx.eflags as u64);
        }
        // If the new context is in guest (PE) code, the redirection replaced
        // the host-side frame; keep guest snapshot consistent.
        ctl.synthetic.store(false, Ordering::SeqCst);
        let g = &mut *ctl.guest.get();
        // Replace the snapshot entirely: CoreCLR redirects RIP to a stub that
        // continues on the same stack, and a later GetThreadContext must see
        // exactly this context (not re-apply the pre-redirect guest frame).
        g.rip = ctx.rip; g.rsp = ctx.rsp;
        g.rbp = ctx.rbp; g.rbx = ctx.rbx; g.rsi = ctx.rsi; g.rdi = ctx.rdi;
        g.r12 = ctx.r12; g.r13 = ctx.r13; g.r14 = ctx.r14; g.r15 = ctx.r15;
        let _ = &mut ctx;
    }
    true
}

/// Install the suspension signal handler (idempotent).
fn install_signal() {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Ordering::SeqCst) { return; }
    sys::signal_install(SIGUSR1, suspend_handler);
}

/// Capture the target thread's register state without suspending it (the
/// signal handler captures and returns immediately when suspend_count == 0).
/// Used by GetThreadContext on a live cooperative thread that CoreCLR did not
/// OS-suspend (Windows reports its current registers).
fn capture_now_signal(ctl: &ThreadCtl) -> bool {
    if ctl.finished.load(Ordering::SeqCst) { return false; }
    // Already suspended with a captured context: use it.
    if ctl.suspend_count.load(Ordering::SeqCst) > 0 && ctl.has_ctx.load(Ordering::SeqCst) {
        return true;
    }
    let my = ctl.req.fetch_add(1, Ordering::SeqCst) + 1;
    ctl.has_ctx.store(false, Ordering::SeqCst);
    let tid = ctl.tid.load(Ordering::SeqCst);
    if tid == 0 { return false; }
    unsafe {
        sys::thread_kill(tid, SIGUSR1);
    }
    let start = windulator_sys::time::Instant::now();
    while ctl.ack.load(Ordering::SeqCst) != my {
        if start.elapsed() > windulator_sys::time::Duration::from_millis(500) { break; }
        let cur = ctl.ack.load(Ordering::SeqCst);
        if cur == my { break; }
        unsafe {
            sys::futex(&ctl.ack, sys::FUTEX_WAIT, cur, 200_000);
        }
    }
    ctl.has_ctx.load(Ordering::SeqCst)
}

/// Host thread-control backend: OS-level suspend/resume and register-context
/// capture used by `SuspendThread`/`GetThreadContext`/`SetThreadContext` and
/// CoreCLR's GC thread suspension.
///
/// The Linux/base-linux backend (`LinuxSignalThreads`) sends SIGUSR1 and parks
/// the target thread's handler on a futex.  A microkernel backend (easyos)
/// implements the same trait with TCB suspend/resume and register reads; the
/// Win32 layer only ever calls through this trait.
pub trait ThreadControl: Send + Sync {
    fn install(&self);
    fn set_current(&self, ctl: *const ThreadCtl);
    fn capture_current(&self, ctl: &ThreadCtl);
    fn suspend(&self, ctl: &ThreadCtl) -> u32;
    fn resume(&self, ctl: &ThreadCtl) -> u32;
    fn capture_now(&self, ctl: &ThreadCtl) -> bool;
    fn copy_ctx(&self, ctl: &ThreadCtl, out: *mut c_void) -> bool;
    fn set_ctx(&self, ctl: &ThreadCtl, inp: *const c_void) -> bool;
}

/// Linux implementation: signal-based thread suspension.
pub struct LinuxSignalThreads;
impl ThreadControl for LinuxSignalThreads {
    fn install(&self) { install_signal(); }
    fn set_current(&self, ctl: *const ThreadCtl) { set_current_signal(ctl); }
    fn capture_current(&self, ctl: &ThreadCtl) { capture_current_signal(ctl); }
    fn suspend(&self, ctl: &ThreadCtl) -> u32 { suspend_signal(ctl) }
    fn resume(&self, ctl: &ThreadCtl) -> u32 { resume_signal(ctl) }
    fn capture_now(&self, ctl: &ThreadCtl) -> bool { capture_now_signal(ctl) }
    fn copy_ctx(&self, ctl: &ThreadCtl, out: *mut c_void) -> bool { copy_ctx_signal(ctl, out) }
    fn set_ctx(&self, ctl: &ThreadCtl, inp: *const c_void) -> bool { set_ctx_signal(ctl, inp) }
}

static BACKEND: std::sync::OnceLock<Box<dyn ThreadControl>> = std::sync::OnceLock::new();
/// The process-wide thread-control backend (Linux signal implementation).
pub fn backend() -> &'static dyn ThreadControl {
    BACKEND.get_or_init(|| Box::new(LinuxSignalThreads)).as_ref()
}

/// Suspend `ctl`'s thread (returns the previous suspend count, like Win32).
fn suspend_signal(ctl: &ThreadCtl) -> u32 {
    let prev = ctl.suspend_count.fetch_add(1, Ordering::SeqCst);
    if prev == 0 {
        // A thread that has already exited cannot receive the signal; keep the
        // context captured at exit so GetThreadContext still succeeds (CoreCLR
        // may still hold its handle in the thread list during GC suspension).
        if ctl.finished.load(Ordering::SeqCst) {
            return prev;
        }
        let my = ctl.req.fetch_add(1, Ordering::SeqCst) + 1;
        ctl.has_ctx.store(false, Ordering::SeqCst);
        let tid = ctl.tid.load(Ordering::SeqCst);
        if tid != 0 {
            unsafe {
                sys::thread_kill(tid, SIGUSR1);
            }
        }
        // Also wake a handler left parked by a previous request (it will see
        // req != my and return, letting the queued SIGUSR1 run).
        unsafe {
            sys::futex(&ctl.ack, sys::FUTEX_WAKE, u32::MAX, 0);
        }
        let start = windulator_sys::time::Instant::now();
        while ctl.ack.load(Ordering::SeqCst) != my {
            if start.elapsed() > windulator_sys::time::Duration::from_secs(5) { break; }
            let cur = ctl.ack.load(Ordering::SeqCst);
            if cur == my { break; }
            unsafe {
                sys::futex(&ctl.ack, sys::FUTEX_WAIT, cur, 1_000_000);
            }
        }
        // Ensure has_ctx is visible after ack (handler stores ack after ctx).
    }
    prev
}

/// Resume `ctl`'s thread (returns the previous suspend count, like Win32).
fn resume_signal(ctl: &ThreadCtl) -> u32 {
    let prev = ctl.suspend_count.load(Ordering::SeqCst);
    if prev == 0 { return 0; }
    let now = prev - 1;
    ctl.suspend_count.store(now, Ordering::SeqCst);
    if now == 0 {
        // Wake the parked handler (futex on ack).  Do not change ack itself:
        // suspend() compares ack == req, and the next request bumps req.
        let cur = ctl.ack.load(Ordering::SeqCst);
        unsafe {
            sys::futex(&ctl.ack, sys::FUTEX_WAKE, u32::MAX, 0);
        }
        let _ = cur;
    }
    prev
}


// Compatibility wrappers (kernel32 calls these names today).
pub fn install() { backend().install(); }
pub fn set_current(ctl: *const ThreadCtl) { backend().set_current(ctl); }
pub fn capture_current(ctl: &ThreadCtl) { backend().capture_current(ctl); }
pub fn suspend(ctl: &ThreadCtl) -> u32 { backend().suspend(ctl) }
pub fn resume(ctl: &ThreadCtl) -> u32 { backend().resume(ctl) }
pub fn capture_now(ctl: &ThreadCtl) -> bool { backend().capture_now(ctl) }
pub fn copy_ctx(ctl: &ThreadCtl, out: *mut c_void) -> bool { backend().copy_ctx(ctl, out) }
pub fn set_ctx(ctl: &ThreadCtl, inp: *const c_void) -> bool { backend().set_ctx(ctl, inp) }
