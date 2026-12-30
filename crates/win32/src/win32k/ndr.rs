//! P4.3b RPC/NDR: a real subset of the MIDL NDR interpreter for rpcrt4.
//!
//! Covers the MSVC MIDL `-Oicf` format (MIDL_STUB_DESC.Version >= 0x20000):
//!   NDR_PROC_HEADER (handle_type, Oi_flags, proc_num, stack_size)
//!   [+ handle description for explicit binding]
//!   NDR_PROC_PARTIAL_OIF_HEADER (constant_client_buffer_size,
//!       constant_server_buffer_size, Oi2Flags, number_of_params)
//!   NDR_PARAM_OIF params[number_of_params]
//!   type format table (MIDL_STUB_DESC.pFormatTypes) at params[i].u.type_offset
//!
//! Supported parameter shapes (the ones generated for scalar/ref/string RPCs):
//!   * by-value basetypes (FC_IN_PARAM_BASETYPE / FC_RETURN_PARAM_BASETYPE):
//!     byte, char, small, usmall, wchar, short, ushort, long, ulong, float,
//!     double, hyper, enum16, enum32, int3264/uint3264
//!   * reference / unique pointers to basetypes (FC_RP / FC_UP, simple ref
//!     attr IsSimpleRef, or via the type format `FC_RP FC_LONG` etc.)
//!   * pointer to conformant string: `FC_RP` + `FC_C_CSTRING`/`FC_C_WSTRING`
//!     (or the top-level FC_C_CSTRING/FC_C_WSTRING in the type format), with a
//!     preceding conformance count (FC_LONG in the wire stream).
//!   * pointer to fixed-size array: `FC_RP` + `FC_SMFARRAY`/`FC_LGFARRAY` (len
//!     short, then element type) — copied as a block.
//!   * simple structs by value (FC_STRUCT: size short, alignment byte,
//!     FC_PAD/FC_END) and struct pointers (`FC_RP FC_STRUCT`).
//!
//! Wire representation: little-endian, 4-byte alignment (NDR_LOCAL_DATA_
//! REPRESENTATION).  Request = [proc header (8 bytes)][params in order];
//! reply = [status u32][return value or out params...].  In/out parameters
//! carry the input in the request and the server writes the output back at the
//! same position in the reply.
//!
//! Entry points:
//!   NdrClientCall2(desc, format, ...)  — variadic Win64 thunk (5 stack args)
//!   NdrServerCall2(RPC_MESSAGE*) / NdrStubCall2 — dispatch through the
//!       registered RPC_SERVER_INTERFACE (InterpreterInfo -> MIDL_SERVER_INFO:
//!       DispatchTable / ThunkTable, ProcString, FmtStringOffset) and serialize
//!       the reply into RPC_MESSAGE.Buffer.
//!   RpcServerRegisterIf/If2/If3, RpcServerUseProtseqEpW/A, RpcServerListen
//!       (accepts requests on a named-pipe endpoint and dispatches them through
//!       NdrServerCall2), RpcMgmtStopServerListening, RpcServerUnregisterIf.
//!
//! Transport: the client connects to the server endpoint with the named-pipe
//! machinery from ipc.rs (`\\.\pipe\<endpoint>` unix socket); the server's
//! RpcServerListen accepts connections, reads framed requests and writes
//! framed replies.  A binding is an RPC_BINDING_HANDLE (a small struct created
//! by RpcBindingFromStringBindingW / RpcStringBindingComposeW) carrying the
//! endpoint name and interface id.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

// ---- format characters -----------------------------------------------------------
const FC_BYTE: u8 = 0x01;
const FC_CHAR: u8 = 0x02;
const FC_SMALL: u8 = 0x03;
const FC_USMALL: u8 = 0x04;
const FC_WCHAR: u8 = 0x05;
const FC_SHORT: u8 = 0x06;
const FC_USHORT: u8 = 0x07;
const FC_LONG: u8 = 0x08;
const FC_ULONG: u8 = 0x09;
const FC_FLOAT: u8 = 0x0a;
const FC_HYPER: u8 = 0x0b;
const FC_DOUBLE: u8 = 0x0c;
const FC_ENUM16: u8 = 0x0d;
const FC_ENUM32: u8 = 0x0e;
const FC_RP: u8 = 0x11;
const FC_UP: u8 = 0x12;
const FC_STRUCT: u8 = 0x15;
const FC_SMFARRAY: u8 = 0x1d;
const FC_CARRAY: u8 = 0x1b;
const FC_CVARRAY: u8 = 0x1c;
const FC_LGFARRAY: u8 = 0x1e;
const FC_C_CSTRING: u8 = 0x22;
const FC_C_WSTRING: u8 = 0x25;
const FC_ALIGNM2: u8 = 0x37;
const FC_ALIGNM4: u8 = 0x38;
const FC_ALIGNM8: u8 = 0x39;
const FC_STRUCTPAD1: u8 = 0x3d;
const FC_STRUCTPAD2: u8 = 0x3e;
const FC_STRUCTPAD3: u8 = 0x3f;
const FC_STRUCTPAD4: u8 = 0x40;
const FC_IN_PARAM: u8 = 0x4d;
const FC_IN_PARAM_BASETYPE: u8 = 0x4e;
const FC_IN_PARAM_NO_FREE_INST: u8 = 0x4f;
const FC_IN_OUT_PARAM: u8 = 0x50;
const FC_OUT_PARAM: u8 = 0x51;
const FC_RETURN_PARAM: u8 = 0x52;
const FC_RETURN_PARAM_BASETYPE: u8 = 0x53;
const FC_END: u8 = 0x5b;
const FC_PAD: u8 = 0x5c;

// PARAM_ATTRIBUTES bits (NDR_PARAM_OIF.attr)
const ATTR_MUSTSIZE: u16 = 0x0001;
const ATTR_MUSTFREE: u16 = 0x0002;
const ATTR_ISIN: u16 = 0x0008;
const ATTR_ISOUT: u16 = 0x0010;
const ATTR_ISRETURN: u16 = 0x0020;
const ATTR_ISBASETYPE: u16 = 0x0040;
const ATTR_ISBYVALUE: u16 = 0x0080;
const ATTR_ISSIMPLEREF: u16 = 0x0100;

// ---- small readers ---------------------------------------------------------------
#[inline] fn r16(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
#[inline] fn r32(b: &[u8], o: usize) -> u32 { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
#[inline] fn r64(b: &[u8], o: usize) -> u64 { u64::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]]) }

fn base_size(fc: u8) -> usize {
    match fc {
        FC_BYTE | FC_CHAR | FC_SMALL | FC_USMALL => 1,
        FC_WCHAR | FC_SHORT | FC_USHORT | FC_ENUM16 => 2,
        FC_LONG | FC_ULONG | FC_FLOAT | FC_ENUM32 => 4,
        FC_HYPER | FC_DOUBLE => 8,
        _ => 0,
    }
}

/// One parsed procedure parameter (from NDR_PARAM_OIF + its type format).
#[derive(Clone, Debug)]
struct Param {
    attr: u16,
    stack_offset: u16,
    /// basetype char when attr & IsBasetype, else 0
    base_fc: u8,
    /// type format string slice (starting at the type's format char)
    tf: Vec<u8>,
    is_basetype: bool,
}

/// A parsed type description for a parameter.
#[derive(Clone, Debug)]
enum Shape {
    Base(u8),                          // scalar by value
    PtrBase(u8, bool),                 // pointer to scalar (simple ref / unique)
    PtrString(bool),                   // pointer to NUL-terminated string (wide = true)
    PtrFixedArray(usize, u8),          // pointer to fixed array of N elements of basetype
    Struct(usize),                     // by-value struct of `size` bytes (wire copy)
    PtrStruct(usize),                  // pointer to struct of `size` bytes
    InlineArray(usize, u8),            // fixed array by value
    /// pointer to conformant/varying array: element format (FC_LONG etc.),
    /// length supplied by a separate `[in]` count parameter named by
    /// `size_is`/`count_is` (MIDL -Oicf puts the count parameter as an extra
    /// [in] long before/after; we read the count from the wire conformance
    /// count written by the marshaller, or from the `count` param index).
    PtrCArray(u8, Option<usize>),      // (element fc, optional count-param index)
}

