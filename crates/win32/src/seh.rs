//! Win64 SEH tables, unwind and TLS.
//!
//! Modern x64 Windows binaries have no `fs:`-relative SEH chain: exception
//! handling is table-driven.  `.pdata` holds sorted `RUNTIME_FUNCTION` entries
//! `{ BeginAddress, EndAddress, UnwindInfoAddress }`; `.xdata` holds
//! `UNWIND_INFO` records (version/flags, prolog size, count of unwind codes,
//! frame register/offset, unwind codes, optional exception handler RVA and
//! handler data).
//!
//! This module provides `RtlLookupFunctionEntry`, `RtlCaptureContext`,
//! `RtlVirtualUnwind` (unwind-code replay), `RtlAddFunctionTable`,
//! `RaiseException` (dispatches frame handlers with the real x64 calling
//! convention), and per-thread Win32 `Tls*`/`Fls*`.  The `CONTEXT` layout
//! matches winnt.h for all fields through `Rip`.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

type DWORD = u32;
type BOOL = i32;

pub const CONTEXT_AMD64: u32 = 0x0010_0000;
pub const CONTEXT_CONTROL: u32 = CONTEXT_AMD64 | 0x1;
pub const CONTEXT_INTEGER: u32 = CONTEXT_AMD64 | 0x2;
pub const CONTEXT_SEGMENTS: u32 = CONTEXT_AMD64 | 0x4;
pub const CONTEXT_FLOATING_POINT: u32 = CONTEXT_AMD64 | 0x8;
pub const CONTEXT_FULL: u32 = CONTEXT_CONTROL | CONTEXT_INTEGER | CONTEXT_FLOATING_POINT;

/// Win64 `CONTEXT` (1232 bytes).  Field offsets match WinNT.h x64:
/// Rax=0x78, Rcx=0x80, Rdx=0x88, Rbx=0x90, Rsp=0x98, Rbp=0xa0, Rsi=0xa8,
/// Rdi=0xb0, R8=0xb8 ... R15=0xf0, Rip=0xf8.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Context {
    pub p1_home: u64, pub p2_home: u64, pub p3_home: u64, pub p4_home: u64,
    pub p5_home: u64, pub p6_home: u64,
    pub context_flags: u32,
    pub mx_csr: u32,
    pub cs: u16, pub ds: u16, pub es: u16, pub fs: u16, pub gs: u16, pub ss: u16,
    pub eflags: u32,
    pub dr0: u64, pub dr1: u64, pub dr2: u64, pub dr3: u64, pub dr6: u64, pub dr7: u64,
    pub rax: u64, pub rcx: u64, pub rdx: u64, pub rbx: u64, pub rsp: u64, pub rbp: u64,
    pub rsi: u64, pub rdi: u64, pub r8: u64, pub r9: u64, pub r10: u64, pub r11: u64,
    pub r12: u64, pub r13: u64, pub r14: u64, pub r15: u64,
    pub rip: u64,
    pub tail: [u8; 1232 - 0x100],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RuntimeFunction { pub begin: u32, pub end: u32, pub unwind: u32 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnwindOp {
    PushNonVol, AllocLarge, AllocSmall, SetFpreg, SaveNonVol, SaveNonVolFar,
    Epilog, SpareCode, SaveXmm128, SaveXmm128Far, PushMachframe, Unknown(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct UnwindCode { pub code_offset: u8, pub op_info: u8, pub arg: u32 }
impl UnwindCode {
    pub fn op(&self) -> UnwindOp {
        match self.op_info & 0xf {
            0 => UnwindOp::PushNonVol,
            1 => UnwindOp::AllocLarge,
            2 => UnwindOp::AllocSmall,
            3 => UnwindOp::SetFpreg,
            4 => UnwindOp::SaveNonVol,
            5 => UnwindOp::SaveNonVolFar,
            6 => UnwindOp::Epilog,
            7 => UnwindOp::SpareCode,
            8 => UnwindOp::SaveXmm128,
            9 => UnwindOp::SaveXmm128Far,
            10 => UnwindOp::PushMachframe,
            x => UnwindOp::Unknown(x),
        }
    }
    pub fn info(&self) -> u8 { self.op_info >> 4 }
}

#[derive(Clone, Debug)]
pub struct UnwindInfo {
    pub version: u8,
    pub flags: u8,
    pub prolog_size: u8,
    pub frame_reg: u8,
    pub frame_offset: u8,
    pub codes: Vec<UnwindCode>,
    pub handler: Option<u32>,
    pub handler_data: *const u8,
    /// Chained parent entry for UNW_FLAG_CHAININFO records.
    pub chain: Option<RuntimeFunction>,
}
unsafe impl Send for UnwindInfo {}

// ---- module / function tables ----------------------------------------------

#[derive(Clone, Copy)]
struct ModuleRange { base: u64, code_size: u64, table: u64, count: u32 }
static MODULES: Mutex<Vec<ModuleRange>> = Mutex::new(Vec::new());

// Dynamic function tables (RtlInstallFunctionTableCallback): used by CoreCLR
// for JIT-generated code.  The callback returns a pointer to a RUNTIME_FUNCTION
// for the control PC (or NULL), given (control_pc, context).
type FuncTableCallback = extern "win64" fn(u64, *mut c_void) -> *const RuntimeFunction;
static CALLBACKS: Mutex<Vec<(u64, u64, FuncTableCallback, u64)>> = Mutex::new(Vec::new());

// Async-signal-safe snapshot of the tables.  The SIGUSR1 suspension handler
// must never take locks or allocate (the interrupted thread may hold them),
// so writers publish an immutable snapshot behind a single atomic pointer.
#[derive(Clone, Copy)]
struct SnapEntry {
    base: u64, end: u64, table: u64, count: u32, cb: usize, cb_ctx: u64,
}
#[repr(C)]
struct Snap { len: usize }
static SNAP: core::sync::atomic::AtomicPtr<Snap> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

fn rebuild_snapshot() {
    let mods = MODULES.lock().unwrap().clone();
    let cbs = CALLBACKS.lock().unwrap().clone();
    let mut v: Vec<SnapEntry> = Vec::with_capacity(mods.len() + cbs.len());
    for m in mods {
        v.push(SnapEntry { base: m.base, end: m.base.saturating_add(m.code_size), table: m.table, count: m.count, cb: 0, cb_ctx: 0 });
    }
    for (b, e, cb, ctx) in cbs {
        v.push(SnapEntry { base: b, end: e, table: 0, count: 0, cb: cb as usize, cb_ctx: ctx });
    }
    let layout = std::alloc::Layout::from_size_align(
        core::mem::size_of::<Snap>() + v.len() * core::mem::size_of::<SnapEntry>(), 8).unwrap();
    let raw = unsafe { std::alloc::alloc(layout) } as *mut Snap;
    if raw.is_null() { return; }
    unsafe {
        (*raw).len = v.len();
        let dst = (raw as *mut u8).add(core::mem::size_of::<Snap>()) as *mut SnapEntry;
        for (i, e) in v.iter().enumerate() { dst.add(i).write(*e); }
    }
    SNAP.store(raw, core::sync::atomic::Ordering::Release);
}

fn snap_entries<'a>(snap: *const Snap) -> &'a [SnapEntry] {
    unsafe {
        let len = (*snap).len;
        let p = (snap as *const u8).add(core::mem::size_of::<Snap>()) as *const SnapEntry;
        core::slice::from_raw_parts(p, len)
    }
}

/// Lock-free, allocation-free PE-code test usable from a signal handler.
/// Does not invoke dynamic-table callbacks (they may lock/allocate).
pub fn is_pe_code_async(pc: u64) -> bool {
    let snap = SNAP.load(core::sync::atomic::Ordering::Acquire);
    if snap.is_null() { return false; }
    for e in snap_entries(snap) {
        if pc < e.base || pc >= e.end { continue; }
        // Dynamic callback ranges cover CoreCLR code heaps (JIT code); any
        // address inside them is executable code, so accept it without
        // invoking the callback (which may take locks).
        if e.cb != 0 { return true; }
        if e.count == 0 || e.table == 0 { continue; }
        let table = e.table as *const RuntimeFunction;
        let rva = pc.wrapping_sub(e.base) as u32;
        let (mut lo, mut hi) = (0usize, e.count as usize);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let cur = unsafe { *table.add(mid) };
            if rva < cur.begin { hi = mid; }
            else if rva >= cur.end { lo = mid + 1; }
            else { return true; }
        }
    }
    false
}

pub fn install_function_table_callback(base: u64, end: u64, cb: usize, ctx: u64) {
    let f: FuncTableCallback = unsafe { core::mem::transmute(cb) };
    CALLBACKS.lock().unwrap().push((base, end, f, ctx));
    rebuild_snapshot();
}

/// Register the main image (or a fitted DLL) and scan its `.pdata` section.
pub fn register_pe_tables(base: u64, size: u64) {
    register_pe_tables_inner(base, size);
    rebuild_snapshot();
}
fn register_pe_tables_inner(base: u64, size: u64) {
    {
        let mut g = MODULES.lock().unwrap();
        if !g.iter().any(|m| m.base == base) {
            g.push(ModuleRange { base, code_size: size, table: 0, count: 0 });
        }
    }
    unsafe {
        let b = base as *const u8;
        if &core::slice::from_raw_parts(b, 2) != b"MZ" { return; }
        let e_lfanew = *(b.add(0x3c) as *const u32) as usize;
        if e_lfanew + 24 > size as usize { return; }
        if &core::slice::from_raw_parts(b.add(e_lfanew), 4) != b"PE\0\0" { return; }
        let coff = e_lfanew + 4;
        let nsec = *(b.add(coff + 2) as *const u16) as usize;
        let optsz = *(b.add(coff + 16) as *const u16) as usize;
        let opt = coff + 20;
        let secs = opt + optsz;
        for i in 0..nsec {
            let o = secs + i * 40;
            let name = core::slice::from_raw_parts(b.add(o), 8);
            if name.starts_with(b".pdata") {
                let va = *(b.add(o + 12) as *const u32) as u64;
                let vsz = *(b.add(o + 8) as *const u32) as u64;
                let raw = *(b.add(o + 16) as *const u32) as u64;
                let len = vsz.max(raw);
                if len >= 12 {
                    set_table(base, (len / 12) as u32, (base + va) as *const RuntimeFunction);
                }
                return;
            }
        }
        // Images without a .pdata section (e.g. ReadyToRun assemblies such as
        // System.Private.CoreLib.dll) carry their exception table in the PE
        // optional-header data directory 3 (IMAGE_DIRECTORY_ENTRY_EXCEPTION).
        let magic = *(b.add(opt) as *const u16);
        let dd = if magic == 0x20b { opt + 112 } else { opt + 96 };
        let rva = *(b.add(dd + 3 * 8) as *const u32) as u64;
        let size_exc = *(b.add(dd + 3 * 8 + 4) as *const u32) as u64;
        if rva != 0 && size_exc >= 12 {
            set_table(base, (size_exc / 12) as u32, (base + rva) as *const RuntimeFunction);
        }
    }
}

fn set_table(base: u64, count: u32, table: *const RuntimeFunction) {
    let mut g = MODULES.lock().unwrap();
    if let Some(m) = g.iter_mut().find(|m| m.base == base) {
        m.table = table as u64; m.count = count;
    } else {
        // Image registered via RtlAddFunctionTable without a prior loader
        // registration: bound the range by the table's own max EndAddress so
        // it cannot shadow other modules mapped nearby.
        let mut max_end = 0u32;
        if count > 0 && !table.is_null() {
            for i in 0..count as usize {
                let e = unsafe { *table.add(i) };
                if e.end > max_end { max_end = e.end; }
            }
        }
        let code_size = if max_end > 0 { max_end as u64 + 0x1000 } else { 0x4000_0000 };
        g.push(ModuleRange { base, code_size, table: table as u64, count });
    }
    drop(g);
    rebuild_snapshot();
}
/// True if `pc` lies in a PE module (static image or callback-registered JIT
/// code range), i.e. has Windows unwind metadata the CLR stack walker can use.
pub fn is_pe_code(pc: u64) -> bool {
    // Must be covered by a real function-table entry (executable code), not
    // merely inside a module image: data pointers inside coreclr's image would
    // otherwise be mistaken for return addresses when scanning a stack.
    find_function_entry(pc).is_some()
}

pub fn register_function_table(base: u64, count: u32, table: *const RuntimeFunction) {
    set_table(base, count, table);
}

fn module_table(pc: u64) -> Option<(u64, *const RuntimeFunction, u32)> {
    let g = MODULES.lock().unwrap();
    for m in g.iter() {
        if m.table != 0 && pc >= m.base && pc < m.base + m.code_size {
            return Some((m.base, m.table as *const RuntimeFunction, m.count));
        }
    }
    drop(g);
    let cbs = CALLBACKS.lock().unwrap().clone();
    for (base, end, cb, ctx) in cbs.iter().copied() {
        if pc >= base && pc < end {
            // Ask the runtime for the function entry covering this PC.
            let rf = unsafe { cb(pc, ctx as *mut c_void) };
            if !rf.is_null() { return Some((base, rf, 0)); }
        }
    }
    None
}

/// Dynamic-table lookup: RtlInstallFunctionTableCallback returns a single
/// RUNTIME_FUNCTION (not a sorted table), so handle it separately.
fn dynamic_function_entry(pc: u64) -> Option<(u64, *const RuntimeFunction, RuntimeFunction)> {
    let cbs = CALLBACKS.lock().unwrap().clone();
    for (base, end, cb, ctx) in cbs {
        if pc >= base && pc < end {
            let rf = unsafe { cb(pc, ctx as *mut c_void) };
            if !rf.is_null() {
                let e = unsafe { *rf };
                let rva = pc.wrapping_sub(base) as u32;
                if rva >= e.begin && rva < e.end { return Some((base, rf, resolve_entry(base, e))); }
            }
        }
    }
    None
}

/// Resolve an indirect RUNTIME_FUNCTION entry (UnwindData low bit set, as
/// emitted for cold code regions): the low bits hold the RVA of the hot
/// function's RUNTIME_FUNCTION relative to the image base.
fn resolve_entry(base: u64, e: RuntimeFunction) -> RuntimeFunction {
    if e.unwind & 1 == 0 { return e; }
    let ptr = (base + (e.unwind & !1) as u64) as *const RuntimeFunction;
    unsafe { *ptr }
}

fn find_function_entry_ptr(pc: u64) -> Option<(u64, *const RuntimeFunction, RuntimeFunction)> {
    let (base, table, count) = match module_table(pc) { Some(x) => x, None => return None };
    if count == 0 {
        // Callback-provided function table entry.
        let e = unsafe { *table };
        let rva = pc.wrapping_sub(base) as u32;
        if rva >= e.begin && rva < e.end { return Some((base, table, resolve_entry(base, e))); }
        return None;
    }
    let rva = pc.wrapping_sub(base) as u32;
    let (mut lo, mut hi) = (0usize, count as usize);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let e = unsafe { *table.add(mid) };
        if rva < e.begin { hi = mid; }
        else if rva >= e.end { lo = mid + 1; }
        else { return Some((base, unsafe { table.add(mid) }, resolve_entry(base, e))); }
    }
    None
}

fn find_function_entry(pc: u64) -> Option<(u64, RuntimeFunction)> {
    let (base, table, count) = match module_table(pc) { Some(x) => x, None => return None };
    if count == 0 {
        let e = unsafe { *table };
        let rva = pc.wrapping_sub(base) as u32;
        if rva >= e.begin && rva < e.end { return Some((base, resolve_entry(base, e))); }
        return None;
    }
    let rva = pc.wrapping_sub(base) as u32;
    let (mut lo, mut hi) = (0usize, count as usize);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let e = unsafe { *table.add(mid) };
        if rva < e.begin { hi = mid; }
        else if rva >= e.end { lo = mid + 1; }
        else { return Some((base, resolve_entry(base, e))); }
    }
    None
}

pub fn parse_unwind_info(base: u64, rva: u32) -> Option<UnwindInfo> {
    unsafe {
        let p = (base + rva as u64) as *const u8;
        let b0 = *p; let b1 = *p.add(1); let b2 = *p.add(2); let b3 = *p.add(3);
        let flags = b0 >> 3;
        let prolog_size = b1;
        let count = b2;
        let frame_reg = b3 & 0xf;
        let frame_offset = b3 >> 4;
        let mut codes = Vec::with_capacity(count as usize);
        let mut off = 4usize;
        let mut i = 0u8;
        // UNWIND_CODE array has `count` 2-byte slots; the exception handler
        // RVA follows the array aligned to an even number of slots.
        let mut slots_used: u32 = 0;
        while i < count {
            let c0 = *p.add(off); let c1 = *p.add(off + 1);
            let op = c1 & 0xf;
            let info = c1 >> 4;
            // Number of *extra* 2-byte slots after the 2-byte code header.
            let slots: u32 = match op {
                0 | 2 | 3 | 7 | 10 => 0,
                6 => 1,                             // UWOP_EPILOG (v2): one extra slot
                1 => if info == 0 { 1 } else { 2 }, // alloc_large: u16 (scaled) or u32 (bytes)
                4 => 1,                             // save_nonvol: u16 (scaled by 8)
                5 => 2,                             // save_nonvol_far: u32 (bytes)
                8 => 1,                             // save_xmm128: u16 (scaled by 16)
                9 => 2,                             // save_xmm128_far: u32 (bytes)
                _ => 0,
            };
            let mut arg: u32 = 0;
            if slots == 1 {
                // UWOP_ALLOC_LARGE(info=0): u16 scaled by 8; SAVE_NONVOL/SIMD:
                // u16 scaled by 8/16.
                arg = *(p.add(off + 2) as *const u16) as u32;
            } else if slots == 2 {
                arg = *(p.add(off + 2) as *const u32);
            }
            codes.push(UnwindCode { code_offset: c0, op_info: c1, arg });
            off += 2 + slots as usize * 2;
            slots_used += 1 + slots;
            i += 1 + slots as u8;
        }
        let _ = slots_used;
        let aligned = 4 + (((count as usize + 1) & !1) * 2);
        if aligned > off { off = aligned; }
        // UNW_FLAG_CHAININFO (0x4): the trailing data is a RUNTIME_FUNCTION
        // {begin, end, unwind} chaining to the primary function's unwind info.
        // The handler and its data come from the chained entry.
        let mut chain = None;
        let mut handler = None;
        let mut handler_data: *const u8 = core::ptr::null();
        if flags & 4 != 0 {
            chain = Some(RuntimeFunction {
                begin: *(p.add(off) as *const u32),
                end: *(p.add(off + 4) as *const u32),
                unwind: *(p.add(off + 8) as *const u32),
            });
        } else if flags & 3 != 0 {
            let hrva = *(p.add(off) as *const u32);
            handler = Some(hrva);
            handler_data = p.add(off + 4);
        }
        Some(UnwindInfo { version: b0 & 7, flags, prolog_size, frame_reg, frame_offset, codes, handler, handler_data, chain })
    }
}

