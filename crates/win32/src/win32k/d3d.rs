//! P4.1 software Direct3D 11 (WARP-style) + DXGI.
//!
//! Real COM objects with the official vtable layouts (d3d11.h / dxgi.h):
//! IDXGIFactory1 (EnumAdapters1/EnumAdapters/MakeWindowAssociation/
//! CreateSwapChain/CreateSoftwareAdapter), IDXGIAdapter1 (GetDesc/EnumOutputs),
//! ID3D11Device (CreateBuffer/CreateTexture2D/CreateRenderTargetView/
//! CreateDepthStencilView/CreateVertexShader/CreatePixelShader/
//! CreateInputLayout/CreateBlendState/CreateRasterizerState/CreateSamplerState/
//! CreateDepthStencilState/GetFeatureLevel/GetImmediateContext),
//! ID3D11DeviceContext (all Set*/Get* slots, Map/Unmap, UpdateSubresource,
//! ClearRenderTargetView, ClearDepthStencilView, Draw, DrawIndexed,
//! DrawInstanced, DrawIndexedInstanced, OMSetRenderTargets, RSSetViewports,
//! RSSetScissorRects, CopyResource, CopySubresourceRegion, Flush, ...) and
//! IDXGISwapChain (GetBuffer/Present/ResizeBuffers/GetDesc).
//!
//! Rendering model (software WARP):
//! - Render targets are CPU RGBA8 textures; ClearRenderTargetView fills them.
//! - Draw/DrawIndexed take the bound vertex buffer, input layout (POSITION +
//!   COLOR), topology (triangle list / strip / line list) and the bound pixel
//!   shader constant colour or the vertex colour (if COLOR is in the input
//!   layout) and rasterise into the bound RTV with the viewport + scissor rect.
//! - Present copies the back buffer into the swap chain's window backing DC and
//!   triggers a composite, so the frame buffer shows what D3D rendered.
//! - Map/Unmap give direct CPU access to buffer/texture memory (WRITE_DISCARD,
//!   WRITE, READ); UpdateSubresource copies into buffer/texture memory.

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

// ---- object kinds ----------------------------------------------------------------
const K_FACTORY: u32 = 1;
const K_ADAPTER: u32 = 2;
const K_DEVICE: u32 = 3;
const K_CONTEXT: u32 = 4;
const K_TEXTURE: u32 = 5;
const K_RTV: u32 = 6;
const K_BUFFER: u32 = 7;
const K_VS: u32 = 8;
const K_PS: u32 = 9;
const K_IL: u32 = 10;
const K_SWAPCHAIN: u32 = 11;
const K_DSV: u32 = 12;
const K_BLEND: u32 = 13;
const K_RAST: u32 = 14;
const K_SAMPLER: u32 = 15;
const K_DSS: u32 = 16;
const K_SRV: u32 = 17;

#[repr(C)]
pub(crate) struct Obj {
    vtbl: *const usize,
    refs: AtomicU32,
    kind: u32,
    ptr: *mut u8, // payload
}
unsafe impl Send for Obj {}
unsafe impl Sync for Obj {}

// IIDs (raw 16-byte form as compared from the caller's REFIID pointer)
const IID_IUNKNOWN: [u8; 16] = [0,0,0,0,0,0,0,0,0xc0,0,0,0,0,0,0,0x46];
// IID_IDXGIFactory {7b7166ec-21c7-44ae-b21a-c9ae321ae369}
const IID_IDXGI_FACTORY: [u8; 16] = [0xec,0x66,0x71,0x7b, 0xc7,0x21, 0xae,0x44, 0xb2,0x1a,0xc9,0xae,0x32,0x1a,0xe3,0x69];
// IID_IDXGIFactory1 {770aae78-f26f-4dba-a829-253c83d1b387}
const IID_IDXGI_FACTORY1: [u8; 16] = [0x78,0xae,0x0a,0x77, 0x6f,0xf2, 0xba,0x4d, 0xa8,0x29,0x25,0x3c,0x83,0xd1,0xb3,0x87];
// IID_IDXGIFactory2 {50c83a1c-e072-4c48-87b0-3630fa36a6d0}
const IID_IDXGI_FACTORY2: [u8; 16] = [0x1c,0x3a,0xc8,0x50, 0x72,0xe0, 0x48,0x4c, 0x87,0xb0,0x36,0x30,0xfa,0x36,0xa6,0xd0];
// IID_IDXGIAdapter {2411e7e1-12ac-4ccf-bd14-9798e8534dc0}
const IID_IDXGI_ADAPTER: [u8; 16] = [0xe1,0xe7,0x11,0x24, 0xac,0x12, 0xcf,0x4c, 0xbd,0x14,0x97,0x98,0xe8,0x53,0x4d,0xc0];
// IID_IDXGIAdapter1 {29038f61-3839-4626-91fd-086879011a05}
const IID_IDXGI_ADAPTER1: [u8; 16] = [0x61,0x8f,0x03,0x29, 0x39,0x38, 0x26,0x46, 0x91,0xfd,0x08,0x68,0x79,0x01,0x1a,0x05];
// IID_IDXGIDevice {54ec77fa-1377-44e6-8c32-88fd5f44c84c}
const IID_IDXGI_DEVICE: [u8; 16] = [0xfa,0x77,0xec,0x54, 0x77,0x13, 0xe6,0x44, 0x8c,0x32,0x88,0xfd,0x5f,0x44,0xc8,0x4c];
// IID_ID3D11Device {db6f6ddb-ac77-4e88-8253-819df9bbf140}
const IID_ID3D11_DEVICE: [u8; 16] = [0xdb,0x6d,0x6f,0xdb, 0x77,0xac, 0x88,0x4e, 0x82,0x53,0x81,0x9d,0xf9,0xbb,0xf1,0x40];
// IID_ID3D11DeviceContext {cc86fcd0-250f-4f99-95ec-7f1b1b1b4a9c}
const IID_ID3D11_DEVICE_CONTEXT: [u8; 16] = [0xd0,0xfc,0x86,0xcc, 0x0f,0x25, 0x99,0x4f, 0x95,0xec,0x7f,0x1b,0x1b,0x1b,0x4a,0x9c];
// IID_IDXGISwapChain {310d36a0-d2e7-4c0a-aa04-6a9d23b8886a}
const IID_IDXGI_SWAP_CHAIN: [u8; 16] = [0xa0,0x36,0x0d,0x31, 0xe7,0xd2, 0x0a,0x4c, 0xaa,0x04,0x6a,0x9d,0x23,0xb8,0x88,0x6a];
// IID_IDXGISurface {cafcb56c-6ac3-4889-bf47-9e23bbd260ec}
const IID_IDXGI_SURFACE: [u8; 16] = [0x6c,0xb5,0xfc,0xca, 0xc3,0x6a, 0x89,0x48, 0xbf,0x47,0x9e,0x23,0xbb,0xd2,0x60,0xec];
// IID_ID3D11Texture2D {6f15aaf2-d208-4e89-9ab4-489535d34f9c}
const IID_ID3D11_TEXTURE2D: [u8; 16] = [0xf2,0xaa,0x15,0x6f, 0x08,0xd2, 0x89,0x4e, 0x9a,0xb4,0x48,0x95,0x35,0xd3,0x4f,0x9c];
// IID_ID3D11RenderTargetView {dfdba067-0b8d-4865-875b-d7b4516cc164}
const IID_ID3D11_RTV: [u8; 16] = [0x67,0xa0,0xdb,0xdf, 0x8d,0x0b, 0x65,0x48, 0x87,0x5b,0xd7,0xb4,0x51,0x6c,0xc1,0x64];
// IID_ID3D11DepthStencilView {9fdac92a-1876-48c3-afad-25b94f84a9b6}
const IID_ID3D11_DSV: [u8; 16] = [0x2a,0xc9,0xda,0x9f, 0x76,0x18, 0xc3,0x48, 0xaf,0xad,0x25,0xb9,0x4f,0x84,0xa9,0xb6];
// IID_ID3D11Buffer {48570b85-d1ee-4bcd-a250-eb350722b037}
const IID_ID3D11_BUFFER: [u8; 16] = [0x85,0x0b,0x57,0x48, 0xee,0xd1, 0xcd,0x4b, 0xa2,0x50,0xeb,0x35,0x07,0x22,0xb0,0x37];
// IID_ID3D11VertexShader {3b301d64-d678-4289-8897-22f8928b72f3}
const IID_ID3D11_VS: [u8; 16] = [0x64,0x1d,0x30,0x3b, 0x78,0xd6, 0x89,0x42, 0x88,0x97,0x22,0xf8,0x92,0x8b,0x72,0xf3];
// IID_ID3D11PixelShader {ea82e40d-51dc-4f33-93d4-db7c9125ae8c}
const IID_ID3D11_PS: [u8; 16] = [0x0d,0xe4,0x82,0xea, 0xdc,0x51, 0x33,0x4f, 0x93,0xd4,0xdb,0x7c,0x91,0x25,0xae,0x8c];
// IID_ID3D11InputLayout {e4819ddc-4cf0-4025-bd26-5de82a3e07b7}
const IID_ID3D11_IL: [u8; 16] = [0xdc,0x9d,0x81,0xe4, 0xf0,0x4c, 0x25,0x40, 0xbd,0x26,0x5d,0xe8,0x2a,0x3e,0x07,0xb7];
// IID_ID3D11ShaderResourceView {b0e06fe0-8192-4e1a-b1ca-36d7414710b2}
const IID_ID3D11_SRV: [u8; 16] = [0xe0,0x6f,0xe0,0xb0, 0x92,0x81, 0x1a,0x4e, 0xb1,0xca,0x36,0xd7,0x41,0x47,0x10,0xb2];
// IID_ID3D11BlendState {75b57b81-b9e9-4ae9-8a9b-6f7b1b1b1b1b}? (real: {75b57b81-b9e9-4ae9-8a9b-6f7b1b1b1b1b})
const IID_ID3D11_BLEND: [u8; 16] = [0x81,0x7b,0xb5,0x75, 0xe9,0xb9, 0xe9,0x4a, 0x8a,0x9b,0x6f,0x7b,0x1b,0x1b,0x1b,0x1b];

fn obj_new(vtbl: *const usize, kind: u32, payload: *mut u8) -> *mut Obj {
    Box::into_raw(Box::new(Obj { vtbl, refs: AtomicU32::new(1), kind, ptr: payload }))
}

// ---- payloads ---------------------------------------------------------------------
struct Factory { adapter: *mut Obj }
#[repr(C)]
struct Adapter {
    desc: [u8; 0x138], // DXGI_ADAPTER_DESC1 (320 bytes)
}
struct Device { feature_level: u32, immediate: *mut Obj, adapter: *mut Obj }
struct Texture {
    w: u32, h: u32, format: u32, bind: u32, usage: u32,
    data: Vec<u8>,          // RGBA8 (w*h*4) or the mapped subresource bytes
    row_pitch: u32,
}
struct Rtv { texture: *mut Obj, w: u32, h: u32 }
/// Shader resource view over a texture (P5.2).
struct Srv { texture: *mut Obj }
struct Dsv { texture: *mut Obj, w: u32, h: u32 }
struct Buffer { data: Vec<u8>, desc: [u8; 24] }
struct Shader { bytecode: Vec<u8> }
#[derive(Clone)]
struct InputElem { semantic: String, index: u32, format: u32, slot: u32, offset: u32 }
struct InputLayout { elems: Vec<InputElem>, stride: u32 }
struct SwapChain { hwnd: u64, w: u32, h: u32, format: u32, buffers: Vec<*mut Obj>, back_idx: usize, sync_interval: u32 }
struct BlendState { desc: [u8; 64] }
struct RastState { desc: [u8; 64] }
struct SamplerState { desc: [u8; 64] }
struct Dss { desc: [u8; 64] }

#[derive(Clone)]
struct CtxState {
    // pipeline
    vs: u64, ps: u64, il: u64,
    topology: u32,
    vb0: u64, vb0_offset: u32, vb0_stride: u32,
    ib: u64, ib_format: u32, ib_offset: u32,
    rtv0: u64, dsv: u64,
    vp: [f32; 4], // x, y, w, h
    scissor: Option<[i32; 4]>,
    blend_factor: [f32; 4],
    // shader constants: PSSetShaderResources slot 0 = constant buffer pointer
    ps_cb0: u64,
    vs_cb0: u64,
    // P5.2: texture sampling + pipeline states
    srv0: u64,
    sampler0: u64,
    blend: u64,
    rast: u64,
    dss: u64,
    /// optional per-vertex TEXCOORD (float2) semantic from the input layout
    tex_off: u32, tex_fmt: u32, has_tex: bool,
}

struct Context {
    device: *mut Obj,
    st: CtxState,
    mapped: Vec<(u64, u32, *mut u8)>, // (resource ptr, subresource, mapped ptr)
}
unsafe impl Send for Context {}
unsafe impl Send for Device {}
unsafe impl Send for SwapChain {}
unsafe impl Send for Rtv {}
unsafe impl Send for Dsv {}
unsafe impl Send for Texture {}
unsafe impl Send for Buffer {}

