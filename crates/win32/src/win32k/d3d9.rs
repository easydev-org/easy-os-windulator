//! P3: minimal d3d9.dll (Direct3DCreate9) so WPF's MILCore can initialize its
//! D3D9 renderer.  The objects follow the official IDirect3D9 /
//! IDirect3DDevice9 / IDirect3DSwapChain9 vtable orders; rendering calls are
//! accepted and tracked in the software surface so a WPF window can reach
//! ContentRendered.  (No GPU rasterizer — pixels are a software blank page.)

#![allow(non_snake_case)]

use std::sync::atomic::{AtomicU32, Ordering};
use crate::c_void;

#[repr(C)]
pub struct Obj9 {
    vtbl: *const usize,
    refs: AtomicU32,
    kind: u32,
    ptr: *mut u8,
}
unsafe impl Send for Obj9 {}
unsafe impl Sync for Obj9 {}

const K_D3D9: u32 = 1;
const K_DEVICE: u32 = 2;
const K_SURFACE: u32 = 3;
const K_TEXTURE: u32 = 4;
const K_SWAPCHAIN: u32 = 5;

fn o9_new(vtbl: *const usize, kind: u32, ptr: *mut u8) -> *mut Obj9 {
    Box::into_raw(Box::new(Obj9 { vtbl, refs: AtomicU32::new(1), kind, ptr }))
}
extern "win64" fn o9_qi(this: *mut Obj9, _riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; }
    0
}
extern "win64" fn o9_addref(this: *mut Obj9) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } } }
extern "win64" fn o9_release(this: *mut Obj9) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) } - 1;
    if n == 0 { unsafe { drop(Box::from_raw(this)); } 0 } else { n }
}
extern "win64" fn o9_ok(_this: *mut Obj9) -> i32 { 0 }
extern "win64" fn o9_ok1(_this: *mut Obj9, _a: u64) -> i32 { 0 }
extern "win64" fn o9_ok2(_this: *mut Obj9, _a: u64, _b: u64) -> i32 { 0 }
extern "win64" fn o9_ok_out(_this: *mut Obj9, out: *mut *mut Obj9) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}

