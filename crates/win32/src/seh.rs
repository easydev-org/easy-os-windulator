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
#[repr(C)]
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
}
unsafe impl Send for UnwindInfo {}

// ---- module / function tables ----------------------------------------------

#[derive(Clone, Copy)]
struct ModuleRange { base: u64, code_size: u64, table: u64, count: u32 }
static MODULES: Mutex<Vec<ModuleRange>> = Mutex::new(Vec::new());

/// Register the main image (or a fitted DLL) and scan its `.pdata` section.
pub fn register_pe_tables(base: u64, size: u64) {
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
        let secs = coff + 20 + optsz;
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
    }
}

fn set_table(base: u64, count: u32, table: *const RuntimeFunction) {
    let mut g = MODULES.lock().unwrap();
    if let Some(m) = g.iter_mut().find(|m| m.base == base) {
        m.table = table as u64; m.count = count;
    } else {
        // Images registered only via pdata (e.g. DLLs): code range is the
        // image; use a generous window bounded by the table's own entries.
        g.push(ModuleRange { base, code_size: 0x4000_0000, table: table as u64, count });
    }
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
    None
}

fn find_function_entry_ptr(pc: u64) -> Option<(u64, *const RuntimeFunction, RuntimeFunction)> {
    let (base, table, count) = match module_table(pc) { Some(x) => x, None => return None };
    let rva = pc.wrapping_sub(base) as u32;
    let (mut lo, mut hi) = (0usize, count as usize);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let e = unsafe { *table.add(mid) };
        if rva < e.begin { hi = mid; }
        else if rva >= e.end { lo = mid + 1; }
        else { return Some((base, unsafe { table.add(mid) }, e)); }
    }
    None
}