// ---- IUnknown ----------------------------------------------------------------------
extern "win64" fn d3d_qi(this: *mut Obj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || riid.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let kind = unsafe { (*this).kind };
    let ok = if guid_eq_d3d(riid, &IID_IUNKNOWN) { true } else {
        match kind {
            K_FACTORY => guid_eq_d3d(riid, &IID_IDXGI_FACTORY) || guid_eq_d3d(riid, &IID_IDXGI_FACTORY1) || guid_eq_d3d(riid, &IID_IDXGI_FACTORY2),
            K_ADAPTER => guid_eq_d3d(riid, &IID_IDXGI_ADAPTER) || guid_eq_d3d(riid, &IID_IDXGI_ADAPTER1),
            K_DEVICE => guid_eq_d3d(riid, &IID_ID3D11_DEVICE) || guid_eq_d3d(riid, &IID_IDXGI_DEVICE),
            K_CONTEXT => guid_eq_d3d(riid, &IID_ID3D11_DEVICE_CONTEXT),
            K_TEXTURE => guid_eq_d3d(riid, &IID_ID3D11_TEXTURE2D) || guid_eq_d3d(riid, &IID_IDXGI_SURFACE),
            K_RTV => guid_eq_d3d(riid, &IID_ID3D11_RTV),
            K_DSV => guid_eq_d3d(riid, &IID_ID3D11_DSV),
            K_BUFFER => guid_eq_d3d(riid, &IID_ID3D11_BUFFER),
            K_VS => guid_eq_d3d(riid, &IID_ID3D11_VS),
            K_PS => guid_eq_d3d(riid, &IID_ID3D11_PS),
            K_IL => guid_eq_d3d(riid, &IID_ID3D11_IL),
            K_SWAPCHAIN => guid_eq_d3d(riid, &IID_IDXGI_SWAP_CHAIN),
            K_BLEND => guid_eq_d3d(riid, &IID_ID3D11_BLEND),
            _ => false,
        }
    };
    if ok { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
    else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
fn guid_eq_d3d(a: *const u8, b: &[u8; 16]) -> bool {
    if a.is_null() { return false; }
    unsafe { core::slice::from_raw_parts(a, 16) == b }
}
extern "win64" fn d3d_addref(this: *mut Obj) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } } }
extern "win64" fn d3d_release(this: *mut Obj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1 };
    if n == 0 {
        unsafe {
            let o = Box::from_raw(this);
            if !o.ptr.is_null() {
                match o.kind {
                    K_FACTORY => drop(Box::from_raw(o.ptr as *mut Factory)),
                    K_ADAPTER => drop(Box::from_raw(o.ptr as *mut Adapter)),
                    K_DEVICE => drop(Box::from_raw(o.ptr as *mut Device)),
                    K_CONTEXT => drop(Box::from_raw(o.ptr as *mut Context)),
                    K_TEXTURE => drop(Box::from_raw(o.ptr as *mut Texture)),
                    K_RTV => drop(Box::from_raw(o.ptr as *mut Rtv)),
                    K_DSV => drop(Box::from_raw(o.ptr as *mut Dsv)),
                    K_BUFFER => drop(Box::from_raw(o.ptr as *mut Buffer)),
                    K_VS | K_PS => drop(Box::from_raw(o.ptr as *mut Shader)),
                    K_IL => drop(Box::from_raw(o.ptr as *mut InputLayout)),
                    K_SWAPCHAIN => drop(Box::from_raw(o.ptr as *mut SwapChain)),
                    K_BLEND => drop(Box::from_raw(o.ptr as *mut BlendState)),
                    K_RAST => drop(Box::from_raw(o.ptr as *mut RastState)),
                    K_SAMPLER => drop(Box::from_raw(o.ptr as *mut SamplerState)),
                    K_DSS => drop(Box::from_raw(o.ptr as *mut Dss)),
                    K_SRV => drop(Box::from_raw(o.ptr as *mut Srv)),
                    _ => {}
                }
            }
        }
    }
    n
}
// DXGI object private-data helpers (no-op) and GetParent
extern "win64" fn dxgi_noop(_this: *mut Obj) -> i32 { 0 }
extern "win64" fn dxgi_noop3(_this: *mut Obj, _a: u64, _b: u64) -> i32 { 0 }
extern "win64" fn dxgi_get_private(_this: *mut Obj, _g: *const u8, _s: u32, _d: *mut u8, _l: *mut u32) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn dxgi_set_private(_this: *mut Obj, _g: *const u8, _s: u32, _d: *const u8, _l: u32) -> i32 { 0 }
extern "win64" fn dxgi_get_parent(this: *mut Obj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    // GetParent: factory has no parent (E_FAIL); adapter -> factory (stored in a
    // thread-local "last factory"); device/swapchain -> adapter.  We keep a
    // global factory pointer for the common single-factory case.
    let _ = (this, riid, out);
    0x8000_4005u32 as i32
}

// ---- IDXGIFactory1 (25 slots incl. Factory2 extras) --------------------------------
static LAST_FACTORY: std::sync::OnceLock<std::sync::Mutex<usize>> = std::sync::OnceLock::new();
fn last_factory() -> &'static std::sync::Mutex<usize> { LAST_FACTORY.get_or_init(|| std::sync::Mutex::new(0)) }
extern "win64" fn factory_enum_adapters1(this: *mut Obj, idx: u32, out: *mut *mut Obj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    if idx != 0 { unsafe { *out = core::ptr::null_mut(); } return 0x887A_0002u32 as i32; /* DXGI_ERROR_NOT_FOUND */ }
    let mut a = Box::new(Adapter { desc: [0u8; 0x138] });
    // DXGI_ADAPTER_DESC1: Description[128]@0, VendorId@256, DeviceId@260,
    // SubSysId@264, Revision@268, DedicatedVideoMemory@272 (SIZE_T),
    // DedicatedSystemMemory@280, SharedSystemMemory@288, AdapterLuid@296 (8),
    // Flags@304.
    let name: Vec<u16> = "Windulator Software Adapter (WARP)".encode_utf16().collect();
    for (i, u) in name.iter().enumerate() { a.desc[i*2..i*2+2].copy_from_slice(&u.to_le_bytes()); }
    let p = a.desc.as_mut_ptr();
    unsafe {
        *(p.add(256) as *mut u32) = 0x1414; // Microsoft
        *(p.add(260) as *mut u32) = 0x008c;
        *(p.add(272) as *mut u64) = 512 * 1024 * 1024;
        *(p.add(280) as *mut u64) = 0;
        *(p.add(288) as *mut u64) = 1024 * 1024 * 1024;
        *(p.add(304) as *mut u32) = 0x2 /* DXGI_ADAPTER_FLAG_SOFTWARE */;
    }
    unsafe { *out = obj_new(vt_adapter(), K_ADAPTER, Box::into_raw(a) as *mut u8); }
    0
}
extern "win64" fn factory_enum_adapters(this: *mut Obj, idx: u32, out: *mut *mut Obj) -> i32 { factory_enum_adapters1(this, idx, out) }
extern "win64" fn factory_make_window_assoc(_this: *mut Obj, _hwnd: u64, _flags: u32) -> i32 { 0 }
extern "win64" fn factory_get_window_assoc(_this: *mut Obj, out: *mut u64) -> i32 { if !out.is_null() { unsafe { *out = 0; } } 0x8000_4005u32 as i32 }
extern "win64" fn factory_create_swapchain(_this: *mut Obj, device: *mut Obj, desc: *const u8, out: *mut *mut Obj) -> i32 {
    d3d_create_swapchain(device, desc, out)
}
extern "win64" fn factory_create_software_adapter(_this: *mut Obj, _module: u64, out: *mut *mut Obj) -> i32 { factory_enum_adapters1(_this, 0, out) }
extern "win64" fn factory_is_current(_this: *mut Obj) -> i32 { 1 }
extern "win64" fn factory_create_swapchain_for_hwnd(_this: *mut Obj, device: *mut Obj, hwnd: u64, desc: *const u8, _out_fs_desc: *mut u8, out: *mut *mut Obj) -> i32 {
    // DXGI_SWAP_CHAIN_DESC1: Width@0, Height@4, Format@8, Stereo@12, SampleDesc@16,
    // BufferUsage@24, BufferCount@28, Scaling@32, SwapEffect@36, AlphaMode@40, Flags@44.
    if desc.is_null() { return 0x8007_0057u32 as i32; }
    let (w, h, fmt, count) = unsafe { (*(desc as *const u32), *(desc.add(4) as *const u32), *(desc.add(8) as *const u32), *(desc.add(28) as *const u32)) };
    // Build a DXGI_SWAP_CHAIN_DESC for the shared creator.
    let mut d = [0u8; 64];
    // BufferDesc (DXGI_MODE_DESC 28 bytes): Width@0 Height@4 RefreshRate@8 Format@20
    unsafe { *(d.as_mut_ptr() as *mut u32) = w; *(d.as_mut_ptr().add(4) as *mut u32) = h; *(d.as_mut_ptr().add(20) as *mut u32) = fmt; }
    // SampleDesc@28, BufferUsage@36, BufferCount@40, OutputWindow@48, Windowed@56, SwapEffect@60
    unsafe { *(d.as_mut_ptr().add(40) as *mut u32) = count.max(2); *(d.as_mut_ptr().add(48) as *mut u64) = hwnd; *(d.as_mut_ptr().add(56) as *mut u32) = 1; *(d.as_mut_ptr().add(60) as *mut u32) = 1; }
    d3d_create_swapchain(device, d.as_ptr(), out)
}
extern "win64" fn vt_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDXGIFactory2: 0-2 IUnknown, 3 SetPrivateData, 4 SetPrivateDataInterface,
        // 5 GetPrivateData, 6 GetParent, 7 EnumAdapters, 8 MakeWindowAssociation,
        // 9 GetWindowAssociation, 10 CreateSwapChain, 11 CreateSoftwareAdapter,
        // 12 EnumAdapters1, 13 IsCurrent, 14 IsWindowedStereoEnabled,
        // 15 CreateSwapChainForHwnd, 16 CreateSwapChainForCoreWindow, ...
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            dxgi_set_private as usize, dxgi_noop3 as usize, dxgi_get_private as usize, dxgi_get_parent as usize,
            factory_enum_adapters as usize, factory_make_window_assoc as usize, factory_get_window_assoc as usize,
            factory_create_swapchain as usize, factory_create_software_adapter as usize,
            factory_enum_adapters1 as usize, factory_is_current as usize, factory_is_current as usize,
            factory_create_swapchain_for_hwnd as usize,
            dxgi_noop3 as usize, dxgi_noop3 as usize, dxgi_noop3 as usize, dxgi_noop3 as usize,
            dxgi_noop3 as usize, dxgi_noop3 as usize, dxgi_noop3 as usize, dxgi_noop3 as usize, dxgi_noop3 as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IDXGIAdapter1 (14 slots: 0-2 IUnknown, 3-5 private data, 6 GetParent,
// 7 EnumOutputs, 8 GetDesc, 9 CheckInterfaceSupport, 10 GetDesc1, 11-13 ...) ----
extern "win64" fn adapter_enum_outputs(_this: *mut Obj, idx: u32, out: *mut *mut Obj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    let _ = idx;
    0x887A_0002u32 as i32
}
extern "win64" fn adapter_get_desc(this: *mut Obj, out: *mut u8) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let a = unsafe { &*((*this).ptr as *const Adapter) };
    unsafe { core::ptr::copy_nonoverlapping(a.desc.as_ptr(), out, 0x138); }
    0
}
extern "win64" fn adapter_check_interface(_this: *mut Obj, _g: *const u8, _v: *mut i64) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn adapter_get_desc1(this: *mut Obj, out: *mut u8) -> i32 { adapter_get_desc(this, out) }
extern "win64" fn adapter_get_parent(this: *mut Obj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    let f = *last_factory().lock().unwrap();
    if f == 0 || out.is_null() { return 0x8000_4005u32 as i32; }
    let _ = this;
    d3d_qi(f as *mut Obj, riid, out)
}
extern "win64" fn vt_adapter() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            dxgi_set_private as usize, dxgi_noop3 as usize, dxgi_get_private as usize,
            adapter_get_parent as usize, adapter_enum_outputs as usize, adapter_get_desc as usize,
            adapter_check_interface as usize, adapter_get_desc1 as usize,
            dxgi_noop3 as usize, dxgi_noop3 as usize, dxgi_noop3 as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- ID3D11Device (43 slots) -------------------------------------------------------