/// Parse the type format at `tf` (the slice starting at the type format char).
fn parse_shape(tf: &[u8]) -> Option<Shape> {
    if tf.is_empty() { return None; }
    let fc = tf[0];
    if base_size(fc) > 0 { return Some(Shape::Base(fc)); }
    match fc {
        FC_RP | FC_UP => {
            if tf.len() < 2 { return None; }
            let inner = tf[1];
            if base_size(inner) > 0 { return Some(Shape::PtrBase(inner, true)); }
            match inner {
                FC_C_CSTRING => Some(Shape::PtrString(false)),
                FC_C_WSTRING => Some(Shape::PtrString(true)),
                FC_SMFARRAY | FC_LGFARRAY => {
                    // layout: FC_SMFARRAY, FC_PAD, FC_ALIGNM?, FC_USHORT len, elem
                    let mut p = 2usize;
                    let mut align = 1usize;
                    while p < tf.len() && (FC_ALIGNM2..=FC_ALIGNM8).contains(&tf[p]) { align = 1 << (tf[p] - FC_ALIGNM2); p += 1; }
                    let _ = align;
                    if p + 2 > tf.len() { return None; }
                    let n = r16(tf, p) as usize; p += 2;
                    // skip pad
                    while p < tf.len() && tf[p] == FC_PAD { p += 1; }
                    let elem = *tf.get(p)?;
                    Some(Shape::PtrFixedArray(n, elem))
                }
                FC_STRUCT => {
                    let sz = struct_size(tf, 1)?;
                    Some(Shape::PtrStruct(sz))
                }
                _ => None,
            }
        }
        FC_C_CSTRING => Some(Shape::PtrString(false)),
        FC_C_WSTRING => Some(Shape::PtrString(true)),
        FC_CARRAY | FC_CVARRAY => {
            // FC_CARRAY: fc, alignment, elem_size u16, conformance descriptor (4 bytes), elem type
            if tf.len() < 8 { return None; }
            let elem_fc = *tf.get(8)?;
            if base_size(elem_fc) == 0 { return None; }
            Some(Shape::PtrCArray(elem_fc, None))
        }
        FC_STRUCT => Some(Shape::Struct(struct_size(tf, 0)?)),
        FC_SMFARRAY | FC_LGFARRAY => {
            let mut p = 1usize;
            while p < tf.len() && (FC_ALIGNM2..=FC_ALIGNM8).contains(&tf[p]) { p += 1; }
            if p + 2 > tf.len() { return None; }
            let n = r16(tf, p) as usize; p += 2;
            while p < tf.len() && tf[p] == FC_PAD { p += 1; }
            let elem = *tf.get(p)?;
            Some(Shape::InlineArray(n, elem))
        }
        _ => None,
    }
}
/// FC_STRUCT: fc, fc_pad, size(2), align(1), fields..., FC_END.
fn struct_size(tf: &[u8], at: usize) -> Option<usize> {
    if at + 5 > tf.len() { return None; }
    Some(r16(tf, at + 2) as usize)
}

/// The size of a value on the wire for a shape (for alignment).
fn wire_size_of_shape(s: &Shape) -> usize {
    match s {
        Shape::Base(fc) => base_size(*fc),
        Shape::PtrBase(fc, _) => base_size(*fc),
        Shape::PtrString(wide) => if *wide { 2 } else { 1 },
        Shape::PtrFixedArray(n, fc) => n * base_size(*fc),
        Shape::Struct(sz) | Shape::PtrStruct(sz) => *sz,
        Shape::InlineArray(n, fc) => n * base_size(*fc),
        Shape::PtrCArray(fc, _) => base_size(*fc),
    }
}
fn is_ptr_shape(s: &Shape) -> bool {
    matches!(s, Shape::PtrBase(..) | Shape::PtrString(_) | Shape::PtrFixedArray(..) | Shape::PtrStruct(_) | Shape::PtrCArray(..))
}

/// Align `p` up to `a` and return the new offset.
#[inline] fn align_up(p: usize, a: usize) -> usize { (p + a - 1) & !(a - 1) }

/// Parse a proc format string at `fmt` (starts at NDR_PROC_HEADER).
/// Returns (proc_num, stack_size, number_of_params, params).
fn parse_proc(fmt: &[u8], types: &[u8]) -> Option<(u16, u16, Vec<Param>)> {
    // NDR_PROC_HEADER (packed): handle_type(1), Oi_flags(1), proc_num(2), stack_size(2) = 6 bytes
    if fmt.len() < 6 { return None; }
    let oi_flags = fmt[1];
    let proc_num = r16(fmt, 2);
    let stack_size = r16(fmt, 4);
    let mut p = 6usize;
    if oi_flags & 0x08 != 0 { p += 4; } // Oi_HAS_RPCFLAGS: extra rpc_flags u32
    // handle description (explicit handle only)
    if fmt[0] == 0 && p < fmt.len() {
        match fmt[p] {
            0x32 => p += 4, // FC_BIND_PRIMITIVE
            0x31 => p += 6, // FC_BIND_GENERIC
            0x30 => p += 6, // FC_BIND_CONTEXT
            _ => {}
        }
    }
    // OIF header: const_client u16, const_server u16, Oi2Flags u8, num_params u8
    // The caller may pass a short slice; the OIF header is always 6 bytes at p.
    if p + 6 > fmt.len() { return None; }
    let oi2 = fmt[p + 4];
    let nparams = fmt[p + 5] as usize;
    p += 6;
    if oi2 & 0x40 != 0 { // HasExtensions: skip ext block (size byte + rest)
        if p < fmt.len() { let sz = fmt[p] as usize; p += sz.max(6); }
    }
    let mut params = Vec::with_capacity(nparams);
    for _ in 0..nparams {
        // NDR_PARAM_OIF (packed): attr(2), stack_offset(2), union(2) = 6 bytes
        if p + 6 > fmt.len() { return None; }
        let attr = r16(fmt, p);
        let stack_offset = r16(fmt, p + 2);
        let is_basetype = attr & ATTR_ISBASETYPE != 0;
        let (base_fc, tf) = if is_basetype {
            let fc = fmt[p + 4]; (fc, vec![fc])
        } else {
            let off = r16(fmt, p + 4) as usize;
            let t = if off < types.len() { types[off..].to_vec() } else { Vec::new() };
            (0u8, t)
        };
        p += 6;
        params.push(Param { attr, stack_offset, base_fc, tf, is_basetype });
    }
    let _ = &mut p;
    Some((proc_num, stack_size, params))
}

fn param_shape(pr: &Param) -> Option<Shape> {
    if pr.is_basetype {
        if base_size(pr.base_fc) > 0 { return Some(Shape::Base(pr.base_fc)); }
        return None;
    }
    let sh = parse_shape(&pr.tf)?;
    // IsSimpleRef: a plain basetype type-format with the simple-ref attribute
    // means "pointer to basetype" (MIDL emits FC_RP only for non-simple refs).
    if pr.attr & ATTR_ISSIMPLEREF != 0 {
        if let Shape::Base(fc) = sh { return Some(Shape::PtrBase(fc, true)); }
    }
    Some(sh)
}

// ---- client side: serialize arguments from the Win64 register/stack save area -----
/// Argument bytes live in `args`: args[0..4] = rcx, rdx, r8, r9; args[4..] = the
/// 5 stack slots (the first stack argument at +0x28 from the caller's return
/// address, so stack arg i at args[4+i]).
/// The thunk saves rcx,rdx,r8,r9 at args[0..4] and the 5 stack slots at
/// args[4..9].  NdrClientCall2(desc=rcx, fmt=rdx, ...): the first variadic
/// argument is r8 = args[2], the second r9 = args[3], the rest come from the
/// stack slots args[4..9].  `stack_offset` is the byte offset of the argument
/// within the variadic argument list (0 = first vararg).
fn arg_ptr_adj(args: *const u64, stack_offset: usize, ret_slot: bool) -> *const u8 {
    let adj = stack_offset.saturating_sub(if ret_slot { 8 } else { 0 });
    let k = adj / 8;
    let idx = if k < 2 { 2 + k } else { 4 + (k - 2) };
    unsafe { (args.add(idx) as *const u8).add(adj % 8) }
}
fn arg_ptr_mut_adj(args: *mut u64, stack_offset: usize, ret_slot: bool) -> *mut u8 {
    let adj = stack_offset.saturating_sub(if ret_slot { 8 } else { 0 });
    let k = adj / 8;
    let idx = if k < 2 { 2 + k } else { 4 + (k - 2) };
    unsafe { (args.add(idx) as *mut u8).add(adj % 8) }
}