// ---- context capture / restore helpers -------------------------------------

#[repr(C)]
struct OwnContext { _pad: [u8; 0x78], regs: [u64; 16] }

/// RtlCaptureContext: naked so the captured RSP/RIP are the caller's values.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "win64" fn crt_rtl_capture_context(ctx: *mut Context) {
    // rcx = CONTEXT*.  CONTEXT offsets: Rdx=0x88, Rbx=0x90, Rsp=0x98,
    // Rbp=0xa0, Rsi=0xa8, Rdi=0xb0, R8=0xb8, R9=0xc0, R10=0xc8, R11=0xd0,
    // R12=0xd8, R13=0xe0, R14=0xe8, R15=0xf0, Rip=0xf8, EFlags=0x44,
    // ContextFlags=0x30.  Rax/Rcx we store as observed in this helper.
    core::arch::naked_asm!(
        "mov [rcx + 0x78], rax",
        "mov [rcx + 0x80], rcx",
        "mov [rcx + 0x88], rdx",
        "mov [rcx + 0x90], rbx",
        "lea rax, [rsp + 8]",
        "mov [rcx + 0x98], rax",
        "mov [rcx + 0xa0], rbp",
        "mov [rcx + 0xa8], rsi",
        "mov [rcx + 0xb0], rdi",
        "mov [rcx + 0xb8], r8",
        "mov [rcx + 0xc0], r9",
        "mov [rcx + 0xc8], r10",
        "mov [rcx + 0xd0], r11",
        "mov [rcx + 0xd8], r12",
        "mov [rcx + 0xe0], r13",
        "mov [rcx + 0xe8], r14",
        "mov [rcx + 0xf0], r15",
        "mov rax, [rsp]",
        "mov [rcx + 0xf8], rax",
        "pushfq",
        "pop rax",
        "mov [rcx + 0x44], eax",
        "mov dword ptr [rcx + 0x30], 0x0010000f",
        "stmxcsr [rcx + 0x34]",
        "fxsave [rcx + 0x100]",
        "ret",
    );
}

/// Register number -> Context field access (Win64 unwind register numbering:
/// 0=rax 1=rcx 2=rdx 3=rbx 4=rsp 5=rbp 6=rsi 7=rdi 8..15=r8..r15).
fn set_int_reg(ctx: &mut Context, reg: usize, val: u64) {
    match reg {
        0 => ctx.rax = val, 1 => ctx.rcx = val, 2 => ctx.rdx = val, 3 => ctx.rbx = val,
        5 => ctx.rbp = val, 6 => ctx.rsi = val, 7 => ctx.rdi = val,
        8 => ctx.r8 = val, 9 => ctx.r9 = val, 10 => ctx.r10 = val, 11 => ctx.r11 = val,
        12 => ctx.r12 = val, 13 => ctx.r13 = val, 14 => ctx.r14 = val, 15 => ctx.r15 = val,
        _ => {}
    }
}

/// Replay unwind codes to restore the caller's context (epilog state).
/// `KNONVOLATILE_CONTEXT_POINTERS` (Win64, 256 bytes): 16 XMM pointers then
/// 16 integer register pointers (Rax..R15).  CoreCLR's GC stack walker uses
/// these to locate live nonvolatile roots in the unwound frame and to patch
/// them in place after relocation.
#[repr(C)]
pub struct NonVolatileContextPointers {
    pub xmm: [*mut u8; 16],
    pub int: [*mut u64; 16],
}

fn apply_unwind_codes(ui: &UnwindInfo, ctx: &mut Context, in_prolog_offset: Option<u8>) {
    apply_unwind_codes_ptrs(ui, ctx, in_prolog_offset, core::ptr::null_mut())
}

fn apply_unwind_codes_ptrs(ui: &UnwindInfo, ctx: &mut Context, in_prolog_offset: Option<u8>, cptrs: *mut NonVolatileContextPointers) {
    let mut frame = ctx.rsp;
    apply_one_level(ui, ctx, in_prolog_offset, cptrs, &mut frame);
}

/// Apply one unwind-info level.  `frame` is the shared establisher-frame base
/// persisting across chained levels; a level with a frame register recomputes
/// it from the live context (Wine semantics).
fn apply_one_level(ui: &UnwindInfo, ctx: &mut Context, in_prolog_offset: Option<u8>, cptrs: *mut NonVolatileContextPointers, frame: &mut u64) {
    if ui.frame_reg != 0 {
        let reg = (ui.frame_reg & 0xf) as usize;
        let fp = match reg {
            5 => ctx.rbp, 6 => ctx.rsi, 7 => ctx.rdi,
            8 => ctx.r8, 9 => ctx.r9, 10 => ctx.r10, 11 => ctx.r11,
            12 => ctx.r12, 13 => ctx.r13, 14 => ctx.r14, 15 => ctx.r15, _ => 0,
        };
        *frame = fp.wrapping_sub((ui.frame_offset as u64) * 16);
    }
    let frame = *frame;
    // UNWIND_CODE entries are sorted by descending prolog offset; replay them
    // in array order (from the last prolog operation backwards).
    let n = ui.codes.len();
    for i in 0..n {
        let c = ui.codes[i];
        if let Some(off) = in_prolog_offset {
            if c.code_offset > off { continue; }
        }
        match c.op() {
            UnwindOp::PushNonVol => {
                let slot = ctx.rsp;
                let val = unsafe { *(slot as *const u64) };
                if !cptrs.is_null() { unsafe { *(*cptrs).int.get_unchecked_mut(c.info() as usize) = slot as *mut u64; } }
                ctx.rsp += 8;
                set_int_reg(ctx, c.info() as usize, val);
            }
            UnwindOp::AllocLarge => {
                // info==0: arg is size/8 (u16); info==1: arg is size in bytes.
                if c.info() == 0 { ctx.rsp += (c.arg as u64) * 8; } else { ctx.rsp += c.arg as u64; }
            }
            UnwindOp::AllocSmall => { ctx.rsp += (c.info() as u64) * 8 + 8; }
            UnwindOp::SetFpreg => {
                ctx.rsp = frame;
            }
            UnwindOp::SaveNonVol => {
                let offset_bytes = (c.arg as u64) * 8;
                let slot = frame + offset_bytes;
                let val = unsafe { *(slot as *const u64) };
                if !cptrs.is_null() { unsafe { *(*cptrs).int.get_unchecked_mut(c.info() as usize) = slot as *mut u64; } }
                set_int_reg(ctx, c.info() as usize, val);
            }
            UnwindOp::SaveNonVolFar => {
                let offset_bytes = c.arg as u64;
                let slot = frame + offset_bytes;
                let val = unsafe { *(slot as *const u64) };
                if !cptrs.is_null() { unsafe { *(*cptrs).int.get_unchecked_mut(c.info() as usize) = slot as *mut u64; } }
                set_int_reg(ctx, c.info() as usize, val);
            }
            UnwindOp::SaveXmm128 | UnwindOp::SaveXmm128Far | UnwindOp::PushMachframe => {}
            _ => {}
        }
    }
}

/// Wine-compatible epilogue detection: returns true only if `pc` starts a
/// complete epilogue ending in ret/jmp out of the function.  Conservative so
/// normal function bodies are never misidentified.
unsafe fn is_inside_epilog(pc: u64, base: u64, entry: &RuntimeFunction) -> bool {
    let fstart = base + entry.begin as u64;
    let fend = base + entry.end as u64;
    let rb = |a: u64| *(a as *const u8);
    let mut p = pc;
    if rb(p) & 0xf8 == 0x48 {
        match rb(p + 1) {
            0x81 => { if rb(p) == 0x48 && rb(p + 2) == 0xc4 { p += 7; } else { return false; } }
            0x83 => { if rb(p) == 0x48 && rb(p + 2) == 0xc4 { p += 4; } else { return false; } }
            0x8d => {
                if rb(p) & 0x06 != 0 { return false; }
                if (rb(p + 2) >> 3) & 7 != 4 { return false; }
                if rb(p + 2) & 7 == 4 { return false; }
                let m = rb(p + 2) >> 6;
                if m == 1 { p += 4; } else if m == 2 { p += 7; } else { return false; }
            }
            _ => {}
        }
    }
    loop {
        let mut rex = 0u8;
        if rb(p) & 0xf0 == 0x40 { rex = rb(p) & 0x0f; p += 1; }
        match rb(p) {
            0x58..=0x5f => { p += 1; }
            0xc2 | 0xc3 => return true,
            0xe9 => {
                let rel = *((p + 1) as *const i32) as i64;
                let t = p.wrapping_add(5).wrapping_add(rel as u64);
                return t < fstart || t >= fend;
            }
            0xeb => {
                let rel = *((p + 1) as *const i8) as i64;
                let t = p.wrapping_add(2).wrapping_add(rel as u64);
                return t < fstart || t >= fend;
            }
            0xf3 => return rb(p + 1) == 0xc3,
            0xff => {
                if rex != 0 && rex != 8 { return false; }
                if rb(p + 1) == 0x25 { return true; }
                return rex != 0 && ((rb(p + 1) >> 3) & 7) == 4;
            }
            _ => return false,
        }
    }
}

unsafe fn interpret_epilog(mut pc: u64, ctx: &mut Context, cptrs: *mut NonVolatileContextPointers) {
    let rb = |a: u64| *(a as *const u8);
    loop {
        let mut rex = 0u8;
        if rb(pc) & 0xf0 == 0x40 { rex = rb(pc) & 0x0f; pc += 1; }
        let op = rb(pc);
        match op {
            0x58..=0x5f => {
                let reg = (op - 0x58) as usize + if rex & 1 != 0 { 8 } else { 0 };
                let slot = ctx.rsp;
                let val = *(slot as *const u64);
                if !cptrs.is_null() { *(*cptrs).int.get_unchecked_mut(reg) = slot as *mut u64; }
                set_int_reg(ctx, reg, val);
                ctx.rsp += 8;
                pc += 1;
            }
            0x81 => {
                let imm = *((pc + 2) as *const i32) as i64;
                ctx.rsp = ctx.rsp.wrapping_add(imm as u64);
                pc += 6;
            }
            0x83 => {
                let imm = *((pc + 2) as *const i8) as i64;
                ctx.rsp = ctx.rsp.wrapping_add(imm as u64);
                pc += 3;
            }
            0x8d => {
                let reg = (rb(pc + 1) & 7) as usize + if rex & 1 != 0 { 8 } else { 0 };
                let bv = get_int_reg(ctx, reg);
                if rb(pc + 1) >> 6 == 1 {
                    let d = *((pc + 2) as *const i8) as i64;
                    ctx.rsp = bv.wrapping_add(d as u64);
                    pc += 3;
                } else {
                    let d = *((pc + 2) as *const i32) as i64;
                    ctx.rsp = bv.wrapping_add(d as u64);
                    pc += 6;
                }
            }
            0xc2 => {
                ctx.rip = *(ctx.rsp as *const u64);
                ctx.rsp = ctx.rsp.wrapping_add(8).wrapping_add(*((pc + 1) as *const u16) as u64);
                return;
            }
            0xe9 | 0xeb | 0xc3 | 0xf3 | 0xff => {
                ctx.rip = *(ctx.rsp as *const u64);
                ctx.rsp = ctx.rsp.wrapping_add(8);
                return;
            }
            _ => return,
        }
    }
}

fn get_int_reg(ctx: &Context, reg: usize) -> u64 {
    match reg {
        0 => ctx.rax, 1 => ctx.rcx, 2 => ctx.rdx, 3 => ctx.rbx, 5 => ctx.rbp,
        6 => ctx.rsi, 7 => ctx.rdi, 8 => ctx.r8, 9 => ctx.r9, 10 => ctx.r10, 11 => ctx.r11,
        12 => ctx.r12, 13 => ctx.r13, 14 => ctx.r14, 15 => ctx.r15, _ => 0,
    }
}

/// RtlVirtualUnwind(HandlerType, ImageBase, ControlPc, FunctionEntry, Context,
/// HandlerData, EstablisherFrame, ContextPointers) -> handler address (or 0).
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_virtual_unwind(
    _handler_type: u32,
    _image_base: u64,
    control_pc: u64,
    function_entry: *mut RuntimeFunction,
    context: *mut Context,
    handler_data: *mut *mut c_void,
    establisher_frame: *mut u64,
    context_pointers: *mut c_void,
) -> usize {
    // NOTE: do not clear `context_pointers`.  CoreCLR pre-fills it with
    // `FillContextPointers` so every RNax..R15 slot points into the live
    // CONTEXT; `RtlVirtualUnwind` must only overwrite slots for registers
    // restored from unwind info, leaving the rest valid.  Zeroing here makes
    // `GcInfoDecoder::GetRegisterSlot` return NULL for register roots and the
    // GC then calls `Promote(NULL, ...)` -> fail-fast 0x80131506.
    if context.is_null() { return 0; }
    let ctx = &mut *context;
    let rf = if !function_entry.is_null() {
        let (base, _) = match find_function_entry(control_pc) { Some(x) => x, None => (0, RuntimeFunction { begin: 0, end: 0, unwind: 0 }) };
        let e = *function_entry;
        (if base != 0 { base } else { _image_base }, e)
    } else {
        match find_function_entry(control_pc) {
            Some((base, e)) => (base, e),
            None => {
                let ret = *((*ctx).rsp as *const u64);
                (*ctx).rsp += 8;
                (*ctx).rip = ret;
                    return 0;
            }
        }
    };
    let (base, entry) = rf;
    let entry = resolve_entry(base, entry);
    if let Some(ui0) = parse_unwind_info(base, entry.unwind) {
        // Walk (possibly chained) unwind-info levels innermost-first; each
        // level uses its own frame register/offset, prolog bounds and codes.
        let mut cur_entry = entry;
        let mut cur_ui = ui0;
        let mut frame = (*ctx).rsp;
        let mut depth = 0u32;
        let mut first = true;
        loop {
            depth += 1;
            if depth > 32 { break; }
            let lrva = control_pc.wrapping_sub(base) as u32;
            let lfn = lrva.saturating_sub(cur_entry.begin);
            let lprolog = lfn < cur_ui.prolog_size as u32;
            if first {
                if !lprolog && cur_ui.chain.is_none() && !cur_ui.codes.is_empty()
                    && is_inside_epilog(control_pc, base, &cur_entry) {
                    interpret_epilog(control_pc, ctx, context_pointers as *mut NonVolatileContextPointers);
                    if !establisher_frame.is_null() {
                        *establisher_frame = if cur_ui.frame_reg != 0 { (*ctx).rsp.wrapping_sub(8) } else { (*ctx).rsp };
                    }
                    return 0;
                }
            }
            apply_one_level(&cur_ui, ctx, if lprolog { Some(lfn as u8) } else { None },
                context_pointers as *mut NonVolatileContextPointers, &mut frame);
            if let Some(ch) = cur_ui.chain {
                if let Some(par) = parse_unwind_info(base, ch.unwind) {
                    cur_entry = ch;
                    cur_ui = par;
                    first = false;
                    continue;
                }
                break;
            }
            break;
        }
        if !establisher_frame.is_null() { *establisher_frame = (*ctx).rsp; }
        let ret = *((*ctx).rsp as *const u64);
        (*ctx).rsp += 8;
        (*ctx).rip = ret;
        let ui = cur_ui;
        if let Some(hrva) = ui.handler {
            // For dynamic function tables (RtlInstallFunctionTableCallback) the
            // code-heap personality routine sits at base+0, so a zero handler
            // RVA is a valid handler there.  For static images a zero RVA in an
            // EHANDLER/UHANDLER record is also treated as "no handler".
            let is_dynamic = module_table(control_pc).map(|(_, _, c)| c == 0).unwrap_or(false);
            if hrva != 0 || is_dynamic {
                // HandlerData is the address of the field following the handler
                // RVA inside the mapped image (already absolute).
                if !handler_data.is_null() { *handler_data = ui.handler_data as *mut c_void; }
                return (base + hrva as u64) as usize;
            }
        }
    } else {
        if !establisher_frame.is_null() { *establisher_frame = (*ctx).rsp; }
        let ret = *((*ctx).rsp as *const u64);
        (*ctx).rsp += 8;
        (*ctx).rip = ret;
    }
    0
}