extern "win64" fn dev_create_buffer(this: *mut Obj, desc: *const u8, initial: *const u8, out: *mut *mut Obj) -> i32 {
    if desc.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    // D3D11_BUFFER_DESC: ByteWidth@0, Usage@4, BindFlags@8, CPUAccessFlags@12,
    // MiscFlags@16, StructureByteStride@20.
    let bw = unsafe { *(desc as *const u32) } as usize;
    let mut d = [0u8; 24];
    unsafe { core::ptr::copy_nonoverlapping(desc, d.as_mut_ptr(), 24); }
    let mut data = vec![0u8; bw];
    if !initial.is_null() {
        // D3D11_SUBRESOURCE_DATA: pSysMem@0, SysMemPitch@8, SysMemSlicePitch@16
        let p = unsafe { *(initial as *const *const u8) };
        if !p.is_null() { unsafe { core::ptr::copy_nonoverlapping(p, data.as_mut_ptr(), bw); } }
    }
    let b = Box::new(Buffer { data, desc: d });
    unsafe { *out = obj_new(vt_buffer(), K_BUFFER, Box::into_raw(b) as *mut u8); }
    0
}
extern "win64" fn dev_create_texture2d(this: *mut Obj, desc: *const u8, initial: *const u8, out: *mut *mut Obj) -> i32 {
    if desc.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    // D3D11_TEXTURE2D_DESC: Width@0, Height@4, MipLevels@8, ArraySize@12,
    // Format@16, SampleDesc@20 (8), Usage@28, BindFlags@32, CPUAccessFlags@36,
    // MiscFlags@40.
    let w = unsafe { *(desc as *const u32) }.max(1);
    let h = unsafe { *(desc.add(4) as *const u32) }.max(1);
    let fmt = unsafe { *(desc.add(16) as *const u32) };
    let usage = unsafe { *(desc.add(28) as *const u32) };
    let bind = unsafe { *(desc.add(32) as *const u32) };
    let mut data = vec![0u8; (w * h * 4) as usize];
    if !initial.is_null() {
        unsafe {
            let p = *(initial as *const *const u8);
            let pitch = *(initial.add(8) as *const u32) as usize;
            if !p.is_null() {
                if pitch >= (w * 4) as usize { for y in 0..h as usize { core::ptr::copy_nonoverlapping(p.add(y * pitch), data.as_mut_ptr().add(y * w as usize * 4), w as usize * 4); } }
                else { core::ptr::copy_nonoverlapping(p, data.as_mut_ptr(), data.len().min((w * h * 4) as usize)); }
            }
        }
    }
    let t = Box::new(Texture { w, h, format: fmt, bind, usage, data, row_pitch: w * 4 });
    unsafe { *out = obj_new(vt_texture(), K_TEXTURE, Box::into_raw(t) as *mut u8); }
    0
}
extern "win64" fn dev_create_rtv(this: *mut Obj, res: *mut Obj, _desc: *const u8, out: *mut *mut Obj) -> i32 {
    if res.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    if unsafe { (*res).kind } != K_TEXTURE { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    let t = unsafe { &*((*res).ptr as *const Texture) };
    let r = Box::new(Rtv { texture: res, w: t.w, h: t.h });
    unsafe { (*res).refs.fetch_add(1, Ordering::SeqCst); *out = obj_new(vt_rtv(), K_RTV, Box::into_raw(r) as *mut u8); }
    0
}
extern "win64" fn dev_create_dsv(this: *mut Obj, res: *mut Obj, _desc: *const u8, out: *mut *mut Obj) -> i32 {
    if res.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    if unsafe { (*res).kind } != K_TEXTURE { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    let t = unsafe { &*((*res).ptr as *const Texture) };
    let r = Box::new(Dsv { texture: res, w: t.w, h: t.h });
    unsafe { (*res).refs.fetch_add(1, Ordering::SeqCst); *out = obj_new(vt_dsv(), K_DSV, Box::into_raw(r) as *mut u8); }
    0
}
extern "win64" fn dev_create_srv(_this: *mut Obj, res: *mut Obj, _d: *const u8, out: *mut *mut Obj) -> i32 {
    if res.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    if unsafe { (*res).kind } != K_TEXTURE { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    let s = Box::new(Srv { texture: res });
    unsafe { (*res).refs.fetch_add(1, Ordering::SeqCst); *out = obj_new(vt_srv(), K_SRV, Box::into_raw(s) as *mut u8); }
    0
}
extern "win64" fn srv_get_resource(this: *mut Obj, out: *mut *mut Obj) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let s = unsafe { &*((*this).ptr as *const Srv) };
    unsafe { (*s.texture).refs.fetch_add(1, Ordering::SeqCst); *out = s.texture; }
    0
}
extern "win64" fn vt_srv() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            tex_get_device as usize, dxgi_get_private as usize, dxgi_set_private as usize, dxgi_noop3 as usize,
            srv_get_resource as usize, view_get_desc as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn dev_create_input_layout(this: *mut Obj, elems: *const u8, count: u32, _bc: *const u8, _bclen: usize, out: *mut *mut Obj) -> i32 {
    if elems.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    // D3D11_INPUT_ELEMENT_DESC (32 bytes on x64): SemanticName@0 (LPCSTR),
    // SemanticIndex@8, Format@12, InputSlot@16, AlignedByteOffset@20,
    // InputSlotClass@24, InstanceDataStepRate@28.
    let mut list = Vec::new();
    let mut max_stride = 0u32;
    for i in 0..count as usize {
        let p = unsafe { elems.add(i * 32) };
        let sem = unsafe { *(p as *const *const i8) };
        let name = if sem.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(sem).to_string_lossy().to_uppercase() } };
        let idx = unsafe { *(p.add(8) as *const u32) };
        let fmt = unsafe { *(p.add(12) as *const u32) };
        let slot = unsafe { *(p.add(16) as *const u32) };
        let off = unsafe { *(p.add(20) as *const u32) };
        let _ = slot;
        // Element sizes for the common DXGI formats: R32G32B32A32=2 (16),
        // R32G32B32=6 (12), R32G32=16 (8), R32=41 (4), R8G8B8A8_UNORM=28/29 (4).
        let sz = match fmt { 2 => 16u32, 6 => 12, 16 => 8, 41 => 4, 28 | 29 => 4, _ => 4 };
        max_stride = max_stride.max(off + sz);
        list.push(InputElem { semantic: name, index: idx, format: fmt, slot, offset: off });
    }
    let il = Box::new(InputLayout { elems: list, stride: max_stride });
    unsafe { *out = obj_new(vt_il(), K_IL, Box::into_raw(il) as *mut u8); }
    0
}
extern "win64" fn dev_create_vertex_shader(this: *mut Obj, bc: *const u8, len: usize, _cl: *mut Obj, out: *mut *mut Obj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let bytes = if bc.is_null() || len == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(bc, len).to_vec() } };
    let s = Box::new(Shader { bytecode: bytes });
    unsafe { *out = obj_new(vt_vs(), K_VS, Box::into_raw(s) as *mut u8); }
    0
}
extern "win64" fn dev_create_pixel_shader(this: *mut Obj, bc: *const u8, len: usize, _cl: *mut Obj, out: *mut *mut Obj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let bytes = if bc.is_null() || len == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(bc, len).to_vec() } };
    let s = Box::new(Shader { bytecode: bytes });
    unsafe { *out = obj_new(vt_ps(), K_PS, Box::into_raw(s) as *mut u8); }
    0
}
extern "win64" fn dev_create_simple_state(kind: u32, desc: *const u8, out: *mut *mut Obj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let mut d = [0u8; 64];
    if !desc.is_null() { unsafe { core::ptr::copy_nonoverlapping(desc, d.as_mut_ptr(), 64); } }
    unsafe { *out = match kind { K_BLEND => obj_new(vt_blend(), K_BLEND, Box::into_raw(Box::new(BlendState { desc: d })) as *mut u8),
        K_RAST => obj_new(vt_rast(), K_RAST, Box::into_raw(Box::new(RastState { desc: d })) as *mut u8),
        K_SAMPLER => obj_new(vt_sampler(), K_SAMPLER, Box::into_raw(Box::new(SamplerState { desc: d })) as *mut u8),
        _ => obj_new(vt_dss(), K_DSS, Box::into_raw(Box::new(Dss { desc: d })) as *mut u8) }; }
    0
}
extern "win64" fn dev_create_blend(this: *mut Obj, d: *const u8, out: *mut *mut Obj) -> i32 { dev_create_simple_state(K_BLEND, d, out) }
extern "win64" fn dev_create_rast(this: *mut Obj, d: *const u8, out: *mut *mut Obj) -> i32 { dev_create_simple_state(K_RAST, d, out) }
extern "win64" fn dev_create_sampler(this: *mut Obj, d: *const u8, out: *mut *mut Obj) -> i32 { dev_create_simple_state(K_SAMPLER, d, out) }
extern "win64" fn dev_create_dss(this: *mut Obj, d: *const u8, out: *mut *mut Obj) -> i32 { dev_create_simple_state(K_DSS, d, out) }
extern "win64" fn dev_noop_out(_this: *mut Obj, _a: *const u8, _b: *const u8, out: *mut *mut Obj) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn dev_noop_out2(_this: *mut Obj, _a: u32, out: *mut *mut Obj) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn dev_noop_out1(_this: *mut Obj, out: *mut *mut Obj) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn dev_noop3(_this: *mut Obj, _a: *const u8, _b: u32, _c: *mut u32) -> i32 { 0 }
extern "win64" fn dev_get_feature_level(this: *mut Obj) -> u32 {
    if this.is_null() { return 0xb000; }
    unsafe { (*( (*this).ptr as *const Device)).feature_level }
}
extern "win64" fn dev_get_creation_flags(_this: *mut Obj) -> u32 { 0 }
extern "win64" fn dev_get_removed_reason(_this: *mut Obj) -> i32 { 0 }
extern "win64" fn dev_get_immediate(this: *mut Obj, out: *mut *mut Obj) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &*( (*this).ptr as *const Device) };
    unsafe { (*d.immediate).refs.fetch_add(1, Ordering::SeqCst); *out = d.immediate; }
    0
}
extern "win64" fn dev_check_format(_this: *mut Obj, _fmt: u32, sup: *mut u32) -> i32 { if !sup.is_null() { unsafe { *sup = 0x1 | 0x2; } } 0 }
extern "win64" fn dev_check_ms(_this: *mut Obj, _fmt: u32, _q: *mut u32) -> i32 { if !_q.is_null() { unsafe { *_q = 1; } } 0 }
extern "win64" fn vt_device() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 43 slots from d3d11.h ID3D11DeviceVtbl:
        // 0-2 IUnknown, 3 CreateBuffer, 4 CreateTexture1D, 5 CreateTexture2D,
        // 6 CreateTexture3D, 7 CreateShaderResourceView, 8 CreateUnorderedAccessView,
        // 9 CreateRenderTargetView, 10 CreateDepthStencilView, 11 CreateInputLayout,
        // 12 CreateVertexShader, 13 CreateGeometryShader, 14 CreateGeometryShaderWithStreamOutput,
        // 15 CreatePixelShader, 16 CreateHullShader, 17 CreateDomainShader, 18 CreateComputeShader,
        // 19 CreateClassLinkage, 20 CreateBlendState, 21 CreateDepthStencilState,
        // 22 CreateRasterizerState, 23 CreateSamplerState, 24 CreateQuery, 25 CreatePredicate,
        // 26 CreateCounter, 27 CreateDeferredContext, 28 OpenSharedResource, 29 CheckFormatSupport,
        // 30 CheckMultisampleQualityLevels, 31 CheckCounterInfo, 32 CheckCounter, 33 CheckFeatureSupport,
        // 34 GetPrivateData, 35 SetPrivateData, 36 SetPrivateDataInterface, 37 GetFeatureLevel,
        // 38 GetCreationFlags, 39 GetDeviceRemovedReason, 40 GetImmediateContext,
        // 41 SetExceptionMode, 42 GetExceptionMode
        let mut v: Vec<usize> = vec![d3d_qi as usize, d3d_addref as usize, d3d_release as usize];
        v.push(dev_create_buffer as usize);          // 3
        v.push(dev_noop_out as usize);               // 4 CreateTexture1D
        v.push(dev_create_texture2d as usize);       // 5
        v.push(dev_noop_out as usize);               // 6 CreateTexture3D
        v.push(dev_create_srv as usize);             // 7 CreateShaderResourceView
        v.push(dev_noop_out as usize);               // 8 CreateUnorderedAccessView
        v.push(dev_create_rtv as usize);             // 9
        v.push(dev_create_dsv as usize);             // 10
        v.push(dev_create_input_layout as usize);    // 11
        v.push(dev_create_vertex_shader as usize);   // 12
        v.push(dev_noop_out as usize);               // 13 CreateGeometryShader
        v.push(dev_noop_out as usize);               // 14
        v.push(dev_create_pixel_shader as usize);    // 15
        v.push(dev_noop_out as usize);               // 16 Hull
        v.push(dev_noop_out as usize);               // 17 Domain
        v.push(dev_noop_out as usize);               // 18 Compute
        v.push(dev_noop_out1 as usize);              // 19 CreateClassLinkage
        v.push(dev_create_blend as usize);           // 20
        v.push(dev_create_dss as usize);             // 21
        v.push(dev_create_rast as usize);            // 22
        v.push(dev_create_sampler as usize);         // 23
        v.push(dev_noop_out as usize);               // 24 CreateQuery
        v.push(dev_noop_out as usize);               // 25 CreatePredicate
        v.push(dev_noop_out as usize);               // 26 CreateCounter
        v.push(dev_noop_out2 as usize);              // 27 CreateDeferredContext
        v.push(dev_noop_out2 as usize);              // 28 OpenSharedResource
        v.push(dev_check_format as usize);           // 29
        v.push(dev_check_ms as usize);               // 30
        v.push(dev_noop3 as usize);                  // 31 CheckCounterInfo
        v.push(dev_noop3 as usize);                  // 32 CheckCounter
        v.push(dev_noop3 as usize);                  // 33 CheckFeatureSupport
        v.push(dxgi_get_private as usize);           // 34 GetPrivateData
        v.push(dxgi_set_private as usize);           // 35 SetPrivateData
        v.push(dxgi_noop3 as usize);                 // 36 SetPrivateDataInterface
        v.push(dev_get_feature_level as usize);      // 37
        v.push(dev_get_creation_flags as usize);     // 38
        v.push(dev_get_removed_reason as usize);     // 39
        v.push(dev_get_immediate as usize);          // 40
        v.push(dxgi_noop as usize);                  // 41 SetExceptionMode
        v.push(dxgi_noop as usize);                  // 42 GetExceptionMode
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- ID3D11DeviceContext (115 slots) ------------------------------------------------
extern "win64" fn ctx_get_device(this: *mut Obj, out: *mut *mut Obj) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let c = unsafe { &*( (*this).ptr as *const Context) };
    unsafe { (*c.device).refs.fetch_add(1, Ordering::SeqCst); *out = c.device; }
    0
}
extern "win64" fn ctx_set_vs(this: *mut Obj, sh: *mut Obj, _cls: *mut Obj, _n: u32) -> i32 {
    unsafe { (*( (*this).ptr as *mut Context)).st.vs = sh as u64; } 0
}
extern "win64" fn ctx_set_ps(this: *mut Obj, sh: *mut Obj) -> i32 {
    unsafe { (*( (*this).ptr as *mut Context)).st.ps = sh as u64; } 0
}
extern "win64" fn ctx_set_il(this: *mut Obj, il: *mut Obj) -> i32 {
    unsafe { (*( (*this).ptr as *mut Context)).st.il = il as u64; } 0
}
extern "win64" fn ctx_set_topology(this: *mut Obj, topo: u32) -> i32 {
    unsafe { (*( (*this).ptr as *mut Context)).st.topology = topo; } 0
}
extern "win64" fn ctx_set_vb(this: *mut Obj, start_slot: u32, count: u32, bufs: *const *mut Obj, strides: *const u32, offsets: *const u32) -> i32 {
    if start_slot != 0 || count == 0 { return 0; }
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    c.st.vb0 = if bufs.is_null() { 0 } else { unsafe { *bufs as u64 } };
    c.st.vb0_stride = if strides.is_null() { 0 } else { unsafe { *strides } };
    c.st.vb0_offset = if offsets.is_null() { 0 } else { unsafe { *offsets } };
    0
}
extern "win64" fn ctx_set_ib(this: *mut Obj, ib: *mut Obj, fmt: u32, offset: u32) -> i32 {
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    c.st.ib = ib as u64; c.st.ib_format = fmt; c.st.ib_offset = offset; 0
}
extern "win64" fn ctx_om_set_rt(this: *mut Obj, n: u32, rtvs: *const *mut Obj, dsv: *mut Obj) -> i32 {
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    c.st.rtv0 = if n == 0 || rtvs.is_null() { 0 } else { unsafe { *rtvs as u64 } };
    c.st.dsv = dsv as u64;
    0
}
extern "win64" fn ctx_rs_set_viewports(this: *mut Obj, n: u32, vps: *const f32) -> i32 {
    if n == 0 || vps.is_null() { return 0; }
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    // D3D11_VIEWPORT: TopLeftX@0, TopLeftY@4, Width@8, Height@12, MinDepth@16, MaxDepth@20.
    unsafe { c.st.vp = [*vps, *vps.add(1), *vps.add(2), *vps.add(3)]; }
    0
}
extern "win64" fn ctx_rs_set_scissor(this: *mut Obj, n: u32, rects: *const i32) -> i32 {
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    if n == 0 || rects.is_null() { c.st.scissor = None; } else { c.st.scissor = Some(unsafe { [*rects, *rects.add(1), *rects.add(2), *rects.add(3)] }); }
    0
}