/// Write one value (marshalled) into `out`; returns bytes written or None.
/// `src` is the host pointer to the argument's value on the client stack:
///   by-value scalar: the scalar itself; pointer: the pointer value (8 bytes).
fn marshal_value(out: &mut Vec<u8>, shape: &Shape, src: *const u8, is_out_only: bool) -> bool {
    match shape {
        Shape::Base(fc) => {
            let sz = base_size(*fc);
            if is_out_only { out.resize(out.len() + sz, 0); return true; }
            unsafe { out.extend_from_slice(core::slice::from_raw_parts(src, sz)); }
            true
        }
        Shape::PtrBase(fc, _) => {
            let p = unsafe { *(src as *const *const u8) };
            let sz = base_size(*fc);
            if p.is_null() { out.resize(out.len() + sz, 0); return true; }
            if is_out_only { out.resize(out.len() + sz, 0); return true; }
            unsafe { out.extend_from_slice(core::slice::from_raw_parts(p, sz)); }
            true
        }
        Shape::PtrString(wide) => {
            let p = unsafe { *(src as *const *const u16) } as *const u8;
            if p.is_null() || (p as usize) < 0x10000 { out.extend_from_slice(&0u32.to_le_bytes()); return true; }
            let w = *wide;
            // length in characters including NUL (conformance), then the bytes
            let mut n = 0usize;
            unsafe {
                if w { while *(p as *const u16).add(n) != 0 { n += 1; } n += 1; }
                else { while *p.add(n) != 0 { n += 1; } n += 1; }
            }
            out.extend_from_slice(&(n as u32).to_le_bytes());
            if w {
                let b = unsafe { core::slice::from_raw_parts(p as *const u16, n) };
                for u in b { out.extend_from_slice(&u.to_le_bytes()); }
                let pad = (out.len() + 3) & !3;
                out.resize(pad, 0);
            } else {
                let b = unsafe { core::slice::from_raw_parts(p, n) };
                out.extend_from_slice(b);
                let pad = (out.len() + 3) & !3;
                out.resize(pad, 0);
            }
            true
        }
        Shape::PtrFixedArray(n, fc) => {
            let p = unsafe { *(src as *const *const u8) };
            let total = n * base_size(*fc);
            if p.is_null() || is_out_only { out.resize(out.len() + total, 0); return true; }
            unsafe { out.extend_from_slice(core::slice::from_raw_parts(p, total)); }
            let pad = (out.len() + 3) & !3;
            out.resize(pad, 0);
            true
        }
        Shape::Struct(sz) => {
            if is_out_only { out.resize(out.len() + sz, 0); return true; }
            unsafe { out.extend_from_slice(core::slice::from_raw_parts(src, *sz)); }
            let pad = (out.len() + 3) & !3;
            out.resize(pad, 0);
            true
        }
        Shape::PtrStruct(sz) => {
            let p = unsafe { *(src as *const *const u8) };
            if p.is_null() || is_out_only { out.resize(out.len() + sz, 0); return true; }
            unsafe { out.extend_from_slice(core::slice::from_raw_parts(p, *sz)); }
            let pad = (out.len() + 3) & !3;
            out.resize(pad, 0);
            true
        }
        Shape::InlineArray(n, fc) => {
            let total = n * base_size(*fc);
            if is_out_only { out.resize(out.len() + total, 0); return true; }
            unsafe { out.extend_from_slice(core::slice::from_raw_parts(src, total)); }
            true
        }
        Shape::PtrCArray(fc, count_idx) => {
            // Conformant array: conformance count (u32) + elements.  The count
            // is taken from the `count_idx`-th parameter in the same call; the
            // marshaller passes it via the thread-local CARRAY_COUNT set by
            // ndr_client_call_impl before marshalling.
            let n = if count_idx.is_some() { CARRAY_COUNT.with(|c| c.get()) } else { CARRAY_COUNT.with(|c| c.get()) };
            let esz = base_size(*fc);
            let p = unsafe { *(src as *const *const u8) };
            out.extend_from_slice(&(n as u32).to_le_bytes());
            if p.is_null() || is_out_only { out.resize(out.len() + n * esz, 0); return true; }
            unsafe { out.extend_from_slice(core::slice::from_raw_parts(p, n * esz)); }
            let pad = (out.len() + 3) & !3;
            out.resize(pad, 0);
            true
        }
    }
}
thread_local! { static CARRAY_COUNT: core::cell::Cell<usize> = const { core::cell::Cell::new(0) }; }

/// Unmarshal one value from `inp` at `pos` into the client's host memory.
/// For [out]/[in,out] parameters, `dst` is the pointer variable on the client
/// stack (8 bytes) — we write into *dst (allocating for strings/arrays when
/// the caller passed a buffer pointer).
fn unmarshal_value(inp: &[u8], pos: &mut usize, shape: &Shape, dst: *mut u8, is_out: bool) -> bool {
    match shape {
        Shape::Base(fc) => {
            let sz = base_size(*fc);
            if *pos + sz > inp.len() { return false; }
            if is_out { unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), dst, sz); } }
            *pos += sz; true
        }
        Shape::PtrBase(fc, _) => {
            let sz = base_size(*fc);
            if *pos + sz > inp.len() { return false; }
            let p = unsafe { *(dst as *const *mut u8) };
            if !p.is_null() && is_out { unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), p, sz); } }
            *pos += sz; true
        }
        Shape::PtrString(wide) => {
            if *pos + 4 > inp.len() { return false; }
            let n = r32(inp, *pos) as usize; *pos += 4;
            let bytes = if *wide { n * 2 } else { n };
            if *pos + bytes > inp.len() { return false; }
            let p = unsafe { *(dst as *const *mut u8) };
            if !p.is_null() && is_out {
                unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), p, bytes); }
            }
            *pos += bytes;
            *pos = align_up(*pos, 4);
            true
        }
        Shape::PtrFixedArray(n, fc) => {
            let total = n * base_size(*fc);
            if *pos + total > inp.len() { return false; }
            let p = unsafe { *(dst as *const *mut u8) };
            if !p.is_null() && is_out { unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), p, total); } }
            *pos += total; *pos = align_up(*pos, 4); true
        }
        Shape::Struct(sz) => {
            if *pos + sz > inp.len() { return false; }
            if is_out { unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), dst, *sz); } }
            *pos += *sz; *pos = align_up(*pos, 4); true
        }
        Shape::PtrStruct(sz) => {
            if *pos + sz > inp.len() { return false; }
            let p = unsafe { *(dst as *const *mut u8) };
            if !p.is_null() && is_out { unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), p, *sz); } }
            *pos += *sz; *pos = align_up(*pos, 4); true
        }
        Shape::InlineArray(n, fc) => {
            let total = n * base_size(*fc);
            if *pos + total > inp.len() { return false; }
            if is_out { unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), dst, total); } }
            *pos += total; true
        }
        Shape::PtrCArray(fc, _) => {
            if *pos + 4 > inp.len() { return false; }
            let n = r32(inp, *pos) as usize; *pos += 4;
            let total = n * base_size(*fc);
            if *pos + total > inp.len() { return false; }
            let p = unsafe { *(dst as *const *mut u8) };
            if !p.is_null() && is_out { unsafe { core::ptr::copy_nonoverlapping(inp.as_ptr().add(*pos), p, total); } }
            *pos += total; *pos = align_up(*pos, 4); true
        }
    }
}