#[no_mangle]
pub extern "win64" fn crt_rtl_lookup_function_entry(pc: u64, image_base_out: *mut u64, _table: *mut RuntimeFunction) -> *mut RuntimeFunction {
    // RtlLookupFunctionEntry(ControlPc, ImageBase*, HistoryTable*): writes the
    // module base to *ImageBase (CoreCLR passes it on to the personality so it
    // can decompress/relocate handler data) and returns the entry pointer.
    match find_function_entry(pc) {
        Some((base, _e)) => {
            if !image_base_out.is_null() { unsafe { *image_base_out = base; } }
            // Return pointer into the registered table.
            if let Some((_, table, count)) = module_table(pc) {
                if count == 0 { return table as *mut RuntimeFunction; }
                let rva = pc.wrapping_sub(base) as u32;
                let (mut lo, mut hi) = (0usize, count as usize);
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    let cur = unsafe { *table.add(mid) };
                    if rva < cur.begin { hi = mid; }
                    else if rva >= cur.end { lo = mid + 1; }
                    else {
                        let e = unsafe { *table.add(mid) };
                        if e.unwind & 1 != 0 {
                            return (base + (e.unwind & !1) as u64) as *mut RuntimeFunction;
                        }
                        return unsafe { table.add(mid) as *mut RuntimeFunction };
                    }
                }
            }
            core::ptr::null_mut()
        }
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "win64" fn crt_rtl_add_function_table(table: *const RuntimeFunction, count: u32, base: u64) -> u8 {
    // BOOLEAN RtlAddFunctionTable(PRUNTIME_FUNCTION FunctionTable,
    //                             DWORD EntryCount, DWORD64 BaseAddress)
    if table.is_null() || count == 0 || base == 0 { return 0; }
    register_function_table(base, count, table);
    1
}
#[no_mangle]
pub extern "win64" fn crt_rtl_delete_function_table(table: *const RuntimeFunction) -> u8 {
    // BOOLEAN RtlDeleteFunctionTable(PRUNTIME_FUNCTION FunctionTable)
    // For dynamic tables (RtlInstallFunctionTableCallback) CoreCLR passes the
    // TableIdentifier (base | 3), not a RUNTIME_FUNCTION pointer.  Remove both
    // static tables and dynamic callback ranges so deleted JIT code heaps can
    // never be unwound via a stale callback.
    if table.is_null() { return 0; }
    let id = table as u64;
    let base = id & !7u64;
    {
        let mut g = MODULES.lock().unwrap();
        g.retain(|m| m.table != id && m.base != base);
    }
    {
        let mut cbs = CALLBACKS.lock().unwrap();
        cbs.retain(|(b, _, _, _)| *b != base);
    }
    rebuild_snapshot();
    1
}

// ---- RaiseException dispatch ------------------------------------------------
//
// RaiseException walks the stack with RtlVirtualUnwind, and for each frame
// that has a language-specific handler, calls it with the Win64 signature
//   handler(ExceptionRecord, EstablisherFrame, ContextRecord, DispatcherContext)
// If the handler returns ExceptionContinueSearch (0), unwinding continues.
// If it returns ExceptionContinueExecution (1), the handler has already
// modified ContextRecord; we restore it and resume.  For C++ (mingw/LLVM)
// the personality routine itself calls RtlUnwindEx to jump to the landing pad,
// so a non-returning handler path is expected there.

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExceptionRecord {
    pub code: u32, pub flags: u32, pub record: *mut ExceptionRecord, pub address: *mut c_void,
    pub num_params: u32, pub _pad: u32, pub info: [u64; 15],
}

static VECTORED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
thread_local! {
    /// Context captured at the throw site (after ReleaseException return addr)
    /// used by RtlUnwindEx when called from the MSVC C++ personality.
    static ORIG_EXC: std::cell::RefCell<Option<(Context, ExceptionRecord)>> = const { std::cell::RefCell::new(None) };
    static RETHROW_REC: std::cell::RefCell<Option<ExceptionRecord>> = const { std::cell::RefCell::new(None) };
    /// Currently-handled C++ exception (ExceptionRecord + thrown object +
    /// ThrowInfo) for std::current_exception() / exception_ptr support.
    static CURRENT_CXX: std::cell::RefCell<Option<(ExceptionRecord, u64, u64)>> = const { std::cell::RefCell::new(None) };
    /// Throw-site register state captured by the naked `_CxxThrowException`
    /// thunk (guest RIP/RSP/callee-saved registers).
    static PENDING_RAISE: std::cell::RefCell<Option<SavedRegs>> = const { std::cell::RefCell::new(None) };
}


#[no_mangle]
pub extern "win64" fn crt_rtl_add_vectored_exception_handler(first: u32, handler: usize) -> *mut c_void {
    let mut g = VECTORED.lock().unwrap();
    if first != 0 { g.insert(0, handler); } else { g.push(handler); }
    handler as *mut c_void
}
#[no_mangle]
pub extern "win64" fn crt_rtl_remove_vectored_exception_handler(handler: *mut c_void) -> u32 {
    let mut g = VECTORED.lock().unwrap();
    if let Some(i) = g.iter().position(|h| *h == handler as usize) { g.remove(i); 1 } else { 0 }
}

/// Compute a frame's establisher frame RSP (the RSP value after unwinding this
/// frame's prolog but *before* popping the return address).  Used to compare
/// against RtlUnwindEx's TargetFrame.
fn frame_establisher_rsp(pc: u64, ctx: &Context) -> u64 {
    if let Some((base, entry)) = find_function_entry(pc) {
        if let Some(mut ui) = parse_unwind_info(base, entry.unwind) {
            let mut tmp = *ctx;
            let mut cur_entry = entry;
            let mut frame = tmp.rsp;
            let mut depth = 0;
            loop {
                depth += 1;
                if depth > 32 { break; }
                let rva = pc.wrapping_sub(base) as u32;
                let fn_off = rva.saturating_sub(cur_entry.begin);
                let in_prolog = fn_off < ui.prolog_size as u32;
                apply_one_level(&ui, &mut tmp, if in_prolog { Some(fn_off as u8) } else { None },
                    core::ptr::null_mut(), &mut frame);
                if let Some(ch) = ui.chain {
                    if let Some(par) = parse_unwind_info(base, ch.unwind) {
                        cur_entry = ch; ui = par; continue;
                    }
                }
                break;
            }
            return tmp.rsp;
        }
    }
    ctx.rsp
}

/// Invoke a Win64 handler with four arguments.
unsafe fn call_win64_handler(h: usize, a0: u64, a1: u64, a2: u64, a3: u64) -> i32 {
    let f: extern "win64" fn(u64, u64, u64, u64) -> i32 = core::mem::transmute(h);
    f(a0, a1, a2, a3)
}

#[no_mangle]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SavedRegs { pub rip: u64, pub rsp: u64, pub rbx: u64, pub rbp: u64, pub rsi: u64, pub rdi: u64, pub r12: u64, pub r13: u64, pub r14: u64, pub r15: u64 }

/// Called by the naked `_CxxThrowException` thunk with the guest throw-site
/// registers; raises CXX_EXCEPTION from that context.
#[no_mangle]
#[export_name = "crt_throw_from_site"]
pub unsafe extern "win64" fn crt_throw_from_site(object: *mut c_void, throw_info: *mut c_void, site: *const SavedRegs) -> ! {
    PENDING_RAISE.with(|p| *p.borrow_mut() = Some(*site));
    let base = crate::dllmgr::find_module_by_addr(throw_info as u64).map(|m| m.base).unwrap_or(0);
    let args: [u64; 4] = [0x1993_0520, object as u64, throw_info as u64, base];
    if std::env::var_os("WINDULATOR_SEH_DEBUG").is_some() {
        let st = &*site;
        eprintln!("[cxx] _CxxThrowException obj={object:p} info={throw_info:p} site_rip={:#x} site_rsp={:#x}", st.rip, st.rsp);
    }
    crt_raise_exception(CXX_EXCEPTION_CODE, 1, 4, args.as_ptr());
}

#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "win64" fn crt_raise_exception(code: u32, flags: u32, nargs: u32, args: *const u64) -> ! {
    // Naked trampoline: capture the caller's return address, RSP and the
    // callee-saved registers (which hold the throwing frame's values because
    // RaiseException preserves them), then call the Rust dispatcher.
    // Win64 args to inner: rcx=code, rdx=flags, r8=nargs, r9=args,
    // 5th arg [rsp+0x20] = *SavedRegs.
    core::arch::naked_asm!(
        "mov rax, [rsp]",
        "lea r10, [rsp + 8]",
        "sub rsp, 0x78",
        "mov [rsp + 0x28], rax",
        "mov [rsp + 0x30], r10",
        "mov [rsp + 0x38], rbx",
        "mov [rsp + 0x40], rbp",
        "mov [rsp + 0x48], rsi",
        "mov [rsp + 0x50], rdi",
        "mov [rsp + 0x58], r12",
        "mov [rsp + 0x60], r13",
        "mov [rsp + 0x68], r14",
        "mov [rsp + 0x70], r15",
        "lea rax, [rsp + 0x28]",
        "mov [rsp + 0x20], rax",
        "call {inner}",
        "ud2",
        inner = sym raise_exception_inner,
    );
}

unsafe extern "win64" fn raise_exception_inner(code: u32, flags: u32, nargs: u32, args: *const u64, saved: *const SavedRegs) -> ! {
    // If the exception was raised from the naked `_CxxThrowException` thunk,
    // use the captured guest throw-site context instead of our own stack.
    let pending = PENDING_RAISE.with(|p| p.borrow_mut().take());
    let saved_copy: SavedRegs;
    let saved = match pending {
        Some(pr) => { saved_copy = pr; &saved_copy }
        None => &*saved,
    };
    let sr = saved;
    let rip_v = sr.rip;
    let rsp_v = sr.rsp;
    let mut er = ExceptionRecord {
        code, flags, record: core::ptr::null_mut(), address: rip_v as *mut c_void,
        num_params: nargs.min(15), _pad: 0, info: [0; 15],
    };
    if !args.is_null() {
        let cnt = (nargs as usize).min(15);
        for i in 0..cnt { er.info[i] = *args.add(i); }
    }
    // On the C++ rethrow path the arguments are {0x19930520, 0, 0, 0}; the
    // original exception record is restored inside the personality when a
    // handler matches. Do not mutate the record here.
    if std::env::var_os("WINDULATOR_SEH_DEBUG").is_some() && code == CXX_EXCEPTION_CODE {
        eprintln!("[seh] cxx raise rip={rip_v:#x} nargs={nargs} params=[{:x}, {:x}, {:x}, {:x}]", er.info[0], er.info[1], er.info[2], er.info[3]);
    }
    let mut ctx: Context = core::mem::zeroed();
    ctx.context_flags = CONTEXT_FULL;
    init_context_fp(&mut ctx);
    ctx.rip = rip_v;
    ctx.rsp = rsp_v;
    ctx.rbx = sr.rbx; ctx.rbp = sr.rbp; ctx.rsi = sr.rsi; ctx.rdi = sr.rdi;
    ctx.r12 = sr.r12; ctx.r13 = sr.r13; ctx.r14 = sr.r14; ctx.r15 = sr.r15;
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    reset_stale_consolidate(rsp_v);
    ORIG_EXC.with(|c| *c.borrow_mut() = Some((ctx, er)));

    // Vectored exception handlers run first (before frame-based dispatch),
    // like RtlDispatchException on Windows.  EXCEPTION_CONTINUE_EXECUTION (-1)
    // resumes with the (possibly modified) context.
    {
        let vh: Vec<usize> = VECTORED.lock().unwrap().clone();
        for h in vh {
            #[repr(C)]
            struct ExceptionPointers { er: *mut ExceptionRecord, ctx: *mut Context }
            let mut ep = ExceptionPointers { er: &mut er as *mut ExceptionRecord, ctx: &mut ctx as *mut Context };
            let f: extern "win64" fn(*mut ExceptionPointers) -> i32 = unsafe { core::mem::transmute(h) };
            let rc = f(&mut ep);
            if rc == -1 { restore_context(&ctx); }
        }
    }

    // Phase 1: walk frames from the raising PC outward, calling each frame's
    // language-specific handler.  A handler that finds a catcher normally
    // calls RtlUnwindEx (which never returns); a handler returning nonzero
    // (ExceptionContinueExecution) resumes the modified context.
    let mut pc = rip_v;
    let mut cur = ctx;
    let mut guard = 0u32;
    loop {
        guard += 1;
        if guard > 100_000 { break; }
        if debug { eprintln!("[seh] raise pc={pc:#x} rsp={:#x}", cur.rsp); }
        if debug && find_function_entry(pc).is_none() {
            eprintln!("[seh] nonmodule pc={pc:#x} CONSOL_ACTIVE={} target={}", unsafe { CONSOL_ACTIVE }, unsafe { CONSOL_TARGET_CTX.is_some() });
        }
        if unsafe { CONSOL_ACTIVE && CONSOL_TARGET_CTX.is_some() } && find_function_entry(pc).is_none() {
            if let Some(tc) = unsafe { CONSOL_TARGET_CTX.take() } {
                unsafe { CONSOL_ACTIVE = false; CONSOL_DEPTH = 0; CONSOL_RET_ADDR = 0; }
                cur = tc;
                // Unwinding out of the consolidate catch funclet: resume the
                // search at the target frame's caller, like Windows' synthetic
                // call_consolidate_callback machine frame does.
                cur = unwind_one_frame(&cur);
                pc = cur.rip;
                continue;
            }
        }
        match find_function_entry(pc) {
            Some((base, _entry)) => {
                let frame = cur.rsp;
                let fe_ptr = find_function_entry_ptr(pc).map(|x| x.1 as *mut RuntimeFunction).unwrap_or(core::ptr::null_mut());
                let mut handler_data: *mut c_void = core::ptr::null_mut();
                let mut next = cur;
                let h = crt_rtl_virtual_unwind(0, base, pc, fe_ptr, &mut next as *mut Context, &mut handler_data as *mut *mut c_void, core::ptr::null_mut(), core::ptr::null_mut());
                if h != 0 {
                    let mut disp: [u64; 11] = [pc, base, fe_ptr as u64, frame, 0, (&cur as *const Context) as u64, h as u64, handler_data as u64, 0, 0, 0];
                    if debug { eprintln!("[seh] handler {h:#x} base={base:#x} rva={:#x} frame={frame:#x} ercode={:#x} erflags={:#x} erinfo1={:#x} erinfo2={:#x}", h.wrapping_sub(base as usize), er.code, er.flags, er.info[1], er.info[2]); }
                    LAST_HANDLER_CTX.with(|c| *c.borrow_mut() = Some((frame, cur)));
                    HANDLER_FRAMES.with(|c| c.borrow_mut().push(cur));
                    let rc = call_win64_handler(h, &er as *const ExceptionRecord as u64, frame, (&cur as *const Context) as *mut Context as u64, disp.as_mut_ptr() as u64);
                    HANDLER_FRAMES.with(|c| { c.borrow_mut().pop(); });
                    if debug { eprintln!("[seh] handler returned {rc}"); }
                    // EXCEPTION_DISPOSITION: ExceptionContinueExecution == 0,
                    // ExceptionContinueSearch == 1.
                    if rc == 0 {
                        restore_context(&cur);
                    }
                }
                pc = next.rip;
                cur = next;
                if pc == 0 { break; }
            }
            None => {
                // Unwinding walked off a module (e.g. through our synthetic
                // consolidate call frame with no unwind metadata): if we are
                // inside a rethrow from a catch funclet, return to the
                // consolidate target frame's context.
                if unsafe { CONSOL_ACTIVE && CONSOL_TARGET_CTX.is_some() } {
                    if let Some(tc) = unsafe { CONSOL_TARGET_CTX.take() } {
                        unsafe { CONSOL_ACTIVE = false; CONSOL_DEPTH = 0; CONSOL_RET_ADDR = 0; }
                        cur = unwind_one_frame(&tc);
                        pc = cur.rip;
                        continue;
                    }
                }
                if maybe_resume_consolidate(&mut cur, pc) { pc = cur.rip; continue; }
                if let Some(hc) = host_frame_resume(&cur) {
                    cur = hc;
                    pc = cur.rip;
                    continue;
                }
                let ret = *(cur.rsp as *const u64);
                cur.rsp += 8;
                cur.rip = ret;
                pc = ret;
                if pc == 0 { break; }
            }
        }
    }
    eprintln!("[windulator] unhandled exception {code:#x} at rip={rip_v:#x}");
    windulator_sys::process::abort();
}