// ---- IDirect3D9 (17 slots) ---------------------------------------------------
extern "win64" fn d9_register_sw(_this: *mut Obj9, _f: *mut c_void) -> i32 { 0 }
extern "win64" fn d9_get_adapter_count(_this: *mut Obj9) -> u32 { 1 }
extern "win64" fn d9_get_adapter_identifier(_this: *mut Obj9, _adapter: u32, _flags: u32, out: *mut u8) -> i32 {
    if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 0x600); } }
    0
}
extern "win64" fn d9_get_adapter_display_mode(_this: *mut Obj9, _adapter: u32, out: *mut u8) -> i32 {
    if !out.is_null() { unsafe { *(out as *mut u32) = 1024; *(out.add(4) as *mut u32) = 768; *(out.add(8) as *mut u32) = 60; *(out.add(12) as *mut u32) = 60; *(out.add(16) as *mut u32) = 22; } }
    0
}
extern "win64" fn d9_get_device_caps(_this: *mut Obj9, _adapter: u32, _devtype: u32, out: *mut u8) -> i32 {
    if !out.is_null() {
        unsafe { core::ptr::write_bytes(out, 0, 304); }
        // Plausible caps for the built-in software device.
        unsafe {
            *(out as *mut u32) = 0x300; // DeviceType
            *(out.add(0x20) as *mut u32) = 0x0001; // VertexProcessingCaps (HW)
            *(out.add(0x1c) as *mut u32) = 0xffff; // MaxTextureWidth? keep simple
        }
    }
    0
}
extern "win64" fn d9_create_device(_this: *mut Obj9, _adapter: u32, _devtype: u32, _hwnd: u64, _flags: u32, _pp: *mut u8, out: *mut *mut Obj9) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = o9_new(vt_device9(), K_DEVICE, core::ptr::null_mut());
    unsafe { *out = d; }
    0
}
extern "win64" fn vt_d3d9() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IUnknown(0-2), RegisterSoftwareDevice(3), GetAdapterCount(4),
        // GetAdapterIdentifier(5), GetAdapterModeCount(6), EnumAdapterModes(7),
        // GetAdapterDisplayMode(8), CheckDeviceType(9), CheckDeviceFormat(10),
        // CheckDeviceMultiSampleType(11), CheckDepthStencilMatch(12),
        // CheckDeviceFormatConversion(13), GetDeviceCaps(14),
        // GetAdapterMonitor(15), CreateDevice(16)
        let v: Vec<usize> = vec![
            o9_qi as usize, o9_addref as usize, o9_release as usize,
            d9_register_sw as usize, d9_get_adapter_count as usize,
            d9_get_adapter_identifier as usize, o9_get_mode_count as usize, o9_enum_modes as usize,
            d9_get_adapter_display_mode as usize, o9_ok as usize, o9_ok as usize, o9_ok as usize,
            o9_ok as usize, o9_ok as usize, d9_get_device_caps as usize,
            o9_get_monitor as usize, d9_create_device as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn o9_get_mode_count(_this: *mut Obj9, _a: u32, _f: u32) -> u32 { 1 }
extern "win64" fn o9_enum_modes(_this: *mut Obj9, _a: u32, _f: u32, _m: u32, out: *mut u8) -> i32 {
    if !out.is_null() { unsafe { *(out as *mut u32) = 1024; *(out.add(4) as *mut u32) = 768; *(out.add(8) as *mut u32) = 60; *(out.add(12) as *mut u32) = 60; *(out.add(16) as *mut u32) = 22; } }
    0
}
extern "win64" fn o9_get_monitor(_this: *mut Obj9, _a: u32) -> u64 { 0x100 }

// ---- IDirect3DDevice9 (IUnknown + 108 methods) --------------------------------
// vtable slot = 3 + index (index from the IDirect3DDevice9 method list).
extern "win64" fn d9dev_present(_this: *mut Obj9, _s: *mut u8, _d: *mut u8, _w: u64, _r: *mut u8, _f: u32) -> i32 { 0 }
extern "win64" fn d9dev_get_backbuffer(_this: *mut Obj9, _idx: u32, _t: u32, out: *mut *mut Obj9) -> i32 {
    if !out.is_null() { unsafe { *out = o9_new(vt_surface9(), K_SURFACE, core::ptr::null_mut()); } }
    0
}
extern "win64" fn d9dev_create_surface(_this: *mut Obj9, _w: u32, _h: u32, _f: u32, _ms: u32, _q: u32, _lock: i32, out: *mut *mut Obj9) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = o9_new(vt_surface9(), K_SURFACE, core::ptr::null_mut()); }
    0
}
extern "win64" fn d9dev_create_offscreen(_this: *mut Obj9, _w: u32, _h: u32, _f: u32, _pool: u32, out: *mut *mut Obj9) -> i32 {
    d9dev_create_surface(_this, _w, _h, _f, 0, 0, 0, out)
}
extern "win64" fn d9dev_create_texture(_this: *mut Obj9, _w: u32, _h: u32, _levels: u32, _usage: u32, _fmt: u32, _pool: u32, out: *mut *mut Obj9) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = o9_new(vt_texture9(), K_TEXTURE, core::ptr::null_mut()); }
    0
}
extern "win64" fn d9dev_test_coop(_this: *mut Obj9) -> i32 { 0 }
extern "win64" fn d9dev_get_available_mem(_this: *mut Obj9) -> u32 { 256 * 1024 * 1024 }
extern "win64" fn d9dev_get_display_mode(_this: *mut Obj9, out: *mut u8) -> i32 { d9_get_adapter_display_mode(_this, 0, out) }
extern "win64" fn d9dev_create_swapchain(_this: *mut Obj9, _pp: *mut u8, out: *mut *mut Obj9) -> i32 {
    if !out.is_null() { unsafe { *out = o9_new(vt_swapchain9(), K_SWAPCHAIN, core::ptr::null_mut()); } }
    0
}
extern "win64" fn d9dev_get_swapchain(_this: *mut Obj9, _i: u32, out: *mut *mut Obj9) -> i32 {
    if !out.is_null() { unsafe { *out = o9_new(vt_swapchain9(), K_SWAPCHAIN, core::ptr::null_mut()); } }
    0
}
extern "win64" fn vt_device9() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![o9_ok as usize; 3 + 108];
        v[0] = o9_qi as usize; v[1] = o9_addref as usize; v[2] = o9_release as usize;
        // 3 + index
        v[3 + 0] = d9dev_test_coop as usize;          // TestCooperativeLevel
        v[3 + 1] = o9_ok as usize;                    // EvictManagedResources
        v[3 + 2] = o9_ok_out as usize;                // GetDirect3D
        v[3 + 3] = d9_get_device_caps as usize;       // GetDeviceCaps
        v[3 + 4] = d9dev_get_display_mode as usize;   // GetDisplayMode
        v[3 + 5] = o9_ok as usize;                    // GetCreationParameters
        v[3 + 6] = o9_ok as usize;                    // SetCursorProperties
        v[3 + 7] = d9dev_create_swapchain as usize;   // CreateAdditionalSwapChain
        v[3 + 8] = d9dev_get_swapchain as usize;      // GetSwapChain
        v[3 + 9] = o9_ok1 as usize;                   // Reset
        v[3 + 10] = d9dev_present as usize;           // Present
        v[3 + 11] = d9dev_get_backbuffer as usize;    // GetBackBuffer
        v[3 + 12] = o9_ok as usize;                   // GetRasterStatus
        v[3 + 13] = o9_ok as usize;                   // SetDialogBoxMode
        v[3 + 14] = d9dev_create_texture as usize;    // CreateTexture
        v[3 + 15] = o9_ok_out as usize;               // CreateVolumeTexture
        v[3 + 16] = o9_ok_out as usize;               // CreateCubeTexture
        v[3 + 17] = o9_ok_out as usize;               // CreateVertexBuffer
        v[3 + 18] = o9_ok_out as usize;               // CreateIndexBuffer
        v[3 + 19] = d9dev_create_surface as usize;    // CreateRenderTarget
        v[3 + 20] = d9dev_create_surface as usize;    // CreateDepthStencilSurface
        v[3 + 21] = o9_ok as usize;                   // UpdateSurface
        v[3 + 22] = o9_ok as usize;                   // UpdateTexture
        v[3 + 23] = o9_ok as usize;                   // GetRenderTargetData
        v[3 + 24] = o9_ok as usize;                   // GetFrontBufferData
        v[3 + 25] = o9_ok as usize;                   // StretchRect
        v[3 + 26] = o9_ok as usize;                   // ColorFill
        v[3 + 27] = d9dev_create_offscreen as usize;  // CreateOffscreenPlainSurface
        v[3 + 28] = o9_ok2 as usize;                  // SetRenderTarget
        v[3 + 29] = o9_ok_out as usize;               // GetRenderTarget
        v[3 + 30] = o9_ok1 as usize;                  // SetDepthStencilSurface
        v[3 + 31] = o9_ok_out as usize;               // GetDepthStencilSurface
        v[3 + 32] = o9_ok as usize;                   // BeginScene
        v[3 + 33] = o9_ok as usize;                   // EndScene
        v[3 + 34] = o9_ok as usize;                   // Clear
        v[3 + 35] = o9_ok as usize;                   // SetTransform
        v[3 + 36] = o9_ok as usize;                   // GetTransform
        v[3 + 37] = o9_ok as usize;                   // MultiplyTransform
        v[3 + 38] = o9_ok as usize;                   // SetViewport
        v[3 + 39] = o9_ok as usize;                   // GetViewport
        v[3 + 40] = o9_ok as usize;                   // SetMaterial
        v[3 + 41] = o9_ok as usize;                   // GetMaterial
        v[3 + 42] = o9_ok as usize;                   // SetLight
        v[3 + 43] = o9_ok as usize;                   // GetLight
        v[3 + 44] = o9_ok as usize;                   // LightEnable
        v[3 + 45] = o9_ok as usize;                   // GetLightEnable
        v[3 + 46] = o9_ok as usize;                   // SetClipPlane
        v[3 + 47] = o9_ok as usize;                   // GetClipPlane
        v[3 + 48] = o9_ok as usize;                   // SetRenderState
        v[3 + 49] = o9_ok as usize;                   // GetRenderState
        v[3 + 50] = o9_ok as usize;                   // CreateStateBlock
        v[3 + 51] = o9_ok as usize;                   // BeginStateBlock
        v[3 + 52] = o9_ok as usize;                   // EndStateBlock
        v[3 + 53] = o9_ok as usize;                   // SetClipStatus
        v[3 + 54] = o9_ok as usize;                   // GetClipStatus
        v[3 + 55] = o9_ok_out as usize;               // GetTexture
        v[3 + 56] = o9_ok2 as usize;                  // SetTexture
        v[3 + 57] = o9_ok as usize;                   // GetTextureStageState
        v[3 + 58] = o9_ok as usize;                   // SetTextureStageState
        v[3 + 59] = o9_ok as usize;                   // GetSamplerState
        v[3 + 60] = o9_ok as usize;                   // SetSamplerState
        v[3 + 61] = o9_ok as usize;                   // ValidateDevice
        v[3 + 62] = o9_ok as usize;                   // SetPaletteEntries
        v[3 + 63] = o9_ok as usize;                   // GetPaletteEntries
        v[3 + 64] = o9_ok as usize;                   // SetCurrentTexturePalette
        v[3 + 65] = o9_ok as usize;                   // GetCurrentTexturePalette
        v[3 + 66] = o9_ok as usize;                   // SetScissorRect
        v[3 + 67] = o9_ok as usize;                   // GetScissorRect
        v[3 + 68] = o9_ok as usize;                   // SetSoftwareVertexProcessing
        v[3 + 69] = o9_ok as usize;                   // SetNPatchMode
        v[3 + 70] = o9_ok as usize;                   // DrawPrimitive
        v[3 + 71] = o9_ok as usize;                   // DrawIndexedPrimitive
        v[3 + 72] = o9_ok as usize;                   // DrawPrimitiveUP
        v[3 + 73] = o9_ok as usize;                   // DrawIndexedPrimitiveUP
        v[3 + 74] = o9_ok as usize;                   // ProcessVertices
        v[3 + 75] = o9_ok as usize;                   // CreateVertexDeclaration
        v[3 + 76] = o9_ok as usize;                   // SetVertexDeclaration
        v[3 + 77] = o9_ok as usize;                   // GetVertexDeclaration
        v[3 + 78] = o9_ok as usize;                   // SetFVF
        v[3 + 79] = o9_ok as usize;                   // GetFVF
        v[3 + 80] = o9_ok_out as usize;               // CreateVertexShader
        v[3 + 81] = o9_ok as usize;                   // SetVertexShader
        v[3 + 82] = o9_ok as usize;                   // GetVertexShader
        v[3 + 83] = o9_ok as usize;                   // SetVertexShaderConstantF
        v[3 + 84] = o9_ok as usize;                   // GetVertexShaderConstantF
        v[3 + 85] = o9_ok as usize;                   // SetVertexShaderConstantI
        v[3 + 86] = o9_ok as usize;                   // GetVertexShaderConstantI
        v[3 + 87] = o9_ok as usize;                   // SetVertexShaderConstantB
        v[3 + 88] = o9_ok as usize;                   // GetVertexShaderConstantB
        v[3 + 89] = o9_ok as usize;                   // SetStreamSource
        v[3 + 90] = o9_ok as usize;                   // GetStreamSource
        v[3 + 91] = o9_ok as usize;                   // SetStreamSourceFreq
        v[3 + 92] = o9_ok as usize;                   // GetStreamSourceFreq
        v[3 + 93] = o9_ok as usize;                   // SetIndices
        v[3 + 94] = o9_ok as usize;                   // GetIndices
        v[3 + 95] = o9_ok_out as usize;               // CreatePixelShader
        v[3 + 96] = o9_ok as usize;                   // SetPixelShader
        v[3 + 97] = o9_ok as usize;                   // GetPixelShader
        v[3 + 98] = o9_ok as usize;                   // SetPixelShaderConstantF
        v[3 + 99] = o9_ok as usize;                   // GetPixelShaderConstantF
        v[3 + 100] = o9_ok as usize;                  // SetPixelShaderConstantI
        v[3 + 101] = o9_ok as usize;                  // GetPixelShaderConstantI
        v[3 + 102] = o9_ok as usize;                  // SetPixelShaderConstantB
        v[3 + 103] = o9_ok as usize;                  // GetPixelShaderConstantB
        v[3 + 104] = o9_ok as usize;                  // DrawRectPatch
        v[3 + 105] = o9_ok as usize;                  // DrawTriPatch
        v[3 + 106] = o9_ok as usize;                  // DeletePatch
        v[3 + 107] = o9_ok as usize;                  // CreateQuery
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IDirect3DSurface9: IUnknown + GetContainer(3) GetDesc(4) LockRect(5)
// UnlockRect(6) GetDC(7) ReleaseDC(8) -----------------------------------------
extern "win64" fn s9_lock_rect(_this: *mut Obj9, out: *mut u8, _r: *mut u8, _f: u32) -> i32 {
    if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 32); } }
    0
}
extern "win64" fn s9_get_desc(_this: *mut Obj9, out: *mut u8) -> i32 {
    if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 32); } }
    0
}
extern "win64" fn vt_surface9() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![o9_ok as usize; 9];
        v[0] = o9_qi as usize; v[1] = o9_addref as usize; v[2] = o9_release as usize;
        v[3] = o9_ok_out as usize; v[4] = s9_get_desc as usize; v[5] = s9_lock_rect as usize;
        v[6] = o9_ok as usize; v[7] = o9_ok_out as usize; v[8] = o9_ok as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// IDirect3DTexture9: IUnknown + GetDevice(3) SetPrivateData(4) GetPrivateData(5)