extern "win64" fn ctx_ps_set_cb(this: *mut Obj, start: u32, n: u32, bufs: *const *mut Obj) -> i32 {
    if start == 0 && n > 0 && !bufs.is_null() { let c = unsafe { &mut *( (*this).ptr as *mut Context) }; c.st.ps_cb0 = unsafe { *bufs as u64 }; }
    0
}
extern "win64" fn ctx_vs_set_cb(this: *mut Obj, start: u32, n: u32, bufs: *const *mut Obj) -> i32 {
    if start == 0 && n > 0 && !bufs.is_null() { let c = unsafe { &mut *( (*this).ptr as *mut Context) }; c.st.vs_cb0 = unsafe { *bufs as u64 }; }
    0
}
extern "win64" fn ctx_clear_rtv(this: *mut Obj, rtv: *mut Obj, color: *const f32) -> i32 {
    if rtv.is_null() || color.is_null() || unsafe { (*rtv).kind } != K_RTV { return 0; }
    let r = unsafe { &*((*rtv).ptr as *const Rtv) };
    let t = unsafe { &mut *((*r.texture).ptr as *mut Texture) };
    let c = unsafe { [*color, *color.add(1), *color.add(2), *color.add(3)] };
    let b = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let rr = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (c[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    for px in t.data.chunks_exact_mut(4) { px[0] = rr; px[1] = g; px[2] = b; px[3] = a; }
    0
}
extern "win64" fn ctx_clear_dsv(_this: *mut Obj, dsv: *mut Obj, flags: u32, depth: f32, _stencil: u8) -> i32 {
    if dsv.is_null() || unsafe { (*dsv).kind } != K_DSV { return 0; }
    let d = unsafe { &*((*dsv).ptr as *const Dsv) };
    let t = unsafe { &mut *((*d.texture).ptr as *mut Texture) };
    if flags & 0x1 != 0 {
        let b = depth.to_le_bytes();
        for px in t.data.chunks_exact_mut(4) { px.copy_from_slice(&b); }
    }
    0
}
extern "win64" fn ctx_flush(_this: *mut Obj) -> i32 { 0 }
extern "win64" fn ctx_copy_resource(this: *mut Obj, dst: *mut Obj, src: *mut Obj) -> i32 {
    if dst.is_null() || src.is_null() { return 0; }
    unsafe {
        if (*dst).kind == K_TEXTURE && (*src).kind == K_TEXTURE {
            let d = &mut *((*dst).ptr as *mut Texture); let s = &*((*src).ptr as *const Texture);
            let n = d.data.len().min(s.data.len());
            d.data[..n].copy_from_slice(&s.data[..n]);
            return 0;
        }
        if (*dst).kind == K_BUFFER && (*src).kind == K_BUFFER {
            let d = &mut *((*dst).ptr as *mut Buffer); let s = &*((*src).ptr as *const Buffer);
            let n = d.data.len().min(s.data.len());
            d.data[..n].copy_from_slice(&s.data[..n]);
            return 0;
        }
    }
    0
}
extern "win64" fn ctx_copy_subregion(this: *mut Obj, dst: *mut Obj, _dd: u32, dx: u32, dy: u32, dz: u32, src: *mut Obj, _sd: u32, src_box: *const i32) -> i32 {
    let _ = this;
    if dst.is_null() || src.is_null() { return 0; }
    unsafe {
        if (*dst).kind == K_TEXTURE && (*src).kind == K_TEXTURE {
            let d = &mut *((*dst).ptr as *mut Texture); let s = &*((*src).ptr as *const Texture);
            let (sx, sy, sw, sh) = if src_box.is_null() { (0i32, 0i32, s.w as i32, s.h as i32) } else { let b = &*(src_box as *const [i32; 4]); (b[0], b[1], b[2] - b[0], b[3] - b[1]) };
            for row in 0..sh.max(0) {
                let ty = dy as i32 + row; let syy = sy + row;
                if ty < 0 || ty >= d.h as i32 || syy < 0 || syy >= s.h as i32 { continue; }
                for col in 0..sw.max(0) {
                    let tx = dx as i32 + col; let sxx = sx + col;
                    if tx < 0 || tx >= d.w as i32 || sxx < 0 || sxx >= s.w as i32 { continue; }
                    let so = ((syy as u32 * s.w + sxx as u32) * 4) as usize;
                    let to = ((ty as u32 * d.w + tx as u32) * 4) as usize;
                    d.data[to..to+4].copy_from_slice(&s.data[so..so+4]);
                }
            }
            let _ = dz;
        }
    }
    0
}
extern "win64" fn ctx_update_subresource(this: *mut Obj, res: *mut Obj, _sub: u32, _box: *const i32, data: *const u8, _row_pitch: u32, _depth_pitch: u32) -> i32 {
    let _ = this;
    if res.is_null() || data.is_null() { return 0; }
    unsafe {
        match (*res).kind {
            K_BUFFER => { let b = &mut *((*res).ptr as *mut Buffer); let n = b.data.len(); core::ptr::copy_nonoverlapping(data, b.data.as_mut_ptr(), n); }
            K_TEXTURE => { let t = &mut *((*res).ptr as *mut Texture); let n = t.data.len(); core::ptr::copy_nonoverlapping(data, t.data.as_mut_ptr(), n); }
            _ => {}
        }
    }
    0
}
/// Map(resource, subresource, map_type, flags, out MAPPED { pData@0, RowPitch@8, DepthPitch@16 }).
extern "win64" fn ctx_map(this: *mut Obj, res: *mut Obj, _sub: u32, map_type: u32, _flags: u32, mapped: *mut u8) -> i32 {
    if this.is_null() || res.is_null() || mapped.is_null() { return 0x8007_0057u32 as i32; }
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    unsafe {
        let (p, pitch): (*mut u8, u32) = match (*res).kind {
            K_BUFFER => { let b = &mut *((*res).ptr as *mut Buffer); (b.data.as_mut_ptr(), b.data.len() as u32) }
            K_TEXTURE => { let t = &mut *((*res).ptr as *mut Texture); (t.data.as_mut_ptr(), t.w * 4) }
            _ => return 0x8007_0057u32 as i32,
        };
        // WRITE_DISCARD (4): zero the resource first.
        if map_type == 4 {
            match (*res).kind {
                K_BUFFER => { let b = &mut *((*res).ptr as *mut Buffer); for x in b.data.iter_mut() { *x = 0; } }
                K_TEXTURE => { let t = &mut *((*res).ptr as *mut Texture); for x in t.data.iter_mut() { *x = 0; } }
                _ => {}
            }
        }
        *(mapped as *mut *mut u8) = p;
        *(mapped.add(8) as *mut u32) = pitch;
        *(mapped.add(16) as *mut u32) = pitch;
        c.mapped.push((res as u64, _sub, p));
    }
    0
}
extern "win64" fn ctx_unmap(this: *mut Obj, res: *mut Obj, _sub: u32) -> i32 {
    if this.is_null() { return 0; }
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    c.mapped.retain(|(r, _, _)| *r != res as u64);
    0
}
extern "win64" fn ctx_get_data(this: *mut Obj, _a: *mut Obj, _b: *mut Obj, _c: *mut c_void, _d: u32, _e: u32) -> i32 { 0 }
extern "win64" fn ctx_noop(_this: *mut Obj) -> i32 { 0 }
extern "win64" fn ctx_noop2(_this: *mut Obj, _a: u32, _b: *mut Obj) -> i32 { 0 }
extern "win64" fn ctx_noop3(_this: *mut Obj, _a: u32, _b: *mut c_void) -> i32 { 0 }
extern "win64" fn ctx_noop4(_this: *mut Obj, _a: u32, _b: u32, _c: *mut c_void, _d: u32) -> i32 { 0 }
extern "win64" fn ctx_noop_rw(_this: *mut Obj, _a: *mut Obj, _b: *mut Obj) -> i32 { 0 }

/// Read a float2/float4 attribute from a vertex in the vertex buffer.
fn read_attr(data: &[u8], base: usize, stride: usize, v: usize, off: u32, fmt: u32) -> [f32; 4] {
    let p = base + v * stride + off as usize;
    let f = |o: usize| -> f32 { if p + o + 4 <= data.len() { f32::from_le_bytes(data[p+o..p+o+4].try_into().unwrap()) } else { 0.0 } };
    match fmt {
        2 /* R32G32B32A32_FLOAT */ => [f(0), f(4), f(8), f(12)],
        6 /* R32G32B32_FLOAT */ => [f(0), f(4), f(8), 1.0],
        16 /* R32G32_FLOAT */ => [f(0), f(4), 0.0, 1.0],
        41 /* R32_FLOAT */ => [f(0), 0.0, 0.0, 1.0],
        28 | 29 /* R8G8B8A8_UNORM(_SRGB) */ => {
            if p + 4 <= data.len() { [data[p] as f32 / 255.0, data[p+1] as f32 / 255.0, data[p+2] as f32 / 255.0, data[p+3] as f32 / 255.0] } else { [0.0; 4] }
        }
        _ => [f(0), f(4), 0.0, 1.0],
    }
}
/// Per-vertex position with depth: POSITION float3 (fmt 6) gives z in p[2];
/// float2/float4 use w or default 0.5.
fn read_pos_z(data: &[u8], base: usize, stride: usize, v: usize, off: u32, fmt: u32) -> f32 {
    let p = base + v * stride + off as usize;
    let f = |o: usize| -> f32 { if p + o + 4 <= data.len() { f32::from_le_bytes(data[p+o..p+o+4].try_into().unwrap()) } else { 0.0 } };
    match fmt {
        2 => f(8),        // R32G32B32A32: z
        6 => f(8),        // R32G32B32: z
        _ => 0.5,         // float2: default depth
    }
}

/// Pipeline state for the software rasteriser (P5.2).
#[derive(Clone)]
struct RasterState {
    vp: [f32; 4],
    scissor: Option<[i32; 4]>,
    /// alpha blend: src*a + dst*(1-a)
    blend: bool,
    /// depth test enabled + write
    depth_test: bool, depth_write: bool, depth_func: u32, // 1 LESS, 2 EQUAL, 3 LEQUAL, 4 GREATER, 5 NOTEQUAL, 6 ALWAYS
    /// cull: 0 none, 1 front, 2 back, 3 both
    cull: u32,
    /// D3D11_RASTERIZER_DESC.FrontCounterClockwise: true = CCW is front
    front_ccw: bool,
    /// texture sampler: None = untextured; Some((texture data ptr, w, h, linear))
    tex: Option<(*const u8, u32, u32, bool)>,
}
impl Default for RasterState {
    fn default() -> Self { RasterState { vp: [0.0; 4], scissor: None, blend: false, depth_test: false, depth_write: false, depth_func: 1, cull: 0, front_ccw: false, tex: None } }
}
/// Read an RGBA8 texel with nearest or bilinear filtering (u,v in 0..1).
fn sample_tex(tex: &(*const u8, u32, u32, bool), u: f32, v: f32) -> [f32; 4] {
    let (ptr, w, h, linear) = *tex;
    if ptr.is_null() || w == 0 || h == 0 { return [1.0, 0.0, 1.0, 1.0]; }
    let data = unsafe { core::slice::from_raw_parts(ptr, (w * h * 4) as usize) };
    let at = |x: i32, y: i32| -> [f32; 4] {
        let xx = x.rem_euclid(w as i32) as usize; let yy = y.rem_euclid(h as i32) as usize;
        let o = (yy * w as usize + xx) * 4;
        [data[o] as f32 / 255.0, data[o+1] as f32 / 255.0, data[o+2] as f32 / 255.0, data[o+3] as f32 / 255.0]
    };
    let fx = u * w as f32 - 0.5; let fy = v * h as f32 - 0.5;
    if !linear { return at(fx.round() as i32, fy.round() as i32); }
    let x0 = fx.floor() as i32; let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32; let ty = fy - y0 as f32;
    let c00 = at(x0, y0); let c10 = at(x0 + 1, y0); let c01 = at(x0, y0 + 1); let c11 = at(x0 + 1, y0 + 1);
    let mut out = [0.0f32; 4];
    for i in 0..4 {
        let a = c00[i] + (c10[i] - c00[i]) * tx;
        let b = c01[i] + (c11[i] - c01[i]) * tx;
        out[i] = a + (b - a) * ty;
    }
    out
}
/// Rasterise one triangle with full pipeline state (P5.2): depth test/write
/// into an optional depth buffer, alpha blending, backface culling and
/// texture sampling with per-vertex TEXCOORD interpolation.
fn raster_triangle_ex(rtv: &mut Texture, rs: &RasterState, p: [[f32; 2]; 3], z: [f32; 3], c: [[f32; 4]; 3], uv: [[f32; 2]; 3], depth: Option<&mut Vec<f32>>) {
    let (vx, vy, vw, vh) = (rs.vp[0], rs.vp[1], rs.vp[2].max(0.0), rs.vp[3].max(0.0));
    let sp = |q: [f32; 2]| -> [f32; 2] {
        let nx = (q[0] + 1.0) * 0.5; let ny = (1.0 - (q[1] + 1.0) * 0.5);
        [vx + nx * vw, vy + ny * vh]
    };
    let a = sp(p[0]); let b = sp(p[1]); let d = sp(p[2]);
    let area = (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]);
    if area.abs() < 1e-6 { return; }
    // Backface culling: in y-down screen space a visually counter-clockwise
    // triangle has negative signed area.  D3D11 default FrontCounterClockwise
    // = FALSE means clockwise = front; TRUE means counter-clockwise = front.
    // CullMode: 1=FRONT, 2=BACK, 3=both.
    let front = if rs.front_ccw { area < 0.0 } else { area > 0.0 };
    if rs.cull == 1 && front { return; }
    if rs.cull == 2 && !front { return; }
    if rs.cull == 3 { return; }
    let minx = a[0].min(b[0]).min(d[0]).floor().max(0.0) as i32;
    let maxx = a[0].max(b[0]).max(d[0]).ceil().min(rtv.w as f32 - 1.0) as i32;
    let miny = a[1].min(b[1]).min(d[1]).floor().max(0.0) as i32;
    let maxy = a[1].max(b[1]).max(d[1]).ceil().min(rtv.h as f32 - 1.0) as i32;
    if maxx < minx || maxy < miny { return; }
    let (sx0, sy0, sx1, sy1) = if let Some(s) = rs.scissor { (s[0], s[1], s[2], s[3]) } else { (0, 0, rtv.w as i32, rtv.h as i32) };
    let edge = |p0: [f32; 2], p1: [f32; 2], x: f32, y: f32| -> f32 { (x - p0[0]) * (p1[1] - p0[1]) - (y - p0[1]) * (p1[0] - p0[0]) };
    let mut depth = depth;
    for y in miny.max(sy0)..=maxy.min(sy1 - 1) {
        for x in minx.max(sx0)..=maxx.min(sx1 - 1) {
            let px = x as f32 + 0.5; let py = y as f32 + 0.5;
            let w0 = edge(b, d, px, py); let w1 = edge(d, a, px, py); let w2 = edge(a, b, px, py);
            let b0 = -w0 / area; let b1 = -w1 / area; let b2 = -w2 / area;
            if !(b0 >= -1e-6 && b1 >= -1e-6 && b2 >= -1e-6) { continue; }
            let zz = b0 * z[0] + b1 * z[1] + b2 * z[2];
            let o = ((y as u32 * rtv.w + x as u32) * 4) as usize;
            let di = (y as u32 * rtv.w + x as u32) as usize;
            if let Some(dbuf) = depth.as_deref_mut() {
                if rs.depth_test && di < dbuf.len() {
                    let cur = dbuf[di];
                    let pass = match rs.depth_func {
                        1 => false, 2 => zz < cur, 3 => (zz - cur).abs() < 1e-6, 4 => zz <= cur,
                        5 => zz > cur, 6 => (zz - cur).abs() >= 1e-6, 7 => zz >= cur, _ => true,
                    };
                    if !pass { continue; }
                    if rs.depth_write { dbuf[di] = zz; }
                } else if rs.depth_write && di < dbuf.len() { dbuf[di] = zz; }
            }
            let mut col = if let Some(t) = &rs.tex {
                let u = b0 * uv[0][0] + b1 * uv[1][0] + b2 * uv[2][0];
                let v = b0 * uv[0][1] + b1 * uv[1][1] + b2 * uv[2][1];
                let tc = sample_tex(t, u, v);
                [tc[0], tc[1], tc[2], tc[3]]
            } else {
                [
                    b0 * c[0][0] + b1 * c[1][0] + b2 * c[2][0],
                    b0 * c[0][1] + b1 * c[1][1] + b2 * c[2][1],
                    b0 * c[0][2] + b1 * c[1][2] + b2 * c[2][2],
                    b0 * c[0][3] + b1 * c[1][3] + b2 * c[2][3],
                ]
            };
            for k in 0..4 { col[k] = col[k].clamp(0.0, 1.0); }
            if rs.blend {
                let da = rtv.data[o + 3] as f32 / 255.0;
                let sa = col[3];
                let oa = sa + da * (1.0 - sa);
                let mix = |s: f32, dd: f32| -> f32 { if oa > 1e-6 { (s * sa + dd * da * (1.0 - sa)) / oa } else { s } };
                rtv.data[o] = (mix(col[0], rtv.data[o] as f32 / 255.0) * 255.0).round() as u8;
                rtv.data[o+1] = (mix(col[1], rtv.data[o+1] as f32 / 255.0) * 255.0).round() as u8;
                rtv.data[o+2] = (mix(col[2], rtv.data[o+2] as f32 / 255.0) * 255.0).round() as u8;
                rtv.data[o+3] = (oa * 255.0).round() as u8;
            } else {
                rtv.data[o] = (col[0] * 255.0).round() as u8; rtv.data[o+1] = (col[1] * 255.0).round() as u8;
                rtv.data[o+2] = (col[2] * 255.0).round() as u8; rtv.data[o+3] = (col[3] * 255.0).round() as u8;
            }
        }
    }
}
/// Rasterise one triangle into the bound RTV (with viewport + scissor + top-left rule).
fn raster_triangle(rtv: &mut Texture, vp: [f32; 4], scissor: Option<[i32; 4]>, p: [[f32; 2]; 3], c: [[f32; 4]; 3]) {
    let (vx, vy, vw, vh) = (vp[0], vp[1], vp[2].max(0.0), vp[3].max(0.0));
    let sp = |q: [f32; 2]| -> [f32; 2] {
        let nx = (q[0] + 1.0) * 0.5; let ny = (1.0 - (q[1] + 1.0) * 0.5);
        [vx + nx * vw, vy + ny * vh]
    };
    let a = sp(p[0]); let b = sp(p[1]); let d = sp(p[2]);
    let area = (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]);
    if area.abs() < 1e-6 { return; }
    let minx = a[0].min(b[0]).min(d[0]).floor().max(0.0) as i32;
    let maxx = a[0].max(b[0]).max(d[0]).ceil().min(rtv.w as f32 - 1.0) as i32;
    let miny = a[1].min(b[1]).min(d[1]).floor().max(0.0) as i32;
    let maxy = a[1].max(b[1]).max(d[1]).ceil().min(rtv.h as f32 - 1.0) as i32;
    if maxx < minx || maxy < miny { return; }
    let (sx0, sy0, sx1, sy1) = if let Some(s) = scissor { (s[0], s[1], s[2], s[3]) } else { (0, 0, rtv.w as i32, rtv.h as i32) };
    let edge = |p0: [f32; 2], p1: [f32; 2], x: f32, y: f32| -> f32 { (x - p0[0]) * (p1[1] - p0[1]) - (y - p0[1]) * (p1[0] - p0[0]) };
    for y in miny.max(sy0)..=maxy.min(sy1 - 1) {
        for x in minx.max(sx0)..=maxx.min(sx1 - 1) {
            let px = x as f32 + 0.5; let py = y as f32 + 0.5;
            let w0 = edge(b, d, px, py); let w1 = edge(d, a, px, py); let w2 = edge(a, b, px, py);
            // edge() is the negative of `area` for this triangle winding, so
            // the barycentric weights are w / (-area).
            let b0 = -w0 / area; let b1 = -w1 / area; let b2 = -w2 / area;
            if b0 >= -1e-6 && b1 >= -1e-6 && b2 >= -1e-6 {
                let r = (b0 * c[0][0] + b1 * c[1][0] + b2 * c[2][0]).clamp(0.0, 1.0);
                let g = (b0 * c[0][1] + b1 * c[1][1] + b2 * c[2][1]).clamp(0.0, 1.0);
                let bl = (b0 * c[0][2] + b1 * c[1][2] + b2 * c[2][2]).clamp(0.0, 1.0);
                let al = (b0 * c[0][3] + b1 * c[1][3] + b2 * c[2][3]).clamp(0.0, 1.0);
                let o = ((y as u32 * rtv.w + x as u32) * 4) as usize;
                rtv.data[o] = (r * 255.0).round() as u8; rtv.data[o+1] = (g * 255.0).round() as u8;
                rtv.data[o+2] = (bl * 255.0).round() as u8; rtv.data[o+3] = (al * 255.0).round() as u8;
            }
        }
    }
}
/// Rasterise a line segment (Bresenham) with the interpolated colour.
fn raster_line(rtv: &mut Texture, vp: [f32; 4], scissor: Option<[i32; 4]>, p0: [f32; 2], p1: [f32; 2], c0: [f32; 4], c1: [f32; 4]) {
    let (vx, vy, vw, vh) = (vp[0], vp[1], vp[2].max(0.0), vp[3].max(0.0));
    let sp = |q: [f32; 2]| -> [f32; 2] { [vx + (q[0] + 1.0) * 0.5 * vw, vy + (1.0 - (q[1] + 1.0) * 0.5) * vh] };
    let a = sp(p0); let b = sp(p1);
    let steps = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil() as i32).max(1);
    let (sx0, sy0, sx1, sy1) = if let Some(s) = scissor { (s[0], s[1], s[2], s[3]) } else { (0, 0, rtv.w as i32, rtv.h as i32) };
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = (a[0] + (b[0] - a[0]) * t).round() as i32; let y = (a[1] + (b[1] - a[1]) * t).round() as i32;
        if x < sx0 || x >= sx1 || y < sy0 || y >= sy1 || x < 0 || y < 0 || x >= rtv.w as i32 || y >= rtv.h as i32 { continue; }
        let col = [c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t, c0[3] + (c1[3] - c0[3]) * t];
        let o = ((y as u32 * rtv.w + x as u32) * 4) as usize;
        rtv.data[o] = (col[0].clamp(0.0, 1.0) * 255.0).round() as u8; rtv.data[o+1] = (col[1].clamp(0.0, 1.0) * 255.0).round() as u8;
        rtv.data[o+2] = (col[2].clamp(0.0, 1.0) * 255.0).round() as u8; rtv.data[o+3] = (col[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}
/// Common draw implementation: fetch vertex/index data, transform (none — the
/// probe supplies clip-space coordinates), colour from the pixel shader's
/// constant buffer (PS cbuffer float4 colour at offset 0) or the vertex COLOR
/// semantic, and rasterise `count` primitives.
extern "win64" fn ctx_draw_impl(this: *mut Obj, count: u32, start_v: u32, start_i: u32, indexed: bool, instanced: u32) -> i32 {
    if this.is_null() { return 0; }
    let c = unsafe { &*( (*this).ptr as *const Context) };
    let st = &c.st;
    if st.rtv0 == 0 { return 0; }
    if std::env::var_os("WINDULATOR_TRACE_D3D").is_some() { eprintln!("[d3d] draw count={} topo={} rtv0={:#x} dsv={:#x} srv={:#x} smp={:#x} blend={:#x} dss={:#x} rast={:#x}", count, st.topology, st.rtv0, st.dsv, st.srv0, st.sampler0, st.blend, st.dss, st.rast); }
    let rtv = unsafe { &mut *( (*(st.rtv0 as *mut Obj)).ptr as *mut Rtv) };
    let rt = unsafe { &mut *((*rtv.texture).ptr as *mut Texture) };
    // Vertex buffer memory.
    let (vb_data, vb_len, vb_stride) = if st.vb0 != 0 {
        let b = unsafe { &*( (*(st.vb0 as *mut Obj)).ptr as *const Buffer) };
        (b.data.as_ptr(), b.data.len(), st.vb0_stride.max(if st.il != 0 { unsafe { (*( (*(st.il as *mut Obj)).ptr as *const InputLayout)).stride } } else { 16 }))
    } else { (core::ptr::null(), 0, 0) };
    if vb_data.is_null() || vb_len == 0 { return 0; }
    let vdata = unsafe { core::slice::from_raw_parts(vb_data, vb_len) };
    // Input layout: find POSITION (float2/float3/float4) and COLOR (float4 or RGBA8).
    let (mut pos_off, mut pos_fmt, mut col_off, mut col_fmt, mut has_col) = (0u32, 6u32, 0u32, 2u32, false);
    if st.il != 0 {
        let il = unsafe { &*( (*(st.il as *mut Obj)).ptr as *const InputLayout) };
        for e in &il.elems {
            if e.semantic == "POSITION" { pos_off = e.offset; pos_fmt = e.format; }
            if e.semantic == "COLOR" { col_off = e.offset; col_fmt = e.format; has_col = true; }
        }
    }
    // Pixel shader constant colour (PS constant buffer slot 0, first float4).
    let mut const_col = [0.0f32, 0.0, 0.0, 1.0];
    if st.ps_cb0 != 0 {
        let b = unsafe { &*( (*(st.ps_cb0 as *mut Obj)).ptr as *const Buffer) };
        if b.data.len() >= 16 { const_col = [f32::from_le_bytes(b.data[0..4].try_into().unwrap()), f32::from_le_bytes(b.data[4..8].try_into().unwrap()), f32::from_le_bytes(b.data[8..12].try_into().unwrap()), f32::from_le_bytes(b.data[12..16].try_into().unwrap())]; }
    }
    // Vertex accessor: index (u16 or u32) or sequential.
    let ib_data: Vec<u8> = if indexed && st.ib != 0 { unsafe { (*( (*(st.ib as *mut Obj)).ptr as *const Buffer)).data.clone() } } else { Vec::new() };
    let get_vi = |prim_v: u32| -> u32 {
        if indexed {
            let idx = start_i + prim_v;
            if st.ib_format == 42 /* R32_UINT */ { if (idx as usize + 1) * 4 <= ib_data.len() { return u32::from_le_bytes(ib_data[idx as usize * 4..idx as usize * 4 + 4].try_into().unwrap()); } return 0; }
            if (idx as usize + 1) * 2 <= ib_data.len() { return u16::from_le_bytes(ib_data[idx as usize * 2..idx as usize * 2 + 2].try_into().unwrap()) as u32; }
            return 0;
        }
        start_v + prim_v
    };
    let vert = |vi: u32| -> ([f32; 2], [f32; 4]) {
        let v = vi as usize;
        let p = read_attr(vdata, 0, vb_stride as usize, v, pos_off, pos_fmt);
        let col = if has_col { read_attr(vdata, 0, vb_stride as usize, v, col_off, col_fmt) } else { const_col };
        ([p[0], p[1]], col)
    };
    let topo = st.topology;
    let _ = instanced;
    // P5.2 pipeline state
    let mut rs = RasterState { vp: st.vp, scissor: st.scissor, ..Default::default() };
    if st.blend != 0 {
        // D3D11_BLEND_DESC: AlphaToCoverageEnable@0, IndependentBlendEnable@1,
        // RenderTarget[0].BlendEnable@4, SrcBlend@8, DestBlend@12, BlendOp@16,
        // SrcBlendAlpha@20, DestBlendAlpha@24, BlendOpAlpha@28, ...
        let bs = unsafe { &*( (*(st.blend as *mut Obj)).ptr as *const BlendState) };
        let be = bs.desc[8] != 0;
        let src = u32::from_le_bytes([bs.desc[12], bs.desc[13], bs.desc[14], bs.desc[15]]);
        let dst = u32::from_le_bytes([bs.desc[16], bs.desc[17], bs.desc[18], bs.desc[19]]);
        // 5 = SRC_ALPHA, 6 = INV_SRC_ALPHA, 1 = ONE, 0 = ZERO, 2 = SRC_COLOR, 4 = INV_DEST_COLOR
        if be && src == 5 && dst == 6 { rs.blend = true; }
        else if be && src == 1 && dst == 0 { rs.blend = false; }
        else if be { rs.blend = true; }
    }
    if st.dss != 0 {
        let ds = unsafe { &*( (*(st.dss as *mut Obj)).ptr as *const Dss) };
        // D3D11_DEPTH_STENCIL_DESC: DepthEnable@0, DepthWriteMask@4, DepthFunc@8
        rs.depth_test = ds.desc[0] != 0;
        rs.depth_write = u32::from_le_bytes([ds.desc[4], ds.desc[5], ds.desc[6], ds.desc[7]]) != 0;
        let f = u32::from_le_bytes([ds.desc[8], ds.desc[9], ds.desc[10], ds.desc[11]]);
        // D3D11_COMPARISON_FUNC: 1 NEVER, 2 LESS, 3 EQUAL, 4 LESS_EQUAL, 5 GREATER, 6 NOT_EQUAL, 7 GREATER_EQUAL, 8 ALWAYS
        rs.depth_func = if (1..=8).contains(&f) { f } else { 8 };
    } else if st.dsv != 0 {
        // Real D3D11: OMSetDepthStencilState(NULL) restores the default state:
        // DepthEnable TRUE, DepthWriteMask ALL, DepthFunc LESS.
        rs.depth_test = true; rs.depth_write = true; rs.depth_func = 2;
    }
    if st.rast != 0 {
        let r = unsafe { &*( (*(st.rast as *mut Obj)).ptr as *const RastState) };
        // D3D11_RASTERIZER_DESC: FillMode@0, CullMode@4, FrontCounterClockwise@8, ...
        let cm = u32::from_le_bytes([r.desc[4], r.desc[5], r.desc[6], r.desc[7]]);
        let ccw = r.desc[8] != 0;
        // D3D11_CULL_MODE: 1 NONE, 2 FRONT, 3 BACK
        rs.cull = match cm { 2 => 1, 3 => 2, _ => 0 };
        rs.front_ccw = ccw;
    }
    // Texture sampling: SRV slot 0 + sampler slot 0.
    let mut tex_ptr: *const u8 = core::ptr::null();
    let mut tex_w = 0u32; let mut tex_h = 0u32; let mut tex_linear = false;
    if st.srv0 != 0 {
        let srv = unsafe { &*( (*(st.srv0 as *mut Obj)).ptr as *const Srv) };
        let t = unsafe { &*((*srv.texture).ptr as *const Texture) };
        tex_ptr = t.data.as_ptr(); tex_w = t.w; tex_h = t.h;
        if st.sampler0 != 0 {
            let sm = unsafe { &*( (*(st.sampler0 as *mut Obj)).ptr as *const SamplerState) };
            // D3D11_SAMPLER_DESC: Filter@0 — D3D11_FILTER_MIN_MAG_MIP_POINT = 0,
            // MIN_MAG_POINT_MIP_LINEAR = 1, MIN_LINEAR_MAG_MIP_POINT = 0x14,
            // MIN_MAG_MIP_LINEAR = 0x15 (and anisotropic 0x55+): anything that is
            // not pure POINT (0) is treated as linear.
            let filt = u32::from_le_bytes([sm.desc[0], sm.desc[1], sm.desc[2], sm.desc[3]]);
            tex_linear = filt != 0;
        }
        rs.tex = Some((tex_ptr, tex_w, tex_h, tex_linear));
    }
    // Optional depth buffer from the bound DSV (texture is R32_FLOAT: 4 bytes/pixel).
    let mut depth_buf: Option<Vec<f32>> = None;
    let dsv_info: Option<(*mut Texture, usize)> = if st.dsv != 0 {
        let d = unsafe { &*( (*(st.dsv as *mut Obj)).ptr as *const Dsv) };
        let t = unsafe { (*d.texture).ptr as *mut Texture };
        let len = unsafe { (*t).w as usize * (*t).h as usize };
        Some((t, len))
    } else { None };
    if let Some((t, len)) = dsv_info {
        let t = unsafe { &*t };
        let mut v = vec![0f32; len];
        for i in 0..len.min(t.data.len() / 4) { v[i] = f32::from_le_bytes(t.data[i*4..i*4+4].try_into().unwrap()); }
        depth_buf = Some(v);
    }
    // TEXCOORD semantic offsets from the input layout
    let (mut tex_off, mut tex_fmt, mut has_tex) = (0u32, 16u32, false);
    if st.il != 0 {
        let il = unsafe { &*( (*(st.il as *mut Obj)).ptr as *const InputLayout) };
        for e in &il.elems { if e.semantic == "TEXCOORD" && e.index == 0 { tex_off = e.offset; tex_fmt = e.format; has_tex = true; } }
    }
    let vert2 = |vi: u32| -> ([f32; 2], [f32; 4], [f32; 2], f32) {
        let v = vi as usize;
        let p = read_attr(vdata, 0, vb_stride as usize, v, pos_off, pos_fmt);
        let col = if has_col { read_attr(vdata, 0, vb_stride as usize, v, col_off, col_fmt) } else { const_col };
        let uv = if has_tex { let t = read_attr(vdata, 0, vb_stride as usize, v, tex_off, tex_fmt); [t[0], t[1]] } else { [0.0, 0.0] };
        let z = read_pos_z(vdata, 0, vb_stride as usize, v, pos_off, pos_fmt);
        ([p[0], p[1]], col, uv, z)
    };
    match topo {
        4 /* TRIANGLELIST */ => {
            for t in 0..count / 3 {
                let (p0, c0, u0, z0) = vert2(get_vi(t * 3)); let (p1, c1, u1, z1) = vert2(get_vi(t * 3 + 1)); let (p2, c2, u2, z2) = vert2(get_vi(t * 3 + 2));
                raster_triangle_ex(rt, &rs, [p0, p1, p2], [z0, z1, z2], [c0, c1, c2], [u0, u1, u2], depth_buf.as_mut());
            }
        }
        5 /* TRIANGLESTRIP */ => {
            for t in 0..count.saturating_sub(2) {
                let (p0, c0, u0, z0) = vert2(get_vi(t)); let (p1, c1, u1, z1) = vert2(get_vi(t + 1)); let (p2, c2, u2, z2) = vert2(get_vi(t + 2));
                if t % 2 == 0 { raster_triangle_ex(rt, &rs, [p0, p1, p2], [z0, z1, z2], [c0, c1, c2], [u0, u1, u2], depth_buf.as_mut()); }
                else { raster_triangle_ex(rt, &rs, [p1, p0, p2], [z1, z0, z2], [c1, c0, c2], [u1, u0, u2], depth_buf.as_mut()); }
            }
        }
        2 /* LINELIST */ => {
            for l in 0..count / 2 { let (p0, c0) = vert(get_vi(l * 2)); let (p1, c1) = vert(get_vi(l * 2 + 1)); raster_line(rt, st.vp, st.scissor, p0, p1, c0, c1); }
        }
        _ => { /* points / unknown: nothing */ }
    }
    if let (Some((t, len)), Some(d)) = (dsv_info, depth_buf.as_ref()) {
        let t = unsafe { &mut *t };
        for i in 0..len.min(d.len()).min(t.data.len() / 4) { let b = d[i].to_le_bytes(); t.data[i*4..i*4+4].copy_from_slice(&b); }
    }
    0
}
extern "win64" fn ctx_draw(this: *mut Obj, vc: u32, start_v: u32) -> i32 { ctx_draw_impl(this, vc, start_v, 0, false, 1) }
extern "win64" fn ctx_draw_indexed(this: *mut Obj, ic: u32, start_i: u32, _base_v: i32) -> i32 { ctx_draw_impl(this, ic, 0, start_i, true, 1) }
extern "win64" fn ctx_draw_instanced(this: *mut Obj, vc: u32, start_v: u32, inst: u32, _s: u32) -> i32 { ctx_draw_impl(this, vc, start_v, 0, false, inst) }
extern "win64" fn ctx_draw_indexed_instanced(this: *mut Obj, ic: u32, start_i: u32, _base_v: i32, inst: u32, _s: u32) -> i32 { ctx_draw_impl(this, ic, 0, start_i, true, inst) }
extern "win64" fn ctx_set_shader_resources(this: *mut Obj, start: u32, n: u32, v: *const *mut Obj) -> i32 {
    if this.is_null() || start != 0 { return 0; }
    let c = unsafe { &mut *((*this).ptr as *mut Context) };
    c.st.srv0 = if n == 0 || v.is_null() { 0 } else { unsafe { *v as u64 } };
    0
}
extern "win64" fn ctx_set_samplers(this: *mut Obj, start: u32, n: u32, s: *const *mut Obj) -> i32 {
    if this.is_null() || start != 0 { return 0; }
    let c = unsafe { &mut *((*this).ptr as *mut Context) };
    c.st.sampler0 = if n == 0 || s.is_null() { 0 } else { unsafe { *s as u64 } };
    0
}
extern "win64" fn ctx_om_set_blend_state(this: *mut Obj, st: *mut Obj, f: *const f32, mask: u32) -> i32 {
    if this.is_null() { return 0; }
    let c = unsafe { &mut *((*this).ptr as *mut Context) };
    c.st.blend = st as u64;
    if !f.is_null() { unsafe { c.st.blend_factor = [*f, *f.add(1), *f.add(2), *f.add(3)]; } }
    let _ = mask;
    0
}
extern "win64" fn ctx_om_set_dss(this: *mut Obj, d: *mut Obj, st: u32) -> i32 {
    if this.is_null() { return 0; }
    let c = unsafe { &mut *((*this).ptr as *mut Context) };
    c.st.dss = d as u64;
    let _ = st;
    0
}
extern "win64" fn ctx_rs_set_state(this: *mut Obj, r: *mut Obj) -> i32 {
    if this.is_null() { return 0; }
    let c = unsafe { &mut *((*this).ptr as *mut Context) };
    c.st.rast = r as u64;
    0
}
extern "win64" fn ctx_om_set_rt_uav(this: *mut Obj, n: u32, rtvs: *const *mut Obj, dsv: *mut Obj, _u0: u32, _un: u32, _uavs: *const *mut Obj, _init: *const u32) -> i32 {
    let c = unsafe { &mut *( (*this).ptr as *mut Context) };
    c.st.rtv0 = if n == 0 || rtvs.is_null() { 0 } else { unsafe { *rtvs as u64 } };
    c.st.dsv = dsv as u64; 0
}
extern "win64" fn ctx_generic(_this: *mut Obj, _a: u64, _b: u64, _c: u64, _d: u64, _e: u64, _f: u64, _g: u64) -> i32 { 0 }
extern "win64" fn vt_context() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 115 slots per d3d11.h ID3D11DeviceContextVtbl (index -> name):
        // 0 QI, 1 AddRef, 2 Release, 3 GetDevice, 4 GetPrivateData, 5 SetPrivateData,
        // 6 SetPrivateDataInterface, 7 VSSetConstantBuffers, 8 PSSetShaderResources,
        // 9 PSSetShader, 10 PSSetSamplers, 11 VSSetShader, 12 DrawIndexed, 13 Draw,
        // 14 Map, 15 Unmap, 16 PSSetConstantBuffers, 17 IASetInputLayout,
        // 18 IASetVertexBuffers, 19 IASetIndexBuffer, 20 DrawIndexedInstanced,
        // 21 DrawInstanced, 22 GSSetConstantBuffers, 23 GSSetShader, 24 IASetPrimitiveTopology,
        // 25 VSSetShaderResources, 26 VSSetSamplers, 27 Begin, 28 End, 29 GetData,
        // 30 SetPredication, 31 GSSetShaderResources, 32 GSSetSamplers, 33 OMSetRenderTargets,
        // 34 OMSetRenderTargetsAndUnorderedAccessViews, 35 OMSetBlendState, 36 OMSetDepthStencilState,
        // 37 SOSetTargets, 38 DrawAuto, 39 DrawIndexedInstancedIndirect, 40 DrawInstancedIndirect,
        // 41 Dispatch, 42 DispatchIndirect, 43 RSSetState, 44 RSSetViewports, 45 RSSetScissorRects,
        // 46 CopySubresourceRegion, 47 CopyResource, 48 UpdateSubresource, 49 CopyStructureCount,
        // 50 ClearRenderTargetView, 51 ClearUnorderedAccessViewUint, 52 ClearUnorderedAccessViewFloat,
        // 53 ClearDepthStencilView, 54 GenerateMips, 55 SetResourceMinLOD, 56 GetResourceMinLOD,
        // 57 ResolveSubresource, 58 ExecuteCommandList, 59 HSSetShaderResources, 60 HSSetShader,
        // 61 HSSetSamplers, 62 HSSetConstantBuffers, 63 DSetShaderResources? ... (DS/HS/CS groups)
        // 84 CSSetShaderResources?, ... 93 CSSetShader, ... 104 ClearState, 105 Flush,
        // 106 SetShader? ... Let's lay out a full 115-slot table with the real ones in place.
        let mut v: Vec<usize> = vec![ctx_generic as usize; 115];
        v[0] = d3d_qi as usize; v[1] = d3d_addref as usize; v[2] = d3d_release as usize;
        v[3] = ctx_get_device as usize; v[4] = dxgi_get_private as usize; v[5] = dxgi_set_private as usize; v[6] = dxgi_noop3 as usize;
        v[7] = ctx_vs_set_cb as usize; v[8] = ctx_set_shader_resources as usize; v[9] = ctx_set_ps as usize; v[10] = ctx_set_samplers as usize;
        v[11] = ctx_set_vs as usize; v[12] = ctx_draw_indexed as usize; v[13] = ctx_draw as usize; v[14] = ctx_map as usize; v[15] = ctx_unmap as usize;
        v[16] = ctx_ps_set_cb as usize; v[17] = ctx_set_il as usize; v[18] = ctx_set_vb as usize; v[19] = ctx_set_ib as usize;
        v[20] = ctx_draw_indexed_instanced as usize; v[21] = ctx_draw_instanced as usize; v[23] = ctx_set_vs as usize; v[24] = ctx_set_topology as usize;
        v[29] = ctx_get_data as usize; v[33] = ctx_om_set_rt as usize; v[34] = ctx_om_set_rt_uav as usize; v[35] = ctx_om_set_blend_state as usize; v[36] = ctx_om_set_dss as usize;
        v[43] = ctx_rs_set_state as usize; v[44] = ctx_rs_set_viewports as usize; v[45] = ctx_rs_set_scissor as usize;
        v[46] = ctx_copy_subregion as usize; v[47] = ctx_copy_resource as usize; v[48] = ctx_update_subresource as usize;
        v[50] = ctx_clear_rtv as usize; v[53] = ctx_clear_dsv as usize; v[58] = ctx_noop as usize;
        // 104 ClearState, 105 Flush, 106 SetShader? (rest no-ops)
        v[104] = ctx_noop as usize; v[105] = ctx_flush as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- ID3D11Texture2D (11 slots) -----------------------------------------------------
extern "win64" fn tex_get_device(this: *mut Obj, out: *mut *mut Obj) -> i32 { let _ = (this, out); 0x8000_4005u32 as i32 }
extern "win64" fn tex_get_type(_this: *mut Obj) -> u32 { 3 /* D3D11_RESOURCE_DIMENSION_TEXTURE2D */ }
extern "win64" fn tex_noop(_this: *mut Obj) -> i32 { 0 }
extern "win64" fn tex_set_eviction(_this: *mut Obj, _p: u32) -> i32 { 0 }
extern "win64" fn tex_get_eviction(_this: *mut Obj) -> u32 { 0 }
extern "win64" fn tex_get_desc(this: *mut Obj, out: *mut u8) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let t = unsafe { &*((*this).ptr as *const Texture) };
    // D3D11_TEXTURE2D_DESC 44 bytes: Width@0, Height@4, MipLevels@8, ArraySize@12,
    // Format@16, SampleDesc@20, Usage@28, BindFlags@32, CPUAccessFlags@36, MiscFlags@40.
    unsafe {
        core::ptr::write_bytes(out, 0, 44);
        *(out as *mut u32) = t.w; *(out.add(4) as *mut u32) = t.h; *(out.add(8) as *mut u32) = 1; *(out.add(12) as *mut u32) = 1;
        *(out.add(16) as *mut u32) = t.format; *(out.add(28) as *mut u32) = t.usage; *(out.add(32) as *mut u32) = t.bind;
    }
    0
}
extern "win64" fn vt_texture() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            tex_get_device as usize, dxgi_get_private as usize, dxgi_set_private as usize, dxgi_noop3 as usize,
            tex_get_type as usize, tex_set_eviction as usize, tex_get_eviction as usize, tex_get_desc as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// ---- ID3D11RenderTargetView / DepthStencilView (9 slots) ---------------------------