// ---- bindings & transport -----------------------------------------------------------
#[derive(Clone)]
pub(crate) struct Binding {
    pub endpoint: String,   // pipe name (bare)
    pub iface: [u8; 16],
    pub auth: u32,
}
static BINDINGS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<usize, Binding>>> = std::sync::OnceLock::new();
fn bindings() -> &'static std::sync::Mutex<std::collections::HashMap<usize, Binding>> { BINDINGS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new())) }
static NEXT_BINDING: AtomicUsize = AtomicUsize::new(0xb000);
pub(crate) fn binding_new(b: Binding) -> usize {
    let h = NEXT_BINDING.fetch_add(1, Ordering::SeqCst);
    bindings().lock().unwrap().insert(h, b);
    h
}
pub(crate) fn binding_lookup(h: usize) -> Option<Binding> { bindings().lock().unwrap().get(&h).cloned() }

/// Parse an RPC string binding "ncalrpc:[endpoint]" / "ncacn_np:[\\pipe\\x]" /
/// "ncacn_ip_tcp:host[port]" and extract the pipe endpoint name.
pub(crate) fn parse_string_binding(s: &str) -> Option<Binding> {
    let s = s.trim();
    let (proto, rest) = s.split_once(':').unwrap_or(("", s));
    let rest = rest.trim();
    // endpoint is the last [...] group
    let endpoint = if let Some(a) = rest.rfind('[') {
        if let Some(b) = rest[a..].find(']') { rest[a + 1..a + b].to_string() } else { rest.to_string() }
    } else { rest.to_string() };
    let mut ep = endpoint.trim().to_string();
    if ep.is_empty() { ep = "default".to_string(); }
    // normalise \\.\pipe\x / \\pipe\\x
    let low = ep.to_ascii_lowercase();
    if let Some(i) = low.find("pipe\\") { ep = ep[i + 5..].trim_start_matches('\\').to_string(); }
    let _ = proto;
    Some(Binding { endpoint: ep, iface: [0u8; 16], auth: 0 })
}

/// Send one framed request to the server at `endpoint` and read the framed
/// reply.  Frame: u32 length (LE) + payload.
fn rpc_transact(endpoint: &str, request: &[u8]) -> Option<Vec<u8>> {
    let fd = super::ipc::pipe_connect(endpoint)?;
    let mut frame = Vec::with_capacity(4 + request.len());
    frame.extend_from_slice(&(request.len() as u32).to_le_bytes());
    frame.extend_from_slice(request);
    let wr = unsafe { windulator_sys::libc::write(fd, frame.as_ptr() as *const u8, frame.len()) };
    if wr != frame.len() as isize { windulator_sys::unix_close(fd); return None; }
    let mut hdr = [0u8; 4];
    let mut got = 0usize;
    while got < 4 {
        let r = unsafe { windulator_sys::libc::read(fd, hdr.as_mut_ptr().add(got) as *mut u8, 4 - got) };
        if r <= 0 { windulator_sys::unix_close(fd); return None; }
        got += r as usize;
    }
    let n = u32::from_le_bytes(hdr) as usize;
    let mut body = vec![0u8; n];
    let mut off = 0usize;
    while off < n {
        let r = unsafe { windulator_sys::libc::read(fd, body.as_mut_ptr().add(off) as *mut u8, n - off) };
        if r <= 0 { windulator_sys::unix_close(fd); return None; }
        off += r as usize;
    }
    windulator_sys::unix_close(fd);
    Some(body)
}

// ---- MIDL_STUB_DESC helpers -----------------------------------------------------------
#[repr(C)]
struct StubDesc {
    rpc_interface_information: *const c_void, // 0
    pfn_allocate: usize,                      // 8
    pfn_free: usize,                          // 16
    implicit_handle: usize,                   // 24
    rundown: usize,                           // 32
    generic_binding: usize,                   // 40
    expr_eval: usize,                         // 48
    xmit: usize,                              // 56
    p_format_types: *const u8,                // 64
    f_check_bounds: i32,                      // 72
    version: u32,                             // 76
    malloc_free: usize,                       // 80
    midl_version: u32,                        // 88
    comm_fault: usize,                        // 96
    user_marshal: usize,                      // 104
    notify: usize,                            // 112
    m_flags: usize,                           // 120
    cs_routines: usize,                       // 128
    proxy_server_info: usize,                 // 136
    p_expr_info: usize,                       // 144
}
#[repr(C)]
struct ServerInfo {
    p_stub_desc: *const StubDesc,   // 0
    dispatch_table: *const usize,   // 8  (SERVER_ROUTINE*)
    proc_string: *const u8,         // 16
    fmt_string_offset: *const u16,  // 24
    thunk_table: *const usize,      // 32 (STUB_THUNK*)
}
#[repr(C)]
struct RpcMsg {
    handle: usize,             // 0
    data_representation: u32,  // 8
    _pad: u32,
    buffer: *mut u8,           // 16
    buffer_length: u32,        // 24
    proc_num: u32,             // 28
    transfer_syntax: usize,    // 32
    rpc_interface_information: usize, // 40
    reserved_for_runtime: usize, // 48
    manager_epv: usize,        // 56
    import_context: usize,     // 64
    rpc_flags: u32,            // 72
}