fn find_function_entry(pc: u64) -> Option<(u64, RuntimeFunction)> {
    let (base, table, count) = match module_table(pc) { Some(x) => x, None => return None };
    let rva = pc.wrapping_sub(base) as u32;
    let (mut lo, mut hi) = (0usize, count as usize);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let e = unsafe { *table.add(mid) };
        if rva < e.begin { hi = mid; }
        else if rva >= e.end { lo = mid + 1; }
        else { return Some((base, e)); }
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
                0 | 2 | 3 | 6 | 7 | 10 => 0,
                1 => if info == 0 { 1 } else { 2 }, // alloc_large: u16 (scaled) or u32 (bytes)
                4 => 1,                             // save_nonvol: u16 (scaled by 8)
                5 => 2,                             // save_nonvol_far: u32 (bytes)
                8 => 1,                             // save_xmm128: u16 (scaled by 16)
                9 => 2,                             // save_xmm128_far: u32 (bytes)
                _ => 0,
            };
            let mut arg: u32 = 0;
            if slots == 1 {
                arg = *p.add(off + 2) as u32;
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
        let (handler, handler_data) = if flags & 3 != 0 {
            let hrva = *(p.add(off) as *const u32);
            (Some(hrva), p.add(off + 4))
        } else { (None, core::ptr::null()) };
        Some(UnwindInfo { version: b0 & 7, flags, prolog_size, frame_reg, frame_offset, codes, handler, handler_data })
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
        "mov dword ptr [rcx + 0x34], 0",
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
fn apply_unwind_codes(ui: &UnwindInfo, ctx: &mut Context, in_prolog_offset: Option<u8>) {
    // Win64 unwind: `frame` is the establisher frame RSP used as the base for
    // SAVE_NONVOL offsets.  For a frame register it is computed first.
    let mut frame = ctx.rsp;
    if ui.frame_reg != 0 && in_prolog_offset.is_none() {
        let reg = (ui.frame_reg & 0xf) as usize;
        let fp = match reg {
            5 => ctx.rbp, 6 => ctx.rsi, 7 => ctx.rdi,
            8 => ctx.r8, 9 => ctx.r9, 10 => ctx.r10, 11 => ctx.r11,
            12 => ctx.r12, 13 => ctx.r13, 14 => ctx.r14, 15 => ctx.r15, _ => 0,
        };
        frame = fp.wrapping_sub((ui.frame_offset as u64) * 16);
    }
    let n = ui.codes.len();
    let mut i = n;
    while i > 0 {
        i -= 1;
        let c = ui.codes[i];
        if let Some(off) = in_prolog_offset {
            if c.code_offset > off { continue; }
        }
        match c.op() {
            UnwindOp::PushNonVol => {
                let val = unsafe { *(ctx.rsp as *const u64) };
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
                let val = unsafe { *((frame + offset_bytes) as *const u64) };
                set_int_reg(ctx, c.info() as usize, val);
            }
            UnwindOp::SaveNonVolFar => {
                let offset_bytes = c.arg as u64;
                let val = unsafe { *((frame + offset_bytes) as *const u64) };
                set_int_reg(ctx, c.info() as usize, val);
            }
            UnwindOp::SaveXmm128 | UnwindOp::SaveXmm128Far | UnwindOp::PushMachframe => {}
            _ => {}
        }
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
) -> usize {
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
    let rva = control_pc.wrapping_sub(base) as u32;
    if let Some(ui) = parse_unwind_info(base, entry.unwind) {
        let in_prolog = rva < ui.prolog_size as u32;
        apply_unwind_codes(&ui, ctx, if in_prolog { Some(rva as u8) } else { None });
        let ret = *((*ctx).rsp as *const u64);
        (*ctx).rsp += 8;
        (*ctx).rip = ret;
        if let Some(hrva) = ui.handler {
            if !handler_data.is_null() { *handler_data = ui.handler_data as *mut c_void; }
            return (base + hrva as u64) as usize;
        }
    } else {
        let ret = *((*ctx).rsp as *const u64);
        (*ctx).rsp += 8;
        (*ctx).rip = ret;
    }
    0
}

#[no_mangle]
pub extern "win64" fn crt_rtl_lookup_function_entry(pc: u64, _image_base: u64, _table: *mut RuntimeFunction) -> *mut RuntimeFunction {
    match find_function_entry(pc) {
        Some((base, e)) => {
            // Return pointer into the registered table.
            if let Some((_, table, count)) = module_table(pc) {
                let rva = pc.wrapping_sub(base) as u32;
                let (mut lo, mut hi) = (0usize, count as usize);
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    let cur = unsafe { *table.add(mid) };
                    if rva < cur.begin { hi = mid; }
                    else if rva >= cur.end { lo = mid + 1; }
                    else { return unsafe { table.add(mid) as *mut RuntimeFunction }; }
                }
            }
            let _ = e;
            core::ptr::null_mut()
        }
        None => core::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "win64" fn crt_rtl_add_function_table(base: u64, count: u32, table: *const RuntimeFunction) -> u8 {
    register_function_table(base, count, table);
    1
}
#[no_mangle]
pub extern "win64" fn crt_rtl_delete_function_table(_table: *const RuntimeFunction) -> u8 { 1 }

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
pub struct ExceptionRecord {
    pub code: u32, pub flags: u32, pub record: *mut ExceptionRecord, pub address: *mut c_void,
    pub num_params: u32, pub _pad: u32, pub info: [u64; 15],
}

static VECTORED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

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
        let rva = pc.wrapping_sub(base) as u32;
        if let Some(ui) = parse_unwind_info(base, entry.unwind) {
            let mut tmp = *ctx;
            let in_prolog = rva < ui.prolog_size as u32;
            apply_unwind_codes(&ui, &mut tmp, if in_prolog { Some(rva as u8) } else { None });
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
pub struct SavedRegs { pub rip: u64, pub rsp: u64, pub rbx: u64, pub rbp: u64, pub rsi: u64, pub rdi: u64, pub r12: u64, pub r13: u64, pub r14: u64, pub r15: u64 }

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
    let sr = &*saved;
    let rip_v = sr.rip;
    let rsp_v = sr.rsp;
    let mut er = ExceptionRecord {
        code, flags, record: core::ptr::null_mut(), address: rip_v as *mut c_void,
        num_params: nargs.min(15), _pad: 0, info: [0; 15],
    };
    if !args.is_null() {
        for i in 0..er.num_params as usize { er.info[i] = *args.add(i); }
    }
    let mut ctx: Context = core::mem::zeroed();
    ctx.context_flags = CONTEXT_FULL;
    ctx.rip = rip_v;
    ctx.rsp = rsp_v;
    ctx.rbx = sr.rbx; ctx.rbp = sr.rbp; ctx.rsi = sr.rsi; ctx.rdi = sr.rdi;
    ctx.r12 = sr.r12; ctx.r13 = sr.r13; ctx.r14 = sr.r14; ctx.r15 = sr.r15;
    let debug = std::env::var_os("WINDULATOR_SEH_DEBUG").is_some();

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
        match find_function_entry(pc) {
            Some((base, _entry)) => {
                let frame = cur.rsp;
                let fe_ptr = find_function_entry_ptr(pc).map(|x| x.1 as *mut RuntimeFunction).unwrap_or(core::ptr::null_mut());
                let mut handler_data: *mut c_void = core::ptr::null_mut();
                let mut next = cur;
                let h = crt_rtl_virtual_unwind(0, base, pc, fe_ptr, &mut next as *mut Context, &mut handler_data as *mut *mut c_void);
                if h != 0 {
                    let mut disp: [u64; 11] = [pc, base, fe_ptr as u64, frame, 0, (&cur as *const Context) as u64, h as u64, handler_data as u64, 0, 0, 0];
                    if debug { eprintln!("[seh] handler {h:#x} frame={frame:#x}"); }
                    let rc = call_win64_handler(h, &er as *const ExceptionRecord as u64, frame, (&cur as *const Context) as *mut Context as u64, disp.as_mut_ptr() as u64);
                    if debug { eprintln!("[seh] handler returned {rc}"); }
                    if rc != 0 {
                        // Handler did not consume the exception: resume.
                        restore_context(&cur);
                    }
                }
                pc = next.rip;
                cur = next;
                if pc == 0 { break; }
            }
            None => {
                let ret = *(cur.rsp as *const u64);
                cur.rsp += 8;
                cur.rip = ret;
                pc = ret;
                if pc == 0 { break; }
            }
        }
    }
    eprintln!("[windulator] unhandled exception {code:#x} at rip={rip_v:#x}");
    std::process::abort();
}

/// Restore a CONTEXT and resume execution at its Rip/Rsp.  Uses a SysV-ABI asm
/// trampoline: moves the context pointer into rdi first.
#[inline(never)]
unsafe fn restore_context(ctx: &Context) -> ! {
    let p = ctx as *const Context;
    core::arch::asm!(
        "mov rdi, {p}",
        "mov rsp, [rdi + 0x98]",
        "push qword ptr [rdi + 0xf8]",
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
    if args.context != 0 {
        let c = &*(args.context as *const Context);
        if c.rip != 0 && c.rsp != 0 {
            cur = *c;
            cur.context_flags = CONTEXT_FULL;
        }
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
        let h = crt_rtl_virtual_unwind(1, base, pc, fe_ptr, &mut next as *mut Context, &mut hdata as *mut *mut c_void);
        if h != 0 {
            if end_frame != 0 && frame == end_frame { (*er).flags |= 0x20; } // EXCEPTION_TARGET_UNWIND
            let mut disp: [u64; 11] = [pc, base, fe_ptr as u64, frame, target_ip, (&cur as *const Context) as u64, h as u64, hdata as u64, args.table, 0, 0];
            if debug { eprintln!("[seh] unwind pc={pc:#x} frame={frame:#x} handler={h:#x} flags={:#x}", (*er).flags); }
            let rc = call_win64_handler(h, er as u64, frame, (&cur as *const Context) as *mut Context as u64, disp.as_mut_ptr() as u64);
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
    if target_ip != 0 { cur.rip = target_ip; }
    if debug { eprintln!("[seh] RtlUnwindEx resume rip={:#x} rsp={:#x} rax={:#x} rdx={:#x}", cur.rip, cur.rsp, cur.rax, cur.rdx); }
    restore_context(&cur)
}

// ---- per-thread TLS/FLS -----------------------------------------------------

static TLS_SLOTS: OnceLock<Mutex<HashMap<std::thread::ThreadId, Vec<u64>>>> = OnceLock::new();
static TLS_NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn tls_map() -> &'static Mutex<HashMap<std::thread::ThreadId, Vec<u64>>> {
    TLS_SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[no_mangle]
pub extern "win64" fn crt_tls_alloc() -> DWORD {
    TLS_NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}
#[no_mangle]
pub extern "win64" fn crt_tls_get_value(index: DWORD) -> *mut c_void {
    let tid = std::thread::current().id();
    let g = tls_map().lock().unwrap();
    g.get(&tid).and_then(|slots| slots.get(index as usize)).copied().unwrap_or(0) as *mut c_void
}
#[no_mangle]
pub extern "win64" fn crt_tls_set_value(index: DWORD, val: *mut c_void) -> BOOL {
    let tid = std::thread::current().id();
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
    if exception_record.is_null() || context_record.is_null() || dispatcher_context.is_null() { return 0; }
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
    if handler_data.is_null() { return 0; }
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
        return 0;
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
                -1 => return 1, // EXCEPTION_CONTINUE_EXECUTION
                _ => continue,
            }
        }
        if execute {
            if debug { eprintln!("[cseh] unwind to {target:#x} frame={establisher_frame:#x}"); }
            crt_rtl_unwind_ex(establisher_frame as *mut c_void, target as *mut c_void,
                exception_record as *mut c_void, er.code as u64, context_record, history_table as *mut c_void);
        }
    }
    0
}

pub fn symbol_table() -> HashMap<String, u64> {
    let entries: Vec<(&str, usize)> = vec![
        ("__C_specific_handler", crt_c_specific_handler as usize),
        ("RtlLookupFunctionEntry", crt_rtl_lookup_function_entry as usize),
        ("RtlCaptureContext", crt_rtl_capture_context as usize),
        ("RtlVirtualUnwind", crt_rtl_virtual_unwind as usize),
        ("RtlUnwindEx", crt_rtl_unwind_ex as usize),
        ("RtlAddFunctionTable", crt_rtl_add_function_table as usize),
        ("RtlDeleteFunctionTable", crt_rtl_delete_function_table as usize),
        ("RtlAddVectoredExceptionHandler", crt_rtl_add_vectored_exception_handler as usize),
        ("RtlRemoveVectoredExceptionHandler", crt_rtl_remove_vectored_exception_handler as usize),
        ("RaiseException", crt_raise_exception as usize),
        ("TlsAlloc", crt_tls_alloc as usize),
        ("TlsGetValue", crt_tls_get_value as usize),
        ("TlsSetValue", crt_tls_set_value as usize),
        ("TlsFree", crt_tls_free as usize),
        ("FlsAlloc", crt_tls_alloc as usize),
        ("FlsGetValue", crt_tls_get_value as usize),
        ("FlsSetValue", crt_tls_set_value as usize),
        ("FlsFree", crt_tls_free as usize),
    ];
    entries.into_iter().map(|(n, a)| (n.to_string(), a as u64)).collect()
}