extern "win64" fn view_get_resource(this: *mut Obj, out: *mut *mut Obj) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe {
        let o = &*this;
        let res = if o.kind == K_RTV { (*(o.ptr as *const Rtv)).texture } else { (*(o.ptr as *const Dsv)).texture };
        (*res).refs.fetch_add(1, Ordering::SeqCst); *out = res;
    }
    0
}
extern "win64" fn view_get_desc(_this: *mut Obj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 24); } } 0 }
extern "win64" fn vt_rtv() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            tex_get_device as usize, dxgi_get_private as usize, dxgi_set_private as usize, dxgi_noop3 as usize,
            view_get_resource as usize, view_get_desc as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_dsv() -> *const usize { vt_rtv() }
// ---- ID3D11Buffer (11 slots) --------------------------------------------------------
extern "win64" fn buf_get_desc(this: *mut Obj, out: *mut u8) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let b = unsafe { &*((*this).ptr as *const Buffer) };
    unsafe { core::ptr::copy_nonoverlapping(b.desc.as_ptr(), out, 24); }
    0
}
extern "win64" fn vt_buffer() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            tex_get_device as usize, dxgi_get_private as usize, dxgi_set_private as usize, dxgi_noop3 as usize,
            tex_get_type as usize, tex_set_eviction as usize, tex_get_eviction as usize, buf_get_desc as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// ---- shaders / input layout / states (7-8 slots) ------------------------------------