/// Dispatch a hardware exception (signal) captured by the host backend.
/// `regs` layout (10 u64): rip, rsp, rbx, rbp, rsi, rdi, r12, r13, r14, r15.
/// `info` holds up to `nargs` exception parameters (access violation:
/// [0]=0 read / 1 write, [1]=faulting address).
#[no_mangle]
pub unsafe extern "win64" fn crt_seh_raise_hw(code: u32, flags: u32, nargs: u32, info: *const u64, regs: *const u64) -> ! {
    let r = core::slice::from_raw_parts(regs, 13);
    let mut er = ExceptionRecord {
        code, flags, record: core::ptr::null_mut(), address: r[0] as *mut c_void,
        num_params: nargs.min(15), _pad: 0, info: [0; 15],
    };
    if !info.is_null() && nargs > 0 {
        for i in 0..er.num_params as usize { er.info[i] = *info.add(i); }
    }
    let mut ctx: Context = core::mem::zeroed();
    ctx.context_flags = CONTEXT_FULL;
    init_context_fp(&mut ctx);
    ctx.rip = r[0]; ctx.rsp = r[1];
    ctx.rbx = r[2]; ctx.rbp = r[3]; ctx.rsi = r[4]; ctx.rdi = r[5];
    ctx.r12 = r[6]; ctx.r13 = r[7]; ctx.r14 = r[8]; ctx.r15 = r[9];
    ctx.rax = r[10]; ctx.rcx = r[11]; ctx.rdx = r[12];
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    if debug {
        eprintln!("[seh] hw exception {code:#x} rip={:#x} rsp={:#x} rax={:#x} rbx={:#x} rcx={:#x} rdx={:#x} rbp={:#x} rsi={:#x} rdi={:#x} r12={:#x} r13={:#x} r14={:#x} r15={:#x}",
            ctx.rip, ctx.rsp, ctx.rax, ctx.rbx, ctx.rcx, ctx.rdx, ctx.rbp, ctx.rsi, ctx.rdi, ctx.r12, ctx.r13, ctx.r14, ctx.r15);
        if let Some(maps) = windulator_sys::proc_maps() {
            let mut hit = None;
            for line in maps.lines() {
                let range = line.split_whitespace().next().unwrap_or("");
                let mut it = range.split('-');
                if let (Some(a), Some(b)) = (it.next(), it.next()) {
                    if let (Ok(a), Ok(b)) = (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
                        if ctx.rip >= a && ctx.rip < b { hit = Some(line.to_string()); break; }
                    }
                }
            }
            eprintln!("[seh] ripmap {} pid={}", hit.as_deref().unwrap_or("NONE"), windulator_sys::process::id());
            // Dump raw stack words to identify the caller.
            let sp = ctx.rsp as *const u64;
            let mut words = Vec::new();
            for i in 0..24 { words.push(unsafe { *sp.add(i) }); }
            eprintln!("[seh] rsp words: {:x?}", words);
        }
        {
            let b = ctx.rip as *const u8;
            let mut bs = [0u8; 16];
            for i in 0..16 { bs[i] = *b.add(i); }
            eprintln!("[seh]   code@{:#x}: {:02x?}", ctx.rip, bs);
        }
        if ctx.rbx > 0x10000 {
            let rb = ctx.rbx as *const u8;
            let mut v = [0u8; 24];
            for i in 0..24 { v[i] = *rb.add(i); }
            eprintln!("[seh]   rbx bytes = {:02x?}", v);
            let flag = *rb.add(0x17) as i8;
            if flag >= 0 {
                // short string: data inline at rbx
                let len = flag as usize;
                let mut s = String::new();
                for i in 0..len.min(22) { s.push(*rb.add(i) as char); }
                eprintln!("[seh]   rbx short string (len={}): {:?}", len, s);
            } else {
                let ptr = *(rb as *const *const u8);
                let len = *(rb.add(8) as *const u64);
                let mut s = String::new();
                for i in 0..(len.min(200) as usize) { s.push(*ptr.add(i) as char); }
                eprintln!("[seh]   rbx long string (len={}): {:?}", len, s);
            }
        }
        if ctx.rcx > 0x10000 && ctx.rcx < 0x0000_7fff_ffff_ffff {
            let q = ctx.rcx as *const u64;
            eprintln!("[seh]   rcx mem[0..0x48]: {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x}",
                *q, *q.add(1), *q.add(2), *q.add(3), *q.add(4), *q.add(5), *q.add(6), *q.add(7), *q.add(8));
            if *q.add(4) > 0x10000 && *q.add(4) < 0x0000_7fff_ffff_ffff {
                let w = *q.add(4) as *const u64;
                eprintln!("[seh]   [rcx+0x20] mem[0..0x20]: {:x} {:x} {:x} {:x}", *w, *w.add(1), *w.add(2), *w.add(3));
            }
            // For msedge.dll +0x7dd206: at crash rax=0, rcx=[this+0x20], and
            // [this+0x20] = [rcx] ... dump the actual chain used by the code:
            //   mov 0x20(%rsi),%rax ; mov (%rax),%rcx ; mov (%rcx),%rax ; mov 0x8(%rax)
            let this = ctx.rsi as *const u64;
            let w = *this.add(4);
            eprintln!("[seh]   CHAIN this={:#x} this+0x20={:#x} rcx_at_crash={:#x}", ctx.rsi, w, ctx.rcx);
            if w > 0x10000 && w < 0x0000_7fff_ffff_ffff {
                let wp = w as *const u64;
                eprintln!("[seh]   CHAIN [this+0x20]: {:x} {:x} {:x} {:x}", *wp, *wp.add(1), *wp.add(2), *wp.add(3));
            }
            if ctx.rcx > 0x10000 && ctx.rcx < 0x0000_7fff_ffff_ffff {
                let cp = ctx.rcx as *const u64;
                eprintln!("[seh]   CHAIN [rcx]: {:x} {:x} {:x} {:x}", *cp, *cp.add(1), *cp.add(2), *cp.add(3));
            }
            // Dump the wrapper/object region for 0x7dd206 analysis.
            let at_vcall = { let b = ctx.rip as *const u8; *b == 0x48 && *b.add(1) == 0x8b && *b.add(2) == 0x40 && *b.add(3) == 0x08 };
            if at_vcall {
                let dump = |a: u64, label: &str, n: usize| {
                    if a > 0x10000 && a < 0x0000_7fff_ffff_ffff {
                        let q = a as *const u64;
                        let mut v = [0u64; 16];
                        for i in 0..n.min(16) { v[i] = *q.add(i); }
                        eprintln!("[seh]   {} @{:#x}: {:x?}", label, a, &v[..n.min(16)]);
                    }
                };
                dump(ctx.rsp + 0x140, "stack0", 8);
                dump(ctx.rsp + 0x180, "stack", 16);
                dump(ctx.rsp + 0x200, "stack2", 16);
                dump(ctx.rsp + 0x280, "stack3", 16);
                dump(ctx.rsp + 0x300, "stack4", 16);
                dump(ctx.rbx, "rbx", 8);
            }
            // Follow the actual virtual-call chain: P=[this+0x20]; Q=[P]; vt=[Q]; slot1=[vt+8].
            let p0 = *this.add(4);
            if p0 > 0x10000 && p0 < 0x0000_7fff_ffff_ffff {
                let pp = p0 as *const u64;
                let q = *pp;
                if q > 0x10000 && q < 0x0000_7fff_ffff_ffff {
                    let qp = q as *const u64;
                    let vt = *qp;
                    eprintln!("[seh]   VCALL P={:#x} Q={:#x} vtable={:#x} Q0..4={:x} {:x} {:x} {:x}", p0, q, vt, *qp, *qp.add(1), *qp.add(2), *qp.add(3));
                    if vt > 0x10000 && vt < 0x0000_7fff_ffff_ffff {
                        let vp = vt as *const u64;
                        eprintln!("[seh]   VCALL vtable slot0={:#x} slot1={:#x} slot2={:#x}", *vp, *vp.add(1), *vp.add(2));
                    }
                }
            }
        }
        if ctx.rdx > 0x10000 && ctx.rdx < 0x0000_7fff_ffff_ffff {
            let q = ctx.rdx as *const u64;
            eprintln!("[seh]   rdx mem: {:x} {:x} {:x} {:x}", *q, *q.add(1), *q.add(2), *q.add(3));
        }
        if ctx.rsi > 0x10000 {
            let q = ctx.rsi as *const u64;
            let v = |i: usize| *q.add(i);
            eprintln!("[seh]   [rsi+0x00..0x48] = {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x}",
                v(0), v(1), v(2), v(3), v(4), v(5), v(6), v(7), v(8));
            eprintln!("[seh]   rsi+0x30={:x} rsi+0x38={:x} rsi+0x40={:x}", v(0x30/8), v(0x38/8), v(0x40/8));
            // dump raw memory outline: first few qwords
            for i in 0..14 { if i*8 < 0x70 { let b = ctx.rsi as *const u64; eprintln!("[seh]   mem[{:#x}]={:#x}", i*8, *b.add(i)); } }
        }
    }
    reset_stale_consolidate(ctx.rsp);
    ORIG_EXC.with(|c| *c.borrow_mut() = Some((ctx, er)));
    // Vectored handlers first, then frame dispatch.
    {
        let vh: Vec<usize> = VECTORED.lock().unwrap().clone();
        for h in vh {
            #[repr(C)]
            struct ExceptionPointers { er: *mut ExceptionRecord, ctx: *mut Context }
            let mut ep = ExceptionPointers { er: &mut er as *mut ExceptionRecord, ctx: &mut ctx as *mut Context };
            let f: extern "win64" fn(*mut ExceptionPointers) -> i32 = core::mem::transmute(h);
            let rc = f(&mut ep);
            if rc == -1 { restore_context(&ctx); }
        }
    }
    let mut pc = ctx.rip;
    let mut cur = ctx;
    let mut guard = 0u32;
    loop {
        guard += 1;
        if guard > 100_000 { break; }
        if debug { eprintln!("[seh] hw raise pc={pc:#x} rsp={:#x}", cur.rsp); }
        match find_function_entry(pc) {
            Some((base, _entry)) => {
                let frame = cur.rsp;
                let fe_ptr = find_function_entry_ptr(pc).map(|x| x.1 as *mut RuntimeFunction).unwrap_or(core::ptr::null_mut());
                let mut handler_data: *mut c_void = core::ptr::null_mut();
                let mut next = cur;
                let h = crt_rtl_virtual_unwind(0, base, pc, fe_ptr, &mut next as *mut Context, &mut handler_data as *mut *mut c_void, core::ptr::null_mut(), core::ptr::null_mut());
                if h != 0 {
                    let mut disp: [u64; 11] = [pc, base, fe_ptr as u64, frame, 0, (&cur as *const Context) as u64, h as u64, handler_data as u64, 0, 0, 0];
                    HANDLER_FRAMES.with(|c| c.borrow_mut().push(cur));
                    let rc = call_win64_handler(h, &er as *const ExceptionRecord as u64, frame, (&cur as *const Context) as *mut Context as u64, disp.as_mut_ptr() as u64);
                    HANDLER_FRAMES.with(|c| { c.borrow_mut().pop(); });
                    if rc == 0 { restore_context(&cur); }
                }
                pc = next.rip;
                cur = next;
                if pc == 0 { break; }
            }
            None => {
                // Unwinding walked off a module (e.g. through our synthetic
                // consolidate call frame with no unwind metadata): if we are
                // inside a rethrow from a catch funclet, return to the
                // consolidate target frame's context.
                if unsafe { CONSOL_ACTIVE && CONSOL_TARGET_CTX.is_some() } {
                    if let Some(tc) = unsafe { CONSOL_TARGET_CTX.take() } {
                        unsafe { CONSOL_ACTIVE = false; CONSOL_DEPTH = 0; CONSOL_RET_ADDR = 0; }
                        cur = tc;
                        pc = cur.rip;
                        continue;
                    }
                }
                if maybe_resume_consolidate(&mut cur, pc) { pc = cur.rip; continue; }
                if let Some(hc) = host_frame_resume(&cur) {
                    cur = hc;
                    pc = cur.rip;
                    continue;
                }
                let ret = *(cur.rsp as *const u64);
                cur.rsp += 8;
                cur.rip = ret;
                pc = ret;
                if pc == 0 { break; }
            }
        }
    }
    if std::env::var_os("WINDULATOR_SEH_DEBUG").is_some() {
        if let Some(maps) = windulator_sys::proc_maps() {
            let mut found = false;
            for line in maps.lines() {
                let range = line.split_whitespace().next().unwrap_or("");
                let mut it = range.split('-');
                if let (Some(a), Some(b)) = (it.next(), it.next()) {
                    if let (Ok(a), Ok(b)) = (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
                        if ctx.rip >= a && ctx.rip < b { eprintln!("[seh] ripmap {}", line); found = true; break; }
                    }
                }
            }
            if !found { eprintln!("[seh] ripmap NONE rip={:#x} pid={}", ctx.rip, windulator_sys::process::id()); }
        }
        // Print a rough stack trace (return addresses in loaded modules).
        let sp = ctx.rsp as *const u64;
        let mut printed = 0;
        for i in 0..64 {
            let v = unsafe { *sp.add(i) };
            if let Some(m) = crate::dllmgr::find_module_by_addr(v) {
                eprintln!("[seh] stack[{i}] {}+{:#x}", m.name, v - m.base);
                printed += 1;
                if printed >= 12 { break; }
            }
        }
    }
    let mut modinfo = crate::dllmgr::find_module_by_addr(ctx.rip).map(|m| format!("{} + {:#x}", m.path, ctx.rip.wrapping_sub(m.base))).unwrap_or_else(|| "?".into());
    if modinfo == "?" && std::env::var_os("WINDULATOR_SEH_DEBUG").is_some() {
        if let Some(maps) = windulator_sys::proc_maps() {
            for line in maps.lines() {
                let range = line.split_whitespace().next().unwrap_or("");
                let mut it = range.split('-');
                if let (Some(a), Some(b)) = (it.next(), it.next()) {
                    if let (Ok(a), Ok(b)) = (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
                        if ctx.rip >= a && ctx.rip < b { modinfo = format!("map[{}]", line); break; }
                    }
                }
            }
        }
    }
    eprintln!("[windulator] unhandled hardware exception {code:#x} at rip={:#x} ({}) pid={}", ctx.rip, modinfo, windulator_sys::process::id());
    if std::env::var_os("WINDULATOR_DUMP_CONTEXT").is_some() {
        // Try to symbolize the faulting RIP against the loaded PE modules by
        // reading the mapped image at ctx.rip (the module base is the PE
        // header address; find the module whose [base, base+size) contains it).
        let mut mod_hit = String::from("none");
        let mut off = 0u64;
        for m in crate::dllmgr::list_modules() {
            if ctx.rip >= m.base && ctx.rip < m.base + m.size { mod_hit = m.name.clone(); off = ctx.rip - m.base; break; }
        }
        eprintln!("[windulator] ctx rip module={} rva={:#x}", mod_hit, off);
        unsafe {
            let q = ctx.rip as *const u8;
            let mut bytes = String::new();
            for i in 0..24 { bytes.push_str(&format!("{:02x} ", *q.add(i))); }
            eprintln!("[windulator] ctx rip bytes: {}", bytes);
            let stack = ctx.rsp as *const u64;
            let mut st = String::new();
            for i in 0..12 { st.push_str(&format!("{:x} ", *stack.add(i))); }
            eprintln!("[windulator] ctx stack: {}", st);
        }
        eprintln!("[windulator] ctx rax={:#x} rbx={:#x} rcx={:#x} rdx={:#x} rsi={:#x} rdi={:#x} rbp={:#x} rsp={:#x}",
            ctx.rax, ctx.rbx, ctx.rcx, ctx.rdx, ctx.rsi, ctx.rdi, ctx.rbp, ctx.rsp);
        eprintln!("[windulator] ctx r8={:#x} r9={:#x} r10={:#x} r11={:#x} r12={:#x} r13={:#x} r14={:#x} r15={:#x}",
            ctx.r8, ctx.r9, ctx.r10, ctx.r11, ctx.r12, ctx.r13, ctx.r14, ctx.r15);
        let base = crate::dllmgr::main_base();
        eprintln!("[windulator] ctx rip-base={:#x} (base={:#x})", ctx.rip.wrapping_sub(base), base);
        eprintln!("[windulator] host self={:#x} abort={:#x} print={:#x}",
            windulator_self_addr(), windulator_sys::process::abort as usize, 0usize);
        // If the faulting RIP is inside the host windulator binary, report the
        // offset from the binary's load base so it can be symbolized with nm.
        // Host-address mapping lookup without /proc/self/maps: use the sys
        // boundary's memory map query for the host binary range.
        if let Some((lo, hi, _prot)) = windulator_sys::mem_lookup(windulator_self_addr()) {
            if ctx.rip >= lo as u64 && ctx.rip < hi as u64 {
                eprintln!("[windulator] ctx rip in host windulator-rt offset={:#x} (base={:#x})", ctx.rip.wrapping_sub(lo as u64), lo);
            }
        }
        for m in crate::dllmgr::list_modules() {
            eprintln!("[windulator] module {} base={:#x} size={:#x}", m.name, m.base, m.size);
        }
    }
    windulator_sys::process::abort();
}

#[inline(never)]
fn windulator_self_addr() -> usize { windulator_self_addr as usize }

/// Restore a CONTEXT and resume execution at its Rip/Rsp.  Uses a SysV-ABI asm
/// trampoline: moves the context pointer into rdi first.
/// Default MXCSR (0x1f80): all SSE exceptions masked, round-to-nearest.  Our
/// RaiseException trampoline synthesizes a CONTEXT without executing stmxcsr;
/// restoring 0 into MXCSR would unmask all FP exceptions and make benign
/// conversions (e.g. ICU cvttps2dq) trap with #XM.
const DEFAULT_MXCSR: u32 = 0x1f80;

/// Initialize the FP/SSE save area (FXSAVE layout at CONTEXT+0x100) of a
/// synthesized context: MXCSR default, x87 control word 0x037f, all masks set.
unsafe fn init_context_fp(ctx: &mut Context) {
    ctx.mx_csr = DEFAULT_MXCSR;
    let p = (ctx as *mut Context as *mut u8).add(0x100);
    // FXSAVE: FCW at +0, MXCSR at +24.
    *(p as *mut u16) = 0x037f;
    *(p.add(24) as *mut u32) = DEFAULT_MXCSR;
}

#[inline(never)]
unsafe fn restore_context(ctx: &Context) -> ! {
    HANDLER_FRAMES.with(|h| {
        let mut g = h.borrow_mut();
        g.retain(|c| c.rsp > ctx.rsp);
    });
    let p = ctx as *const Context;
    core::arch::asm!(
        "mov rdi, {p}",
        "mov rsp, [rdi + 0x98]",
        "push qword ptr [rdi + 0xf8]",
        "ldmxcsr dword ptr [rdi + 0x34]",
        "mov rax, [rdi + 0x78]",
        "mov rbx, [rdi + 0x90]",
        "mov rcx, [rdi + 0x80]",
        "mov rdx, [rdi + 0x88]",
        "mov rsi, [rdi + 0xa8]",
        "mov rbp, [rdi + 0xa0]",
        "mov r8,  [rdi + 0xb8]",
        "mov r9,  [rdi + 0xc0]",
        "mov r10, [rdi + 0xc8]",
        "mov r11, [rdi + 0xd0]",
        "mov r12, [rdi + 0xd8]",
        "mov r13, [rdi + 0xe0]",
        "mov r14, [rdi + 0xe8]",
        "mov r15, [rdi + 0xf0]",
        "mov rdi, [rdi + 0xb0]",
        "ret",
        p = in(reg) p,
        options(noreturn),
    );
}

/// RtlUnwindEx(EndFrame, TargetIp, ExceptionRecord, ReturnValue, Context,
///             HistoryTable) — the Windows x64 phase-2 unwinder.
///
/// Walks from RtlUnwindEx's caller outward, calling each frame's unwind
/// handler with EXCEPTION_UNWINDING (and EXCEPTION_TARGET_UNWIND for the target
/// frame).  The target frame's handler sets RDX in ContextRecord; afterwards
/// execution resumes at TargetIp with RSP = EndFrame, RAX = ReturnValue.
#[repr(C)]
pub struct UnwindArgs {
    pub end_frame: u64, pub target_ip: u64, pub rec: u64, pub retval: u64,
    pub context: u64, pub table: u64,
    pub rip: u64, pub rsp: u64, pub rbx: u64, pub rbp: u64, pub rsi: u64, pub rdi: u64,
    pub r12: u64, pub r13: u64, pub r14: u64, pub r15: u64,
}

/// RtlUnwind(EndFrame, TargetIp, ExceptionRecord, ReturnValue): legacy
/// wrapper around RtlUnwindEx with a context captured at the caller.  CoreCLR's
/// ClrUnwindEx uses it to start the unwind pass from the personality routine.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "win64" fn crt_rtl_unwind(
    _end_frame: *mut c_void,
    _target_ip: *mut c_void,
    _rec: *mut c_void,
    _retval: u64,
) -> ! {
    core::arch::naked_asm!(
        "mov rax, [rsp]",
        "lea r10, [rsp + 8]",
        "sub rsp, 0xa8",
        "mov [rsp + 0x00], rcx",
        "mov [rsp + 0x08], rdx",
        "mov [rsp + 0x10], r8",
        "mov [rsp + 0x18], r9",
        "mov qword ptr [rsp + 0x20], 0",
        "mov qword ptr [rsp + 0x28], 0",
        "mov [rsp + 0x30], rax",
        "mov [rsp + 0x38], r10",
        "mov [rsp + 0x40], rbx",
        "mov [rsp + 0x48], rbp",
        "mov [rsp + 0x50], rsi",
        "mov [rsp + 0x58], rdi",
        "mov [rsp + 0x60], r12",
        "mov [rsp + 0x68], r13",
        "mov [rsp + 0x70], r14",
        "mov [rsp + 0x78], r15",
        "mov rcx, rsp",
        "call {inner}",
        "ud2",
        inner = sym rtl_unwind_inner,
    );
}