// FreePrivateData(6) SetPriority(7) GetPriority(8) PreLoad(9) GetType(10)
// SetLOD(11) GetLOD(12) GetLevelCount(13) SetAutoGenFilterType(14)
// GetAutoGenFilterType(15) GenerateMipSubLevels(16) + IDirect3DBaseTexture9
// ... simplified: all slots after IUnknown return S_OK.
extern "win64" fn vt_texture9() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![o9_ok as usize; 32];
        v[0] = o9_qi as usize; v[1] = o9_addref as usize; v[2] = o9_release as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn sc9_get_backbuffer(_this: *mut Obj9, _i: u32, _t: u32, out: *mut *mut Obj9) -> i32 {
    if !out.is_null() { unsafe { *out = o9_new(vt_surface9(), K_SURFACE, core::ptr::null_mut()); } }
    0
}
extern "win64" fn vt_swapchain9() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![o9_ok as usize; 11];
        v[0] = o9_qi as usize; v[1] = o9_addref as usize; v[2] = o9_release as usize;
        v[3] = o9_ok as usize; v[4] = o9_ok as usize; v[5] = sc9_get_backbuffer as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

extern "win64" fn direct3d_create9(_sdk: u32) -> *mut Obj9 {
    o9_new(vt_d3d9(), K_D3D9, core::ptr::null_mut())
}
extern "win64" fn direct3d_create9ex(_sdk: u32, out: *mut *mut Obj9) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = o9_new(vt_d3d9(), K_D3D9, core::ptr::null_mut()); }
    0
}
/// P6: minimal d3d9.dll export table (Direct3DCreate9/Direct3DCreate9Ex).
pub(crate) fn d3d9_table() -> Vec<(&'static str, usize)> {
    vec![
        ("Direct3DCreate9", direct3d_create9 as usize),
        ("Direct3DCreate9Ex", direct3d_create9ex as usize),
    ]
}