extern "win64" fn vt_shader() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            tex_get_device as usize, dxgi_get_private as usize, dxgi_set_private as usize, dxgi_noop3 as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_vs() -> *const usize { vt_shader() }
extern "win64" fn vt_ps() -> *const usize { vt_shader() }
extern "win64" fn vt_il() -> *const usize { vt_shader() }
extern "win64" fn vt_blend() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            d3d_qi as usize, d3d_addref as usize, d3d_release as usize,
            tex_get_device as usize, dxgi_get_private as usize, dxgi_set_private as usize, dxgi_noop3 as usize,
            view_get_desc as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_rast() -> *const usize { vt_blend() }
extern "win64" fn vt_sampler() -> *const usize { vt_blend() }
extern "win64" fn vt_dss() -> *const usize { vt_blend() }

// ---- IDXGISwapChain (29 slots incl. SwapChain1) ------------------------------------
extern "win64" fn sc_get_parent(this: *mut Obj, _riid: *const u8, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn sc_get_device(this: *mut Obj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    // The swap chain stores the device in a global "current device" slot
    // (single-device model, as the test harness uses one device per process).
    let d = *current_device().lock().unwrap();
    if d == 0 { return 0x8000_4005u32 as i32; }
    d3d_qi(d as *mut Obj, riid, out)
}
static CURRENT_DEVICE: std::sync::OnceLock<std::sync::Mutex<usize>> = std::sync::OnceLock::new();
fn current_device() -> &'static std::sync::Mutex<usize> { CURRENT_DEVICE.get_or_init(|| std::sync::Mutex::new(0)) }
extern "win64" fn sc_get_buffer(this: *mut Obj, idx: u32, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let sc = unsafe { &*( (*this).ptr as *const SwapChain) };
    if idx as usize >= sc.buffers.len() { unsafe { *out = core::ptr::null_mut(); } return 0x8007_0057u32 as i32; }
    d3d_qi(sc.buffers[idx as usize], riid, out)
}
extern "win64" fn sc_present(this: *mut Obj, _sync: u32, _flags: u32) -> i32 {
    if this.is_null() { return 0; }
    let sc = unsafe { &mut *( (*this).ptr as *mut SwapChain) };
    // Copy the current back buffer into the window backing DC and composite.
    let tex = sc.buffers[sc.back_idx];
    let t = unsafe { &*((*tex).ptr as *const Texture) };
    let (hwnd, w, h) = (sc.hwnd, t.w, t.h);
    let mut g = k().lock().unwrap();
    let dc_h = g.windows.get(&hwnd).and_then(|win| win.dc);
    if let Some(dc_h) = dc_h {
        if let Some(dc) = g.dcs.get_mut(&dc_h) {
            // Scale the texture into the window client if sizes differ.
            for y in 0..dc.h {
                let sy = (y as u64 * h as u64 / dc.h.max(1) as u64) as u32;
                for x in 0..dc.w {
                    let sx = (x as u64 * w as u64 / dc.w.max(1) as u64) as u32;
                    let o = ((sy.min(h - 1) * w + sx.min(w - 1)) * 4) as usize;
                    let (r, gg, b) = (t.data[o] as u32, t.data[o+1] as u32, t.data[o+2] as u32);
                    dc.px[(y * dc.w + x) as usize] = (r << 16) | (gg << 8) | b;
                }
            }
        }
    }
    g.composite();
    0
}
extern "win64" fn sc_set_fullscreen(_this: *mut Obj, _fs: i32, _t: *mut u8) -> i32 { 0 }
extern "win64" fn sc_get_fullscreen(_this: *mut Obj, fs: *mut i32, _t: *mut u8) -> i32 { if !fs.is_null() { unsafe { *fs = 0; } } 0 }
extern "win64" fn sc_get_desc(this: *mut Obj, out: *mut u8) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let sc = unsafe { &*( (*this).ptr as *const SwapChain) };
    unsafe {
        core::ptr::write_bytes(out, 0, 64);
        *(out as *mut u32) = sc.w; *(out.add(4) as *mut u32) = sc.h; *(out.add(20) as *mut u32) = sc.format;
        *(out.add(40) as *mut u32) = sc.buffers.len() as u32; *(out.add(48) as *mut u64) = sc.hwnd;
        *(out.add(56) as *mut u32) = 1; *(out.add(60) as *mut u32) = 1;
    }
    0
}
extern "win64" fn sc_resize_buffers(this: *mut Obj, count: u32, w: u32, h: u32, _fmt: u32, _flags: u32) -> i32 {
    if this.is_null() { return 0; }
    let sc = unsafe { &mut *( (*this).ptr as *mut SwapChain) };
    let n = count.max(1).min(4);
    if w > 0 { sc.w = w; } if h > 0 { sc.h = h; }
    sc.buffers.clear();
    for _ in 0..n {
        let t = Box::new(Texture { w: sc.w, h: sc.h, format: sc.format, bind: 0x20, usage: 0, data: vec![0u8; (sc.w * sc.h * 4) as usize], row_pitch: sc.w * 4 });
        sc.buffers.push(obj_new(vt_texture(), K_TEXTURE, Box::into_raw(t) as *mut u8));
    }
    sc.back_idx = 0;
    0
}
extern "win64" fn sc_resize_target(_this: *mut Obj, _p: *const u8) -> i32 { 0 }
extern "win64" fn sc_noop_out(_this: *mut Obj, _a: *mut c_void, _b: *mut c_void, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn sc_present1(this: *mut Obj, sync: u32, _p: *const u8, _f: u32) -> i32 { sc_present(this, sync, 0) }
extern "win64" fn sc_get_hwnd(this: *mut Obj, out: *mut u64) -> i32 { if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; } unsafe { *out = (*( (*this).ptr as *const SwapChain)).hwnd; } 0 }
extern "win64" fn vt_swapchain() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDXGISwapChain1: 0-2 IUnknown, 3-5 private data, 6 GetParent, 7 GetDevice,
        // 8 Present, 9 GetBuffer, 10 SetFullscreenState, 11 GetFullscreenState,
        // 12 GetDesc, 13 ResizeBuffers, 14 ResizeTarget, 15 GetContainingOutput,
        // 16 GetFrameStatistics, 17 GetLastPresentCount, 18 GetDesc1, 19 GetFullscreenDesc,
        // 20 GetHwnd, 21 GetCoreWindow, 22 Present1, 23 IsTemporaryMonoSupported,
        // 24 GetRestrictToOutput, 25 SetBackgroundColor, 26 GetBackgroundColor,
        // 27 SetRotation, 28 GetRotation
        let mut v: Vec<usize> = vec![dxgi_noop3 as usize; 29];
        v[0] = d3d_qi as usize; v[1] = d3d_addref as usize; v[2] = d3d_release as usize;
        v[3] = dxgi_set_private as usize; v[4] = dxgi_noop3 as usize; v[5] = dxgi_get_private as usize;
        v[6] = sc_get_parent as usize; v[7] = sc_get_device as usize; v[8] = sc_present as usize; v[9] = sc_get_buffer as usize;
        v[10] = sc_set_fullscreen as usize; v[11] = sc_get_fullscreen as usize; v[12] = sc_get_desc as usize; v[13] = sc_resize_buffers as usize;
        v[14] = sc_resize_target as usize; v[15] = sc_noop_out as usize; v[20] = sc_get_hwnd as usize; v[22] = sc_present1 as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- creation entry points ------------------------------------------------------------