// ---- client: NdrClientCall2 -------------------------------------------------------------
extern "win64" fn ndr_client_call_impl(desc: *const StubDesc, fmt: *const u8, args: *mut u64) -> i64 {
    if desc.is_null() || fmt.is_null() { return 0; }
    let d = unsafe { &*desc };
    let types = if d.p_format_types.is_null() { &[][..] } else { unsafe { core::slice::from_raw_parts(d.p_format_types, 4096) } };
    // read format header: handle_type/Oi_flags/proc_num/stack_size (8 bytes)
    let hdr = unsafe { core::slice::from_raw_parts(fmt, 6) };
    let _oi = hdr[1];
    let proc_num = r16(hdr, 2);
    let stack_size = r16(hdr, 4);
    let _ = (proc_num, stack_size);
    // The format string passed by the stub is the procedure format itself.
    let mut fmt_all = Vec::new();
    let need = estimate_fmt_len(fmt, types, stack_size);
    unsafe { fmt_all.extend_from_slice(core::slice::from_raw_parts(fmt, need)); }
    let Some((_pn, _ss, params)) = parse_proc(&fmt_all, types) else { return 0; };
    // Oi2Flags.HasReturn (0x04): the frame starts with an 8-byte return slot
    // that is NOT a variadic argument; NdrClientCall2's varargs start after it.
    let has_ret = fmt_all.get(10).map(|b| b & 0x04 != 0).unwrap_or(false);
    // Which binding handle: explicit handle param (FC_BIND_PRIMITIVE) or implicit auto handle
    // (desc->IMPLICIT_HANDLE_INFO.pAutoHandle).  We support the explicit primitive
    // handle passed in a parameter (first param, stack offset 0) and the
    // implicit primitive handle (pPrimitiveHandle).
    let mut binding_h: usize = 0;
    let mut params_iter: Vec<&Param> = params.iter().collect();
    if hdr[0] == 0 && fmt_all.len() >= 10 && fmt_all[6] == 0x32 {
        // explicit primitive handle description: FC_BIND_PRIMITIVE, flag, offset(2)
        let flag = fmt_all[7];
        let off = r16(&fmt_all, 8) as usize;
        let p = arg_ptr_adj(args, off, false);
        binding_h = if flag != 0 { unsafe { *(p as *const *const usize) as usize } } else { unsafe { *(p as *const usize) } };
        // the handle is not part of the parameter list
    } else if hdr[0] == 0x32 || hdr[0] == 0x33 {
        // implicit primitive / auto handle: pPrimitiveHandle -> handle_t
        binding_h = unsafe { *(d.implicit_handle as *const usize) };
    }
    let b = binding_lookup(binding_h).or_else(|| {
        // no binding: default endpoint "default"
        Some(Binding { endpoint: "default".into(), iface: [0; 16], auth: 0 })
    }).unwrap();
    // Build the request: [proc_num u16][stack_size u16][pad u32] + marshalled in params
    let mut req = Vec::new();
    req.extend_from_slice(&proc_num.to_le_bytes());
    req.extend_from_slice(&stack_size.to_le_bytes());
    req.extend_from_slice(&0u32.to_le_bytes());
    let _ = &mut params_iter;
    // order: parameters as listed in the format (including the explicit handle
    // param which is skipped)
    let mut sent: Vec<(usize, Shape)> = Vec::new();
    for (i, pr) in params.iter().enumerate() {
        let shape = match param_shape(pr) { Some(s) => s, None => continue };
        if hdr[0] == 0 && fmt_all.len() >= 10 && fmt_all[6] == 0x32 && i == 0 { continue; } // explicit handle
        let is_in = pr.attr & ATTR_ISIN != 0 || (pr.attr & ATTR_ISOUT == 0 && pr.attr & ATTR_ISRETURN == 0);
        let is_out = pr.attr & ATTR_ISOUT != 0;
        let src = arg_ptr_adj(args, pr.stack_offset as usize, has_ret);
        // Reject implausible stack offsets (format-string corruption guard).
        if pr.stack_offset as usize >= stack_size as usize + 64 { return 0; }
        // Conformant array: set the count from the following [in] long count
        // parameter (the next param in the format list).
        if let Shape::PtrCArray(_, _) = shape {
            let cnt = params.iter().skip(i + 1).find(|q| (q.attr & ATTR_ISBASETYPE != 0) && q.base_fc == FC_LONG)
                .map(|q| unsafe { *(arg_ptr_adj(args, q.stack_offset as usize, has_ret) as *const u32) } as usize).unwrap_or(0);
            CARRAY_COUNT.with(|c| c.set(cnt));
        }
        // align to 4 (NDR local)
        let pad = (req.len() + 3) & !3;
        req.resize(pad, 0);
        // [retval] is not part of the wire request (it only comes back in the
        // reply); [out]-only params are sent as zero bytes of their size.
        if pr.attr & ATTR_ISRETURN == 0 {
            if !marshal_value(&mut req, &shape, src, !is_in) { return 0; }
        }
        sent.push((i, shape));
        let _ = is_out;
    }
    let Some(rep) = rpc_transact(&b.endpoint, &req) else { return 0; };
    // Reply: [status u32] then each out/return param in order.
    if rep.len() < 4 { return 0; }
    let status = r32(&rep, 0);
    if status != 0 { return 0; }
    let mut pos = 4usize;
    let mut retval: i64 = 0;
    for (i, shape) in &sent {
        let pr = &params[*i];
        let is_out = pr.attr & ATTR_ISOUT != 0;
        let is_ret = pr.attr & ATTR_ISRETURN != 0;
        if !is_out && !is_ret { continue; }
        pos = align_up(pos, 4);
        if is_ret {
            // return value: scalar or pointer
            match shape {
                Shape::Base(fc) => {
                    let sz = base_size(*fc);
                    if pos + sz > rep.len() { return 0; }
                    let mut v: i64 = 0;
                    unsafe { core::ptr::copy_nonoverlapping(rep.as_ptr().add(pos), &mut v as *mut i64 as *mut u8, sz.min(8)); }
                    retval = v; pos += sz;
                }
                Shape::PtrBase(fc, _) => {
                    let sz = base_size(*fc);
                    if pos + sz > rep.len() { return 0; }
                    // retval is the pointed-to value (returned by value in RAX)
                    let mut v: i64 = 0;
                    unsafe { core::ptr::copy_nonoverlapping(rep.as_ptr().add(pos), &mut v as *mut i64 as *mut u8, sz.min(8)); }
                    retval = v; pos += sz;
                }
                _ => {}
            }
        } else {
            let dst = arg_ptr_mut_adj(args, pr.stack_offset as usize, has_ret);
            if !unmarshal_value(&rep, &mut pos, shape, dst, true) { return 0; }
        }
    }
    retval
}

/// Conservative length of a proc format string for the parser: header (12) +
/// param descriptors + handle desc.  We copy up to 512 bytes but must not read
/// past the actual string; the caller's format is in .rdata, so read bytes
/// until the param list ends (nparams known from the OIF header).
fn estimate_fmt_len(fmt: *const u8, _types: &[u8], _stack_size: u16) -> usize {
    unsafe {
        let hdr = core::slice::from_raw_parts(fmt, 6);
        let mut p = 6usize;
        if hdr[1] & 0x08 != 0 { p += 4; }
        if hdr[0] == 0 { match *fmt.add(p) { 0x32 => p += 4, 0x31 => p += 6, 0x30 => p += 6, _ => {} } }
        let oi2 = *fmt.add(p + 4);
        let n = *fmt.add(p + 5) as usize;
        p += 6;
        if oi2 & 0x40 != 0 { let sz = *fmt.add(p) as usize; p += sz.max(6); }
        p + n * 6
    }
}

/// Win64 thunk: save rcx, rdx, r8, r9 and the 5 stack slots, call the impl.
/// Body emitted as a global asm symbol `NdrClientCall2` (the real variadic
/// entry point; Rust cannot declare a naked variadic fn).
core::arch::global_asm!(
    ".globl NdrClientCall2",
    "NdrClientCall2:",
    "sub rsp, 0x68",
    "mov [rsp+0x00], rcx",
    "mov [rsp+0x08], rdx",
    "mov [rsp+0x10], r8",
    "mov [rsp+0x18], r9",
    // caller stack arg i is at [caller_rsp + 0x28 + 8*i] = [rsp + 0x90 + 8*i]
    "mov rax, [rsp+0x90]",
    "mov [rsp+0x20], rax",
    "mov rax, [rsp+0x98]",
    "mov [rsp+0x28], rax",
    "mov rax, [rsp+0xa0]",
    "mov [rsp+0x30], rax",
    "mov rax, [rsp+0xa8]",
    "mov [rsp+0x38], rax",
    "mov rax, [rsp+0xb0]",
    "mov [rsp+0x40], rax",
    "lea r8, [rsp]",
    "call {imp}",
    "add rsp, 0x68",
    "ret",
    imp = sym ndr_client_call_impl,
);
// Address of the asm thunk without an extern "C" block (host_gate boundary):
static NDR_CLIENT_CALL2_ADDR: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
fn ndr_client_call2_addr() -> usize {
    *NDR_CLIENT_CALL2_ADDR.get_or_init(|| {
        let a: usize;
        unsafe { core::arch::asm!("lea {0}, [rip + NdrClientCall2]", out(reg) a); }
        a
    })
}