#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "win64" fn crt_rtl_unwind_ex(
    _end_frame: *mut c_void,
    _target_ip: *mut c_void,
    _rec: *mut c_void,
    _retval: u64,
    _context: *mut Context,
    _table: *mut c_void,
) -> ! {
    // Capture caller state into a UnwindArgs on the stack and call the inner
    // Rust unwinder with a pointer to it.
    core::arch::naked_asm!(
        "mov rax, [rsp]",
        "lea r10, [rsp + 8]",
        "sub rsp, 0xa8",
        "mov [rsp + 0x00], rcx",
        "mov [rsp + 0x08], rdx",
        "mov [rsp + 0x10], r8",
        "mov [rsp + 0x18], r9",
        "mov r11, [rsp + 0xd0]",
        "mov [rsp + 0x20], r11",
        "mov r11, [rsp + 0xd8]",
        "mov [rsp + 0x28], r11",
        "mov [rsp + 0x30], rax",
        "mov [rsp + 0x38], r10",
        "mov [rsp + 0x40], rbx",
        "mov [rsp + 0x48], rbp",
        "mov [rsp + 0x50], rsi",
        "mov [rsp + 0x58], rdi",
        "mov [rsp + 0x60], r12",
        "mov [rsp + 0x68], r13",
        "mov [rsp + 0x70], r14",
        "mov [rsp + 0x78], r15",
        "mov rcx, rsp",
        "call {inner}",
        "ud2",
        inner = sym rtl_unwind_inner,
    );
}

unsafe extern "win64" fn rtl_unwind_inner(a: *const UnwindArgs) -> ! {
    let args = &*a;
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    let end_frame = args.end_frame;
    let target_ip = args.target_ip;
    let retval = args.retval;
    // If no exception record is supplied, synthesize a STATUS_UNWIND one.
    let mut local_er = ExceptionRecord {
        code: 0xC000_0025, flags: 0, record: core::ptr::null_mut(),
        address: args.rip as *mut c_void, num_params: 0, _pad: 0, info: [0; 15],
    };
    let er: *mut ExceptionRecord = if args.rec != 0 { args.rec as *mut ExceptionRecord } else { &mut local_er };
    (*er).flags |= 2; // EXCEPTION_UNWINDING
    if end_frame == 0 { (*er).flags |= 4; } // EXCEPTION_EXIT_UNWIND

    let mut cur: Context = core::mem::zeroed();
    cur.context_flags = CONTEXT_FULL;
    cur.rip = args.rip;
    cur.rsp = args.rsp;
    cur.rbx = args.rbx; cur.rbp = args.rbp; cur.rsi = args.rsi; cur.rdi = args.rdi;
    cur.r12 = args.r12; cur.r13 = args.r13; cur.r14 = args.r14; cur.r15 = args.r15;
    // The personality routine passes the original exception CONTEXT (captured
    // at the throw site, i.e. the frame chain of the throwing code).  RtlUnwindEx
    // must unwind that program chain, not the dispatcher's own Rust stack
    // (which has no Windows unwind metadata).  When Context is supplied, start
    // from it; its Rip/Rsp may already have been updated by a prior phase.
    if debug { eprintln!("[unwind] call end_frame={end_frame:#x} target_ip={target_ip:#x} code={:#x} flags={:#x}", (*er).code, (*er).flags); }
    let consolidate = (*er).code == 0x8000_0029; // STATUS_UNWIND_CONSOLIDATE
    if consolidate {
        // C++ personality found a catch and is unwinding from the original
        // throw site to the catcher frame so intermediate frames run their
        // local unwind handlers (destructors).
        ORIG_EXC.with(|c| {
            if let Some((oc, _)) = *c.borrow() {
                cur = oc;
                cur.context_flags = CONTEXT_FULL;
            }
        });
    } else if args.context != 0 {
        let c = &*(args.context as *const Context);
        if c.rip != 0 && c.rsp != 0 {
            cur = *c;
            cur.context_flags = CONTEXT_FULL;
        }
    } else if (*er).flags & 2 != 0 {
        // RtlUnwind/RtlUnwindEx invoked without an explicit context (e.g. from
        // a personality routine during exception dispatch): unwind the
        // throwing program's frame chain (captured at RaiseException), not the
        // dispatcher's own stack (which is host Rust code without metadata).
        ORIG_EXC.with(|c| {
            if let Some((oc, _)) = *c.borrow() {
                cur = oc;
                cur.context_flags = CONTEXT_FULL;
            }
        });
    }

    let mut guard = 0u32;
    loop {
        guard += 1;
        if guard > 100_000 { break; }
        let pc = cur.rip;
        if pc == 0 { break; }
        let frame = cur.rsp;
        let fe = find_function_entry(pc);
        let (base, _) = match fe { Some(x) => x, None => {
            if consolidate && end_frame != 0 {
                // Unwinding out of a consolidate catch funclet hit our
                // synthetic trampoline frame (no PE unwind metadata).  Resume
                // at the consolidate target frame's context so its handler gets
                // EXCEPTION_TARGET_UNWIND.
                let tc = LAST_HANDLER_CTX.with(|c| c.borrow().clone());
                if let Some((hf, hc)) = tc {
                    if hf == end_frame {
                        cur = hc;
                        continue;
                    }
                }
            }
            // If we are unwinding out of a handler/funclet invoked on the
            // host stack, resume the walk at the owning guest frame context.
            if let Some(hc) = host_frame_resume(&cur) {
                cur = hc;
                continue;
            }
            // Leaf frame: pop return address.
            let ret = *(cur.rsp as *const u64);
            cur.rsp += 8;
            cur.rip = ret;
            if end_frame != 0 && frame == end_frame { break; }
            continue;
        }};
        let fe_ptr = find_function_entry_ptr(pc).map(|x| x.1 as *mut RuntimeFunction).unwrap_or(core::ptr::null_mut());
        let mut hdata: *mut c_void = core::ptr::null_mut();
        let mut next = cur;
        let h = crt_rtl_virtual_unwind(1, base, pc, fe_ptr, &mut next as *mut Context, &mut hdata as *mut *mut c_void, core::ptr::null_mut(), core::ptr::null_mut());
        if h != 0 {
            if end_frame != 0 && frame == end_frame { (*er).flags |= 0x20; } // EXCEPTION_TARGET_UNWIND
            let mut disp: [u64; 11] = [pc, base, fe_ptr as u64, frame, target_ip, (&cur as *const Context) as u64, h as u64, hdata as u64, args.table, 0, 0];
            if debug { eprintln!("[seh] unwind pc={pc:#x} frame={frame:#x} handler={h:#x} flags={:#x}", (*er).flags); }
            HANDLER_FRAMES.with(|c| c.borrow_mut().push(cur));
            let rc = call_win64_handler(h, er as u64, frame, (&cur as *const Context) as *mut Context as u64, disp.as_mut_ptr() as u64);
            HANDLER_FRAMES.with(|c| { c.borrow_mut().pop(); });
            if debug { eprintln!("[seh] unwind handler returned {rc}"); }
        }
        if end_frame != 0 && frame == end_frame {
            // Target frame reached: resume with the target frame's context
            // (as modified by its handler) at TargetIp.
            break;
        }
        if frame == end_frame { break; }
        cur = next;
    }
    cur.rax = retval;
    // RtlRestoreContext semantics: for STATUS_UNWIND_CONSOLIDATE the handler
    // has already updated the context; run the consolidate callback on the
    // target frame and resume at the continuation address it returns.
    if consolidate && (*er).num_params >= 1 && (*er).info[0] != 0 {
        CONSOL_TARGET_CTX = Some(cur);
        CONSOL_ACTIVE = true;
        let cont = winulator_call_consolidate(&cur, (*er).info[0], er);
        if debug { eprintln!("[seh] consolidate catch -> cont={cont:#x} rsp={:#x}", cur.rsp); }
        // Keep CONSOL_TARGET_CTX set so that a rethrow inside the catch
        // funclet can resume search from the target frame.
        let mut tc = CONSOL_TARGET_CTX.unwrap_or(cur);
        tc.rip = cont;
        cur = tc;
        CONSOL_ACTIVE = true;
        // Clear when the continuation is not going to rethrow? We cannot know;
        // clear on the next unrelated exception entry instead (see below).
    } else if !consolidate && target_ip != 0 {
        cur.rip = target_ip;
    }
    if debug { eprintln!("[seh] RtlUnwindEx resume rip={:#x} rsp={:#x} rax={:#x} rdx={:#x}", cur.rip, cur.rsp, cur.rax, cur.rdx); }
    restore_context(&cur)
}

// ---- per-thread TLS/FLS -----------------------------------------------------