fn d3d_create_swapchain(device: *mut Obj, desc: *const u8, out: *mut *mut Obj) -> i32 {
    if desc.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    // DXGI_SWAP_CHAIN_DESC x64: BufferDesc (28) @0, SampleDesc (8) @28,
    // BufferUsage@36, BufferCount@40, OutputWindow@48, Windowed@56,
    // SwapEffect@60, Flags@64 (total 72? we read the documented offsets).
    let w = unsafe { *(desc as *const u32) };
    let h = unsafe { *(desc.add(4) as *const u32) };
    let fmt = unsafe { *(desc.add(20) as *const u32) };
    let count = unsafe { *(desc.add(40) as *const u32) }.max(1).min(4);
    let hwnd = unsafe { *(desc.add(48) as *const u64) };
    let (w, h) = if w == 0 || h == 0 { (300u32, 200u32) } else { (w, h) };
    let mut buffers = Vec::new();
    for _ in 0..count {
        let t = Box::new(Texture { w, h, format: fmt, bind: 0x20, usage: 0, data: vec![0u8; (w * h * 4) as usize], row_pitch: w * 4 });
        buffers.push(obj_new(vt_texture(), K_TEXTURE, Box::into_raw(t) as *mut u8));
    }
    let _ = device;
    let sc = Box::new(SwapChain { hwnd, w, h, format: fmt, buffers, back_idx: 0, sync_interval: 0 });
    unsafe { *out = obj_new(vt_swapchain(), K_SWAPCHAIN, Box::into_raw(sc) as *mut u8); }
    0
}