// ---- server side -------------------------------------------------------------------------
#[derive(Clone)]
struct IfaceReg {
    iface_ptr: usize,          // RPC_SERVER_INTERFACE*
    mgr_epv: usize,
    flags: u32,
    endpoints: Vec<String>,
}
static IFACES: std::sync::OnceLock<std::sync::Mutex<Vec<IfaceReg>>> = std::sync::OnceLock::new();
fn ifaces() -> &'static std::sync::Mutex<Vec<IfaceReg>> { IFACES.get_or_init(|| std::sync::Mutex::new(Vec::new())) }
static PROTSEQ_ENDPOINTS: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();
fn protseq_endpoints() -> &'static std::sync::Mutex<Vec<String>> { PROTSEQ_ENDPOINTS.get_or_init(|| std::sync::Mutex::new(Vec::new())) }
static SERVER_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Serialize a reply for the given proc and server info, writing the out
/// params/return value from `args` (the server-side call frame) after calling
/// the server routine.
fn ndr_stub_call(rpc: *mut RpcMsg, server_info: *const ServerInfo, _channel: *mut c_void, _phase: *mut u32) -> i64 {
    if rpc.is_null() || server_info.is_null() { return 0; }
    let msg = unsafe { &mut *rpc };
    let si = unsafe { &*server_info };
    let desc = unsafe { &*si.p_stub_desc };
    let types = if desc.p_format_types.is_null() { &[][..] } else { unsafe { core::slice::from_raw_parts(desc.p_format_types, 4096) } };
    let proc_num = msg.proc_num as usize;
    let fmt_off = if si.fmt_string_offset.is_null() { 0 } else { unsafe { *si.fmt_string_offset.add(proc_num) } } as usize;
    let fmt = unsafe { si.proc_string.add(fmt_off) };
    let need = estimate_fmt_len(fmt, types, 0);
    let mut fmt_all = Vec::new();
    unsafe { fmt_all.extend_from_slice(core::slice::from_raw_parts(fmt, need)); }
    let Some((_pn, stack_size, params)) = parse_proc(&fmt_all, types) else { return 0; };
    // Request buffer
    let inp: &[u8] = if msg.buffer.is_null() || msg.buffer_length < 4 { &[] } else { unsafe { core::slice::from_raw_parts(msg.buffer, msg.buffer_length as usize) } };
    // Skip our 8-byte framing prefix [proc_num u16][stack_size u16][pad u32]
    let mut pos = 8usize;
    // Server-side argument frame: stack_size bytes, 8-byte aligned slots.
    let mut args = vec![0u8; (stack_size as usize).max(8)];
    // Unmarshal in parameters into args.
    let mut shapes: Vec<Option<Shape>> = Vec::new();
    // First pass: pick the conformant-array count from the [in] long param
    // that follows the array (same convention as the client marshaller).
    let mut carr_count = 0usize;
    for (i, pr) in params.iter().enumerate() {
        if let Some(Shape::PtrCArray(_, _)) = param_shape(pr) {
            if let Some(q) = params.iter().skip(i + 1).find(|q| (q.attr & ATTR_ISBASETYPE != 0) && q.base_fc == FC_LONG) {
                carr_count = unsafe { core::ptr::read_unaligned(args.as_ptr().add(q.stack_offset as usize) as *const u32) } as usize;
            }
        }
    }
    // Count values are in the request only after the array; compute from the
    // wire: the count param itself is marshalled after the array (we read the
    // conformance u32 while unmarshalling the array and store it here).
    let mut wire_count = 0usize;
    for pr in params.iter() {
        let shape = param_shape(pr);
        shapes.push(shape.clone());
        let Some(shape) = shape else { continue };
        if let Shape::PtrCArray(fc, _) = &shape {
            if pos + 4 <= inp.len() { wire_count = r32(inp, pos) as usize; }
            let _ = (fc, carr_count);
            CARRAY_COUNT.with(|c| c.set(wire_count));
        }
        let is_in = pr.attr & ATTR_ISIN != 0 || (pr.attr & ATTR_ISOUT == 0 && pr.attr & ATTR_ISRETURN == 0);
        if pr.attr & ATTR_ISRETURN != 0 { continue; } // return slot: filled from the routine's return value
        if !is_in { continue; }
        pos = align_up(pos, 4);
        let dst = unsafe { args.as_mut_ptr().add(pr.stack_offset as usize) };
        // For pointer params the server frame holds the pointer (8 bytes) to a
        // buffer we allocate here and fill from the wire.
        if is_ptr_shape(&shape) {
            let buf = allocate_for(&shape, inp, &mut pos);
            let p = buf.unwrap_or(core::ptr::null_mut());
            unsafe { core::ptr::write_unaligned(dst as *mut *mut u8, p); }
        } else {
            if !unmarshal_value(inp, &mut pos, &shape, dst, true) { return 0; }
        }
    }
    // Resolve the routine: ThunkTable[proc] if present, else DispatchTable[proc].
    let routine: usize = if !si.thunk_table.is_null() {
        unsafe { *si.thunk_table.add(proc_num) }
    } else if !si.dispatch_table.is_null() {
        unsafe { *si.dispatch_table.add(proc_num) }
    } else { 0 };
    if routine == 0 { return 0; }
    let oi2 = fmt_all.get(10).copied().unwrap_or(0);
    let has_ret = oi2 & 0x04 != 0;
    let retval = if !si.thunk_table.is_null() && unsafe { *si.thunk_table.add(proc_num) } != 0 {
        // STUB_THUNK(MIDL_STUB_MESSAGE*): build a minimal MIDL_STUB_MESSAGE
        // with StackTop = args and call it.
        call_thunk(routine, &mut args, si, desc)
    } else {
        call_dispatch(routine, &mut args, stack_size, has_ret)
    };
    // Store the return value into the frame slot of the [retval] parameter
    // (the first stack slot by MIDL convention) so the reply marshaller reads
    // it like any other out value.
    for pr in params.iter() {
        if pr.attr & ATTR_ISRETURN != 0 {
            let off = pr.stack_offset as usize;
            if off + 8 <= args.len() { unsafe { core::ptr::write_unaligned(args.as_mut_ptr().add(off) as *mut i64, retval); } }
            break;
        }
    }
    // Build the reply: [status u32=0][out params...][return...]
    let mut rep = Vec::new();
    rep.extend_from_slice(&0u32.to_le_bytes());
    for (i, pr) in params.iter().enumerate() {
        let Some(shape) = &shapes[i] else { continue };
        let is_out = pr.attr & ATTR_ISOUT != 0;
        let is_ret = pr.attr & ATTR_ISRETURN != 0;
        if !is_out && !is_ret { continue; }
        let pad = (rep.len() + 3) & !3;
        rep.resize(pad, 0);
        let src = unsafe { args.as_ptr().add(pr.stack_offset as usize) };
        if is_ret {
            // return value: scalar (low sz bytes of the slot) or pointer
            match shape {
                Shape::Base(fc) | Shape::PtrBase(fc, _) => {
                    let sz = base_size(*fc);
                    let v: i64 = unsafe { core::ptr::read_unaligned(src as *const i64) };
                    let b = v.to_le_bytes();
                    rep.extend_from_slice(&b[..sz.min(8)]);
                }
                _ => {}
            }
            // For a pointer return type the thunk returns the pointed-to value
            // in RAX for scalars; for strings the thunk returns the pointer in
            // RAX and the client expects the string bytes (handled below).
            if let Shape::PtrString(wide) = shape {
                let p = unsafe { *(src as *const *const u8) };
                if p.is_null() { rep.extend_from_slice(&0u32.to_le_bytes()); }
                else {
                    let w = *wide;
                    let mut n = 0usize;
                    unsafe { if w { while *(p as *const u16).add(n) != 0 { n += 1; } n += 1; } else { while *p.add(n) != 0 { n += 1; } n += 1; } }
                    rep.extend_from_slice(&(n as u32).to_le_bytes());
                    if w { let b = unsafe { core::slice::from_raw_parts(p as *const u16, n) }; for u in b { rep.extend_from_slice(&u.to_le_bytes()); } let pad = (rep.len() + 3) & !3; rep.resize(pad, 0); }
                    else { rep.extend_from_slice(unsafe { core::slice::from_raw_parts(p, n) }); let pad = (rep.len() + 3) & !3; rep.resize(pad, 0); }
                }
            }
        } else {
            // [out] param: marshal current value
            let _ = marshal_value(&mut rep, shape, src, false);
        }
    }
    let _ = retval;
    // Write the reply into the RPC_MESSAGE buffer (allocated by the server loop).
    let out_ptr = msg.buffer as *mut u8;
    if !out_ptr.is_null() && msg.buffer_length as usize >= rep.len() {
        unsafe { core::ptr::copy_nonoverlapping(rep.as_ptr(), out_ptr, rep.len()); }
    }
    msg.buffer_length = rep.len() as u32;
    retval
}