thread_local! {
    static RETHROW_CATCH: std::cell::RefCell<u64> = const { std::cell::RefCell::new(0) };
    static RETHROW_FROM: std::cell::RefCell<u64> = const { std::cell::RefCell::new(0) };
    // Context of the frame whose handler is currently being invoked (search
    // phase).  Used by RtlUnwindEx when unwinding out of a consolidate catch
    // funclet to resume at the target frame.
    static LAST_HANDLER_CTX: std::cell::RefCell<Option<(u64, Context)>> = const { std::cell::RefCell::new(None) };
    // Guest frame contexts whose personality routines are currently being
    // invoked on the host (Rust) stack.  If a new exception is raised inside
    // such a handler/funclet (e.g. `rethrow` or a nested throw in a catch
    // block), unwinding eventually reaches host frames with no PE metadata;
    // we then resume the walk at the owning guest frame context, matching how
    // the Windows dispatcher would climb back through the native helper
    // frames to the parent managed frame.
    static HANDLER_FRAMES: std::cell::RefCell<Vec<Context>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A new exception raised from outside the consolidate catch funclet (its
/// throw-site RSP is above the target frame) is unrelated to the previous
/// C++ consolidated unwind, so drop that stale state.
unsafe fn reset_stale_consolidate(throw_rsp: u64) {
    if CONSOL_ACTIVE {
        if let Some(tc) = CONSOL_TARGET_CTX {
            if throw_rsp > tc.rsp {
                CONSOL_ACTIVE = false;
                CONSOL_TARGET_CTX = None;
                CONSOL_DEPTH = 0;
                CONSOL_RET_ADDR = 0;
            }
        } else {
            CONSOL_ACTIVE = false;
            CONSOL_DEPTH = 0;
            CONSOL_RET_ADDR = 0;
        }
    }
}

/// Return the guest frame context to resume at when the current stack walk
/// hits host (non-module) frames while a guest handler is active.
unsafe fn host_frame_resume(cur: &Context) -> Option<Context> {
    HANDLER_FRAMES.with(|h| {
        let g = h.borrow();
        for c in g.iter().rev() {
            if c.rsp > cur.rsp && c.rip != 0 {
                return Some(*c);
            }
        }
        None
    })
}
static TLS_SLOTS: OnceLock<Mutex<HashMap<windulator_sys::thread::ThreadId, Vec<u64>>>> = OnceLock::new();
static TLS_NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn tls_map() -> &'static Mutex<HashMap<windulator_sys::thread::ThreadId, Vec<u64>>> {
    TLS_SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[no_mangle]
pub extern "win64" fn crt_fls_alloc(_cb: usize) -> DWORD { crt_tls_alloc() }
#[no_mangle]
pub unsafe extern "win64" fn crt_rtl_raise_exception(record: *mut c_void) -> ! {
    // RtlRaiseException(ExceptionRecord*) - raise using the record's
    // code/flags/parameters at the caller site.
    if record.is_null() {
        crt_raise_exception(0xC000_000D, 0, 0, core::ptr::null());
    }
    let er = record as *const ExceptionRecord;
    let code = (*er).code;
    let flags = (*er).flags;
    let nargs = (*er).num_params.min(15);
    let mut local = [0u64; 15];
    for i in 0..nargs as usize { local[i] = (*er).info[i]; }
    crt_raise_exception(code, flags, nargs, local.as_ptr());
}
#[no_mangle]
pub extern "win64" fn crt_tls_alloc() -> DWORD {
    TLS_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}
#[no_mangle]
pub extern "win64" fn crt_tls_get_value(index: DWORD) -> *mut c_void {
    let tid = windulator_sys::thread::current().id();
    let g = tls_map().lock().unwrap();
    g.get(&tid).and_then(|slots| slots.get(index as usize)).copied().unwrap_or(0) as *mut c_void
}
#[no_mangle]
pub extern "win64" fn crt_tls_set_value(index: DWORD, val: *mut c_void) -> BOOL {
    let tid = windulator_sys::thread::current().id();
    let mut g = tls_map().lock().unwrap();
    let slots = g.entry(tid).or_insert_with(Vec::new);
    let i = index as usize;
    if slots.len() <= i { slots.resize(i + 1, 0); }
    slots[i] = val as u64;
    1
}
#[no_mangle]
pub extern "win64" fn crt_tls_free(_index: DWORD) -> BOOL { 1 }

// ---- __C_specific_handler (C __try/__except/__finally) -----------------------

#[repr(C)]
struct ScopeRecord { begin: u32, end: u32, handler: u32, jump_target: u32 }

#[inline(never)]
unsafe fn call_handler_on_frame(frame: u64, handler: u64, a0: u64, a1: u64) -> i32 {
    // Switch rsp to the establisher frame so the __finally funclet runs with
    // the parent function's stack.  SysV args: rdi=frame, rsi=handler, rdx=a0,
    // rcx=a1; Win64 call: rcx=a0, rdx=a1.
    let rc: i32;
    core::arch::asm!(
        "pushq %rbx",
        "pushq %r12",
        "pushq %r13",
        "pushq %r14",
        "movq %rsp, %rbx",
        "movq %rsi, %r8",
        "movq %rdx, %r9",
        "movq %rcx, %r10",
        "movq %rdi, %rsp",
        "andq $-16, %rsp",
        "subq $0x20, %rsp",
        "movq %r9, %rcx",
        "movq %r10, %rdx",
        "callq *%r8",
        "movq %rbx, %rsp",
        "popq %r14",
        "popq %r13",
        "popq %r12",
        "popq %rbx",
        in("rdi") frame,
        in("rsi") handler,
        in("rdx") a0,
        in("rcx") a1,
        out("rax") rc,
        out("r8") _, out("r9") _, out("r10") _, out("r11") _,
        options(att_syntax),
    );
    rc
}

/// `__C_specific_handler`: the standard Win64 scope-table handler used by C
/// `__try/__except/__finally`.  `HandlerData` points at a winnt.h `SCOPE_TABLE`:
/// `{ Count: u32; ScopeRecord[Count] }` with `{ BeginAddress, EndAddress,
/// HandlerAddress, JumpTarget }` as RVAs.
pub unsafe extern "win64" fn crt_c_specific_handler(
    exception_record: *mut ExceptionRecord,
    establisher_frame: u64,
    context_record: *mut Context,
    dispatcher_context: *mut u64,
) -> i32 {
    if exception_record.is_null() || context_record.is_null() || dispatcher_context.is_null() { return 1; }
    let er = &mut *exception_record;
    let ctx = &mut *context_record;
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    let dc = dispatcher_context as *const u64;
    let control_pc = *dc.add(0);
    let image_base = *dc.add(1);
    let target_ip = *dc.add(4);
    let history_table = *dc.add(8);
    let mut scope_index = *dc.add(9) as u32;
    let handler_data = *dc.add(7) as *const u32;
    if handler_data.is_null() { return 1; }
    let count = *handler_data;
    let recs = handler_data.add(1) as *const ScopeRecord;
    let pc_rel = control_pc.wrapping_sub(image_base) as u32;
    if debug { eprintln!("[cseh] pc={control_pc:#x} pc_rel={pc_rel:#x} count={count} flags={:#x} scope={scope_index}", er.flags); }

    if er.flags & (2 | 4) != 0 {
        // Unwind phase: run __finally handlers (records with JumpTarget == 0).
        for i in scope_index..count {
            let r = &*recs.add(i as usize);
            if pc_rel < r.begin || pc_rel >= r.end { continue; }
            if r.jump_target != 0 { continue; }
            if er.flags & 0x20 != 0
                && target_ip >= image_base + r.begin as u64
                && target_ip < image_base + r.end as u64 {
                continue;
            }
            scope_index = i + 1;
            let handler = image_base + r.handler as u64;
            if debug { eprintln!("[cseh] finally {handler:#x} frame={establisher_frame:#x}"); }
            #[repr(C)]
            struct ExceptionPointers { er: *mut ExceptionRecord, ctx: *mut Context }
            let mut ep = ExceptionPointers { er: exception_record, ctx: context_record };
            call_handler_on_frame(establisher_frame, handler, &mut ep as *mut ExceptionPointers as u64, establisher_frame);
        }
        return 1;
    }

    // Search phase: run filters; when one selects a handler, start the unwind
    // to its JumpTarget.
    for i in scope_index..count {
        let r = &*recs.add(i as usize);
        if pc_rel < r.begin || pc_rel >= r.end { continue; }
        if r.jump_target == 0 { continue; }
        let target = image_base + r.jump_target as u64;
        let mut execute = false;
        if r.handler == 1 {
            execute = true; // EXCEPTION_EXECUTE_HANDLER
        } else if r.handler > 1 {
            let handler = image_base + r.handler as u64;
            #[repr(C)]
            struct ExceptionPointers { er: *mut ExceptionRecord, ctx: *mut Context }
            let mut ep = ExceptionPointers { er: exception_record, ctx: context_record };
            let f: extern "win64" fn(*mut ExceptionPointers, u64) -> i32 = core::mem::transmute(handler);
            let rc = f(&mut ep, establisher_frame);
            if debug { eprintln!("[cseh] filter {handler:#x} -> {rc}"); }
            match rc {
                1 => execute = true,
                -1 => return 0, // EXCEPTION_CONTINUE_EXECUTION
                _ => continue,
            }
        }
        if execute {
            if debug { eprintln!("[cseh] unwind to {target:#x} frame={establisher_frame:#x}"); }
            crt_rtl_unwind_ex(establisher_frame as *mut c_void, target as *mut c_void,
                exception_record as *mut c_void, er.code as u64, context_record, history_table as *mut c_void);
        }
    }
    1
}

// ---- MSVC C++ exception personality (__CxxFrameHandler3/4) -----------------
//
// On x64 MSVC uses an RVA-based FuncInfo:
//   { magic, unwind_count, unwind_table, try_count, try_map,
//     ipmap_count, ipmap, unwind_help, [expect_list, flags] }
// with TryBlockMapEntry { start_level, end_level, catch_level, catch_count,
// catch_map_rva } (20 bytes), CatchBlock { flags, type_desc_rva, offset,
// handler_rva, frame_offset } (20 bytes), UnwindMapEntry { prev, handler_rva },
// IPMapEntry { ip, state }.  ThrowInfo { flags, destructor, custom_handler,
// type_info_table } is the CXX_EXCEPTION params[2]; its fields are RVAs
// relative to params[3] (the throwing module's image base).

const CXX_EXCEPTION_CODE: u32 = 0xE06D_7363;
const STATUS_UNWIND_CONSOLIDATE: u32 = 0x8000_0029;

#[derive(Clone, Copy)]
struct FuncInfo {
    magic: u32, unwind_count: u32, unwind_table: u64, try_count: u32, try_map: u64,
    ipmap_count: u32, ipmap: u64, unwind_help: i32, flags: u32,
}

unsafe fn read_func_info(p: *const u8) -> FuncInfo {
    let g = |off: usize| *(p.add(off) as *const u32);
    FuncInfo {
        magic: g(0), unwind_count: g(4), unwind_table: g(8) as u64, try_count: g(12),
        try_map: g(16) as u64, ipmap_count: g(20), ipmap: g(24) as u64,
        unwind_help: g(28) as i32,
        flags: if g(0) >= 0x1993_0520 { g(32) } else { 0 },
    }
}
unsafe fn u32_at(base: u64, rva: u64) -> u32 { *((base + rva) as *const u32) }
unsafe fn i32_at(base: u64, rva: u64) -> i32 { *((base + rva) as *const i32) }
unsafe fn u64_at(base: u64, rva: u64) -> u64 { *((base + rva) as *const u64) }

/// TypeDescriptor name (the mangled name lives inline at +16 after vftable and
/// spare pointer).
unsafe fn type_desc_name(td: u64) -> Option<String> {
    if td == 0 { return None; }
    let p = (td + 16) as *const u8;
    let mut n = 0usize;
    while n < 512 && *p.add(n) != 0 { n += 1; }
    if n == 0 { return None; }
    Some(String::from_utf8_lossy(core::slice::from_raw_parts(p, n)).into_owned())
}

unsafe fn ip_to_state(fi: &FuncInfo, base: u64, ip: u64) -> i32 {
    let mut i = 0u32;
    while i < fi.ipmap_count {
        let ent = fi.ipmap + i as u64 * 8;
        let eip = u32_at(base, ent) as u64;
        if base + eip > ip { break; }
        i += 1;
    }
    if i == 0 { -1 } else { i32_at(base, fi.ipmap + (i as u64 - 1) * 8 + 4) }
}

/// Compute the this-pointer adjustment for a base-class subobject.
unsafe fn get_this_pointer(off_this: i32, off_vbase_descr: i32, off_vbase_offset: i32, obj: u64) -> u64 {
    if obj == 0 { return 0; }
    let mut o = obj;
    if off_vbase_descr >= 0 {
        let p = (o as i64 + off_vbase_descr as i64) as *const u64;
        let vbt = *p;
        if vbt != 0 {
            let delta = *((vbt as i64 + off_vbase_offset as i64) as *const i32);
            o = (o as i64 + delta as i64) as u64;
        }
    }
    (o as i64 + off_this as i64) as u64
}

struct MatchedType { flags: u32, size: u32, copy_ctor: u64,
                     this_offset: i32, vbase_descr: i32, vbase_offset: i32 }

/// Find a cxx_type_info in the ThrowInfo's type table that matches the catch
/// type descriptor (catch_td == 0 means catch(...)).
unsafe fn u32p(p: u64) -> u32 { *(p as *const u32) }
unsafe fn i32p(p: u64) -> i32 { *(p as *const i32) }
unsafe fn u64p(p: u64) -> u64 { *(p as *const u64) }

unsafe fn find_caught_type(exc_type: u64, exc_base: u64, catch_td: u64, catch_flags: u32) -> Option<MatchedType> {
    // `exc_type` is an absolute ThrowInfo pointer; the fields *inside* it are
    // RVAs relative to `exc_base` (the throwing module's image base).  The
    // CatchableType and TypeDescriptor structures it points to are absolute.
    if exc_type == 0 || exc_base == 0 { return None; }
    let tflags = u32p(exc_type);
    let table_rva = u32p(exc_type + 12) as u64;
    if table_rva == 0 { return None; }
    let table = exc_base + table_rva;
    let count = u32p(table);
    if std::env::var_os("WINDULATOR_SEH_DEBUG").is_some() {
        eprintln!("[cxx] caught_type exc_type={exc_type:#x} base={exc_base:#x} tflags={tflags:#x} table={table:#x} count={count} catch_td={catch_td:#x}");
    }
    for i in 0..count.min(16) {
        let info_rva = u32p(table + 4 + i as u64 * 4) as u64;
        if info_rva == 0 { continue; }
        let info = exc_base + info_rva;
        let td_rva = u32p(info + 4) as u64;
        let td = if td_rva != 0 { exc_base + td_rva } else { 0 };
        if std::env::var_os("WINDULATOR_SEH_DEBUG").is_some() {
            eprintln!("[cxx]   [{}] info={info:#x} td_rva={td_rva:#x} td={td:#x} name={:?}", i, type_desc_name(td));
        }
        if catch_td != 0 {
            if catch_td != td {
                let a = type_desc_name(catch_td);
                let b = type_desc_name(td);
                if a.is_none() || b.is_none() || a != b { continue; }
            }
        }
        // cv-qualifier compatibility for reference catches
        if (tflags & 1) != 0 && (catch_flags & 1) == 0 { continue; }
        if (tflags & 2) != 0 && (catch_flags & 2) == 0 { continue; }
        return Some(MatchedType {
            flags: u32p(info),
            size: u32p(info + 20),
            copy_ctor: u32p(info + 24) as u64,
            this_offset: i32p(info + 8),
            vbase_descr: i32p(info + 12),
            vbase_offset: i32p(info + 16),
        });
    }
    None
}

/// Copy the thrown exception object into the catch block's variable slot.
unsafe fn copy_exception(object: u64, dest: u64, catch_flags: u32, mt: &MatchedType, base: u64) {
    if (catch_flags & 8) != 0 { // TYPE_FLAG_REFERENCE
        let p = get_this_pointer(mt.this_offset, mt.vbase_descr, mt.vbase_offset, object);
        *(dest as *mut u64) = p;
    } else if (mt.flags & 1) != 0 { // CLASS_IS_SIMPLE_TYPE
        let n = mt.size;
        core::ptr::copy_nonoverlapping(object as *const u8, dest as *mut u8, n as usize);
        if n == 8 {
            let v = *(dest as *const u64);
            *(dest as *mut u64) = get_this_pointer(mt.this_offset, mt.vbase_descr, mt.vbase_offset, v);
        }
    } else if mt.copy_ctor != 0 {
        let src = get_this_pointer(mt.this_offset, mt.vbase_descr, mt.vbase_offset, object);
        let f: extern "win64" fn(u64, u64, u64) = core::mem::transmute((base + mt.copy_ctor) as usize);
        f(dest, src, if (mt.flags & 4) != 0 { 1 } else { 0 });
    } else {
        core::ptr::copy_nonoverlapping(object as *const u8, dest as *mut u8, mt.size as usize);
    }
}

/// Invoke an unwind/catch funclet with RDX = establisher frame (MSVC x64
/// funclet convention: RCX unused, R8 = 0x100).
unsafe fn call_funclet(handler: u64, frame: u64) -> u64 {
    let f: extern "win64" fn(u64, u64, u64) -> u64 = core::mem::transmute(handler as usize);
    f(0, frame, 0x100)
}

unsafe fn cxx_local_unwind(frame: u64, base: u64, control_pc: u64, fi: &FuncInfo, last_level: i32) {
    let uh = (frame as i64 + fi.unwind_help as i64) as *mut i32;
    let mut trylevel = *uh;
    if trylevel == -2 { trylevel = ip_to_state(fi, base, control_pc); }
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    if debug { eprintln!("[cxx] local unwind frame={frame:#x} trylevel={trylevel} last={last_level}"); }
    while trylevel > last_level {
        if trylevel < 0 || trylevel as u32 >= fi.unwind_count {
            eprintln!("[cxx] invalid trylevel {trylevel} (count {})", fi.unwind_count);
            windulator_sys::process::abort();
        }
        let ent = fi.unwind_table + trylevel as u64 * 8;
        let handler = u32_at(base, ent + 4) as u64;
        if handler != 0 {
            if debug { eprintln!("[cxx] unwind handler {:#x}", base + handler); }
            call_funclet(base + handler, frame);
        }
        trylevel = i32_at(base, ent);
    }
    *uh = trylevel;
}

/// Find the catch funclet matching the current exception (search phase).
/// Returns (handler address, tryblock start_level).
unsafe fn find_catch_block(rec: &ExceptionRecord, frame: u64, base: u64, control_pc: u64,
                           fi: &FuncInfo) -> Option<(u64, i32)> {
    let skip_handler = RETHROW_FROM.with(|r| *r.borrow());
    let exc_base = if rec.num_params == 4 { rec.info[3] } else { base };
    let exc_type = rec.info[2];
    let object = rec.info[1];
    let trylevel = ip_to_state(fi, base, control_pc);
    // nested exception inside a catch handler: use the enclosing try block
    let mut in_catch_idx: Option<usize> = None;
    for i in (0..fi.try_count as usize).rev() {
        let tb = fi.try_map + i as u64 * 20;
        let end_level = i32_at(base, tb + 4);
        let catch_level = i32_at(base, tb + 8);
        if trylevel > end_level && trylevel <= catch_level { in_catch_idx = Some(i); break; }
    }
    let uh = (frame as i64 + fi.unwind_help as i64) as *mut i32;
    let mut level = trylevel;
    if level > *uh.add(1) { *uh = level; *uh.add(1) = level; }
    else { level = *uh.add(1); }
    for i in 0..fi.try_count as usize {
        let tb = fi.try_map + i as u64 * 20;
        let start_level = i32_at(base, tb);
        let end_level = i32_at(base, tb + 4);
        let catch_count = u32_at(base, tb + 12);
        let catch_map = u32_at(base, tb + 16) as u64;
        if level < start_level || level > end_level { continue; }
        if let Some(ic) = in_catch_idx {
            let itb = fi.try_map + ic as u64 * 20;
            if start_level <= i32_at(base, itb + 4) { continue; }
            if end_level > i32_at(base, itb + 8) { continue; }
        }
        for j in 0..catch_count.min(64) {
            let cb = catch_map + j as u64 * 20;
            let cflags = u32_at(base, cb);
            let td_rva = u32_at(base, cb + 4) as u64;
            let offset = u32_at(base, cb + 8) as u64;
            let handler_rva = u32_at(base, cb + 12) as u64;
            if skip_handler != 0 && base + handler_rva == skip_handler { continue; }
            let catch_td = if td_rva != 0 { base + td_rva } else { 0 };
            let Some(mt) = find_caught_type(exc_type, exc_base, catch_td, cflags) else { continue; };
            if catch_td != 0 && offset != 0 {
                copy_exception(object, frame + offset, cflags, &mt, exc_base);
            }
            return Some((base + handler_rva, start_level));
        }
    }
    None
}

// STATUS_UNWIND_CONSOLIDATE callback trampoline (Windows calls this from
// RtlRestoreContext, on the target frame's stack and with the target frame's
// nonvolatile registers).
static mut CONSOL_SLOTS: [[u64; 2]; 16] = [[0, 0]; 16];
static mut CONSOL_DEPTH: u64 = 0;

#[no_mangle]
#[unsafe(naked)]
unsafe extern "win64" fn winulator_call_consolidate(ctx: *const Context, cb: u64, rec: *mut ExceptionRecord) -> u64 {
    // Mirrors Wine's call_consolidate_callback: the callback runs on the
    // current (unwinder) stack with the target frame's nonvolatile registers
    // restored from the context; the target frame pointer is passed in RDX.
    core::arch::naked_asm!(
        "push rbx",
        "push rbp",
        "push rsi",
        "push rdi",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov r9, rsp",
        "mov [rip + {saved_ctx}], rcx",
        "mov [rip + {saved_cb}], rdx",
        "mov rax, [rip + {depth}]",
        "mov r10, rax",
        "inc rax",
        "mov [rip + {depth}], rax",
        "shl r10, 4",
        "lea r11, [rip + {slots}]",
        "mov [r11 + r10], r9",
        "mov [r11 + r10 + 8], rcx",
        "lea rax, [rip + 2f]",
        "mov [rip + {ret}], rax",
        // Align stack and allocate shadow space for the Win64 call.
        "sub rsp, 0x28",
        "mov rbx, [rcx + 0x90]",
        "mov rbp, [rcx + 0xa0]",
        "mov rsi, [rcx + 0xa8]",
        "mov rdi, [rcx + 0xb0]",
        "mov r12, [rcx + 0xd8]",
        "mov r13, [rcx + 0xe0]",
        "mov r14, [rcx + 0xe8]",
        "mov r15, [rcx + 0xf0]",
        "mov rdx, [r8 + 0x40]",       // rec->info[1] = catcher frame
        "mov rcx, r8",                // rec
        "call qword ptr [rip + {saved_cb}]",
        "2:",
        "mov r10, [rip + {depth}]",
        "dec r10",
        "mov [rip + {depth}], r10",
        "shl r10, 4",
        "lea r11, [rip + {slots}]",
        "mov r9, [r11 + r10]",
        "mov rsp, r9",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rdi",
        "pop rsi",
        "pop rbp",
        "pop rbx",
        "mov rcx, [rip + {saved_ctx}]",
        "ret",
        depth = sym CONSOL_DEPTH,
        slots = sym CONSOL_SLOTS,
        saved_ctx = sym CONSOL_SAVED_CTX,
        ret = sym CONSOL_RET_ADDR,
        saved_cb = sym CONSOL_SAVED_CB,
    );
}
static mut CONSOL_SAVED_CTX: *mut Context = core::ptr::null_mut();
static mut CONSOL_SAVED_CB: u64 = 0;
static mut CONSOL_RET_ADDR: u64 = 0;
static mut CONSOL_TARGET_CTX: Option<Context> = None;
// Set while running a catch continuation after a consolidate unwind; if the
// catch funclet rethrows, unwinding hits our synthetic frame (no module) and
// must resume searching from the target frame context.
static mut CONSOL_ACTIVE: bool = false;

/// Advance a context one frame outward using its PE unwind info.
fn unwind_one_frame(c: &Context) -> Context {
    let mut next = *c;
    if let Some((base, _)) = find_function_entry(c.rip) {
        let fe_ptr = find_function_entry_ptr(c.rip).map(|x| x.1 as *mut RuntimeFunction).unwrap_or(core::ptr::null_mut());
        let mut hd: *mut c_void = core::ptr::null_mut();
        let _ = unsafe { crt_rtl_virtual_unwind(0, base, c.rip, fe_ptr, &mut next as *mut Context, &mut hd as *mut *mut c_void, core::ptr::null_mut(), core::ptr::null_mut()) };
    } else {
        let ret = unsafe { *(c.rsp as *const u64) };
        next.rsp += 8;
        next.rip = ret;
    }
    next
}

/// When an exception is thrown inside a STATUS_UNWIND_CONSOLIDATE catch
/// callback (e.g. a C++ rethrow), unwinding reaches our synthetic call frame;
/// restore the consolidate target frame's context and continue dispatch.
fn maybe_resume_consolidate(cur: &mut Context, pc: u64) -> bool {
    unsafe {
        if CONSOL_DEPTH > 0 && CONSOL_TARGET_CTX.is_some() {
            // We are unwinding out of a C++ catch funclet called via our
            // consolidate trampoline (which has no PE unwind metadata).  Like
            // Windows' call_consolidate_callback machine frame, continue the
            // search from the target frame's context.
            if let Some(tc) = CONSOL_TARGET_CTX.take() {
                CONSOL_RET_ADDR = 0;
                CONSOL_DEPTH = 0;
                *cur = tc;
                return true;
            }
        }
        if pc != 0 && pc == CONSOL_RET_ADDR {
            if let Some(tc) = CONSOL_TARGET_CTX.take() {
                CONSOL_RET_ADDR = 0;
                *cur = tc;
                return true;
            }
        }
    }
    false
}

/// MSVC's call_catch_block: invoked by RtlUnwindEx after the stack has been
/// unwound to the catcher frame.  Calls the catch funclet (RDX = frame) and
/// returns the continuation address it yields in RAX.
unsafe extern "win64" fn cxx_call_catch_block(rec: *mut ExceptionRecord, _frame_arg: u64) -> u64 {
    let er = &*rec;
    // The catch funclet runs with RDX = ExceptionInformation[1] (the original
    // catcher frame recorded by the personality), not the unwind end frame.
    let frame = er.info[1];
    let descr = er.info[2];
    let handler = er.info[5];
    // Restore the current-exception state for std::current_exception(): the
    // catch body runs inside the funclet and may query it.
    let orig_rec = er.info[6] as *const ExceptionRecord;
    if !orig_rec.is_null() {
        let r = *orig_rec;
        CURRENT_CXX.with(|c| *c.borrow_mut() = Some((r, r.info[1], r.info[2])));
    }
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    if debug { eprintln!("[cxx] calling catch funclet {handler:#x} frame={frame:#x}"); }
    let cont = call_funclet(handler, frame);
    CURRENT_CXX.with(|c| *c.borrow_mut() = None);
    let fi = read_func_info(descr as *const u8);
    let uh = (frame as i64 + fi.unwind_help as i64) as *mut i32;
    *uh = -2; *uh.add(1) = -1;
    if debug { eprintln!("[cxx] catch funclet returned continuation {cont:#x}"); }
    cont
}

/// __CxxFrameHandler3 / __CxxFrameHandler for x64 MSVC binaries.  HandlerData
/// points to a 4-byte RVA of the function's FuncInfo.
pub unsafe extern "win64" fn crt_cxx_frame_handler3(
    exception_record: *mut ExceptionRecord,
    establisher_frame: u64,
    context_record: *mut Context,
    dispatcher_context: *mut u64,
) -> i32 {
    if exception_record.is_null() || dispatcher_context.is_null() { return 1; }
    let rec = &mut *exception_record;
    let dc = dispatcher_context as *const u64;
    let control_pc = *dc.add(0);
    let image_base = *dc.add(1);
    let history_table = *dc.add(8);
    let handler_data = *dc.add(7) as *const u8;
    if handler_data.is_null() { return 1; }
    // __CxxFrameHandler3 (VC8+) stores a 4-byte RVA to FuncInfo in the handler
    // data; the old __CxxFrameHandler (VC6, used by msvcrt.dll) stores the
    // FuncInfo itself as the handler data.  Detect by the magic word.
    let first = *(handler_data as *const u32);
    let fi_ptr = if first >= 0x1993_0520 && first <= 0x1993_0522 {
        handler_data
    } else {
        (image_base + first as u64) as *const u8
    };
    let fi = read_func_info(fi_ptr);
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    if debug { eprintln!("[cxx] handler entry pc_rva={:#x} magic={:#x} try_count={} flags={:#x} code={:#x} np={} info1={:#x} info2={:#x}", control_pc.wrapping_sub(image_base), fi.magic, fi.try_count, rec.flags, rec.code, rec.num_params, rec.info[1], rec.info[2]); }
    if fi.magic < 0x1993_0520 || fi.magic > 0x1993_0522 {
        if debug { eprintln!("[cxx] unknown FuncInfo magic {:#x}", fi.magic); }
        return 1;
    }
    let trylevel = ip_to_state(&fi, image_base, control_pc);
    let mut orig_frame = establisher_frame;
    let mut unwindlevel: i32 = -1;
    let _ = fi.flags;

    // Nested exception thrown inside a catch handler: recover the original
    // frame from the catch block's saved frame slot.
    for i in (0..fi.try_count as usize).rev() {
        let tb = fi.try_map + i as u64 * 20;
        let end_level = i32_at(image_base, tb + 4);
        let catch_level = i32_at(image_base, tb + 8);
        let catch_count = u32_at(image_base, tb + 12);
        let catch_map = u32_at(image_base, tb + 16) as u64;
        if trylevel > end_level && trylevel <= catch_level {
            let throw_func = find_function_entry(control_pc).map(|(b, e)| b + e.begin as u64).unwrap_or(0);
            for j in 0..catch_count.min(32) {
                let cb = catch_map + j as u64 * 20;
                let handler = image_base + u32_at(image_base, cb + 12) as u64;
                if handler == throw_func {
                    unwindlevel = end_level;
                    let frame_off = u32_at(image_base, cb + 16) as u64;
                    orig_frame = u64_at(establisher_frame, frame_off);
                    break;
                }
            }
        }
    }

    if (rec.flags & (2 | 4)) != 0 {
        // Unwind phase: run local unwinds (destructors) for handlers that are
        // leaving scope.
        let target = if (rec.flags & 0x20) != 0 && rec.code == STATUS_UNWIND_CONSOLIDATE {
            rec.info[3] as i32
        } else if (rec.flags & 0x20) != 0 {
            trylevel
        } else {
            unwindlevel
        };
        cxx_local_unwind(orig_frame, image_base, control_pc, &fi, target);
        return 1;
    }
    if fi.try_count == 0 { return 1; }

    // Rethrow: 'throw;' raises with null object and throw info.
    if rec.code == CXX_EXCEPTION_CODE && rec.info[1] == 0 && rec.info[2] == 0 {
        if debug { eprintln!("[cxx] rethrow detected at frame={establisher_frame:#x} pc={control_pc:#x}"); }
        // Remember the catch function that handled the original throw; on a
        // rethrow the same catch must be skipped.
        RETHROW_REC.with(|r| {
            if let Some(prev) = *r.borrow() {
                if debug { eprintln!("[cxx] rethrow restored type={:#x}", prev.info[2]); }
                *rec = prev;
            }
        });
        RETHROW_FROM.with(|r| {
            *r.borrow_mut() = RETHROW_CATCH.with(|c| *c.borrow());
        });
    }
    if rec.code != CXX_EXCEPTION_CODE { return 1; }
    if debug {
        eprintln!("[cxx] search pc_rva={:#x} frame={establisher_frame:#x} trylevel={} try_count={}", control_pc.wrapping_sub(image_base), trylevel, fi.try_count);
    }
    if let Some((handler, start_level)) = find_catch_block(rec, orig_frame, image_base, control_pc, &fi) {
        if debug { eprintln!("[cxx] matched catch handler={handler:#x} start_level={start_level} pc={control_pc:#x}"); }
        RETHROW_CATCH.with(|c| *c.borrow_mut() = handler);
        RETHROW_FROM.with(|r| *r.borrow_mut() = 0);
        CURRENT_CXX.with(|c| *c.borrow_mut() = Some((*rec, rec.info[1], rec.info[2])));
        let mut catch_rec = ExceptionRecord {
            code: STATUS_UNWIND_CONSOLIDATE,
            flags: 1,
            record: core::ptr::null_mut(),
            address: rec.address,
            num_params: 11,
            _pad: 0,
            info: [0; 15],
        };
        catch_rec.info[0] = cxx_call_catch_block as usize as u64;
        catch_rec.info[1] = orig_frame;
        catch_rec.info[2] = fi_ptr as u64;
        catch_rec.info[3] = start_level as u64;
        catch_rec.info[4] = 0;
        catch_rec.info[5] = handler;
        catch_rec.info[6] = exception_record as u64;
        catch_rec.info[7] = context_record as u64;
        catch_rec.info[10] = u64::MAX;
        RETHROW_REC.with(|r| *r.borrow_mut() = Some(*rec));
        crt_rtl_unwind_ex(establisher_frame as *mut c_void, control_pc as *mut c_void,
            &mut catch_rec as *mut ExceptionRecord as *mut c_void, 0,
            context_record, history_table as *mut c_void);
    }
    1
}

// ---- P1: MSVC C++ exception personality version 4 (__CxxFrameHandler4) -----
//
// VS2017+ compilers emit compact FH4 descriptors instead of the RVA-based
// FuncInfo used by __CxxFrameHandler3.  The descriptor starts with a header
// byte (bit flags) followed by variable-length (7-bit-ish) integers and RVAs.
// Layout (x64, see MSVC's unwind.h / Wine's handler4.c):
//   header byte: 0x01 IS_CATCH, 0x02 IS_SEPARATED, 0x04 BBT, 0x08 UNWIND_MAP,
//                0x10 TRYBLOCK_MAP, 0x20 EHS, 0x40 NO_EXCEPT
//   optional bbt_flags (uint)
//   optional unwind_map (rva)  -> data starts with encoded count, then entries
//   optional tryblock_map (rva)-> data starts with encoded count, then entries
//   ip_map (rva)               -> [separated: count, (func_rva, ipmap_rva)*]
//                                 then encoded count + (ip_delta, state)*
//   optional frame offset (uint, IS_CATCH only)
//
// The trylevel lives in an FLS slot on Windows; we keep it in a thread-local.

thread_local! {
    static FH4_TRYLEVEL: std::cell::Cell<i32> = const { std::cell::Cell::new(-2) };
}

const FH4_IS_CATCH: u8 = 0x01;
const FH4_IS_SEPARATED: u8 = 0x02;
const FH4_BBT: u8 = 0x04;
const FH4_UNWIND_MAP: u8 = 0x08;
const FH4_TRYBLOCK_MAP: u8 = 0x10;
const FH4_EHS: u8 = 0x20;
const FH4_NO_EXCEPT: u8 = 0x40;

#[derive(Clone, Copy, Default)]
struct Fh4Descr {
    header: u8,
    unwind_map: u64,   // absolute pointer to first entry (after encoded count)
    unwind_count: u32,
    try_map: u64,      // absolute pointer to first entry
    try_count: u32,
    ip_map: u64,       // absolute pointer to first (ip_delta, state) pair
    ip_count: u32,
    frame: i32,
}

#[derive(Clone, Copy, Default)]
struct Fh4Unwind { typ: u32, prev: u64, handler: u32, object: u32 }

#[derive(Clone, Copy, Default)]
struct Fh4Catch { flags: u32, ty_info: u32, offset: u32, handler: u32, ret_addr: [u32; 2] }

unsafe fn fh4_decode_uint(p: &mut *const u8) -> u32 {
    let b = *p;
    let b0 = *b;
    let (v, n) = if b0 & 1 == 0 {
        ((b0 >> 1) as u32, 1)
    } else if b0 & 3 == 1 {
        (((b0 >> 2) as u32) + ((*b.add(1) as u32) << 6), 2)
    } else if b0 & 7 == 3 {
        (((b0 >> 3) as u32) + ((*b.add(1) as u32) << 5) + ((*b.add(2) as u32) << 13), 3)
    } else if b0 & 15 == 7 {
        (((b0 >> 4) as u32) + ((*b.add(1) as u32) << 4) + ((*b.add(2) as u32) << 12) + ((*b.add(3) as u32) << 20), 4)
    } else {
        (0, 5)
    };
    *p = b.add(n);
    v
}
unsafe fn fh4_read_rva(p: &mut *const u8) -> u32 {
    let v = *(*p as *const u32);
    *p = (*p).add(4);
    v
}

unsafe fn fh4_parse(handler_data: *const u8, base: u64, func_rva: u32) -> Option<Fh4Descr> {
    if handler_data.is_null() { return None; }
    let field = *(handler_data as *const u32) as u64;
    if field == 0 { return None; }
    let mut p = (base + field) as *const u8;
    let header = *p;
    if header & !0x7f != 0 { return None; }
    p = p.add(1);
    let mut d = Fh4Descr { header, frame: 0, ..Default::default() };
    if header & FH4_BBT != 0 { let _ = fh4_decode_uint(&mut p); }
    if header & FH4_UNWIND_MAP != 0 {
        let um = fh4_read_rva(&mut p) as u64;
        let mut q = (base + um) as *const u8;
        d.unwind_count = fh4_decode_uint(&mut q);
        d.unwind_map = q as u64;
    }
    if header & FH4_TRYBLOCK_MAP != 0 {
        let tm = fh4_read_rva(&mut p) as u64;
        let mut q = (base + tm) as *const u8;
        d.try_count = fh4_decode_uint(&mut q);
        d.try_map = q as u64;
    }
    let mut ip_rva = fh4_read_rva(&mut p) as u64;
    if header & FH4_IS_SEPARATED != 0 {
        let mut m = (base + ip_rva) as *const u8;
        let num = fh4_decode_uint(&mut m);
        let mut found = 0u32;
        for _ in 0..num {
            let f = fh4_read_rva(&mut m);
            let im = fh4_read_rva(&mut m);
            if f == func_rva { found = im; break; }
        }
        if found == 0 { return None; }
        ip_rva = found as u64;
    }
    let mut q = (base + ip_rva) as *const u8;
    d.ip_count = fh4_decode_uint(&mut q);
    d.ip_map = q as u64;
    if header & FH4_IS_CATCH != 0 { d.frame = fh4_decode_uint(&mut p) as i32; }
    Some(d)
}

unsafe fn fh4_ip_to_state(d: &Fh4Descr, base: u64, func_rva: u32, ip: u64) -> i32 {
    let mut p = d.ip_map as *const u8;
    let mut state_ip = base + func_rva as u64;
    let mut ret = -1i32;
    for _ in 0..d.ip_count {
        let delta = fh4_decode_uint(&mut p) as u64;
        let st = fh4_decode_uint(&mut p) as i32 - 1;
        state_ip += delta;
        if ip < state_ip { break; }
        ret = st;
    }
    ret
}

unsafe fn fh4_read_unwind(p: &mut *const u8) -> Fh4Unwind {
    let entry = *p as u64;
    let t = fh4_decode_uint(p);
    let mut ui = Fh4Unwind { typ: t & 3, prev: entry.wrapping_sub((t >> 2) as u64), handler: 0, object: 0 };
    match ui.typ {
        1 | 2 => { ui.handler = fh4_read_rva(p); ui.object = fh4_decode_uint(p); }
        3 => { ui.handler = fh4_read_rva(p); }
        _ => {}
    }
    ui
}

/// Run destructors for scopes deeper than `last_level` (FH4).
unsafe fn fh4_local_unwind(frame: u64, base: u64, d: &Fh4Descr, func_rva: u32, control_pc: u64,
                           mut trylevel: i32, last_level: i32) {
    if trylevel == -2 { trylevel = fh4_ip_to_state(d, base, func_rva, control_pc); }
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    if debug { eprintln!("[fh4] local unwind frame={frame:#x} trylevel={trylevel} last={last_level} count={}", d.unwind_count); }
    if trylevel <= last_level { return; }
    if trylevel < 0 || trylevel as u32 >= d.unwind_count.max(1) + 1000 { return; }
    let mut p = d.unwind_map as *const u8;
    let mut last = (d.unwind_map as i64 - 1) as u64;
    for i in 0..trylevel {
        let addr = p as u64;
        let _ = fh4_read_unwind(&mut p);
        if i == last_level { last = addr; }
    }
    let mut data = p;
    while (data as u64) > last {
        let ui = fh4_read_unwind(&mut data);
        data = ui.prev as *const u8;
        if ui.handler != 0 {
            let handler = base + ui.handler as u64;
            let mut obj = (frame as i64 + ui.object as i32 as i64) as u64;
            if ui.typ == 2 { obj = *(obj as *const u64); }
            if debug { eprintln!("[fh4] dtor type={} handler={handler:#x} obj={obj:#x}", ui.typ); }
            let f: extern "win64" fn(u64, u64) = core::mem::transmute(handler as usize);
            f(obj, frame);
        }
    }
}

/// Parse one FH4 catch block starting at *p.
unsafe fn fh4_read_catchblock(p: &mut *const u8, func_rva: u32) -> Option<Fh4Catch> {
    let header = **p; *p = (*p).add(1);
    if header & !0x3f != 0 { return None; }
    let mut ci = Fh4Catch::default();
    if header & 0x01 != 0 { ci.flags = fh4_decode_uint(p); }
    if header & 0x02 != 0 { ci.ty_info = fh4_read_rva(p); }
    if header & 0x04 != 0 { ci.offset = fh4_decode_uint(p); }
    ci.handler = fh4_read_rva(p);
    let rat = header & 0x30;
    if header & 0x08 != 0 { // SEPARATED: ret addrs are RVAs
        if rat == 0x10 || rat == 0x20 { ci.ret_addr[0] = fh4_read_rva(p); }
        if rat == 0x20 { ci.ret_addr[1] = fh4_read_rva(p); }
    } else {
        if rat == 0x10 || rat == 0x20 { ci.ret_addr[0] = fh4_decode_uint(p) + func_rva; }
        if rat == 0x20 { ci.ret_addr[1] = fh4_decode_uint(p) + func_rva; }
    }
    Some(ci)
}

/// STATUS_UNWIND_CONSOLIDATE callback for FH4 catch blocks.
unsafe extern "win64" fn cxx_call_catch_block4(rec: *mut ExceptionRecord, _frame_arg: u64) -> u64 {
    let er = &*rec;
    let frame = er.info[1];
    let handler = er.info[5];
    let orig_rec = er.info[6] as *const ExceptionRecord;
    if !orig_rec.is_null() {
        let r = *orig_rec;
        CURRENT_CXX.with(|c| *c.borrow_mut() = Some((r, r.info[1], r.info[2])));
    }
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    if debug { eprintln!("[fh4] calling catch funclet {handler:#x} frame={frame:#x}"); }
    let cont = call_funclet(handler, frame);
    CURRENT_CXX.with(|c| *c.borrow_mut() = None);
    FH4_TRYLEVEL.with(|t| t.set(-2));
    if er.info[9] != 0 {
        if cont > 1 { windulator_sys::process::abort(); }
        return er.info[8 + cont as usize];
    }
    if er.info[8] != 0 { return er.info[8]; }
    cont
}

unsafe fn fh4_find_catch_block(rec: &ExceptionRecord, context: *mut Context, frame: u64, base: u64,
                               control_pc: u64, history_table: u64, func_rva: u32, d: &Fh4Descr,
                               exc_type: u64, exc_base: u64, orig_frame: u64, mut trylevel: i32) {
    if trylevel == -2 { trylevel = fh4_ip_to_state(d, base, func_rva, control_pc); }
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    let skip_handler = RETHROW_FROM.with(|r| *r.borrow());
    let object = rec.info[1];
    let mut tryp = d.try_map as *const u8;
    for _ in 0..d.try_count {
        let start_level = fh4_decode_uint(&mut tryp) as i32;
        let end_level = fh4_decode_uint(&mut tryp) as i32;
        let catch_level = fh4_decode_uint(&mut tryp) as i32;
        let cb_rva = fh4_read_rva(&mut tryp);
        if trylevel < start_level || trylevel > end_level { continue; }
        if cb_rva == 0 { continue; }
        let mut cbp = (base + cb_rva as u64) as *const u8;
        let count = fh4_decode_uint(&mut cbp);
        for _ in 0..count.min(64) {
            let Some(ci) = fh4_read_catchblock(&mut cbp, func_rva) else { break; };
            if skip_handler != 0 && base + ci.handler as u64 == skip_handler { continue; }
            if exc_type != 0 {
                let catch_td = if ci.ty_info != 0 { base + ci.ty_info as u64 } else { 0 };
                let Some(mt) = find_caught_type(exc_type, exc_base, catch_td, ci.flags) else { continue; };
                if debug { eprintln!("[fh4] matched type catch_td={catch_td:#x} handler={:#x} offset={} trylevel={trylevel}", base + ci.handler as u64, ci.offset); }
                if catch_td != 0 && ci.offset != 0 {
                    copy_exception(object, orig_frame + ci.offset as u64, ci.flags, &mt, exc_base);
                }
            } else {
                if ci.ty_info != 0 { continue; }
                if debug { eprintln!("[fh4] matched catch(...)"); }
            }
            RETHROW_CATCH.with(|c| *c.borrow_mut() = base + ci.handler as u64);
            RETHROW_FROM.with(|r| *r.borrow_mut() = 0);
            RETHROW_REC.with(|r| *r.borrow_mut() = Some(*rec));
            CURRENT_CXX.with(|c| *c.borrow_mut() = Some((*rec, rec.info[1], rec.info[2])));
            let mut catch_rec = ExceptionRecord {
                code: STATUS_UNWIND_CONSOLIDATE,
                flags: 1,
                record: core::ptr::null_mut(),
                address: rec.address,
                num_params: 10,
                _pad: 0,
                info: [0; 15],
            };
            catch_rec.info[0] = cxx_call_catch_block4 as usize as u64;
            catch_rec.info[1] = orig_frame;
            catch_rec.info[2] = catch_level as u64;
            catch_rec.info[3] = start_level as u64;
            catch_rec.info[4] = 0;
            catch_rec.info[5] = base + ci.handler as u64;
            catch_rec.info[6] = rec as *const ExceptionRecord as u64;
            catch_rec.info[7] = context as u64;
            if ci.ret_addr[0] != 0 { catch_rec.info[8] = base + ci.ret_addr[0] as u64; }
            if ci.ret_addr[1] != 0 { catch_rec.info[9] = base + ci.ret_addr[1] as u64; }
            if debug { eprintln!("[fh4] unwind to catch frame={orig_frame:#x} trylevel={trylevel} start={start_level} catchlevel={catch_level}"); }
            crt_rtl_unwind_ex(frame as *mut c_void, control_pc as *mut c_void,
                &mut catch_rec as *mut ExceptionRecord as *mut c_void, 0,
                context, history_table as *mut c_void);
        }
    }
}

/// __CxxFrameHandler4 (VS2017+ compact FuncInfo format).
pub unsafe extern "win64" fn crt_cxx_frame_handler4(
    exception_record: *mut ExceptionRecord,
    establisher_frame: u64,
    context_record: *mut Context,
    dispatcher_context: *mut u64,
) -> i32 {
    if exception_record.is_null() || dispatcher_context.is_null() { return 1; }
    let rec = &mut *exception_record;
    let dc = dispatcher_context as *const u64;
    let control_pc = *dc.add(0);
    let history_table = *dc.add(8);
    let handler_data = *dc.add(7) as *const u8;
    if handler_data.is_null() { return 1; }
    let (base, fe) = match find_function_entry(control_pc) { Some(x) => x, None => return 1 };
    let func_rva = fe.begin;
    let trylevel = FH4_TRYLEVEL.with(|t| { let v = t.get(); t.set(-2); v });
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
    let d = match fh4_parse(handler_data, base, func_rva) {
        Some(d) => d,
        None => { if debug { eprintln!("[fh4] parse failed src={:#x}", control_pc.wrapping_sub(base)); } return 1; }
    };
    if debug { eprintln!("[fh4] entry src={:#x} header={:#x} unwind={} try={} ip={} flags={:#x} code={:#x}", control_pc.wrapping_sub(base), d.header, d.unwind_count, d.try_count, d.ip_count, rec.flags, rec.code); }
    // EHS frames only handle C++ exceptions (and unwind/consolidate phases).
    let is_consolidate = rec.code == STATUS_UNWIND_CONSOLIDATE && rec.num_params == 10
        && rec.info[0] == cxx_call_catch_block4 as usize as u64;
    if (d.header & FH4_EHS) != 0 && rec.code != CXX_EXCEPTION_CODE && !is_consolidate && rec.code != 0xE06D_7363 {
        // Wine: exceptions with a SEH translator are still handled; we only
        // have catch(...) and no translator, so continue searching.
        if (rec.flags & 6) == 0 { return 1; }
    }
    let mut orig_frame = establisher_frame;
    if (d.header & FH4_IS_CATCH) != 0 {
        orig_frame = *((establisher_frame as i64 + d.frame as i64) as *const u64);
    }
    // Unwind phase: run destructors for scopes being left.
    if (rec.flags & 6) != 0 {
        let mut last_level = -1i32;
        if (rec.flags & 0x20) != 0 && is_consolidate {
            last_level = rec.info[3] as i32;
        }
        fh4_local_unwind(orig_frame, base, &d, func_rva, control_pc, trylevel, last_level);
        return 1;
    }
    if d.try_map == 0 { return 1; }
    // Rethrow (`throw;`) raises with null object and throw info.
    if rec.code == CXX_EXCEPTION_CODE && rec.info[1] == 0 && rec.info[2] == 0 {
        if debug { eprintln!("[fh4] rethrow at frame={establisher_frame:#x} pc={control_pc:#x}"); }
        RETHROW_REC.with(|r| { if let Some(prev) = *r.borrow() { *rec = prev; } });
        RETHROW_FROM.with(|r| *r.borrow_mut() = RETHROW_CATCH.with(|c| *c.borrow()));
    }
    let mut exc_type: u64 = 0;
    let mut exc_base: u64 = 0;
    if rec.code == CXX_EXCEPTION_CODE {
        exc_type = rec.info[2];
        exc_base = if rec.num_params == 4 { rec.info[3] } else { 0 };
    } else if rec.code != 0xE06D_7363 {
        // Non-C++ exception: only catch(...) blocks apply (exc_type = 0).
        if (d.header & FH4_EHS) != 0 { return 1; }
    }
    fh4_find_catch_block(rec, context_record, establisher_frame, base, control_pc, history_table,
        func_rva, &d, exc_type, exc_base, orig_frame, trylevel);
    1
}

#[export_name = "crt_cxx_frame_handler4_impl"]
pub extern "win64" fn crt_cxx_frame_handler4_impl_wrapper(a: *mut c_void, b: u64, c: *mut c_void, d: *mut c_void) -> i32 {
    unsafe { crt_cxx_frame_handler4(a as *mut ExceptionRecord, b, c as *mut Context, d as *mut u64) }
}

/// _CxxThrowException(object, throw_info): raises CXX_EXCEPTION with
/// {magic, object, throw_info, image_base}.
#[no_mangle]
#[export_name = "crt_cxx_frame_handler3_impl"]
pub extern "win64" fn crt_cxx_frame_handler3_impl_wrapper(a: *mut c_void, b: u64, c: *mut c_void, d: *mut c_void) -> i32 {
    unsafe { crt_cxx_frame_handler3(a as *mut ExceptionRecord, b, c as *mut Context, d as *mut u64) }
}

// ---- std::exception_ptr (msvcp140 __ExceptionPtr*) -------------------------

/// __ExceptionPtrCreate(this): zero the two-word exception_ptr.
extern "win64" fn exc_ptr_create(this: *mut u64) { if !this.is_null() { unsafe { *this = 0; *this.add(1) = 0; } } }
extern "win64" fn exc_ptr_destroy(this: *mut u64) { if !this.is_null() { unsafe { *this = 0; *this.add(1) = 0; } } }
extern "win64" fn exc_ptr_copy(dst: *mut u64, src: *const u64) { if !dst.is_null() && !src.is_null() { unsafe { *dst = *src; *dst.add(1) = *src.add(1); } } }
extern "win64" fn exc_ptr_assign(dst: *mut u64, src: *const u64) { exc_ptr_copy(dst, src) }
extern "win64" fn exc_ptr_swap(a: *mut u64, b: *mut u64) {
    if a.is_null() || b.is_null() { return; }
    unsafe { let (x, y) = (*a, *a.add(1)); *a = *b; *a.add(1) = *b.add(1); *b = x; *b.add(1) = y; }
}
extern "win64" fn exc_ptr_compare(a: *const u64, b: *const u64) -> bool {
    if a.is_null() || b.is_null() { return false; }
    unsafe { *a == *b && *a.add(1) == *b.add(1) }
}
extern "win64" fn exc_ptr_to_bool(this: *const u64) -> bool {
    if this.is_null() { return false; }
    unsafe { *this != 0 || *this.add(1) != 0 }
}
/// __ExceptionPtrCurrentException(this): capture the exception being handled.
/// We store the ExceptionRecord copy in _Data1 and the thrown object pointer
/// in _Data2 (matching MSVC's two-word exception_ptr layout).
extern "win64" fn exc_ptr_current(this: *mut u64) {
    if this.is_null() { return; }
    unsafe {
        *this = 0; *this.add(1) = 0;
        let cur = CURRENT_CXX.with(|c| *c.borrow());
        if let Some((rec, obj, _ti)) = cur {
            let boxed = libc_malloc(core::mem::size_of::<ExceptionRecord>()) as *mut ExceptionRecord;
            if !boxed.is_null() {
                core::ptr::write(boxed, rec);
                *this = boxed as u64;
                *this.add(1) = obj;
            }
        }
    }
}
extern "win64" fn exc_ptr_copy_exception(dst: *mut u64, except: *mut c_void, ti: *const c_void) {
    // _Copy_exception(_Except, _ThrowInfo): _Except is the thrown object (the
    // object pointer passed to _CxxThrowException), _ThrowInfo describes it.
    // Store ThrowInfo in _Data1 and the object in _Data2.
    if dst.is_null() { return; }
    unsafe { *dst = ti as u64; *dst.add(1) = except as u64; }
}
core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl windulator_exc_ptr_rethrow",
    "windulator_exc_ptr_rethrow:",
    // rcx = exception_ptr*. Capture the guest throw-site context (return
    // address, post-return RSP, callee-saved registers) and forward to Rust.
    "sub rsp, 0xa8",
    "mov rax, [rsp + 0xa8]",
    "mov [rsp + 0x20], rax",
    "lea rax, [rsp + 0xb0]",
    "mov [rsp + 0x28], rax",
    "mov [rsp + 0x30], rbx",
    "mov [rsp + 0x38], rbp",
    "mov [rsp + 0x40], rsi",
    "mov [rsp + 0x48], rdi",
    "mov [rsp + 0x50], r12",
    "mov [rsp + 0x58], r13",
    "mov [rsp + 0x60], r14",
    "mov [rsp + 0x68], r15",
    "lea rdx, [rsp + 0x20]",
    "call windulator_exc_ptr_rethrow_impl",
    "ud2",
);
extern "C" { fn windulator_exc_ptr_rethrow(this: *const u64) -> !; }
#[no_mangle]
pub unsafe extern "win64" fn windulator_exc_ptr_rethrow_impl(this: *const u64, site: *const SavedRegs) -> ! {
    let rec_box = if this.is_null() { 0 } else { *this };
    let obj = if this.is_null() { 0 } else { *this.add(1) };
    if rec_box != 0 {
        // _Data1 holds the ThrowInfo* for a copied exception (from
        // __ExceptionPtrCopyException) or an ExceptionRecord* (from
        // __ExceptionPtrCurrentException).  Distinguish by the magic: the
        // ExceptionRecord has code 0xe06d7363 at offset 0, while ThrowInfo
        // starts with attributes (0).
        let first = *(rec_box as *const u32);
        if first == CXX_EXCEPTION_CODE {
            let rec = &*(rec_box as *const ExceptionRecord);
            crt_throw_from_site(obj as *mut c_void, rec.info[2] as *mut c_void, site);
        } else {
            crt_throw_from_site(obj as *mut c_void, rec_box as *mut c_void, site);
        }
    }
    let orig = RETHROW_REC.with(|r| *r.borrow());
    if let Some(rec) = orig {
        crt_throw_from_site(rec.info[1] as *mut c_void, rec.info[2] as *mut c_void, site);
    }
    crt_throw_from_site(core::ptr::null_mut(), core::ptr::null_mut(), site);
}
extern "win64" fn exc_ptr_rethrow_catch(this: *const u64) -> ! { unsafe { windulator_exc_ptr_rethrow(this) } }
extern "win64" fn exc_ptr_copy_exception_2(dst: *mut u64, except: *mut c_void, ti: *const c_void) { exc_ptr_copy_exception(dst, except, ti) }
extern "win64" fn x_regex_error(_t: i32) -> ! { unsafe { crate::msvcp::fatal("std::regex_error") } }
extern "win64" fn x_throw_future_error(_ec: *const c_void) -> ! { unsafe { crate::msvcp::fatal("std::future_error") } }
extern "win64" fn throw_cpp_error(_code: i32) -> ! { unsafe { crate::msvcp::fatal("std::system_error") } }
extern "win64" fn rethrow_future_exception(_ep: *const u64) -> ! { unsafe { crate::msvcp::fatal("future exception") } }
extern "win64" fn exc_ptr_copy_exception_dummy() {}
extern "win64" fn libc_malloc(n: usize) -> *mut u8 { extern "C" { fn malloc(n: usize) -> *mut u8; } unsafe { malloc(n) } }

// ---- RTTI helpers (vcruntime140 __RTtypeid / __std_type_info_name) --------

/// __std_type_info_name(_Data*, _RootNode*): return the (undecorated, or
/// failing that the decorated) type name.  `info` points at
/// __std_type_info_data inside the type_info object: _UndecoratedName@0,
/// _DecoratedName[]@8.
extern "win64" fn vcrt_std_type_info_name(info: *const u8, _root: *mut u8) -> *const u8 {
    if info.is_null() { return core::ptr::null(); }
    unsafe {
        let undec = *(info as *const *const u8);
        if !undec.is_null() { return undec; }
        info.add(8)
    }
}

/// __RTtypeid(void* obj): TypeDescriptor* for a polymorphic object.  The
/// vftable's slot at -8 is a pointer to the RTTICompleteObjectLocator (x64):
/// {signature, offset, cdOffset, pTypeDescriptor(RVA), pClassHierarchy, pSelf}.
/// pTypeDescriptor is an RVA relative to the module base of the object.
extern "win64" fn vcrt_rt_typeid(obj: *const u8) -> *const u8 {
    if obj.is_null() { return core::ptr::null(); }
    unsafe {
        let vft = *(obj as *const *const u8);
        let dbg = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();
        if dbg { eprintln!("[rtti] typeid obj={obj:p} vft={vft:p} mod={:?}", crate::dllmgr::find_module_by_addr(vft as u64).map(|m| (m.base, m.size))); }
        if vft.is_null() || crate::dllmgr::find_module_by_addr(vft as u64).is_none() { return core::ptr::null(); }
        // x64 RTTI: vftable[-1] is a pointer to the RTTICompleteObjectLocator.
        // Layout: signature@0 (1), offset@4, cdOffset@8, pTypeDescriptor@12
        // (RVA), pClassDescriptor@16, pSelf@20.  In some builds (e.g. the
        // compiler's own vftable for a locally-defined class) the value is
        // directly the TypeDescriptor pointer; accept both.
        let col = *(vft.sub(8) as *const *const u8);
        if col.is_null() { return core::ptr::null(); }
        let col_addr = col as u64;
        let col_mod = crate::dllmgr::find_module_by_addr(col_addr);
        if col_mod.is_none() {
            // Not a module address: treat it as a TypeDescriptor pointer if
            // it looks readable.
            return col;
        }
        let base = col_mod.unwrap().base;
        let sig = *(col as *const u32);
        if sig == 1 {
            let td_rva = *(col.add(12) as *const u32) as u64;
            (base + td_rva) as *const u8
        } else {
            // The slot holds the TypeDescriptor directly.
            col
        }
    }
}

/// __RTDynamicCast(obj, vfDelta, SrcType, TargetType, isReference): single-
/// inheritance dynamic_cast.  The object's vftable[-1] points at the
/// RTTICompleteObjectLocator {signature, offset, cdOffset, pTypeDescriptor(RVA),
/// ...}; compare that TypeDescriptor with TargetType (by pointer or by the
/// mangled name at +16).  Multiple inheritance is not handled.
extern "win64" fn vcrt_rt_dynamic_cast(obj: *mut c_void, _vf_delta: i32, _src_type: *const c_void, dst_type: *const c_void, _is_ref: i32) -> *mut c_void {
    if obj.is_null() || dst_type.is_null() { return core::ptr::null_mut(); }
    unsafe {
        let vft = *(obj as *const *const u8);
        if vft.is_null() || crate::dllmgr::find_module_by_addr(vft as u64).is_none() { return core::ptr::null_mut(); }
        let col = *(vft.sub(8) as *const *const u8);
        if col.is_null() { return core::ptr::null_mut(); }
        let col_addr = col as u64;
        let base = crate::dllmgr::find_module_by_addr(col_addr).map(|m| m.base).unwrap_or(0);
        let td_rva = *(col.add(12) as *const u32) as u64;
        let td = (base + td_rva) as *const u8;
        if td == dst_type as *const u8 { return obj; }
        let n1 = *(td.add(8) as *const *const u8);
        let n1 = if n1.is_null() { td.add(16) } else { n1 };
        let dt = dst_type as *const u8;
        let n2 = *(dt.add(8) as *const *const u8);
        let n2 = if n2.is_null() { dt.add(16) } else { n2 };
        let mut i = 0usize;
        loop {
            let a = *n1.add(i); let b = *n2.add(i);
            if a != b { return core::ptr::null_mut(); }
            if a == 0 { break; }
            i += 1;
            if i > 512 { break; }
        }
        obj
    }
}

pub fn exception_ptr_symbols() -> Vec<(&'static str, usize)> {
    vec![
        ("?__ExceptionPtrCreate@@YAXPEAX@Z", exc_ptr_create as usize),
        ("?__ExceptionPtrDestroy@@YAXPEAX@Z", exc_ptr_destroy as usize),
        ("?__ExceptionPtrCopy@@YAXPEAXPEBX@Z", exc_ptr_copy as usize),
        ("?__ExceptionPtrAssign@@YAXPEAXPEBX@Z", exc_ptr_assign as usize),
        ("?__ExceptionPtrSwap@@YAXPEAX0@Z", exc_ptr_swap as usize),
        ("?__ExceptionPtrCompare@@YA_NPEBX0@Z", exc_ptr_compare as usize),
        ("?__ExceptionPtrToBool@@YA_NPEBX@Z", exc_ptr_to_bool as usize),
        ("?__ExceptionPtrCurrentException@@YAXPEAX@Z", exc_ptr_current as usize),
        ("?__ExceptionPtrCopyException@@YAXPEAXPEBX1@Z", exc_ptr_copy_exception as usize),
        ("?__ExceptionPtrRethrow@@YAXPEBX@Z", windulator_exc_ptr_rethrow as usize),
        ("?_Xregex_error@std@@YAXW4error_type@regex_constants@1@@Z", x_regex_error as usize),
        ("?_Throw_future_error@std@@YAXAEBVerror_code@1@@Z", x_throw_future_error as usize),
        ("?_Throw_Cpp_error@std@@YAXH@Z", throw_cpp_error as usize),
        ("?_Rethrow_future_exception@std@@YAXVexception_ptr@1@@Z", rethrow_future_exception as usize),
    ]
}

pub fn symbol_table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("__RTtypeid", vcrt_rt_typeid as usize),
        ("__RTDynamicCast", vcrt_rt_dynamic_cast as usize),
        ("__std_type_info_name", vcrt_std_type_info_name as usize),
        ("__C_specific_handler", crt_c_specific_handler as usize),
        ("RtlLookupFunctionEntry", crt_rtl_lookup_function_entry as usize),
        ("RtlCaptureContext", crt_rtl_capture_context as usize),
        ("RtlVirtualUnwind", crt_rtl_virtual_unwind as usize),
        ("RtlUnwindEx", crt_rtl_unwind_ex as usize),
        ("RtlUnwind", crt_rtl_unwind as usize),
        ("RtlAddFunctionTable", crt_rtl_add_function_table as usize),
        ("RtlDeleteFunctionTable", crt_rtl_delete_function_table as usize),
        ("RtlAddVectoredExceptionHandler", crt_rtl_add_vectored_exception_handler as usize),
        ("RtlRemoveVectoredExceptionHandler", crt_rtl_remove_vectored_exception_handler as usize),
        ("RaiseException", crt_raise_exception as usize),
        ("RtlRaiseException", crt_rtl_raise_exception as usize),
        ("TlsAlloc", crt_tls_alloc as usize),
        ("TlsGetValue", crt_tls_get_value as usize),
        ("TlsSetValue", crt_tls_set_value as usize),
        ("TlsFree", crt_tls_free as usize),
        ("FlsAlloc", crt_fls_alloc as usize),
        ("FlsGetValue", crt_tls_get_value as usize),
        ("FlsGetValue2", crt_tls_get_value as usize),
        ("FlsSetValue", crt_tls_set_value as usize),
        ("FlsFree", crt_tls_free as usize),
        ("__CxxFrameHandler", crt_cxx_frame_handler3_impl_wrapper as usize),
        ("__CxxFrameHandler3", crt_cxx_frame_handler3_impl_wrapper as usize),
        ("__CxxFrameHandler4", crt_cxx_frame_handler4_impl_wrapper as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