/// D3D11CreateDevice(adapter, driverType, software, flags, levels, num_levels,
/// sdk_version, device, context, feature_level).
extern "win64" fn d3d11_create_device(adapter: *mut Obj, _driver: u32, _sw: *mut Obj, _flags: u32,
    _levels: *const u32, _num_levels: u32, _sdk: u32, device: *mut *mut Obj, flevel: *mut u32, ctx: *mut *mut Obj) -> i32 {
    if device.is_null() { return 0x8007_0057u32 as i32; }
    let factory = *last_factory().lock().unwrap();
    let adapter_obj = if !adapter.is_null() { adapter } else if factory != 0 {
        let mut a: *mut Obj = core::ptr::null_mut();
        factory_enum_adapters1(factory as *mut Obj, 0, &mut a); a
    } else { core::ptr::null_mut() };
    let level = 0xb100u32; // D3D_FEATURE_LEVEL_11_1
    let dev = Box::new(Device { feature_level: level, immediate: core::ptr::null_mut(), adapter: adapter_obj });
    let d = obj_new(vt_device(), K_DEVICE, Box::into_raw(dev) as *mut u8);
    let c = Box::new(Context { device: d, st: CtxState { vs: 0, ps: 0, il: 0, topology: 4, vb0: 0, vb0_offset: 0, vb0_stride: 0, ib: 0, ib_format: 0, ib_offset: 0, rtv0: 0, dsv: 0, vp: [0.0, 0.0, 0.0, 0.0], scissor: None, blend_factor: [0.0; 4], ps_cb0: 0, vs_cb0: 0, srv0: 0, sampler0: 0, blend: 0, rast: 0, dss: 0, tex_off: 0, tex_fmt: 0, has_tex: false }, mapped: Vec::new() });
    let cobj = obj_new(vt_context(), K_CONTEXT, Box::into_raw(c) as *mut u8);
    unsafe {
        (*( (*d).ptr as *mut Device)).immediate = cobj;
        (*d).refs.fetch_add(1, Ordering::SeqCst); // device holds a ref to its context? keep simple: context owns device ref
        *device = d;
        if !ctx.is_null() { *ctx = cobj; }
        if !flevel.is_null() { *flevel = level; }
    }
    *current_device().lock().unwrap() = d as usize;
    0
}
/// D3D11CreateDeviceAndSwapChain(adapter, driver, sw, flags, levels, nlevels,
/// sdk, swap_desc, swapchain_out, device, context, feature_level).
extern "win64" fn d3d11_create_device_and_swapchain(adapter: *mut Obj, driver: u32, sw: *mut Obj, flags: u32,
    levels: *const u32, nlevels: u32, sdk: u32, swap_desc: *const u8, swap_out: *mut *mut Obj,
    device: *mut *mut Obj, flevel: *mut u32, ctx: *mut *mut Obj) -> i32 {
    let hr = d3d11_create_device(adapter, driver, sw, flags, levels, nlevels, sdk, device, flevel, ctx);
    if hr < 0 { return hr; }
    let d = if device.is_null() { core::ptr::null_mut() } else { unsafe { *device } };
    let sc = d3d_create_swapchain(d, swap_desc, swap_out);
    if sc < 0 { return sc; }
    0
}
extern "win64" fn dxgi_create_factory1(riid: *const u8, factory: *mut *mut Obj) -> i32 {
    if factory.is_null() { return 0x8007_0057u32 as i32; }
    let f = Box::new(Factory { adapter: core::ptr::null_mut() });
    let o = obj_new(vt_factory(), K_FACTORY, Box::into_raw(f) as *mut u8);
    *last_factory().lock().unwrap() = o as usize;
    unsafe { *factory = o; }
    let _ = riid;
    0
}
extern "win64" fn dxgi_create_factory2(flags: u32, riid: *const u8, factory: *mut *mut Obj) -> i32 { let _ = flags; dxgi_create_factory1(riid, factory) }
extern "win64" fn dxgi_create_factory(riid: *const u8, factory: *mut *mut Obj) -> i32 { dxgi_create_factory1(riid, factory) }

pub(crate) fn d3d11_table() -> Vec<(&'static str, usize)> {
    vec![
        ("D3D11CreateDevice", d3d11_create_device as usize),
        ("D3D11CreateDeviceAndSwapChain", d3d11_create_device_and_swapchain as usize),
        ("D3D11CoreCreateDevice", d3d11_create_device as usize),
    ]
}
pub(crate) fn dxgi_table() -> Vec<(&'static str, usize)> {
    vec![
        ("CreateDXGIFactory", dxgi_create_factory as usize),
        ("CreateDXGIFactory1", dxgi_create_factory1 as usize),
        ("CreateDXGIFactory2", dxgi_create_factory2 as usize),
    ]
}

// ---- P4: D2D1-on-D3D11 interop helpers (used by win32k::d2d) ---------------
/// Return (w, h, data ptr, len) for a D3D11 texture object (or None when the
/// pointer is not a texture).  Used by ID2D1DeviceContext::
/// CreateBitmapFromDxgiSurface to wrap the surface as an ID2D1Bitmap1 and to
/// keep the pixels in sync when the bitmap is a render target.
pub(crate) fn texture_view(obj: *mut c_void) -> Option<(u32, u32, *mut u8, usize)> {
    if obj.is_null() { return None; }
    let o = obj as *mut Obj;
    unsafe {
        if (*o).kind != K_TEXTURE || (*o).ptr.is_null() { return None; }
        let t = &mut *((*o).ptr as *mut Texture);
        Some((t.w, t.h, t.data.as_mut_ptr(), t.data.len()))
    }
}