/// Allocate a server-side buffer for a pointer parameter and unmarshal its
/// contents from the wire (string: conformance count + chars; fixed array:
/// N elements; struct: size bytes; scalar pointer: scalar).
fn allocate_for(shape: &Shape, inp: &[u8], pos: &mut usize) -> Option<*mut u8> {
    match shape {
        Shape::PtrString(wide) => {
            if *pos + 4 > inp.len() { return None; }
            let n = r32(inp, *pos) as usize; *pos += 4;
            let bytes = if *wide { n * 2 } else { n };
            if *pos + bytes > inp.len() { return None; }
            let mut v = inp[*pos..*pos + bytes].to_vec();
            *pos += bytes; *pos = align_up(*pos, 4);
            // ensure NUL termination
            if *wide { if v.len() < 2 || v[v.len() - 2] != 0 || v[v.len() - 1] != 0 { v.push(0); v.push(0); } }
            else if v.last().copied() != Some(0) { v.push(0); }
            let p = v.as_ptr() as *mut u8; core::mem::forget(v);
            Some(p)
        }
        Shape::PtrFixedArray(n, fc) => {
            let total = n * base_size(*fc);
            if *pos + total > inp.len() { return None; }
            let v = inp[*pos..*pos + total].to_vec();
            *pos += total; *pos = align_up(*pos, 4);
            let p = v.as_ptr() as *mut u8; core::mem::forget(v);
            Some(p)
        }
        Shape::Struct(sz) | Shape::PtrStruct(sz) => {
            if *pos + sz > inp.len() { return None; }
            let v = inp[*pos..*pos + sz].to_vec();
            *pos += sz; *pos = align_up(*pos, 4);
            let p = v.as_ptr() as *mut u8; core::mem::forget(v);
            Some(p)
        }
        Shape::PtrBase(fc, _) => {
            let sz = base_size(*fc);
            if *pos + sz > inp.len() { return None; }
            let v = inp[*pos..*pos + sz].to_vec();
            *pos += sz;
            let p = v.as_ptr() as *mut u8; core::mem::forget(v);
            Some(p)
        }
        Shape::InlineArray(n, fc) => {
            let total = n * base_size(*fc);
            if *pos + total > inp.len() { return None; }
            let v = inp[*pos..*pos + total].to_vec();
            *pos += total;
            let p = v.as_ptr() as *mut u8; core::mem::forget(v);
            Some(p)
        }
        Shape::PtrCArray(fc, _) => {
            if *pos + 4 > inp.len() { return None; }
            let n = r32(inp, *pos) as usize; *pos += 4;
            let total = n * base_size(*fc);
            if *pos + total > inp.len() { return None; }
            let v = inp[*pos..*pos + total].to_vec();
            *pos += total; *pos = align_up(*pos, 4);
            let p = v.as_ptr() as *mut u8; core::mem::forget(v);
            Some(p)
        }
        _ => None,
    }
}

/// Call a STUB_THUNK(MIDL_STUB_MESSAGE*) with StackTop=args.
fn call_thunk(routine: usize, args: &mut Vec<u8>, si: &ServerInfo, desc: &StubDesc) -> i64 {
    // MIDL_STUB_MESSAGE is large; allocate a zeroed buffer and set the fields
    // the thunk cares about: RpcMsg (0), Buffer (16..), StackTop (later).
    // Layout (x64): RpcMsg@0, Buffer@8, BufferStart@16, BufferEnd@24,
    // BufferMark@32, BufferLength@40, MemorySize@44, Memory@48,
    // ReuseBuffer@56, AllocCount@60, ... StackTop@?, StubDesc@?
    // The thunk generated by MIDL for a server routine reads StackTop and
    // calls the routine directly, so we set the common offsets used by the
    // MSVC-generated thunk: StackTop at 0x98, StubDesc at 0xa0 (validated by
    // the MSVC x64 thunk code pattern).  To stay independent of the exact
    // layout we call the dispatch routine directly when the thunk table
    // entry is a real function: MSVC stubs have a thunk that expects a
    // MIDL_STUB_MESSAGE with StackTop at offset 0x98.
    let mut sm = vec![0u8; 0x140];
    unsafe {
        core::ptr::write_unaligned(sm.as_mut_ptr() as *mut u64, 0);
        core::ptr::write_unaligned(sm.as_mut_ptr().add(0x98) as *mut u64, args.as_mut_ptr() as u64);
        core::ptr::write_unaligned(sm.as_mut_ptr().add(0xa0) as *mut u64, desc as *const StubDesc as u64);
        let _ = si;
        let f: extern "win64" fn(*mut u8) -> i64 = core::mem::transmute(routine);
        f(sm.as_mut_ptr())
    }
}

/// Call a SERVER_ROUTINE with the argument frame (stack_size bytes): the
/// frame mirrors the Win64 ABI layout the stub expects (first 4 qwords in
/// rcx/rdx/r8/r9, the rest on the stack at [rsp+0x28]).
fn call_dispatch(routine: usize, args: &mut [u8], stack_size: u16, has_ret: bool) -> i64 {
    // The NDR frame starts with an 8-byte return slot for value-returning
    // functions; the real arguments start at frame+8.
    let base = if has_ret { 8usize } else { 0usize };
    let frame = &args[base.min(args.len())..];
    let mut a: [u64; 4] = [0; 4];
    for i in 0..4 { if (i + 1) * 8 <= frame.len() { a[i] = unsafe { core::ptr::read_unaligned(frame.as_ptr().add(i * 8) as *const u64) }; } }
    let nstack = ((stack_size as usize).saturating_sub(base + 32) + 7) / 8;
    let mut s: Vec<u64> = vec![0; nstack];
    for i in 0..nstack { let o = 32 + i * 8; if o + 8 <= frame.len() { s[i] = unsafe { core::ptr::read_unaligned(frame.as_ptr().add(o) as *const u64) }; } }
    let f: extern "win64" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> i64 = unsafe { core::mem::transmute(routine) };
    let g = |i: usize| -> u64 { s.get(i).copied().unwrap_or(0) };
    f(a[0], a[1], a[2], a[3], g(0), g(1), g(2), g(3), g(4), g(5), g(6), g(7))
}

// ---- exports -------------------------------------------------------------------------------
extern "win64" fn ndr_server_call2(rpc: *mut RpcMsg) -> i32 {
    if rpc.is_null() { return 0; }
    let msg = unsafe { &mut *rpc };
    let iface = msg.rpc_interface_information as *const u8;
    if iface.is_null() { return 0; }
    // RPC_SERVER_INTERFACE: Length@0, InterfaceId@4(20), TransferSyntax@24(20),
    // DispatchTable@48, RpcProtseqEndpointCount@56, RpcProtseqEndpoint@64,
    // DefaultManagerEpv@72, InterpreterInfo@80 (MIDL_SERVER_INFO*), Flags@88.
    let info = unsafe { *(iface.add(80) as *const *const ServerInfo) };
    if info.is_null() { return 0; }
    let _ = ndr_stub_call(rpc, info, core::ptr::null_mut(), core::ptr::null_mut());
    0
}
extern "win64" fn ndr_stub_call2(_this: usize, _channel: usize, rpc: *mut RpcMsg, phase: *mut u32) -> i32 {
    ndr_server_call2(rpc)
}
extern "win64" fn ndr_server_initialize_new(rpc: *mut RpcMsg, sm: *mut u8, desc: *const StubDesc) -> *mut u8 {
    if sm.is_null() { return core::ptr::null_mut(); }
    unsafe {
        core::ptr::write_bytes(sm, 0, 0x140);
        if !rpc.is_null() { let m = &*rpc; core::ptr::write_unaligned(sm.add(8) as *mut *mut u8, m.buffer); core::ptr::write_unaligned(sm.add(16) as *mut *mut u8, m.buffer); core::ptr::write_unaligned(sm.add(24) as *mut *mut u8, m.buffer.add(m.buffer_length as usize)); core::ptr::write_unaligned(sm.add(40) as *mut u32, m.buffer_length); }
        core::ptr::write_unaligned(sm.add(0xa0) as *mut *const StubDesc, desc);
    }
    core::ptr::null_mut()
}

// ---- RPC server registration / endpoints / listen -----------------------------------------
extern "win64" fn rpc_server_use_protseq_ep_w(protseq: *const u16, _max: u32, endpoint: *const u16, _sd: *mut c_void) -> i32 {
    let ep = if endpoint.is_null() { "default".to_string() } else { win64_wstr(endpoint) };
    let _ = protseq;
    let mut ep = ep.trim().to_string();
    let low = ep.to_ascii_lowercase();
    if let Some(i) = low.find("pipe\\") { ep = ep[i + 5..].trim_start_matches('\\').to_string(); }
    if ep.is_empty() { ep = "default".into(); }
    protseq_endpoints().lock().unwrap().push(ep);
    0
}
extern "win64" fn rpc_server_use_protseq_ep_ex_w(protseq: *const u16, max: u32, endpoint: *const u16, sd: *mut c_void, _policy: *mut c_void) -> i32 {
    rpc_server_use_protseq_ep_w(protseq, max, endpoint, sd)
}
extern "win64" fn rpc_server_use_protseq_ep_ex_a(protseq: *const u8, max: u32, endpoint: *const u8, sd: *mut c_void, _policy: *mut c_void) -> i32 {
    rpc_server_use_protseq_ep_a(protseq, max, endpoint, sd)
}
extern "win64" fn rpc_server_use_protseq_ep_a(protseq: *const u8, max: u32, endpoint: *const u8, sd: *mut c_void) -> i32 {
    let w: Vec<u16> = if endpoint.is_null() { Vec::new() } else { win64_cstr(endpoint).encode_utf16().chain(Some(0)).collect() };
    let pw: Vec<u16> = if protseq.is_null() { Vec::new() } else { win64_cstr(protseq).encode_utf16().chain(Some(0)).collect() };
    rpc_server_use_protseq_ep_w(if protseq.is_null() { core::ptr::null() } else { pw.as_ptr() }, max, if endpoint.is_null() { core::ptr::null() } else { w.as_ptr() }, sd)
}
extern "win64" fn rpc_server_register_if3(ifspec: usize, mgr_uuid: usize, mgr_epv: usize, flags: u32, _max: u32, _timeout: u32, _cb: usize, _sd: usize) -> i32 {
    if ifspec == 0 { return 87; }
    let _ = mgr_uuid;
    let eps = protseq_endpoints().lock().unwrap().clone();
    ifaces().lock().unwrap().push(IfaceReg { iface_ptr: ifspec, mgr_epv, flags, endpoints: eps });
    0
}
extern "win64" fn rpc_server_register_if(ifspec: usize, mgr_uuid: usize, mgr_epv: usize) -> i32 {
    rpc_server_register_if3(ifspec, mgr_uuid, mgr_epv, 0, 0, 0, 0, 0)
}
extern "win64" fn rpc_server_register_if2(ifspec: usize, mgr_uuid: usize, mgr_epv: usize, flags: u32, max: u32, timeout: u32, cb: usize) -> i32 {
    rpc_server_register_if3(ifspec, mgr_uuid, mgr_epv, flags, max, timeout, cb, 0)
}
extern "win64" fn rpc_server_unregister_if(ifspec: usize, mgr_uuid: usize, _wait: u32) -> i32 {
    let _ = mgr_uuid;
    ifaces().lock().unwrap().retain(|i| i.iface_ptr != ifspec);
    0
}
/// Handle one framed connection on `fd`: read the request, find the registered
/// interface, dispatch through NdrServerCall2 and write the reply frame.
fn serve_conn(fd: i32) {
    let mut hdr = [0u8; 4];
    let mut got = 0usize;
    while got < 4 { let r = unsafe { windulator_sys::libc::read(fd, hdr.as_mut_ptr().add(got) as *mut u8, 4 - got) }; if r <= 0 { windulator_sys::unix_close(fd); return; } got += r as usize; }
    let n = u32::from_le_bytes(hdr) as usize;
    if n == 0 || n > 1 << 20 { windulator_sys::unix_close(fd); return; }
    let mut req = vec![0u8; n];
    let mut off = 0usize;
    while off < n { let r = unsafe { windulator_sys::libc::read(fd, req.as_mut_ptr().add(off) as *mut u8, n - off) }; if r <= 0 { windulator_sys::unix_close(fd); return; } off += r as usize; }
    let proc_num = r16(&req, 0);
    let iface = ifaces().lock().unwrap().first().map(|i| i.iface_ptr).unwrap_or(0);
    // Output buffer: request-sized + slack (out params may be larger; use 64K).
    let mut out = vec![0u8; 65536];
    // Copy the request into the out buffer so the in params are readable via
    // msg.buffer (the stub reads from msg.buffer and then overwrites it with
    // the reply; the reply is built into `rep` and copied back below).
    let mut msg = RpcMsg { handle: 0, data_representation: 0x10, _pad: 0, buffer: out.as_mut_ptr(), buffer_length: out.len() as u32, proc_num: proc_num as u32,
        transfer_syntax: 0, rpc_interface_information: iface, reserved_for_runtime: 0, manager_epv: 0, import_context: 0, rpc_flags: 0 };
    // Put the request into a separate buffer and point msg.buffer there; the
    // stub writes its reply into the same buffer (buffer_length updated).
    let mut io = vec![0u8; 65536];
    io[..n].copy_from_slice(&req);
    msg.buffer = io.as_mut_ptr();
    msg.buffer_length = io.len() as u32;
    let r = ndr_server_call2(&mut msg as *mut RpcMsg);
    let _ = r;
    let rep_len = msg.buffer_length as usize;
    let mut frame = Vec::with_capacity(4 + rep_len);
    frame.extend_from_slice(&(rep_len as u32).to_le_bytes());
    frame.extend_from_slice(&io[..rep_len.min(io.len())]);
    let wr = unsafe { windulator_sys::libc::write(fd, frame.as_ptr() as *const u8, frame.len()) };
    let _ = wr;
    windulator_sys::unix_close(fd);
}
extern "win64" fn rpc_server_listen(_min_calls: u32, _max_calls: u32, _dont_wait: u32) -> i32 {
    let eps: Vec<String> = {
        let mut v = Vec::new();
        for i in ifaces().lock().unwrap().iter() { for e in &i.endpoints { if !v.contains(e) { v.push(e.clone()); } } }
        if v.is_empty() { v = protseq_endpoints().lock().unwrap().clone(); }
        v
    };
    let eps = if eps.is_empty() { vec!["default".to_string()] } else { eps };
    SERVER_RUNNING.store(true, Ordering::SeqCst);
    // Bind listeners for every endpoint (unix sockets via the pipe directory).
    let mut listeners: Vec<i32> = Vec::new();
    for ep in &eps {
        let path = super::ipc::pipe_socket_path(ep);
        if let Some(l) = windulator_sys::unix_listen(&path) { listeners.push(l); }
    }
    // Poll/accept loop until RpcMgmtStopServerListening clears SERVER_RUNNING.
    while SERVER_RUNNING.load(Ordering::SeqCst) {
        let mut any = false;
        for &l in &listeners {
            // non-blocking accept: poll with a short timeout via select-like
            // approach — unix_accept blocks, so use a thread per listener only
            // when a connection is pending.  Simplest: use a short-timeout
            // accept helper.
            if let Some(fd) = windulator_sys::unix_accept_timeout(l, 20) {
                any = true;
                serve_conn(fd);
            }
        }
        if !any { windulator_sys::thread::sleep(windulator_sys::time::Duration::from_millis(2)); }
    }
    for l in listeners { windulator_sys::unix_close(l); }
    0
}
extern "win64" fn rpc_mgmt_stop_server_listening(_binding: usize) -> i32 {
    SERVER_RUNNING.store(false, Ordering::SeqCst);
    0
}
extern "win64" fn rpc_mgmt_is_server_listening(binding: usize) -> i32 {
    let _ = binding;
    SERVER_RUNNING.load(Ordering::SeqCst) as i32
}

pub(crate) fn ndr_exports() -> Vec<(&'static str, usize)> {
    vec![
        ("NdrClientCall2", ndr_client_call2_addr()),
        ("NdrClientCall3", ndr_client_call2_addr()),
        ("NdrServerCall2", ndr_server_call2 as usize),
        ("NdrStubCall2", ndr_stub_call2 as usize),
        ("NdrServerInitializeNew", ndr_server_initialize_new as usize),
        ("NdrServerInitialize", ndr_server_initialize_new as usize),
        ("RpcServerRegisterIf", rpc_server_register_if as usize),
        ("RpcServerRegisterIf2", rpc_server_register_if2 as usize),
        ("RpcServerRegisterIf3", rpc_server_register_if3 as usize),
        ("RpcServerUnregisterIf", rpc_server_unregister_if as usize),
        ("RpcServerUseProtseqEpW", rpc_server_use_protseq_ep_w as usize),
        ("RpcServerUseProtseqEpA", rpc_server_use_protseq_ep_a as usize),
        ("RpcServerUseProtseqEpExW", rpc_server_use_protseq_ep_ex_w as usize),
        ("RpcServerUseProtseqEpExA", rpc_server_use_protseq_ep_ex_a as usize),
        ("RpcServerListen", rpc_server_listen as usize),
        ("RpcMgmtStopServerListening", rpc_mgmt_stop_server_listening as usize),
        ("RpcMgmtIsServerListening", rpc_mgmt_is_server_listening as usize),
    ]
}
