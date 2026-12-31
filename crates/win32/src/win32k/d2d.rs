//! P2: Direct2D-on-GDI.
//!
//! A software `d2d1.dll`: `D2D1CreateFactory` returns a real COM
//! `ID2D1Factory` whose render targets (`ID2D1HwndRenderTarget`,
//! `ID2D1DCRenderTarget`) draw into the window manager's software DCs.  This
//! is the same idea as Wine's d2d1 (which renders through Cairo): applications
//! that hard-require Direct2D (modern WinUI / Windows Terminal style apps)
//! get pixel-compatible anti-aliased 2D drawing without a GPU.
//!
//! Implemented interfaces (x64 COM vtables):
//!   ID2D1Factory: GetDesktopDpi, CreateHwndRenderTarget, CreateDCRenderTarget,
//!                 CreateRectangleGeometry, CreateEllipseGeometry,
//!                 CreateRoundedRectangleGeometry, CreatePathGeometry(stub),
//!                 CreateStrokeStyle, CreateDrawingStateBlock
//!   ID2D1RenderTarget (40 + 2 methods): DrawLine, DrawRectangle,
//!                 FillRectangle, DrawRoundedRectangle, FillRoundedRectangle,
//!                 DrawEllipse, FillEllipse, DrawGeometry, FillGeometry,
//!                 DrawBitmap, DrawText, SetTransform/GetTransform,
//!                 PushAxisAlignedClip/PopAxisAlignedClip, Clear, BeginDraw,
//!                 EndDraw, GetPixelFormat, SetDpi/GetDpi, GetSize/GetPixelSize,
//!                 GetMaximumBitmapSize, IsSupported, SetAntialiasMode, ...
//!                 + HwndRenderTarget: CheckWindowState, Resize, GetHwnd
//!                 + DCRenderTarget: BindDC
//!   ID2D1SolidColorBrush: SetColor, GetColor, opacity, GetFactory
//!   ID2D1Bitmap: GetSize, GetPixelSize, GetPixelFormat, GetDpi
//!   ID2D1RectangleGeometry / ID2D1EllipseGeometry: GetRect/GetEllipse
//!   ID2D1LinearGradientBrush / ID2D1GradientStopCollection
//!   ID2D1StrokeStyle (properties only)
//!
//! Colours are premultiplied ARGB (D2D1_COLOR_F: r,g,b,a floats 0..1).
//! Rendering blends into the software surface with source-over alpha.

#![allow(non_snake_case)]
use super::*;

// ---- COM helpers -----------------------------------------------------------

extern "win64" fn hresult_from_bool(ok: bool) -> i32 { if ok { 0 } else { 0x8000_4005u32 as i32 } }
extern "win64" fn e_invalidarg() -> i32 { 0x8007_0057u32 as i32 }
extern "win64" fn e_nointerface() -> i32 { 0x8000_4002u32 as i32 }
extern "win64" fn e_outofmemory() -> i32 { 0x8007_000Eu32 as i32 }
extern "win64" fn e_notimpl() -> i32 { 0x8000_4001u32 as i32 }

/// GUID comparison in the 4 little-endian u32 in-memory layout.
extern "win64" fn guid_eq(a: *const u8, b: [u32; 4]) -> bool {
    if a.is_null() { return false; }
    let w = unsafe { core::slice::from_raw_parts(a as *const u32, 4) };
    w[0] == b[0] && w[1] == b[1] && w[2] == b[2] && w[3] == b[3]
}
extern "win64" fn u32_at(p: *const u8, o: usize) -> u32 { unsafe { *(p.add(o) as *const u32) } }
extern "win64" fn i32_at(p: *const u8, o: usize) -> i32 { unsafe { *(p.add(o) as *const i32) } }
extern "win64" fn f32_at(p: *const u8, o: usize) -> f32 { unsafe { *(p.add(o) as *const f32) } }

const IID_IUNKNOWN: [u32; 4] = [0, 0, 0x0000_00C0, 0x4600_0000];
// {06152247-6f50-465a-9245-118bfd3b6007} ID2D1Factory
const IID_ID2D1FACTORY: [u32; 4] = [0x0615_2247, 0x465a_6f50, 0x8b11_4592, 0x0760_3bfd];
// {bb12d362-daee-4b9a-aa1d-14ba401cfa1f} ID2D1Factory1
const IID_ID2D1FACTORY1: [u32; 4] = [0xbb12_d362, 0x4b9a_daee, 0xba14_1daa, 0x1ffa_1c40];
// {94f81a73-9212-4376-9c58-b16a3a0d3992} ID2D1Factory2
const IID_ID2D1FACTORY2: [u32; 4] = [0x94f8_1a73, 0x4376_9212, 0x6ab1_589c, 0x9239_0d3a];
// {0869759f-4f00-413f-b03e-2bda45404d0f} ID2D1Factory3
const IID_ID2D1FACTORY3: [u32; 4] = [0x0869_759f, 0x413f_4f00, 0xda2b_3eb0, 0x0f4d_4045];
/// True when `riid` names ID2D1Factory or a derived factory interface
/// (Factory1/2/3).  The factory object exposes the base vtable; newer slots
/// are no-ops/not-implemented so callers degrade cleanly.
pub(crate) fn is_d2d_factory_iid(riid: *const u8) -> bool {
    guid_eq(riid, IID_ID2D1FACTORY) || guid_eq(riid, IID_ID2D1FACTORY1)
        || guid_eq(riid, IID_ID2D1FACTORY2) || guid_eq(riid, IID_ID2D1FACTORY3)
}
// {2cd90694-12e2-11dc-9fed-001143a055f9} ID2D1RenderTarget
const IID_ID2D1RENDERTARGET: [u32; 4] = [0x2cd9_0694, 0x11dc_12e2, 0x1100_ed9f, 0xf955_a043];
// {e0db51c3-6f77-4bae-b755-713265f9d935} ID2D1HwndRenderTarget
const IID_ID2D1HWNDRENDERTARGET: [u32; 4] = [0xe0db_51c3, 0x4bae_6f77, 0x3271_55b7, 0x35d9_f965];
// {1c1f4c0f-d0d1-4b3a-a5cc-7a0a0b5d0d6c}-ish; only QueryInterface(Identity) is precise
// {2cd90695-12e2-11dc-9fed-001143a055f9} ID2D1DCRenderTarget
const IID_ID2D1DCRENDERTARGET: [u32; 4] = [0x2cd9_0695, 0x11dc_12e2, 0x1100_ed9f, 0xf955_a043];
// {2cd9069b-12e2-11dc-9fed-001143a055f9} ID2D1SolidColorBrush
const IID_ID2D1SOLIDCOLORBRUSH: [u32; 4] = [0x2cd9_069b, 0x11dc_12e2, 0x1100_ed9f, 0xf955_a043];
// {a062d07b-0d0d-4b0f-9e3e-9e6a0c1a5a1e}-like; QueryInterface accepts by family
// {2cd9069b...} variants handled by object's own iid list.

// ---- colour helpers --------------------------------------------------------

#[derive(Clone, Copy, Default)]
pub(crate) struct ColorF { pub r: f32, pub g: f32, pub b: f32, pub a: f32 }
impl ColorF {
    fn from_ptr(p: *const u8) -> ColorF {
        if p.is_null() { return ColorF::default(); }
        ColorF { r: f32_at(p, 0), g: f32_at(p, 4), b: f32_at(p, 8), a: f32_at(p, 12) }
    }
    /// 0x00RRGGBB + alpha 0..255
    fn rgb(&self) -> (u32, u32) {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        (((c(self.r) << 16) | (c(self.g) << 8) | c(self.b)) & 0x00ff_ffff, c(self.a))
    }
}

/// Blend `color` with alpha 0..255 over `dst` (0x00RRGGBB).
extern "win64" fn blend(dst: u32, color: u32, a: u32) -> u32 { crate::font::blend_over(dst, color & 0x00ff_ffff, a.min(255)) }

// ---- target surface --------------------------------------------------------

/// Where a render target's pixels live.  Either a real window (Hwnd target)
/// or a bound GDI DC (DC target).
#[derive(Clone)]
pub(crate) enum TargetSurface {
    Hwnd(u64),
    Dc(u64),
    /// Off-screen bitmap buffer (ID2D1BitmapRenderTarget), id into BITMAP_BUFS.
    Bitmap(u64),
}

/// Off-screen render-target pixel buffers (id -> w, h, pixels).
extern "win64" fn bitmap_bufs() -> &'static std::sync::Mutex<std::collections::HashMap<u64, (i32, i32, Vec<u32>)>> {
    static BUFS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, (i32, i32, Vec<u32>)>>> = std::sync::OnceLock::new();
    BUFS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}
extern "win64" fn new_bitmap_buf(w: i32, h: i32) -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x6000_0000);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let (w, h) = (w.max(1), h.max(1));
    bitmap_bufs().lock().unwrap().insert(id, (w, h, vec![0u32; (w * h) as usize]));
    id
}

#[derive(Clone)]
pub(crate) struct D2dTarget {
    pub surface: TargetSurface,
    pub w: i32, pub h: i32,
    pub dpi_x: f32, pub dpi_y: f32,
    pub transform: [f32; 6],   // m11 m12 m21 m22 dx dy
    pub clip: Option<(f32, f32, f32, f32)>,
    pub clip_stack: Vec<Option<(f32, f32, f32, f32)>>,
    pub antialias: u32,
    pub pixel_format: u32,     // DXGI_FORMAT_B8G8R8A8_UNORM (87)
    pub tag1: u64, pub tag2: u64,
    pub factory: *const u8,
}

/// A D2D object: header + payload.  Header layout (matches COM):
///   +0: vtable pointer, +8: refcount (atomic u32)
#[repr(C)]
pub(crate) struct D2dObj {
    pub vtbl: *const usize,
    pub refs: std::sync::atomic::AtomicU32,
    pub factory: *const u8,
    /// object kind & payload pointer (leaked Box)
    pub payload: *mut u8,
    pub kind: u32,
}
unsafe impl Send for D2dObj {}
unsafe impl Sync for D2dObj {}

pub(crate) struct D2dBrush { pub color: ColorF, pub opacity: f32, pub transform: [f32; 6] }
pub(crate) struct D2dRectGeom { pub rc: (f32, f32, f32, f32) }
pub(crate) struct D2dEllipseGeom { pub e: (f32, f32, f32, f32) } // cx cy rx ry
/// Path geometry: list of figures, each a closed polygon (line/curve points
/// already sampled into line segments at sink-add time).
#[derive(Clone, Default)]
pub(crate) struct D2dPathGeom { pub figures: Vec<Vec<(f32, f32)>> }
#[derive(Clone, Copy, Default)]
pub(crate) struct D2dGeomSink { pub geom: *mut D2dObj, pub cur: Option<(usize, (f32, f32))>, pub closed: bool }
pub(crate) struct D2dBitmap { pub w: u32, pub h: u32, pub px: Vec<u32>, pub dpi: f32 }
pub(crate) struct D2dGradientStop { pub pos: f32, pub color: ColorF }
pub(crate) struct D2dGradientStops { pub stops: Vec<D2dGradientStop>, pub gamma: u32, pub extend: u32 }
pub(crate) struct D2dLinear { pub start: (f32, f32), pub end: (f32, f32), pub stops: *const u8, pub opacity: f32, pub transform: [f32; 6] }
pub(crate) struct D2dStrokeStyle { pub props: [u32; 8] }

// ---- GDI surface access ----------------------------------------------------

/// Run `f` with the DC backing a target surface (creating the window DC if
/// needed), committing to the Hwnd's window DC / bitmap afterwards.
extern "win64" fn with_target_dc<R>(t: &D2dTarget, f: impl FnOnce(&mut Dc) -> R) -> Option<R> {
    let mut g = k().lock().unwrap();
    let dcid = match t.surface {
        TargetSurface::Hwnd(hwnd) => {
            match g.windows.get(&(hwnd as u64)).and_then(|w| w.dc) {
                Some(d) => d,
                None => {
                    // Window without a backing DC yet: create one and attach.
                    let (w, h) = g.windows.get(&(hwnd as u64)).map(|w| ((w.client.2 - w.client.0).max(1), (w.client.3 - w.client.1).max(1))).unwrap_or((t.w.max(1), t.h.max(1)));
                    let d = g.new_dc(w, h, hwnd as u64);
                    if let Some(win) = g.windows.get_mut(&(hwnd as u64)) { win.dc = Some(d); }
                    d
                }
            }
        }
        TargetSurface::Dc(dc) => dc,
        TargetSurface::Bitmap(id) => {
            // Borrow the buffer into a scratch DC, run f, write the pixels back.
            drop(g);
            let mut bufs = bitmap_bufs().lock().unwrap();
            if !bufs.contains_key(&id) {
                drop(bufs);
                // Bitmap1/Bitmap object used directly as a DeviceContext target:
                // render into a scratch DC and copy back into the bitmap payload.
                let (kind, payload) = obj_kind_payload(id as *mut D2dObj);
                if kind != K_BITMAP1 && kind != K_BITMAP { return None; }
                let (w, h, mut px) = if kind == K_BITMAP1 {
                    let b = unsafe { &*(payload as *const D2dBitmap1) }; (b.bmp.w, b.bmp.h, b.bmp.px.clone())
                } else {
                    let b = unsafe { &*(payload as *const D2dBitmap) }; (b.w, b.h, b.px.clone())
                };
                let mut dc = Dc { w: w as i32, h: h as i32, px: core::mem::take(&mut px),
                    sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0, bk_color: 0, bk_mode: 1,
                    window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() };
                if kind == K_BITMAP1 { b1_sync_from_tex(payload as *mut u8, &mut dc.px); }
                let r = f(&mut dc);
                if kind == K_BITMAP1 {
                    b1_sync_to_tex(payload as *mut u8, &dc.px);
                    unsafe { (*(payload as *mut D2dBitmap1)).bmp.px = core::mem::take(&mut dc.px); }
                }
                else { unsafe { (*(payload as *mut D2dBitmap)).px = core::mem::take(&mut dc.px); } }
                return Some(r);
            }
            let (w, h, px) = bufs.get_mut(&id)?;
            let (w, h) = (*w, *h);
            let mut dc = Dc { w, h, px: core::mem::take(px),
                sel_brush: 0, sel_pen: 0, sel_font: 0, text_color: 0, bk_color: 0, bk_mode: 1,
                window: 0, cursor_x: 0, cursor_y: 0, sel_bitmap: 0, text_align: 0, saved: Vec::new() };
            let r = f(&mut dc);
            *px = core::mem::take(&mut dc.px);
            return Some(r);
        }
    };
    let r = { let dc_ref = g.dcs.get_mut(&dcid)?; f(dc_ref) };
    // DC targets bound to a selected bitmap: flush pixels into the bitmap object
    // so GetDIBits reads the same surface.
    if let TargetSurface::Dc(_) = t.surface {
        super::gdi::flush_dc_bitmap(&mut g, dcid);
    }
    Some(r)
}

extern "win64" fn target_dims(t: &D2dTarget) -> (i32, i32) {
    if t.w > 0 && t.h > 0 { return (t.w, t.h); }
    let g = k().lock().unwrap();
    match t.surface {
        TargetSurface::Hwnd(hwnd) => g.windows.get(&(hwnd as u64)).map(|w| ((w.client.2 - w.client.0).max(1), (w.client.3 - w.client.1).max(1))).unwrap_or((t.w.max(1), t.h.max(1))),
        TargetSurface::Dc(dc) => g.dcs.get(&dc).map(|d| (d.w, d.h)).unwrap_or((t.w, t.h)),
        TargetSurface::Bitmap(id) => {
            let bufs = bitmap_bufs().lock().unwrap();
            if let Some(b) = bufs.get(&id) { (b.0, b.1) } else {
                drop(bufs);
                let (kind, payload) = obj_kind_payload(id as *mut D2dObj);
                if kind == K_BITMAP1 { let b = unsafe { &*(payload as *const D2dBitmap1) }; (b.bmp.w as i32, b.bmp.h as i32) }
                else if kind == K_BITMAP { let b = unsafe { &*(payload as *const D2dBitmap) }; (b.w as i32, b.h as i32) }
                else { (t.w, t.h) }
            }
        }
    }
}

extern "win64" fn target_apply(t: &D2dTarget, x: f32, y: f32) -> (i32, i32) {
    let m = &t.transform;
    let (tx, ty) = (m[4], m[5]);
    ((x * m[0] + y * m[2] + tx).round() as i32, (x * m[1] + y * m[3] + ty).round() as i32)
}
/// Effective clip bounds for a target in pixel coordinates (screen space).
extern "win64" fn clip_bounds(t: &D2dTarget) -> (i32, i32, i32, i32) {
    match t.clip {
        Some((l, tp, r, b)) => {
            let (x0, y0, x1, y1) = target_rect(t, l, tp, r, b);
            (x0, y0, x1, y1)
        }
        None => (i32::MIN / 2, i32::MIN / 2, i32::MAX / 2, i32::MAX / 2),
    }
}
/// Transform a rect (axis-aligned transforms only for exact bounds; general
/// transforms map the two corners).
extern "win64" fn target_rect(t: &D2dTarget, l: f32, top: f32, r: f32, b: f32) -> (i32, i32, i32, i32) {
    let (x0, y0) = target_apply(t, l, top);
    let (x1, y1) = target_apply(t, r, b);
    (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1))
}

// ---- RenderTarget implementation -------------------------------------------

extern "win64" fn rt_draw_line(this: *mut D2dObj, p0: u64, p1: u64, brush: *mut D2dObj, width: f32, _style: u64) {
    // MS x64 ABI: 8-byte structs (D2D1_POINT_2F) are passed as one integer
    // register, so the two points arrive packed as u64.
    let x0 = f32::from_bits(p0 as u32); let y0 = f32::from_bits((p0 >> 32) as u32);
    let x1 = f32::from_bits(p1 as u32); let y1 = f32::from_bits((p1 >> 32) as u32);
    let t = rt_target(this); let Some(b) = brush_color(brush) else { return };
    let (r, g, bl, a) = (b.r, b.g, b.b, b.a);
    let w = width.max(1.0);
    with_target_dc(&t, |dc| {
        let (ax, ay) = target_apply(&t, x0, y0);
        let (bx, by) = target_apply(&t, x1, y1);
        let steps = (bx - ax).abs().max((by - ay).abs()).max(1);
        let half = (w / 2.0).round() as i32;
        let (base, alpha) = ColorF { r, g, b: bl, a }.rgb();
        for s in 0..=steps {
            let px = ax + (bx - ax) * s / steps;
            let py = ay + (by - ay) * s / steps;
            for dy in -half..=half {
                for dx in -half..=half {
                    let (x, y) = (px + dx, py + dy);
                    if x < 0 || y < 0 || x >= dc.w || y >= dc.h { continue; }
                    let i = (y * dc.w + x) as usize;
                    dc.px[i] = blend(dc.px[i], base, alpha);
                }
            }
        }
    });
}
extern "win64" fn rt_draw_rectangle(this: *mut D2dObj, rc: *const u8, brush: *mut D2dObj, width: f32, style: u64) {
    if rc.is_null() { return; }
    let (l, t, r, b) = (f32_at(rc, 0), f32_at(rc, 4), f32_at(rc, 8), f32_at(rc, 12));
    let pk = |x: f32, y: f32| -> u64 { (x.to_bits() as u64) | ((y.to_bits() as u64) << 32) };
    rt_draw_line(this, pk(l, t), pk(r, t), brush, width, style);
    rt_draw_line(this, pk(r, t), pk(r, b), brush, width, style);
    rt_draw_line(this, pk(r, b), pk(l, b), brush, width, style);
    rt_draw_line(this, pk(l, b), pk(l, t), brush, width, style);
}
extern "win64" fn rt_fill_rectangle(this: *mut D2dObj, rc: *const u8, brush: *mut D2dObj) {
    if rc.is_null() { return; }
    let (l, t, r, b) = (f32_at(rc, 0), f32_at(rc, 4), f32_at(rc, 8), f32_at(rc, 12));
    let Some(col) = brush_color(brush) else { return };
    let tgt = rt_target(this);
    let (x0, y0, x1, y1) = target_rect(&tgt, l, t, r, b);
    let (cl, ct, cr, cb2) = clip_bounds(&tgt);
    let (x0, y0, x1, y1) = (x0.max(cl), y0.max(ct), x1.min(cr), y1.min(cb2));
    let (rgb, a) = col.rgb();
    with_target_dc(&tgt, |dc| {
        for y in y0..y1 {
            if y < 0 || y >= dc.h { continue; }
            for x in x0..x1 {
                if x < 0 || x >= dc.w { continue; }
                let i = (y * dc.w + x) as usize;
                dc.px[i] = blend(dc.px[i], rgb, a);
            }
        }
    });
}
extern "win64" fn rt_draw_rounded_rect(this: *mut D2dObj, rr: *const u8, brush: *mut D2dObj, width: f32, style: u64) {
    if rr.is_null() { return; }
    let rc = rr; // rounded rect starts with D2D1_RECT_F
    rt_draw_rectangle(this, rc, brush, width, style);
}
extern "win64" fn rt_fill_rounded_rect(this: *mut D2dObj, rr: *const u8, brush: *mut D2dObj) {
    if rr.is_null() { return; }
    rt_fill_rectangle(this, rr, brush);
}
extern "win64" fn rt_draw_ellipse(this: *mut D2dObj, e: *const u8, brush: *mut D2dObj, width: f32) {
    if e.is_null() { return; }
    let (cx, cy, rx, ry) = (f32_at(e, 0), f32_at(e, 4), f32_at(e, 8), f32_at(e, 12));
    let Some(col) = brush_color(brush) else { return };
    let tgt = rt_target(this);
    let (rgb, a) = col.rgb();
    let w = width.max(1.0);
    with_target_dc(&tgt, |dc| {
        let (px, py) = target_apply(&tgt, cx, cy);
        let (pxf, pyf) = (px as f32, py as f32);
        let (prx, pry) = ((rx * tgt.transform[0]).abs().max(1.0), (ry * tgt.transform[3]).abs().max(1.0));
        let n = ((prx + pry) * 4.0) as i32;
        for s in 0..n.max(16) {
            let ang = s as f32 / n.max(16) as f32 * std::f32::consts::TAU;
            let x = (pxf + prx * ang.cos()) as i32;
            let y = (pyf + pry * ang.sin()) as i32;
            let half = (w / 2.0).floor() as i32;
            for dy in -half..=half {
                for dx in -half..=half {
                    let (xx, yy) = (x as i32 + dx, y as i32 + dy);
                    if xx < 0 || yy < 0 || xx >= dc.w || yy >= dc.h { continue; }
                    let i = (yy * dc.w + xx) as usize;
                    dc.px[i] = blend(dc.px[i], rgb, a);
                }
            }
        }
    });
}
extern "win64" fn rt_fill_ellipse(this: *mut D2dObj, e: *const u8, brush: *mut D2dObj) {
    if e.is_null() { return; }
    let (cx, cy, rx, ry) = (f32_at(e, 0), f32_at(e, 4), f32_at(e, 8), f32_at(e, 12));
    let Some(col) = brush_color(brush) else { return };
    let tgt = rt_target(this);
    let (rgb, a) = col.rgb();
    with_target_dc(&tgt, |dc| {
        let (pxi, pyi) = target_apply(&tgt, cx, cy);
        let (px, py) = (pxi as f32, pyi as f32);
        let prx = (rx * tgt.transform[0]).abs().max(0.5);
        let pry = (ry * tgt.transform[3]).abs().max(0.5);
        let (cl, ct, cr, cb2) = clip_bounds(&tgt);
        let y0 = ((py - pry).floor() as i32).max(ct); let y1 = ((py + pry).ceil() as i32).min(cb2);
        let x0 = ((px - prx).floor() as i32).max(cl); let x1 = ((px + prx).ceil() as i32).min(cr);
        for y in y0..=y1 {
            if y < 0 || y >= dc.h { continue; }
            for x in x0..=x1 {
                if x < 0 || x >= dc.w { continue; }
                // 4x4 supersampled coverage for anti-aliased edges.
                let mut hits = 0u32;
                for sy in 0..4 { for sx in 0..4 {
                    let nx = (x as f32 + (sx as f32 + 0.5) / 4.0 - px) / prx;
                    let ny = (y as f32 + (sy as f32 + 0.5) / 4.0 - py) / pry;
                    if nx * nx + ny * ny <= 1.0 { hits += 1; }
                } }
                if hits > 0 {
                    let i = (y * dc.w + x) as usize;
                    dc.px[i] = blend(dc.px[i], rgb, a * hits / 16);
                }
            }
        }
    });
}
extern "win64" fn rt_draw_geometry(this: *mut D2dObj, geom: *mut D2dObj, brush: *mut D2dObj, width: f32) {
    if geom.is_null() { return; }
    let (kind, payload) = obj_kind_payload(geom);
    match kind {
        K_RECT => { let g = unsafe { &*(payload as *const D2dRectGeom) }; let rc = [g.rc.0, g.rc.1, g.rc.2, g.rc.3]; rt_draw_rectangle(this, rc.as_ptr() as *const u8, brush, width, 0); }
        K_ELLIPSE => { let g = unsafe { &*(payload as *const D2dEllipseGeom) }; let e = [g.e.0, g.e.1, g.e.2, g.e.3]; rt_draw_ellipse(this, e.as_ptr() as *const u8, brush, width); }
        K_PATH_GEOM => {
            let g = unsafe { &*(payload as *const D2dPathGeom) };
            let Some(col) = brush_color(brush) else { return };
            let tgt = rt_target(this);
            let (rgb, a) = col.rgb();
            let w = width.max(1.0);
            with_target_dc(&tgt, |dc| {
                for fig in &g.figures {
                    let n = fig.len();
                    for i in 0..n {
                        let (x0, y0) = fig[i]; let (x1, y1) = fig[(i + 1) % n];
                        let (ax, ay) = target_apply(&tgt, x0, y0);
                        let (bx, by) = target_apply(&tgt, x1, y1);
                        let steps = (ax - bx).abs().max((ay - by).abs()).max(1) * 2;
                        for s in 0..=steps {
                            let t = s as f32 / steps as f32;
                            let x = (ax as f32 + (bx - ax) as f32 * t).round() as i32;
                            let y = (ay as f32 + (by - ay) as f32 * t).round() as i32;
                            let half = (w / 2.0).floor() as i32;
                            for dy in -half..=half { for dx in -half..=half {
                                let (xx, yy) = (x + dx, y + dy);
                                if xx < 0 || yy < 0 || xx >= dc.w || yy >= dc.h { continue; }
                                let idx = (yy * dc.w + xx) as usize;
                                dc.px[idx] = blend(dc.px[idx], rgb, a);
                            } }
                        }
                    }
                }
            });
        }
        _ => {}
    }
}
extern "win64" fn rt_fill_geometry(this: *mut D2dObj, geom: *mut D2dObj, brush: *mut D2dObj) {
    if geom.is_null() { return; }
    let (kind, payload) = obj_kind_payload(geom);
    match kind {
        K_RECT => { let g = unsafe { &*(payload as *const D2dRectGeom) }; let rc = [g.rc.0, g.rc.1, g.rc.2, g.rc.3]; rt_fill_rectangle(this, rc.as_ptr() as *const u8, brush); }
        K_ELLIPSE => { let g = unsafe { &*(payload as *const D2dEllipseGeom) }; let e = [g.e.0, g.e.1, g.e.2, g.e.3]; rt_fill_ellipse(this, e.as_ptr() as *const u8, brush); }
        K_PATH_GEOM => {
            let g = unsafe { &*(payload as *const D2dPathGeom) };
            let Some(col) = brush_color(brush) else { return };
            let tgt = rt_target(this);
            let (rgb, a) = col.rgb();
            with_target_dc(&tgt, |dc| {
                for fig in &g.figures {
                    let n = fig.len();
                    if n < 3 { continue; }
                    // Transform the polygon into pixel space once (float).
                    let pts: Vec<(f32, f32)> = fig.iter().map(|&(x, y)| {
                        let (px, py) = target_apply(&tgt, x, y);
                        (px as f32, py as f32)
                    }).collect();
                    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                    for &(x, y) in &pts { if x < b.0 { b.0 = x; } if y < b.1 { b.1 = y; } if x > b.2 { b.2 = x; } if y > b.3 { b.3 = y; } }
                    let (cl, ct, cr, cb2) = clip_bounds(&tgt);
                    let y0 = (b.1.floor() as i32).max(ct); let y1 = (b.3.ceil() as i32).min(cb2);
                    let x0 = (b.0.floor() as i32).max(cl); let x1 = (b.2.ceil() as i32).min(cr);
                    for y in y0..=y1 {
                        if y < 0 || y >= dc.h { continue; }
                        for x in x0..=x1 {
                            if x < 0 || x >= dc.w { continue; }
                            let mut hits = 0u32;
                            for sy in 0..4 { for sx in 0..4 {
                                let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                                let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                                let mut c = false;
                                for i in 0..n {
                                    let (ax, ay) = pts[i]; let (bx, by) = pts[(i + 1) % n];
                                    if ((ay > py) != (by > py)) && (px < (bx - ax) * (py - ay) / (by - ay) + ax) { c = !c; }
                                }
                                if c { hits += 1; }
                            } }
                            if hits > 0 {
                                let idx = (y * dc.w + x) as usize;
                                dc.px[idx] = blend(dc.px[idx], rgb, a * hits / 16);
                            }
                        }
                    }
                }
            });
        }
        _ => {}
    }
}
extern "win64" fn rt_draw_bitmap(this: *mut D2dObj, bmp: *mut D2dObj, dst: *const u8, opacity: f32, _interp: u32, src: *const u8) {
    if bmp.is_null() { return; }
    let (kind, payload) = obj_kind_payload(bmp);
    if kind != K_BITMAP { return; }
    let bm = unsafe { &*(payload as *const D2dBitmap) };
    let tgt = rt_target(this);
    let (dl, dt, dr, db) = if dst.is_null() { (0.0, 0.0, bm.w as f32, bm.h as f32) } else { (f32_at(dst, 0), f32_at(dst, 4), f32_at(dst, 8), f32_at(dst, 12)) };
    let (x0, y0, x1, y1) = target_rect(&tgt, dl, dt, dr, db);
    let (dw, dh) = ((x1 - x0).max(1), (y1 - y0).max(1));
    let (sl, st, sr, sb) = if src.is_null() { (0.0, 0.0, bm.w as f32, bm.h as f32) } else { (f32_at(src, 0), f32_at(src, 4), f32_at(src, 8), f32_at(src, 12)) };
    let a = (opacity.clamp(0.0, 1.0) * 255.0) as u32;
    with_target_dc(&tgt, |dc| {
        for y in 0..dh {
            for x in 0..dw {
                let sxp = sl + (x as f32 + 0.5) / dw as f32 * (sr - sl);
                let syp = st + (y as f32 + 0.5) / dh as f32 * (sb - st);
                let si = (syp.floor() as i32).clamp(0, bm.h as i32 - 1) as usize * bm.w as usize + (sxp.floor() as i32).clamp(0, bm.w as i32 - 1) as usize;
                let c = bm.px[si];
                let (dx, dy) = (x0 + x, y0 + y);
                if dx < 0 || dy < 0 || dx >= dc.w || dy >= dc.h { continue; }
                let di = (dy * dc.w + dx) as usize;
                dc.px[di] = blend(dc.px[di], c, a);
            }
        }
    });
}

/// DrawTextLayout(rt, origin D2D1_POINT_2F (packed u64), IDWriteTextLayout,
/// brush, options): draws the DirectWrite layout's text at `origin` with the
/// brush colour, honouring the layout's size/alignment/wrapping.
extern "win64" fn rt_draw_text_layout(this: *mut D2dObj, origin: u64, layout: *mut crate::win32k::dwrite::DwObj, brush: *mut D2dObj, _options: u32) {
    let Some(col) = brush_color(brush) else { return };
    let Some(f) = crate::win32k::dwrite::fmt_state(layout) else { return; };
    let ox = f32::from_bits(origin as u32); let oy = f32::from_bits((origin >> 32) as u32);
    let px_size = crate::win32k::dwrite::text_px_size(f);
    let df = f.clone();
    let lw = if df.max_width > 0.0 { df.max_width } else { 0.0 };
    let r = crate::win32k::dwrite::layout_of(&df, lw);
    let tgt = rt_target(this);
    let (rgb, a) = col.rgb();
    let (bx, by) = target_apply(&tgt, ox, oy);
    let lh = r.line_height;
    with_target_dc(&tgt, |dc| {
        let mut line_y = by as f32;
        for line in &r.lines {
            let lw_px = crate::font::measure(line, px_size).0;
            let xoff = match df.text_align {
                1 => if df.max_width > 0.0 { (df.max_width - lw_px as f32).max(0.0) as i32 } else { 0 },
                2 => if df.max_width > 0.0 { ((df.max_width - lw_px as f32) / 2.0).max(0.0) as i32 } else { 0 },
                _ => 0,
            };
            let mut ops: Vec<(i32, i32, u32)> = Vec::new();
            let _ = crate::font::draw_cov(line, bx + xoff, line_y.round() as i32, px_size, None, |x, y, cov| ops.push((x, y, cov)), &mut |_a, _b, _c, _d, _e| {});
            for (x, y, cov) in ops {
                if x < 0 || y < 0 || x >= dc.w || y >= dc.h { continue; }
                let i = (y * dc.w + x) as usize;
                dc.px[i] = blend(dc.px[i], rgb, cov * a / 255);
            }
            line_y += lh;
        }
    });
}

/// DrawText(rt, string, len, textFormat, layoutRect, brush, options, measuring).
/// We ignore the DWrite text format object and draw with a 16px (or format
/// height, if it is one of ours) face using the brush colour.
/// DrawGlyphRun(rt, baselineOrigin D2D1_POINT_2F packed in one register,
/// DWRITE_GLYPH_RUN*, brush, measuringMode).  Glyph indices carry Unicode
/// code points from our IDWriteTextLayout::Draw, so each is rasterized with
/// the TrueType engine at `fontEmSize` DIPs (96 DPI => pixels).
extern "win64" fn rt_draw_glyph_run(this: *mut D2dObj, origin: u64, run: *const u8, brush: *mut D2dObj, _measuring: u32) {
    if run.is_null() { return; }
    let Some(col) = brush_color(brush) else { return };
    let ox = f32::from_bits(origin as u32); let oy = f32::from_bits((origin >> 32) as u32);
    let em = f32_at(run, 8).max(1.0);
    let px_size = em.round().max(1.0) as i32;
    let count = u32_at(run, 12) as usize;
    let indices = unsafe { *(run.add(16) as *const *const u16) };
    let advances = unsafe { *(run.add(24) as *const *const f32) };
    let tgt = rt_target(this);
    let (rgb, a) = col.rgb();
    let (bx, by) = target_apply(&tgt, ox, oy);
    with_target_dc(&tgt, |dc| {
        let mut x = bx as f32;
        for i in 0..count {
            let code = if indices.is_null() { 32u32 } else { (unsafe { *indices.add(i) }) as u32 };
            let ch = char::from_u32(code).unwrap_or(' ');
            if ch != ' ' && ch != '\t' {
                let s = ch.to_string();
                let mut ops: Vec<(i32, i32, u32)> = Vec::new();
                let _ = crate::font::draw_cov(&s, x.round() as i32, by, px_size, None, |gx, gy, cov| ops.push((gx, gy, cov)), &mut |_a, _b, _c, _d, _e| {});
                for (gx, gy, cov) in ops {
                    if gx < 0 || gy < 0 || gx >= dc.w || gy >= dc.h { continue; }
                    let idx = (gy * dc.w + gx) as usize;
                    dc.px[idx] = blend(dc.px[idx], rgb, cov * a / 255);
                }
            }
            let adv = if advances.is_null() { crate::font::advance(code, px_size) as f32 } else { unsafe { *advances.add(i) } };
            x += adv;
        }
    });
}

extern "win64" fn rt_draw_text(this: *mut D2dObj, string: *const u16, len: u32, _fmt: *mut D2dObj, rc: *const u8, brush: *mut D2dObj, _options: u32, _measuring: u32) {
    if string.is_null() { return; }
    let Some(col) = brush_color(brush) else { return };
    let s = if len == u32::MAX { win64_wstr(string) } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(string, len as usize) }) };
    let tgt = rt_target(this);
    let (rgb, a) = col.rgb();
    let (px_size, rect) = if rc.is_null() { (16i32, (0f32, 0f32, f32::MAX, f32::MAX)) } else { (16i32, (f32_at(rc, 0), f32_at(rc, 4), f32_at(rc, 8), f32_at(rc, 12))) };
    // Try to get the font size from our text format object (D2dTextFormat payload: size at +0).
    let mut px_size = px_size;
    let mut dwfmt: Option<crate::win32k::dwrite::DwTextFormat> = None;
    if !_fmt.is_null() {
        // A DirectWrite IDWriteTextFormat created by dwrite.dll?
        if let Some(f) = crate::win32k::dwrite::fmt_state(_fmt as *mut crate::win32k::dwrite::DwObj) {
            px_size = crate::win32k::dwrite::text_px_size(f);
            dwfmt = Some(f.clone());
        } else {
            let (fk, fp) = obj_kind_payload(_fmt);
            if fk == K_TEXTFORMAT && !fp.is_null() {
                let sz = unsafe { *(fp as *const f32) };
                if sz >= 4.0 && sz <= 200.0 { px_size = sz.round() as i32; }
            }
        }
    }
    let mut line_y = target_apply(&tgt, rect.0, rect.1).1 as f32;
    let (mut lx, _) = target_apply(&tgt, rect.0, rect.1);
    lx = lx.max(0);
    // Wrap at the layout rect width when provided.
    let maxw = if rc.is_null() { i32::MAX } else { (target_apply(&tgt, rect.2, 0.0).0 - target_apply(&tgt, rect.0, 0.0).0).max(1) };
    let mut lines: Vec<String> = Vec::new();
    for raw in s.split('\n') {
        if maxw == i32::MAX { lines.push(raw.to_string()); continue; }
        let mut cur = String::new();
        let mut curw = 0;
        for ch in raw.chars() {
            let cw = crate::font::advance(ch as u32, px_size);
            if curw + cw > maxw && !cur.is_empty() {
                // break at last space if possible
                if let Some(sp) = cur.rfind(' ') {
                    let rest = cur[sp + 1..].to_string();
                    cur.truncate(sp);
                    lines.push(core::mem::take(&mut cur));
                    cur = rest;
                    curw = crate::font::measure(&cur, px_size).0;
                } else {
                    lines.push(core::mem::take(&mut cur));
                    curw = 0;
                }
            }
            cur.push(ch);
            curw += cw;
        }
        lines.push(cur);
    }
    let lh = (px_size as f32 * 1.25).round() as i32;
    // With a DirectWrite text format: honour its word wrapping, alignment and
    // paragraph alignment.  Without one, wrap at the layout rect width.
    let mut lines: Vec<String> = lines;
    let mut align_x: Vec<i32> = Vec::new();
    if let Some(df0) = &dwfmt {
        // The layout text comes from the DrawText string; the format only
        // carries styling/wrapping/alignment.
        let mut df = df0.clone();
        df.text = s.clone();
        let lw = if df.max_width > 0.0 { df.max_width } else if maxw == i32::MAX { 0.0 } else { maxw as f32 };
        let r = crate::win32k::dwrite::layout_of(&df, lw);
        if !r.lines.is_empty() { lines = r.lines; }
        let df = &df;
        for line in &lines {
            let lw = crate::font::measure(line, px_size).0;
            let xoff = match df.text_align { 1 => (maxw - lw).max(0), 2 => ((maxw - lw) / 2).max(0), _ => 0 };
            align_x.push(xoff);
        }
        if df.para_align == 2 {
            let total = lines.len() as i32 * lh;
            let recth = if rc.is_null() { total } else { (rect.3 - rect.1) as i32 };
            if recth > total { line_y += ((recth - total) / 2) as f32; }
        } else if df.para_align == 1 {
            let total = lines.len() as i32 * lh;
            let recth = if rc.is_null() { total } else { (rect.3 - rect.1) as i32 };
            if recth > total { line_y += (recth - total) as f32; }
        }
    }
    with_target_dc(&tgt, |dc| {
        for (li, line) in lines.iter().enumerate() {
            let ox = *align_x.get(li).unwrap_or(&0);
            let mut ops: Vec<(i32, i32, u32)> = Vec::new();
            let _ = crate::font::draw_cov(line, lx + ox, line_y.round() as i32, px_size, None, |x, y, cov| ops.push((x, y, cov)), &mut |_a, _b, _c, _d, _e| {});
            for (x, y, cov) in ops {
                if x < 0 || y < 0 || x >= dc.w || y >= dc.h { continue; }
                let i = (y * dc.w + x) as usize;
                dc.px[i] = blend(dc.px[i], rgb, cov * a / 255);
            }
            line_y += lh as f32;
        }
    });
}
extern "win64" fn rt_clear(this: *mut D2dObj, color: *const u8) {
    let c = ColorF::from_ptr(color);
    let (rgb, _a) = c.rgb();
    let tgt = rt_target(this);
    with_target_dc(&tgt, |dc| { for p in dc.px.iter_mut() { *p = rgb; } });
}
extern "win64" fn rt_get_size(this: *mut D2dObj, out: *mut u64) -> *mut u64 {
    let t = rt_target(this);
    let (w, h) = target_dims(&t);
    let v = ((w as f32).to_bits() as u64) | (((h as f32).to_bits() as u64) << 32);
    if !out.is_null() { unsafe { *(out as *mut u64) = v; } }
    out
}
extern "win64" fn rt_get_pixel_size(this: *mut D2dObj, out: *mut u64) -> *mut u64 {
    let t = rt_target(this);
    let (w, h) = target_dims(&t);
    let v = ((w.max(0) as u32) as u64) | (((h.max(0) as u32) as u64) << 32);
    if !out.is_null() { unsafe { *(out as *mut u64) = v; } }
    out
}
extern "win64" fn rt_get_dpi(this: *mut D2dObj, dx: *mut f32, dy: *mut f32) {
    let t = rt_target(this);
    unsafe { if !dx.is_null() { *dx = t.dpi_x; } if !dy.is_null() { *dy = t.dpi_y; } }
}
extern "win64" fn rt_set_dpi(this: *mut D2dObj, dx: f32, dy: f32) {
    rt_target_mut(this, |t| { t.dpi_x = if dx > 0.0 { dx } else { 96.0 }; t.dpi_y = if dy > 0.0 { dy } else { 96.0 }; });
}
extern "win64" fn rt_set_transform(this: *mut D2dObj, m: *const u8) {
    rt_target_mut(this, |t| {
        if m.is_null() { t.transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]; }
        else { for i in 0..6 { t.transform[i] = f32_at(m, i * 4); } }
    });
}
extern "win64" fn rt_get_transform(this: *mut D2dObj, m: *mut u8) {
    if m.is_null() { return; }
    rt_target_mut(this, |t| { for i in 0..6 { unsafe { *(m.add(i * 4) as *mut f32) = t.transform[i]; } } });
}
extern "win64" fn rt_push_clip(this: *mut D2dObj, rc: *const u8, _aa: u32) {
    if rc.is_null() { return; }
    rt_target_mut(this, |t| {
        let prev = t.clip;
        let mut newc = (f32_at(rc, 0), f32_at(rc, 4), f32_at(rc, 8), f32_at(rc, 12));
        if let Some(p) = prev {
            newc = (newc.0.max(p.0), newc.1.max(p.1), newc.2.min(p.2), newc.3.min(p.3));
        }
        t.clip_stack.push(prev);
        t.clip = Some(newc);
    });
}
extern "win64" fn rt_pop_clip(this: *mut D2dObj) { rt_target_mut(this, |t| { t.clip = t.clip_stack.pop().unwrap_or(None); }); }
/// D2D1_PIXEL_FORMAT { DXGI_FORMAT format; D2D1_ALPHA_MODE alphaMode; }.
/// MSVC C++ ABI: a member function returning a struct takes a hidden return
/// pointer in RDX and returns it in RAX (sret).  Real d2d1.dll is MSVC-built,
/// so callers (Notepad4) pass the buffer in RDX — match that ABI.
extern "win64" fn rt_get_pixel_format(this: *mut D2dObj, out: *mut u64) -> *mut u64 {
    let t = rt_target(this);
    let v = ((t.pixel_format as u64) & 0xffff) | ((1u64 /* PREMULTIPLIED */) << 32);
    if !out.is_null() { unsafe { *(out as *mut u64) = v; return out; } }
    out
}
extern "win64" fn rt_begin_draw(_this: *mut D2dObj) {}
extern "win64" fn rt_end_draw(this: *mut D2dObj) -> i32 {
    // Flip the swap chain: composite Hwnd targets into the framebuffer.
    let t = rt_target(this);
    if let TargetSurface::Hwnd(_) = t.surface { let mut g = k().lock().unwrap(); g.composite(); }
    0
}
extern "win64" fn rt_is_supported(this: *mut D2dObj, _props: *const u8) -> i32 { let _ = rt_target(this); 1 }
extern "win64" fn rt_get_max_bitmap_size(_this: *mut D2dObj) -> u32 { 4096 }

// HwndRenderTarget extras
extern "win64" fn hrt_check_window_state(_this: *mut D2dObj) -> u32 { 0 } // D2D1_WINDOW_STATE_NONE
extern "win64" fn hrt_resize(this: *mut D2dObj, size: *const u8) -> i32 {
    if size.is_null() { return e_invalidarg(); }
    let w = u32_at(size, 0) as i32; let h = u32_at(size, 4) as i32;
    rt_target_mut(this, |t| { t.w = w; t.h = h; });
    // Resize the window's backing DC to match.
    let t = rt_target(this);
    if let TargetSurface::Hwnd(hwnd) = t.surface {
        let mut g = k().lock().unwrap();
        if let Some(dc) = g.windows.get(&(hwnd as u64)).and_then(|w| w.dc) {
            if let Some(d) = g.dcs.get_mut(&dc) { d.w = w.max(1); d.h = h.max(1); d.px = vec![0x00ffffff; (w.max(1) * h.max(1)) as usize]; }
        }
    }
    0
}
extern "win64" fn hrt_get_hwnd(this: *mut D2dObj) -> u64 {
    let t = rt_target(this);
    match t.surface { TargetSurface::Hwnd(h) => h, _ => 0 }
}
extern "win64" fn dcrt_bind_dc(this: *mut D2dObj, hdc: u64, sub: *const i32) -> i32 {
    if hdc == 0 { return e_invalidarg(); }
    rt_target_mut(this, |t| {
        t.surface = TargetSurface::Dc(hdc);
        if !sub.is_null() { t.w = unsafe { *sub.add(2) - *sub }; t.h = unsafe { *sub.add(3) - *sub.add(1) }; }
    });
    0
}

// ---- brush implementation --------------------------------------------------

extern "win64" fn brush_set_color(this: *mut D2dObj, c: *const u8) {
    let col = ColorF::from_ptr(c);
    obj_payload_mut::<D2dBrush>(this, |b| b.color = col);
}
extern "win64" fn brush_get_color(this: *mut D2dObj, out: *mut u8) {
    if out.is_null() { return; }
    let c = obj_payload::<D2dBrush, _>(this, |b| b.color).unwrap_or_default();
    unsafe { *(out as *mut f32) = c.r; *(out.add(4) as *mut f32) = c.g; *(out.add(8) as *mut f32) = c.b; *(out.add(12) as *mut f32) = c.a; }
}
extern "win64" fn brush_set_opacity(this: *mut D2dObj, o: f32) { obj_payload_mut::<D2dBrush>(this, |b| b.opacity = o.clamp(0.0, 1.0)); }
extern "win64" fn brush_get_opacity(this: *mut D2dObj) -> f32 { obj_payload::<D2dBrush, _>(this, |b| b.opacity).unwrap_or(1.0) }
extern "win64" fn brush_set_transform(this: *mut D2dObj, m: *const u8) {
    if m.is_null() { return; }
    let mut arr = [0f32; 6]; for i in 0..6 { arr[i] = f32_at(m, i * 4); }
    obj_payload_mut::<D2dBrush>(this, |b| b.transform = arr);
}
extern "win64" fn brush_get_transform(this: *mut D2dObj, m: *mut u8) {
    if m.is_null() { return; }
    let arr = obj_payload::<D2dBrush, _>(this, |b| b.transform).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    for i in 0..6 { unsafe { *(m.add(i * 4) as *mut f32) = arr[i]; } }
}

// ---- geometry implementation ------------------------------------------------

extern "win64" fn rectgeom_get_rect(this: *mut D2dObj, out: *mut u8) {
    if out.is_null() { return; }
    let rc = obj_payload::<D2dRectGeom, _>(this, |g| g.rc).unwrap_or((0.0, 0.0, 0.0, 0.0));
    unsafe { *(out as *mut f32) = rc.0; *(out.add(4) as *mut f32) = rc.1; *(out.add(8) as *mut f32) = rc.2; *(out.add(12) as *mut f32) = rc.3; }
}
extern "win64" fn ellipsegeom_get_ellipse(this: *mut D2dObj, out: *mut u8) {
    if out.is_null() { return; }
    let e = obj_payload::<D2dEllipseGeom, _>(this, |g| g.e).unwrap_or((0.0, 0.0, 0.0, 0.0));
    unsafe { *(out as *mut f32) = e.0; *(out.add(4) as *mut f32) = e.1; *(out.add(8) as *mut f32) = e.2; *(out.add(12) as *mut f32) = e.3; }
}

// ---- bitmap implementation --------------------------------------------------

extern "win64" fn bmp_get_size(this: *mut D2dObj, out: *mut u64) -> *mut u64 {
    let (w, h) = obj_payload::<D2dBitmap, _>(this, |b| (b.w as f32, b.h as f32)).unwrap_or((0.0, 0.0));
    if !out.is_null() { unsafe { *(out as *mut u64) = (w.to_bits() as u64) | ((h.to_bits() as u64) << 32); } }
    out
}
extern "win64" fn bmp_get_pixel_size(this: *mut D2dObj, out: *mut u64) -> *mut u64 {
    let (w, h) = obj_payload::<D2dBitmap, _>(this, |b| (b.w, b.h)).unwrap_or((0, 0));
    if !out.is_null() { unsafe { *(out as *mut u64) = (w as u64) | ((h as u64) << 32); } }
    out
}
extern "win64" fn bmp_get_pixel_format(_this: *mut D2dObj, out: *mut u64) -> *mut u64 {
    if !out.is_null() { unsafe { *(out as *mut u64) = (87u64) | (1u64 << 32); } }
    out
}
extern "win64" fn bmp_get_dpi(this: *mut D2dObj, dx: *mut f32, dy: *mut f32) {
    let d = obj_payload::<D2dBitmap, _>(this, |b| b.dpi).unwrap_or(96.0);
    unsafe { if !dx.is_null() { *dx = d; } if !dy.is_null() { *dy = d; } }
}

// ---- gradient brushes -------------------------------------------------------

extern "win64" fn stops_count(this: *mut D2dObj) -> u32 { obj_payload::<D2dGradientStops, _>(this, |s| s.stops.len() as u32).unwrap_or(0) }
extern "win64" fn stops_get(this: *mut D2dObj, out: *mut u8, n: u32) {
    if out.is_null() { return; }
    if let Some(s) = obj_payload::<D2dGradientStops, _>(this, |s| s.stops.iter().map(|g| (g.pos, g.color.r, g.color.g, g.color.b, g.color.a)).collect::<Vec<_>>()) {
        for (i, (pos, r, g, b, a)) in s.into_iter().take(n as usize).enumerate() {
            let p = unsafe { out.add(i * 20) };
            unsafe { *(p as *mut f32) = pos; *(p.add(4) as *mut f32) = r; *(p.add(8) as *mut f32) = g; *(p.add(12) as *mut f32) = b; *(p.add(16) as *mut f32) = a; }
        }
    }
}
extern "win64" fn stops_gamma(this: *mut D2dObj) -> u32 { obj_payload::<D2dGradientStops, _>(this, |s| s.gamma).unwrap_or(0) }
extern "win64" fn stops_extend(this: *mut D2dObj) -> u32 { obj_payload::<D2dGradientStops, _>(this, |s| s.extend).unwrap_or(0) }
extern "win64" fn linear_set_start(this: *mut D2dObj, p: u64) { let (x, y) = (f32::from_bits(p as u32), f32::from_bits((p >> 32) as u32)); obj_payload_mut::<D2dLinear>(this, |l| l.start = (x, y)); }
extern "win64" fn linear_set_end(this: *mut D2dObj, p: u64) { let (x, y) = (f32::from_bits(p as u32), f32::from_bits((p >> 32) as u32)); obj_payload_mut::<D2dLinear>(this, |l| l.end = (x, y)); }
extern "win64" fn linear_get_start(this: *mut D2dObj, out: *mut u8) { let s = obj_payload::<D2dLinear, _>(this, |l| l.start).unwrap_or((0.0, 0.0)); unsafe { if !out.is_null() { *(out as *mut f32) = s.0; *(out.add(4) as *mut f32) = s.1; } } }
extern "win64" fn linear_get_end(this: *mut D2dObj, out: *mut u8) { let s = obj_payload::<D2dLinear, _>(this, |l| l.end).unwrap_or((0.0, 0.0)); unsafe { if !out.is_null() { *(out as *mut f32) = s.0; *(out.add(4) as *mut f32) = s.1; } } }
extern "win64" fn linear_get_stops(this: *mut D2dObj, out: *mut *mut D2dObj) { if !out.is_null() { unsafe { *out = obj_payload::<D2dLinear, _>(this, |l| l.stops as *mut D2dObj).unwrap_or(core::ptr::null_mut()); } } }

// ---- generic resource helpers ----------------------------------------------

extern "win64" fn resource_get_factory(this: *mut D2dObj, out: *mut *mut c_void) {
    if out.is_null() { return; }
    let f = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    unsafe { *out = f as *mut c_void; }
    if !f.is_null() { add_ref(f as *mut D2dObj); }
}

// ---- vtables ----------------------------------------------------------------

extern "win64" fn vt_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut a: Vec<usize> = vec![0; 16];
        a[0] = common_query_interface as usize;
        a[1] = common_add_ref as usize;
        a[2] = common_release as usize;
        a[3] = factory_reload_metrics as usize;
        a[4] = factory_get_desktop_dpi as usize;
        a[5] = factory_create_rect_geometry as usize;
        a[6] = factory_create_rounded_rect_geometry as usize;
        a[7] = factory_create_ellipse_geometry as usize;
        a[8] = factory_create_geometry_group as usize;
        a[9] = factory_create_transformed_geometry as usize;
        a[10] = factory_create_path_geometry as usize;
        a[11] = factory_create_stroke_style as usize;
        a[12] = factory_create_drawing_state_block as usize;
        a[13] = factory_create_wic_render_target as usize;
        a[14] = factory_create_hwnd_render_target as usize;
        a[15] = factory_create_dxgi_surface_render_target as usize;
        // CreateDCRenderTarget is slot 16
        let mut v: Vec<usize> = a; v.push(factory_create_dc_render_target as usize);
        // ID2D1Factory1 extras (slots 17..): CreateDevice, CreateStrokeStyle
        // (PROPERTIES1), CreatePathGeometry, CreateStrokeStyle, CreatePathGeometry...
        // We expose the same CreateStrokeStyle/CreatePathGeometry where the
        // signature is compatible and a clean E_NOTIMPL stub elsewhere.
        v.push(factory1_create_device as usize); // 17 CreateDevice
        v.push(factory_create_stroke_style as usize); // 18 CreateStrokeStyle(PROPERTIES1)
        v.push(factory_stub_notimpl as usize); // 19 CreatePathGeometry
        v.push(factory_stub_notimpl as usize); // 20 CreateStrokeStyle
        v.push(factory_stub_notimpl as usize); // 21 CreatePathGeometry
        v.push(factory_stub_notimpl as usize); // 22 CreateGeometryGroup
        v.push(factory_stub_notimpl as usize); // 23 CreateTransformedGeometry
        v.push(factory_stub_notimpl as usize); // 24 CreateGeometryGroup
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
/// RenderTarget vtable: IUnknown(3) + resource(1) + 40 base methods
/// (CreateBitmap .. IsSupported) + target-specific extras.
/// Slot map: 0-2 IUnknown, 3 GetFactory, 4 CreateBitmap, ... 28 DrawGlyphRun,
/// 30 SetTransform, ..., 38 Clear, 39 BeginDraw, 40 EndDraw, ...
extern "win64" fn vt_render_target(kind: u32) -> *const usize {
    // kind: 0 = DC target, 1 = Hwnd target, 2 = Bitmap render target
    static VT_HWND: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    static VT_DC: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    static VT_BMP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let hwnd = kind == 1;
    let cell = if hwnd { &VT_HWND } else if kind == 2 { &VT_BMP } else { &VT_DC };
    *cell.get_or_init(|| {
        // Exact ID2D1RenderTarget vtable (57 slots):
        //  0..2 IUnknown, 3 GetFactory, 4 CreateBitmap, 5 CreateBitmapFromWicBitmap,
        //  6 CreateSharedBitmap, 7 CreateBitmapBrush, 8 CreateSolidColorBrush,
        //  9 CreateGradientStopCollection, 10 CreateLinearGradientBrush,
        //  11 CreateRadialGradientBrush, 12 CreateCompatibleRenderTarget,
        //  13 CreateLayer, 14 CreateMesh, 15 DrawLine, 16 DrawRectangle,
        //  17 FillRectangle, 18 DrawRoundedRectangle, 19 FillRoundedRectangle,
        //  20 DrawEllipse, 21 FillEllipse, 22 DrawGeometry, 23 FillGeometry,
        //  24 FillMesh, 25 FillOpacityMask, 26 DrawBitmap, 27 DrawText,
        //  28 DrawTextLayout, 29 DrawGlyphRun, 30 SetTransform, 31 GetTransform,
        //  32 SetAntialiasMode, 33 GetAntialiasMode, 34 SetTextAntialiasMode,
        //  35 GetTextAntialiasMode, 36 SetTextRenderingParams,
        //  37 GetTextRenderingParams, 38 SetTags, 39 GetTags, 40 PushLayer,
        //  41 PopLayer, 42 Flush, 43 SaveDrawingState, 44 RestoreDrawingState,
        //  45 PushAxisAlignedClip, 46 PopAxisAlignedClip, 47 Clear, 48 BeginDraw,
        //  49 EndDraw, 50 GetPixelFormat, 51 SetDpi, 52 GetDpi, 53 GetSize,
        //  54 GetPixelSize, 55 GetMaximumBitmapSize, 56 IsSupported.
        // Target extras: Hwnd 57 CheckWindowState, 58 Resize, 59 GetHwnd;
        //                DC   57 BindDC.
        let mut b: Vec<usize> = vec![rt_noop1 as usize; 57];
        b[0] = common_query_interface as usize;
        b[1] = common_add_ref as usize;
        b[2] = common_release as usize;
        b[3] = resource_get_factory as usize;
        b[4] = rt_create_bitmap as usize;
        b[8] = rt_create_solid_brush as usize;
        b[9] = rt_create_gradient_stops as usize;
        b[10] = rt_create_linear_gradient as usize;
        b[7] = rt_create_bitmap_brush as usize;
        b[12] = rt_create_compatible_render_target as usize;
        b[15] = rt_draw_line as usize;
        b[16] = rt_draw_rectangle as usize;
        b[17] = rt_fill_rectangle as usize;
        b[18] = rt_draw_rounded_rect as usize;
        b[19] = rt_fill_rounded_rect as usize;
        b[20] = rt_draw_ellipse as usize;
        b[21] = rt_fill_ellipse as usize;
        b[22] = rt_draw_geometry as usize;
        b[23] = rt_fill_geometry as usize;
        b[26] = rt_draw_bitmap as usize;
        b[27] = rt_draw_text as usize;
        b[28] = rt_draw_text_layout as usize;
        b[29] = rt_draw_glyph_run as usize;
        b[30] = rt_set_transform as usize;
        b[31] = rt_get_transform as usize;
        b[32] = rt_set_antialias_mode as usize;
        b[33] = rt_get_antialias_mode as usize;
        b[34] = rt_set_text_aa_mode as usize;
        b[35] = rt_get_text_aa_mode as usize;
        b[36] = rt_set_text_params as usize;
        b[37] = rt_get_text_params as usize;
        b[38] = rt_set_tags as usize;
        b[39] = rt_get_tags as usize;
        b[40] = rt_push_layer as usize;
        b[41] = rt_pop_layer as usize;
        b[42] = rt_flush as usize;
        b[43] = rt_save_state as usize;
        b[44] = rt_restore_state as usize;
        b[45] = rt_push_clip as usize;
        b[46] = rt_pop_clip as usize;
        b[47] = rt_clear as usize;
        b[48] = rt_begin_draw as usize;
        b[49] = rt_end_draw as usize;
        b[50] = rt_get_pixel_format as usize;
        b[51] = rt_set_dpi as usize;
        b[52] = rt_get_dpi as usize;
        b[53] = rt_get_size as usize;
        b[54] = rt_get_pixel_size as usize;
        b[55] = rt_get_max_bitmap_size as usize;
        b[56] = rt_is_supported as usize;
        if hwnd {
            b.push(hrt_check_window_state as usize); // 57
            b.push(hrt_resize as usize);             // 58
            b.push(hrt_get_hwnd as usize);           // 59
        } else if kind == 2 {
            b.push(brt_get_bitmap as usize);         // 57
        } else {
            b.push(dcrt_bind_dc as usize);           // 57
        }
        Box::leak(b.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn rt_flush(_this: *mut D2dObj, _t1: *mut u64, _t2: *mut u64) -> i32 { 0 }

/// ID2D1BitmapRenderTarget::GetBitmap(out): snapshot the off-screen buffer.
extern "win64" fn brt_get_bitmap(this: *mut D2dObj, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let t = rt_target(this);
    let id = match t.surface { TargetSurface::Bitmap(id) => id, _ => { unsafe { *out = core::ptr::null_mut(); } return e_invalidarg(); } };
    let (w, h, px) = match bitmap_bufs().lock().unwrap().get(&id) { Some(v) => (v.0 as u32, v.1 as u32, v.2.clone()), None => { unsafe { *out = core::ptr::null_mut(); } return e_invalidarg(); } };
    let o = new_obj(vt_bitmap(), K_BITMAP, this as *const u8, Box::into_raw(Box::new(D2dBitmap { w, h, px, dpi: t.dpi_x })) as *mut u8);
    unsafe { *out = o; }
    0
}

/// ID2D1RenderTarget::CreateCompatibleRenderTarget(desiredSize, desiredPixelSize,
/// desiredFormat, options, out): an off-screen bitmap render target (used by
/// Scintilla for buffered painting / measurements).
extern "win64" fn rt_create_compatible_render_target(this: *mut D2dObj, size: *const u8, pxsize: *const u8, _fmt: *const u8, _opts: u32, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let t = rt_target(this);
    let (tw, th) = target_dims(&t);
    let mut w = tw; let mut h = th;
    if !pxsize.is_null() { let pw = u32_at(pxsize, 0) as i32; let ph = u32_at(pxsize, 4) as i32; if pw > 0 && ph > 0 { w = pw; h = ph; } }
    else if !size.is_null() { let fw = f32_at(size, 0); let fh = f32_at(size, 4); if fw > 0.0 && fh > 0.0 { w = fw.round() as i32; h = fh.round() as i32; } }
    let id = new_bitmap_buf(w, h);
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let tgt = D2dTarget { surface: TargetSurface::Bitmap(id), w, h, dpi_x: t.dpi_x, dpi_y: t.dpi_y,
        transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], clip: None, clip_stack: Vec::new(), antialias: 0,
        pixel_format: 87, tag1: 0, tag2: 0, factory: fac };
    let o = new_obj(vt_render_target(2), K_BITMAP_RT, fac, Box::into_raw(Box::new(tgt)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn rt_create_bitmap_brush(this: *mut D2dObj, bmp: *mut D2dObj, _bprops: *const u8, _props: *const u8, out: *mut *mut D2dObj) -> i32 {
    // Simplified: a bitmap brush paints the first pixel colour of the bitmap.
    if out.is_null() { return e_invalidarg(); }
    let (k, p) = if bmp.is_null() { (0u32, core::ptr::null_mut()) } else { obj_kind_payload(bmp) };
    let _ = k;
    let col = if !p.is_null() { let b = unsafe { &*(p as *const D2dBitmap) }; let c = b.px.first().copied().unwrap_or(0); ColorF { r: ((c >> 16) & 0xff) as f32 / 255.0, g: ((c >> 8) & 0xff) as f32 / 255.0, b: (c & 0xff) as f32 / 255.0, a: 1.0 } } else { ColorF { r: 0.0, g: 0.0, b: 0.0, a: 1.0 } };
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let o = new_obj(vt_solid_brush(), K_SOLID_BRUSH, fac, Box::into_raw(Box::new(D2dBrush { color: col, opacity: 1.0, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] })) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn vt_solid_brush() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let a: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            resource_get_factory as usize, brush_set_opacity as usize, brush_set_transform as usize,
            brush_get_opacity as usize, brush_get_transform as usize,
            brush_set_color as usize, brush_get_color as usize,
        ];
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_bitmap() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let a: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            resource_get_factory as usize, bmp_get_size as usize, bmp_get_pixel_size as usize,
            bmp_get_pixel_format as usize, bmp_get_dpi as usize,
        ];
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_rect_geometry() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let a: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            resource_get_factory as usize, rectgeom_get_rect as usize,
        ];
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_ellipse_geometry() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let a: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            resource_get_factory as usize, ellipsegeom_get_ellipse as usize,
        ];
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
/// ID2D1PathGeometry vtable: IUnknown(3) + GetFactory + ID2D1Geometry
/// (GetBounds/GetWidenedBounds/StrokeContainsPoint/FillContainsPoint/
/// CompareWithGeometry/Simplify/Outline/Tessellate/CombineWithGeometry/
/// ComputeLength/ComputePointAtLength/Widen) + Open.
extern "win64" fn vt_path_geometry() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // Exact ID2D1PathGeometry vtable (21 slots):
        //  0..2 IUnknown, 3 GetFactory, 4 GetBounds, 5 GetWidenedBounds,
        //  6 StrokeContainsPoint, 7 FillContainsPoint, 8 CompareWithGeometry,
        //  9 Simplify, 10 Tessellate, 11 CombineWithGeometry, 12 Outline,
        //  13 ComputeArea, 14 ComputeLength, 15 ComputePointAtLength,
        //  16 Widen, 17 Open, 18 Stream, 19 GetSegmentCount, 20 GetFigureCount.
        let mut v: Vec<usize> = vec![geom_noop as usize; 21];
        v[0] = common_query_interface as usize;
        v[1] = common_add_ref as usize;
        v[2] = common_release as usize;
        v[3] = resource_get_factory as usize;
        v[4] = pathgeom_get_bounds as usize;      // GetBounds
        v[7] = pathgeom_fill_contains as usize;   // FillContainsPoint
        v[17] = pathgeom_open as usize;           // Open
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn geom_noop(_this: *mut D2dObj) -> i32 { e_notimpl() }
/// ID2D1GeometrySink vtable: IUnknown(3) + ID2D1SimplifiedGeometrySink
/// (SetFillMode/SetSegmentFlags/BeginFigure/EndFigure/AddLines/AddBeziers/
/// AddQuadraticBeziers/Close) + ID2D1GeometrySink (AddLine/AddBezier/
/// AddQuadraticBezier/AddArc/AddArc/SetSegmentFlags...).  Exact slot order:
///  3 SetFillMode, 4 SetSegmentFlags, 5 BeginFigure, 6 EndFigure,
///  7 AddLines, 8 AddBeziers, 9 AddQuadraticBeziers, 10 Close,
///  11 AddLine, 12 AddBezier, 13 AddQuadraticBezier, 14 AddArc, 15 AddArc.
extern "win64" fn vt_geom_sink() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // Exact ID2D1GeometrySink vtable (16 slots):
        //  0..2 IUnknown, 3 SetFillMode, 4 SetSegmentFlags, 5 BeginFigure,
        //  6 AddLines, 7 AddBeziers, 8 EndFigure, 9 Close, 10 AddLine,
        //  11 AddBezier, 12 AddQuadraticBezier, 13 AddQuadraticBeziers,
        //  14 AddArc, 15 (unused/arc variant).
        let v: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            sink_set_fill_mode as usize, sink_set_segment_flags as usize,
            sink_begin_figure as usize, sink_add_lines as usize,
            sink_add_beziers as usize, sink_end_figure as usize, sink_close as usize,
            sink_add_line as usize, sink_add_bezier as usize,
            sink_add_quadratic_bezier as usize, sink_add_quadratic_beziers as usize,
            sink_add_arc as usize, sink_add_arc as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn sink_set_fill_mode(_this: *mut D2dObj, _m: u32) -> i32 { 0 }
extern "win64" fn sink_set_segment_flags(_this: *mut D2dObj, _f: u32) -> i32 { 0 }
extern "win64" fn sink_begin_figure(this: *mut D2dObj, pt: *const u8, _begin: u32, _closed: u32) -> i32 {
    if pt.is_null() { return e_invalidarg(); }
    let (x, y) = (f32_at(pt, 0), f32_at(pt, 4));
    obj_payload_mut::<D2dGeomSink>(this, |sk| {
        if !sk.geom.is_null() {
            if let Some(g) = obj_payload_mut_get::<D2dPathGeom>(sk.geom) {
                g.figures.push(vec![(x, y)]);
                sk.cur = Some((g.figures.len() - 1, (x, y)));
            }
        }
    });
    0
}
extern "win64" fn sink_end_figure(this: *mut D2dObj, _end: u32) -> i32 {
    obj_payload_mut::<D2dGeomSink>(this, |sk| { sk.cur = None; });
    0
}
extern "win64" fn sink_add_line(this: *mut D2dObj, pt: *const u8) -> i32 {
    if pt.is_null() { return e_invalidarg(); }
    let (x, y) = (f32_at(pt, 0), f32_at(pt, 4));
    obj_payload_mut::<D2dGeomSink>(this, |sk| {
        if let (Some((fi, _)), true) = (sk.cur, !sk.geom.is_null()) {
            if let Some(g) = obj_payload_mut_get::<D2dPathGeom>(sk.geom) {
                if let Some(fig) = g.figures.get_mut(fi) { fig.push((x, y)); }
                sk.cur = Some((fi, (x, y)));
            }
        }
    });
    0
}
extern "win64" fn sink_add_lines(this: *mut D2dObj, pts: *const u8, count: u32) -> i32 {
    if pts.is_null() { return e_invalidarg(); }
    for i in 0..count as usize { sink_add_line(this, unsafe { pts.add(i * 8) }); }
    0
}
extern "win64" fn sink_add_bezier(this: *mut D2dObj, p1: *const u8, p2: *const u8, p3: *const u8) -> i32 {
    if p1.is_null() || p2.is_null() || p3.is_null() { return e_invalidarg(); }
    let (x1, y1, x2, y2, x3, y3) = (f32_at(p1, 0), f32_at(p1, 4), f32_at(p2, 0), f32_at(p2, 4), f32_at(p3, 0), f32_at(p3, 4));
    obj_payload_mut::<D2dGeomSink>(this, |sk| {
        if let (Some((fi, (x0, y0))), true) = (sk.cur, !sk.geom.is_null()) {
            if let Some(g) = obj_payload_mut_get::<D2dPathGeom>(sk.geom) {
                if let Some(fig) = g.figures.get_mut(fi) {
                    let n = 16;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let x = u * u * u * x0 + 3.0 * u * u * t * x1 + 3.0 * u * t * t * x2 + t * t * t * x3;
                        let y = u * u * u * y0 + 3.0 * u * u * t * y1 + 3.0 * u * t * t * y2 + t * t * t * y3;
                        fig.push((x, y));
                    }
                }
                sk.cur = Some((fi, (x3, y3)));
            }
        }
    });
    0
}
extern "win64" fn sink_add_beziers(this: *mut D2dObj, segs: *const u8, count: u32) -> i32 {
    if segs.is_null() { return e_invalidarg(); }
    for i in 0..count as usize {
        let p = unsafe { segs.add(i * 24) };
        sink_add_bezier(this, p, unsafe { p.add(8) }, unsafe { p.add(16) });
    }
    0
}
extern "win64" fn sink_add_quadratic_bezier(this: *mut D2dObj, p1: *const u8, p2: *const u8) -> i32 {
    if p1.is_null() || p2.is_null() { return e_invalidarg(); }
    let (x1, y1, x2, y2) = (f32_at(p1, 0), f32_at(p1, 4), f32_at(p2, 0), f32_at(p2, 4));
    obj_payload_mut::<D2dGeomSink>(this, |sk| {
        if let (Some((fi, (x0, y0))), true) = (sk.cur, !sk.geom.is_null()) {
            if let Some(g) = obj_payload_mut_get::<D2dPathGeom>(sk.geom) {
                if let Some(fig) = g.figures.get_mut(fi) {
                    let n = 12;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let x = u * u * x0 + 2.0 * u * t * x1 + t * t * x2;
                        let y = u * u * y0 + 2.0 * u * t * y1 + t * t * y2;
                        fig.push((x, y));
                    }
                }
                sk.cur = Some((fi, (x2, y2)));
            }
        }
    });
    0
}
extern "win64" fn sink_add_quadratic_beziers(this: *mut D2dObj, segs: *const u8, count: u32) -> i32 {
    if segs.is_null() { return e_invalidarg(); }
    for i in 0..count as usize {
        let p = unsafe { segs.add(i * 16) };
        sink_add_quadratic_bezier(this, p, unsafe { p.add(8) });
    }
    0
}
extern "win64" fn sink_add_arc(this: *mut D2dObj, arc: *const u8) -> i32 {
    // D2D1_ARC_SEGMENT { point(x,y) size(w,h) rotationAngle sweepDirection arcSize }
    if arc.is_null() { return e_notimpl(); }
    let (px, py) = (f32_at(arc, 0), f32_at(arc, 4));
    let (rx, ry) = (f32_at(arc, 8).abs().max(0.5), f32_at(arc, 12).abs().max(0.5));
    obj_payload_mut::<D2dGeomSink>(this, |sk| {
        if let (Some((fi, (x0, y0))), true) = (sk.cur, !sk.geom.is_null()) {
            if let Some(g) = obj_payload_mut_get::<D2dPathGeom>(sk.geom) {
                if let Some(fig) = g.figures.get_mut(fi) {
                    // simple quarter-ish arc approximation: sample a circle
                    // centred so that it passes through the current point and
                    // the target point.
                    let cx = (x0 + px) / 2.0; let cy = (y0 + py) / 2.0;
                    let a0 = (y0 - cy).atan2(x0 - cx); let a1 = (py - cy).atan2(px - cx);
                    let mut da = a1 - a0; if da <= 0.0 { da += std::f32::consts::TAU; }
                    let n = 12;
                    for i in 1..=n { let a = a0 + da * i as f32 / n as f32; fig.push((cx + rx * a.cos(), cy + ry * a.sin())); }
                }
                sk.cur = Some((fi, (px, py)));
            }
        }
    });
    0
}
extern "win64" fn sink_close(this: *mut D2dObj) -> i32 { obj_payload_mut::<D2dGeomSink>(this, |sk| { sk.cur = None; }); 0 }

extern "win64" fn obj_payload_mut_get<T>(o: *mut D2dObj) -> Option<&'static mut T> {
    if o.is_null() { return None; }
    let (_, p) = obj_kind_payload(o);
    if p.is_null() { return None; }
    Some(unsafe { &mut *(p as *mut T) })
}
extern "win64" fn pathgeom_open(this: *mut D2dObj, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let sk = D2dGeomSink { geom: this, cur: None, closed: false };
    let o = new_obj(vt_geom_sink(), K_GEOM_SINK, fac, Box::into_raw(Box::new(sk)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn pathgeom_bounds(this: *mut D2dObj) -> Option<(f32, f32, f32, f32)> {
    obj_payload::<D2dPathGeom, _>(this, |g| {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for fig in &g.figures { for &(x, y) in fig {
            if x < b.0 { b.0 = x; } if y < b.1 { b.1 = y; } if x > b.2 { b.2 = x; } if y > b.3 { b.3 = y; }
        } }
        if b.0 == f32::MAX { (0.0, 0.0, 0.0, 0.0) } else { b }
    })
}
extern "win64" fn pathgeom_get_bounds(this: *mut D2dObj, out: *mut u8, _xform: *const u8) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let b = pathgeom_bounds(this).unwrap_or((0.0, 0.0, 0.0, 0.0));
    unsafe { *(out as *mut f32) = b.0; *(out.add(4) as *mut f32) = b.1; *(out.add(8) as *mut f32) = b.2; *(out.add(12) as *mut f32) = b.3; }
    0
}
extern "win64" fn pathgeom_fill_contains(this: *mut D2dObj, pt: *const u8, _xform: *const u8, _tol: f32, contains: *mut i32) -> i32 {
    if pt.is_null() || contains.is_null() { return e_invalidarg(); }
    let (px, py) = (f32_at(pt, 0), f32_at(pt, 4));
    let inside = obj_payload::<D2dPathGeom, _>(this, |g| {
        let mut c = false;
        for fig in &g.figures {
            let n = fig.len();
            for i in 0..n {
                let (x1, y1) = fig[i]; let (x2, y2) = fig[(i + 1) % n];
                if ((y1 > py) != (y2 > py)) && (px < (x2 - x1) * (py - y1) / (y2 - y1) + x1) { c = !c; }
            }
        }
        c
    }).unwrap_or(false);
    unsafe { *contains = if inside { 1 } else { 0 }; }
    0
}

extern "win64" fn vt_gradient_stops() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let a: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            resource_get_factory as usize, stops_count as usize, stops_get as usize,
            stops_gamma as usize, stops_extend as usize,
        ];
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_linear_gradient() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let a: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            resource_get_factory as usize, brush_set_opacity as usize, brush_set_transform as usize,
            brush_get_opacity as usize, brush_get_transform as usize,
            linear_set_start as usize, linear_set_end as usize, linear_get_start as usize,
            linear_get_end as usize, linear_get_stops as usize,
        ];
        Box::leak(a.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- object management ------------------------------------------------------

pub(crate) const K_FACTORY: u32 = 1;
pub(crate) const K_HWND_RT: u32 = 2;
pub(crate) const K_DC_RT: u32 = 3;
pub(crate) const K_SOLID_BRUSH: u32 = 4;
pub(crate) const K_BITMAP: u32 = 5;
pub(crate) const K_RECT: u32 = 6;
pub(crate) const K_ELLIPSE: u32 = 7;
pub(crate) const K_GRADIENT_STOPS: u32 = 8;
pub(crate) const K_LINEAR: u32 = 9;
pub(crate) const K_STROKE_STYLE: u32 = 10;
pub(crate) const K_TEXTFORMAT: u32 = 11;
pub(crate) const K_BITMAP_RT: u32 = 12;
pub(crate) const K_PATH_GEOM: u32 = 13;
pub(crate) const K_GEOM_SINK: u32 = 14;

extern "win64" fn new_obj(vtbl: *const usize, kind: u32, factory: *const u8, payload: *mut u8) -> *mut D2dObj {
    Box::into_raw(Box::new(D2dObj { vtbl, refs: std::sync::atomic::AtomicU32::new(1), factory, payload, kind }))
}
extern "win64" fn add_ref(o: *mut D2dObj) -> u32 { unsafe { (*o).refs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 } }
extern "win64" fn common_add_ref(this: *mut D2dObj) -> u32 { if this.is_null() { 0 } else { add_ref(this) } }
extern "win64" fn common_release(this: *mut D2dObj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) };
    if n <= 1 {
        unsafe {
            let o = Box::from_raw(this);
            // free payload according to kind
            if !o.payload.is_null() {
                match o.kind {
                    K_FACTORY => drop(Box::from_raw(o.payload as *mut u8)),
                    K_HWND_RT | K_DC_RT | K_BITMAP_RT => {
                        let t = Box::from_raw(o.payload as *mut D2dTarget);
                        if let TargetSurface::Bitmap(id) = t.surface { bitmap_bufs().lock().unwrap().remove(&id); }
                    }
                    K_SOLID_BRUSH => drop(Box::from_raw(o.payload as *mut D2dBrush)),
                    K_BITMAP => drop(Box::from_raw(o.payload as *mut D2dBitmap)),
                    K_RECT => drop(Box::from_raw(o.payload as *mut D2dRectGeom)),
                    K_ELLIPSE => drop(Box::from_raw(o.payload as *mut D2dEllipseGeom)),
                    K_PATH_GEOM => drop(Box::from_raw(o.payload as *mut D2dPathGeom)),
                    K_GEOM_SINK => drop(Box::from_raw(o.payload as *mut D2dGeomSink)),
                    K_GRADIENT_STOPS => drop(Box::from_raw(o.payload as *mut D2dGradientStops)),
                    K_LINEAR => drop(Box::from_raw(o.payload as *mut D2dLinear)),
                    K_STROKE_STYLE => drop(Box::from_raw(o.payload as *mut D2dStrokeStyle)),
                    _ => {}
                }
            }
        }
        0
    } else { n - 1 }
}
extern "win64" fn common_query_interface(this: *mut D2dObj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    if this.is_null() { unsafe { *out = core::ptr::null_mut(); } return e_nointerface(); }
    // A D2D object implements IUnknown and its own interface (plus the family
    // interfaces it derives from); we accept IUnknown + anything with the
    // same vtable family as a superset for robustness.
    let ok = guid_eq(riid, IID_IUNKNOWN) || {
        let kind = unsafe { (*this).kind };
        match kind {
            K_FACTORY => is_d2d_factory_iid(riid),
            K_HWND_RT => guid_eq(riid, IID_ID2D1RENDERTARGET) || guid_eq(riid, IID_ID2D1HWNDRENDERTARGET),
            K_DC_RT => guid_eq(riid, IID_ID2D1RENDERTARGET) || guid_eq(riid, IID_ID2D1DCRENDERTARGET),
            K_SOLID_BRUSH => guid_eq(riid, IID_ID2D1SOLIDCOLORBRUSH),
            _ => true,
        }
    };
    if ok { add_ref(this); unsafe { *out = this as *mut c_void; } 0 } else { unsafe { *out = core::ptr::null_mut(); } e_nointerface() }
}

extern "win64" fn obj_kind_payload(o: *mut D2dObj) -> (u32, *mut u8) { unsafe { ((*o).kind, (*o).payload) } }
extern "win64" fn obj_payload<T, R>(o: *mut D2dObj, f: impl FnOnce(&T) -> R) -> Option<R> {
    if o.is_null() { return None; }
    let (k, p) = obj_kind_payload(o);
    let _ = k;
    if p.is_null() { return None; }
    Some(f(unsafe { &*(p as *const T) }))
}
extern "win64" fn obj_payload_mut<T>(o: *mut D2dObj, f: impl FnOnce(&mut T)) {
    if o.is_null() { return; }
    let (_, p) = obj_kind_payload(o);
    if p.is_null() { return; }
    f(unsafe { &mut *(p as *mut T) });
}
extern "win64" fn brush_color(o: *mut D2dObj) -> Option<ColorF> {
    if o.is_null() { return None; }
    let (k, p) = obj_kind_payload(o);
    if p.is_null() { return None; }
    match k {
        K_SOLID_BRUSH => {
            let b = unsafe { &*(p as *const D2dBrush) };
            let mut c = b.color; c.a *= b.opacity; Some(c)
        }
        K_LINEAR => {
            let l = unsafe { &*(p as *const D2dLinear) };
            let c = if !l.stops.is_null() {
                let s = unsafe { &*(l.stops as *const D2dGradientStops) };
                s.stops.first().map(|g| g.color).unwrap_or_default()
            } else { ColorF { r: 0.0, g: 0.0, b: 0.0, a: 1.0 } };
            let mut c = c; c.a *= l.opacity; Some(c)
        }
        _ => None,
    }
}
extern "win64" fn rt_target(this: *mut D2dObj) -> D2dTarget {
    if this.is_null() { return D2dTarget { surface: TargetSurface::Dc(0), w: 0, h: 0, dpi_x: 96.0, dpi_y: 96.0, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], clip: None, clip_stack: Vec::new(), antialias: 0, pixel_format: 87, tag1: 0, tag2: 0, factory: core::ptr::null() }; }
    let (k, p) = obj_kind_payload(this);
    if p.is_null() { return rt_target(core::ptr::null_mut()); }
    let _ = k;
    unsafe { (*(p as *const D2dTarget)).clone() }
}
extern "win64" fn rt_target_mut(this: *mut D2dObj, f: impl FnOnce(&mut D2dTarget)) {
    if this.is_null() { return; }
    let (_, p) = obj_kind_payload(this);
    if p.is_null() { return; }
    f(unsafe { &mut *(p as *mut D2dTarget) });
}

// ---- no-op / default method stubs -------------------------------------------
extern "win64" fn rt_noop1(_a: u64) {}
extern "win64" fn rt_noop2(_a: u64, _b: u64) {}
extern "win64" fn rt_noop3(_a: u64, _b: u64, _c: u64, _d: u64) {}
extern "win64" fn rt_noop5(_a: u64, _b: u64, _c: u64, _d: u64, _e: u64) {}
extern "win64" fn rt_noop6(_a: u64, _b: u64, _c: u64, _d: u64, _e: u64, _f: u64) {}
extern "win64" fn rt_noop8(_a: u64, _b: u64, _c: u64, _d: u64, _e: u64, _f: u64, _g: u64, _h: u64) {}
extern "win64" fn rt_set_antialias_mode(this: *mut D2dObj, m: u32) { rt_target_mut(this, |t| t.antialias = m); }
extern "win64" fn rt_get_antialias_mode(this: *mut D2dObj) -> u32 { rt_target(this).antialias }
extern "win64" fn rt_set_text_aa_mode(_this: *mut D2dObj, _m: u32) {}
extern "win64" fn rt_get_text_aa_mode(_this: *mut D2dObj) -> u32 { 0 }
extern "win64" fn rt_set_text_params(_this: *mut D2dObj, _p: u64) {}
extern "win64" fn rt_get_text_params(_this: *mut D2dObj, out: *mut u64) { if !out.is_null() { unsafe { *out = 0; } } }
extern "win64" fn rt_set_tags(this: *mut D2dObj, a: u64, b: u64) { rt_target_mut(this, |t| { t.tag1 = a; t.tag2 = b; }); }
extern "win64" fn rt_get_tags(this: *mut D2dObj, a: *mut u64, b: *mut u64) { let t = rt_target(this); unsafe { if !a.is_null() { *a = t.tag1; } if !b.is_null() { *b = t.tag2; } } }
extern "win64" fn rt_push_layer(_this: *mut D2dObj, _p: u64, _l: u64) {}
extern "win64" fn rt_pop_layer(_this: *mut D2dObj) {}
extern "win64" fn rt_save_state(_this: *mut D2dObj, _s: u64) {}
extern "win64" fn rt_restore_state(_this: *mut D2dObj, _s: u64) {}

// resource creation on a render target
extern "win64" fn rt_create_solid_brush(this: *mut D2dObj, color: *const u8, _props: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut c = ColorF::from_ptr(color);
    c.a = if c.a <= 0.0 { 1.0 } else { c.a };
    let mut opacity = 1.0f32;
    if !_props.is_null() { opacity = f32_at(_props, 0); if opacity <= 0.0 { opacity = 1.0; } }
    let o = new_obj(vt_solid_brush(), K_SOLID_BRUSH, fac, Box::into_raw(Box::new(D2dBrush { color: c, opacity, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] })) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn rt_create_bitmap(this: *mut D2dObj, size: u64, src: *const u8, pitch: u32, _props: *const u8, out: *mut *mut D2dObj) -> i32 {
    let w = (size & 0xffff_ffff) as u32; let h = (size >> 32) as u32;
    if out.is_null() || w == 0 || h == 0 { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut px = vec![0u32; (w * h) as usize];
    if !src.is_null() {
        let bpp = if pitch > 0 { pitch / w } else { 4 };
        let is32 = bpp >= 4;
        for y in 0..h as usize {
            for x in 0..w as usize {
                let o = if is32 { y * pitch as usize + x * 4 } else { y * pitch as usize + x * 3 };
                let (b, g, r, a) = unsafe { (*src.add(o), *src.add(o + 1), *src.add(o + 2), if is32 { *src.add(o + 3) } else { 255 }) };
                // straight -> premultiplied when the source is BGRA
                let (r, g, b) = (r as u32 * a as u32 / 255, g as u32 * a as u32 / 255, b as u32 * a as u32 / 255);
                px[y * w as usize + x] = (r << 16) | (g << 8) | b;
            }
        }
    }
    let o = new_obj(vt_bitmap(), K_BITMAP, fac, Box::into_raw(Box::new(D2dBitmap { w, h, px, dpi: 96.0 })) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn rt_create_gradient_stops(this: *mut D2dObj, stops: *const u8, count: u32, gamma: u32, extend: u32, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || stops.is_null() || count == 0 { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut v = Vec::new();
    for i in 0..count as usize {
        let p = unsafe { stops.add(i * 20) };
        v.push(D2dGradientStop { pos: f32_at(p, 0), color: ColorF::from_ptr(unsafe { p.add(4) }) });
    }
    let o = new_obj(vt_gradient_stops(), K_GRADIENT_STOPS, fac, Box::into_raw(Box::new(D2dGradientStops { stops: v, gamma, extend })) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn rt_create_linear_gradient(this: *mut D2dObj, props: *const u8, _bprops: *const u8, stops: *mut D2dObj, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || props.is_null() || stops.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut opacity = 1.0f32;
    if !_bprops.is_null() { opacity = f32_at(_bprops, 0); if opacity <= 0.0 { opacity = 1.0; } }
    let start = (f32_at(props, 0), f32_at(props, 4));
    let end = (f32_at(props, 8), f32_at(props, 12));
    let o = new_obj(vt_linear_gradient(), K_LINEAR, fac, Box::into_raw(Box::new(D2dLinear { start, end, stops: stops as *const u8, opacity, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] })) as *mut u8);
    unsafe { *out = o; }
    0
}

// factory methods
extern "win64" fn factory_reload_metrics(_this: *mut D2dObj) -> i32 { 0 }
extern "win64" fn factory_get_desktop_dpi(_this: *mut D2dObj, dx: *mut f32, dy: *mut f32) { unsafe { if !dx.is_null() { *dx = 96.0; } if !dy.is_null() { *dy = 96.0; } } }
extern "win64" fn factory_create_rect_geometry(this: *mut D2dObj, rc: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || rc.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let g = D2dRectGeom { rc: (f32_at(rc, 0), f32_at(rc, 4), f32_at(rc, 8), f32_at(rc, 12)) };
    let o = new_obj(vt_rect_geometry(), K_RECT, fac, Box::into_raw(Box::new(g)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn factory_create_rounded_rect_geometry(this: *mut D2dObj, rr: *const u8, out: *mut *mut D2dObj) -> i32 { factory_create_rect_geometry(this, rr, out) }
extern "win64" fn factory_create_ellipse_geometry(this: *mut D2dObj, e: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || e.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let g = D2dEllipseGeom { e: (f32_at(e, 0), f32_at(e, 4), f32_at(e, 8), f32_at(e, 12)) };
    let o = new_obj(vt_ellipse_geometry(), K_ELLIPSE, fac, Box::into_raw(Box::new(g)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn factory_create_geometry_group(_this: *mut D2dObj, _fm: u32, _geoms: *const u8, _n: u32, out: *mut *mut D2dObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    e_notimpl()
}
extern "win64" fn factory_create_transformed_geometry(_this: *mut D2dObj, _src: *mut D2dObj, _xform: *const u8, out: *mut *mut D2dObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    e_notimpl()
}
extern "win64" fn factory_stub_notimpl(_a: u64, _b: u64, _c: u64, _d: u64) -> i32 { e_notimpl() }
extern "win64" fn factory_create_path_geometry(this: *mut D2dObj, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let g = D2dPathGeom::default();
    let o = new_obj(vt_path_geometry(), K_PATH_GEOM, fac, Box::into_raw(Box::new(g)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn factory_create_stroke_style(this: *mut D2dObj, props: *const u8, _dashes: *const f32, _n: u32, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut p = [0u32; 8];
    if !props.is_null() { for i in 0..8 { p[i] = u32_at(props, i * 4); } }
    let o = new_obj(vt_factory(), K_STROKE_STYLE, fac, Box::into_raw(Box::new(D2dStrokeStyle { props: p })) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn factory_create_drawing_state_block(_this: *mut D2dObj, _d: *const u8, _t: u64, out: *mut *mut D2dObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    e_notimpl()
}
extern "win64" fn factory_create_wic_render_target(_this: *mut D2dObj, _w: u64, _p: *const u8, out: *mut *mut D2dObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    e_notimpl()
}
extern "win64" fn factory_create_dxgi_surface_render_target(_this: *mut D2dObj, _s: u64, _p: *const u8, out: *mut *mut D2dObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    e_notimpl()
}
extern "win64" fn factory_create_hwnd_render_target(this: *mut D2dObj, rtp: *const u8, hrtp: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || hrtp.is_null() { return e_invalidarg(); }
    // D2D1_HWND_RENDER_TARGET_PROPERTIES: hwnd@0, pixelSize(w,h)@8, presentOptions@16
    let hwnd = unsafe { *(hrtp as *const u64) };
    if hwnd == 0 || k().lock().unwrap().windows.get(&hwnd).is_none() { unsafe { *out = core::ptr::null_mut(); } return e_invalidarg(); }
    let (cw, ch) = { let g = k().lock().unwrap(); g.windows.get(&hwnd).map(|w| ((w.client.2 - w.client.0).max(1), (w.client.3 - w.client.1).max(1))).unwrap_or((1, 1)) };
    let mut w = cw; let mut h = ch;
    if !hrtp.is_null() {
        let pw = u32_at(hrtp, 8) as i32; let ph = u32_at(hrtp, 12) as i32;
        if pw > 0 && ph > 0 { w = pw; h = ph; }
    }
    let (mut dpi_x, mut dpi_y) = (96.0f32, 96.0f32);
    if !rtp.is_null() {
        // D2D1_RENDER_TARGET_PROPERTIES: type(4) pixelFormat(8: format@0 alphaMode@4) dpiX@12 dpiY@16 usage@20 minLevel@24
        let dx = f32_at(rtp, 12); let dy = f32_at(rtp, 16);
        if dx > 0.0 { dpi_x = dx; } if dy > 0.0 { dpi_y = dy; }
    }
    let fac = this as *const u8;
    let t = D2dTarget { surface: TargetSurface::Hwnd(hwnd), w, h, dpi_x, dpi_y, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], clip: None, clip_stack: Vec::new(), antialias: 0, pixel_format: 87, tag1: 0, tag2: 0, factory: fac };
    let o = new_obj(vt_render_target(1), K_HWND_RT, fac, Box::into_raw(Box::new(t)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn factory_create_dc_render_target(this: *mut D2dObj, rtp: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let (mut dpi_x, mut dpi_y) = (96.0f32, 96.0f32);
    if !rtp.is_null() { let dx = f32_at(rtp, 12); let dy = f32_at(rtp, 16); if dx > 0.0 { dpi_x = dx; } if dy > 0.0 { dpi_y = dy; } }
    let fac = this as *const u8;
    let t = D2dTarget { surface: TargetSurface::Dc(0), w: 0, h: 0, dpi_x, dpi_y, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], clip: None, clip_stack: Vec::new(), antialias: 0, pixel_format: 87, tag1: 0, tag2: 0, factory: fac };
    let o = new_obj(vt_render_target(0), K_DC_RT, fac, Box::into_raw(Box::new(t)) as *mut u8);
    unsafe { *out = o; }
    0
}

/// D2D1CreateFactory(factoryType, riid, factoryOptions, ppIFactory)
pub(crate) extern "win64" fn d2d1_create_factory(_ft: u32, riid: *const u8, _opts: *const u8, factory: *mut *mut u8) -> i32 {
    if factory.is_null() { return e_invalidarg(); }
    if !riid.is_null() && !is_d2d_factory_iid(riid) && !guid_eq(riid, IID_IUNKNOWN) {
        unsafe { *factory = core::ptr::null_mut(); }
        return e_nointerface();
    }
    let o = new_obj(vt_factory(), K_FACTORY, core::ptr::null(), Box::into_raw(Box::new(0u8)) as *mut u8);
    unsafe { (*o).factory = o as *const u8; *factory = o as *mut u8; }
    0
}

pub(crate) extern "win64" fn dll_exports() -> Vec<(&'static str, usize)> {
    vec![("D2D1CreateFactory", d2d1_create_factory as usize)]
}

// ============================================================================
// P3.2 Direct2D 1.1: ID2D1Device, ID2D1DeviceContext, ID2D1Bitmap1, ID2D1Effect
// ----------------------------------------------------------------------------
// The DeviceContext is a D2dObj (K_DC_RT-like target in its own payload:
// K_DEVICE_CTX) that reuses the software renderer: its payload is a
// `D2dTarget` plus the optional target image (Bitmap1) it renders into.
// The base IW: D2D1DeviceContext vtable = 57 ID2D1RenderTarget slots + 1.1
// extras; the extra slots are implemented directly on the DC object.
// ============================================================================
pub(crate) const K_DEVICE: u32 = 20;
pub(crate) const K_DEVICE_CTX: u32 = 21;
pub(crate) const K_BITMAP1: u32 = 22;
pub(crate) const K_EFFECT: u32 = 23;

pub(crate) struct D2dDevice { pub factory: *const u8 }
#[derive(Clone, Default)]
pub(crate) struct EffectProp { pub name: String, pub ptype: u32, pub data: Vec<u8> }
pub(crate) struct D2dEffect {
    pub clsid: [u8; 16],
    pub inputs: Vec<*mut D2dObj>,       // input images (bitmaps/effects)
    pub input_count: u32,
    pub props: Vec<EffectProp>,
}
/// Bitmap1 is a D2dBitmap + options + buffer id; its pixels live in the
/// D2dBitmap; rendering into it from a DC uses a DC backed by its buffer.
pub(crate) struct D2dBitmap1 { pub bmp: D2dBitmap, pub options: u32, pub buf_id: u64, pub dxgi_tex: *mut c_void }

extern "win64" fn guid16_eq(a: *const u8, b: [u8; 16]) -> bool {
    if a.is_null() { return false; }
    unsafe { core::slice::from_raw_parts(a, 16) == b }
}
// CLSIDs of built-in D2D effects (Pascal layout = bytes as stored in the GUID struct).
const CLSID_BLUR: [u8; 16] = [0x69,0x6d,0xeb,0x1f, 0xe6,0x2f, 0xc9,0x4a, 0x8c,0x58,0x1d,0x7f,0x93,0xe7,0xa6,0xa5];
const CLSID_SHADOW: [u8; 16] = [0x61,0xa3,0x7e,0xc6, 0x63,0x18, 0x69,0x4e, 0x89,0xdb,0x69,0x5d,0x3e,0x9a,0x5b,0x6b];
const CLSID_COLORMATRIX: [u8; 16] = [0xd6,0x03,0x1f,0x92, 0x1c,0x64, 0xdf,0x47, 0x85,0x2d,0xb4,0xbb,0x61,0x53,0xae,0x11];
const CLSID_OPACITY: [u8; 16] = [0x43,0x2c,0x5a,0x81, 0x64,0x52, 0x1f,0x4d, 0x91,0x32,0x9a,0xc1,0x7a,0x2b,0x11,0x93];
const CLSID_COMPOSITE: [u8; 16] = [0x51,0x9f,0xfc,0x48, 0xac,0xf6, 0xf1,0x48, 0x8b,0x58,0x3b,0x28,0xac,0x46,0xf7,0x6d];
const CLSID_CROP: [u8; 16] = [0x10,0x71,0x3f,0xe2, 0x9a,0x0e, 0x24,0x43, 0xaf,0x47,0x6a,0x2c,0x0c,0x46,0xf3,0x5b];
const CLSID_SCALE: [u8; 16] = [0x69,0x93,0xaf,0x9d, 0x46,0x38, 0x0e,0x4d, 0xa4,0x4e,0x0c,0x60,0x79,0x34,0xa5,0xd7];
const CLSID_OPACITY_EFFECT: [u8; 16] = [0xba,0x7a,0x7c,0x81, 0x9d,0x19, 0x42,0x4e, 0x83,0x8b,0x8e,0x02,0x6b,0x3e,0x0c,0x1e];

// ---- IID checks for D2D1.1 interfaces --------------------------------------
const IID_ID2D1DEVICE: [u32; 4] = [0x47dd_5753, 0x5e2d_d4e0, 0x1a4e_f9a7, 0x4e3e_5d22]; // {47dd5753-5e2d-4e00-...} approximate; accept via kind
fn is_dc_iid(_riid: *const u8) -> bool { true } // DeviceContext accepts its own/derived IIDs

// ---- effect property helpers ----------------------------------------------
fn effect_default_props(clsid: [u8; 16]) -> Vec<EffectProp> {
    let mk = |n: &str, t: u32, data: Vec<u8>| EffectProp { name: n.to_string(), ptype: t, data };
    let f32v = |v: f32| v.to_le_bytes().to_vec();
    if clsid == CLSID_BLUR {
        // D2D1_BLUR_PROPERTIES: StandardDeviation(0,f32), Optimization(1,u32), BorderMode(2,u32)
        vec![mk("StandardDeviation", 3, f32v(3.0)), mk("Optimization", 2, 0u32.to_le_bytes().to_vec()), mk("BorderMode", 2, 0u32.to_le_bytes().to_vec())]
    } else if clsid == CLSID_COLORMATRIX {
        // ColorMatrix (D2D1_MATRIX_5X4_F = 20 f32, rows of RGBA), AlphaMode(1,u32), ClampOutput(2,bool)
        // D2D1_MATRIX_5X4_F is 4 rows x 5 columns (R,G,B,A,offset per row),
        // identity: r' = r, g' = g, b' = b, a' = a.
        let mut id = [0f32; 20];
        id[0] = 1.0; id[6] = 1.0; id[12] = 1.0; id[18] = 1.0;
        let mut data = Vec::new(); for v in id { data.extend_from_slice(&v.to_le_bytes()); }
        vec![mk("ColorMatrix", 7, data), mk("AlphaMode", 2, 0u32.to_le_bytes().to_vec()), mk("ClampOutput", 2, 0u32.to_le_bytes().to_vec())]
    } else if clsid == CLSID_SHADOW {
        vec![mk("BlurStandardDeviation", 3, f32v(3.0)), mk("Optimization", 2, 0u32.to_le_bytes().to_vec())]
    } else if clsid == CLSID_CROP {
        // D2D1_VECTOR_4F rect (left, top, right, bottom)
        let mut data = Vec::new(); for v in [0.0f32, 0.0, 1.0, 1.0] { data.extend_from_slice(&v.to_le_bytes()); }
        vec![mk("Rect", 6, data)]
    } else if clsid == CLSID_SCALE {
        let mut data = Vec::new(); for v in [0.0f32, 0.0, 1.0, 1.0] { data.extend_from_slice(&v.to_le_bytes()); }
        vec![mk("Scale", 6, data.clone()), mk("CenterPoint", 6, data), mk("BorderMode", 2, 0u32.to_le_bytes().to_vec()), mk("Sharpness", 3, f32v(0.0)), mk("InterpolationMode", 2, 0u32.to_le_bytes().to_vec())]
    } else if clsid == CLSID_COMPOSITE {
        vec![mk("Mode", 2, 0u32.to_le_bytes().to_vec())]
    } else if clsid == CLSID_OPACITY || clsid == CLSID_OPACITY_EFFECT {
        vec![mk("Opacity", 3, f32v(1.0))]
    } else { Vec::new() }
}

extern "win64" fn effect_find_prop(this: *mut D2dObj, name: *const u16) -> Option<usize> {
    let want = unsafe { cstr16_to_string(name) };
    obj_payload::<D2dEffect, _>(this, |e| e.props.iter().position(|p| p.name == want)).flatten()
}
unsafe fn cstr16_to_string(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize; while *p.add(n) != 0 { n += 1; }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
}
// ID2D1Properties slots (after IUnknown): 3 GetPropertyCount, 4 GetPropertyName,
// 5 GetPropertyNameLength, 6 GetType, 7 GetPropertyIndex, 8 SetValueByName,
// 9 SetValue, 10 GetValueByName, 11 GetValue, 12 GetValueSize, 13 GetSubProperties
extern "win64" fn eff_get_prop_count(this: *mut D2dObj) -> u32 { obj_payload::<D2dEffect, _>(this, |e| e.props.len() as u32).unwrap_or(0) }
extern "win64" fn eff_get_prop_name(this: *mut D2dObj, idx: u32, buf: *mut u16, count: u32) -> i32 {
    let name = obj_payload::<D2dEffect, _>(this, |e| e.props.get(idx as usize).map(|p| p.name.clone())).flatten().unwrap_or_default();
    let w: Vec<u16> = name.encode_utf16().collect();
    if !buf.is_null() && count > 0 { let n = w.len().min(count as usize - 1); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; } }
    0
}
extern "win64" fn eff_get_prop_name_len(this: *mut D2dObj, idx: u32) -> u32 {
    obj_payload::<D2dEffect, _>(this, |e| e.props.get(idx as usize).map(|p| p.name.encode_utf16().count() as u32 + 1)).flatten().unwrap_or(0)
}
extern "win64" fn eff_get_type(this: *mut D2dObj, idx: u32) -> u32 { obj_payload::<D2dEffect, _>(this, |e| e.props.get(idx as usize).map(|p| p.ptype)).flatten().unwrap_or(0) }
extern "win64" fn eff_get_prop_index(this: *mut D2dObj, name: *const u16) -> u32 { effect_find_prop(this, name).map(|i| i as u32).unwrap_or(0xFFFF_FFFF) }
extern "win64" fn eff_set_value_by_name(this: *mut D2dObj, name: *const u16, _ptype: u32, data: *const u8, size: u32) -> i32 {
    if data.is_null() { return e_invalidarg(); }
    let Some(i) = effect_find_prop(this, name) else { return e_invalidarg(); };
    eff_set_value(this, i as u32, 0, data, size)
}
extern "win64" fn eff_set_value(this: *mut D2dObj, idx: u32, _ptype: u32, data: *const u8, size: u32) -> i32 {
    if data.is_null() { return e_invalidarg(); }
    obj_payload_mut::<D2dEffect>(this, |e| {
        if let Some(p) = e.props.get_mut(idx as usize) {
            let n = size as usize;
            p.data.clear(); p.data.extend_from_slice(unsafe { core::slice::from_raw_parts(data, n) });
        }
    });
    0
}
extern "win64" fn eff_get_value_by_name(this: *mut D2dObj, name: *const u16, _ptype: u32, data: *mut u8, size: u32) -> i32 {
    let Some(i) = effect_find_prop(this, name) else { return e_invalidarg(); };
    eff_get_value(this, i as u32, 0, data, size)
}
extern "win64" fn eff_get_value(this: *mut D2dObj, idx: u32, _ptype: u32, data: *mut u8, size: u32) -> i32 {
    if data.is_null() { return e_invalidarg(); }
    obj_payload::<D2dEffect, _>(this, |e| {
        if let Some(p) = e.props.get(idx as usize) {
            let n = (size as usize).min(p.data.len());
            unsafe { core::ptr::copy_nonoverlapping(p.data.as_ptr(), data, n); }
        }
    });
    0
}
extern "win64" fn eff_get_value_size(this: *mut D2dObj, idx: u32) -> u32 { obj_payload::<D2dEffect, _>(this, |e| e.props.get(idx as usize).map(|p| p.data.len() as u32)).flatten().unwrap_or(0) }
extern "win64" fn eff_get_sub_props(_this: *mut D2dObj, _idx: u32, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } e_notimpl() }
// ID2D1Effect extras (slot 14..): SetInput, SetInputCount, GetInput, GetInputCount, GetOutput
extern "win64" fn eff_set_input(this: *mut D2dObj, idx: u32, input: *mut D2dObj, _invalidate: i32) {
    let mut keep = 0usize;
    obj_payload_mut::<D2dEffect>(this, |e| {
        if e.inputs.len() <= idx as usize { e.inputs.resize(idx as usize + 1, core::ptr::null_mut()); }
        e.inputs[idx as usize] = input;
        keep = 1;
    });
    let _ = keep;
}
extern "win64" fn eff_set_input_count(this: *mut D2dObj, n: u32) -> i32 {
    obj_payload_mut::<D2dEffect>(this, |e| { e.input_count = n; e.inputs.resize(n as usize, core::ptr::null_mut()); });
    0
}
extern "win64" fn eff_get_input(this: *mut D2dObj, idx: u32, out: *mut *mut D2dObj) {
    if out.is_null() { return; }
    let p = obj_payload::<D2dEffect, _>(this, |e| e.inputs.get(idx as usize).copied().unwrap_or(core::ptr::null_mut())).unwrap_or(core::ptr::null_mut());
    unsafe { *out = p; }
}
extern "win64" fn eff_get_input_count(this: *mut D2dObj) -> u32 { obj_payload::<D2dEffect, _>(this, |e| e.input_count.max(e.inputs.len() as u32)).unwrap_or(0) }
extern "win64" fn eff_get_output(this: *mut D2dObj, out: *mut *mut D2dObj) {
    // The output image of an effect is the effect itself (DrawImage reads it).
    if !out.is_null() { unsafe { *out = this; } }
}

extern "win64" fn vt_effect() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            eff_get_prop_count as usize, eff_get_prop_name as usize, eff_get_prop_name_len as usize,
            eff_get_type as usize, eff_get_prop_index as usize, eff_set_value_by_name as usize,
            eff_set_value as usize, eff_get_value_by_name as usize, eff_get_value as usize,
            eff_get_value_size as usize, eff_get_sub_props as usize,
            eff_set_input as usize, eff_set_input_count as usize, eff_get_input as usize,
            eff_get_input_count as usize, eff_get_output as usize,
        ];
        v.shrink_to_fit();
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- DeviceContext: base render target vtable + 1.1 extras ----------------
// IW: ID2D1DeviceContext has the 57-slot ID2D1RenderTarget base + slots 57..:
//  57 CreateBitmap(1) 58 CreateBitmapFromWicBitmap 59 CreateColorContext
//  60 CreateColorContextFromFilename 61 CreateColorContextFromWicColorContext
//  62 CreateBitmapFromDxgiSurface 63 CreateEffect 64 CreateGradientStopCollection
//  65 CreateImageBrush 66 CreateBitmapBrush 67 CreateCommandList
//  68 GetImageLocalBounds 69 GetImageWorldBounds 70 GetGlyphRunWorldBounds
//  71 InvalidateEffectInputRectangle 72 GetEffectInvalidRectangleCount
//  73 GetEffectInvalidRectangles 74 GetEffectRequiredInputRectangles
//  75 FillOpacityMask 76 GetFactory 77 GetDevice 78 SetTarget 79 GetTarget
//  80 SetRenderingControls 81 GetRenderingControls 82 SetPrimitiveBlend
//  83 GetPrimitiveBlend 84 SetUnitMode 85 GetUnitMode 86 DrawGlyphRun
//  87 DrawImage 88 DrawGdiMetafile 89 DrawBitmap 90 PushLayer 91 PopLayer ...
extern "win64" fn dc_create_bitmap1(this: *mut D2dObj, size_w: u32, size_h: u32, src: *const u8, pitch: u32, _props: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || size_w == 0 || size_h == 0 { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut px = vec![0u32; (size_w * size_h) as usize];
    if !src.is_null() {
        for y in 0..size_h as usize { for x in 0..size_w as usize {
            let o = y * pitch as usize + x * 4;
            let (b, g, r, a) = unsafe { (*src.add(o), *src.add(o + 1), *src.add(o + 2), *src.add(o + 3)) };
            px[y * size_w as usize + x] = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
        } }
    }
    let b = D2dBitmap1 { bmp: D2dBitmap { w: size_w, h: size_h, px, dpi: 96.0 }, options: 0, buf_id: 0, dxgi_tex: core::ptr::null_mut() };
    unsafe { *out = new_obj(vt_bitmap1(), K_BITMAP1, fac, Box::into_raw(Box::new(b)) as *mut u8); }
    0
}
extern "win64" fn dc_create_bitmap_from_wic(this: *mut D2dObj, wic: *mut c_void, _props: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || wic.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    // WIC source: call CopyPixels into BGRA via its vtable slot 7 (CopyPixels).
    let vt = unsafe { *(wic as *const *const usize) };
    if vt.is_null() { return e_invalidarg(); }
    let get_size: extern "win64" fn(*mut c_void, *mut u32, *mut u32) -> i32 = unsafe { core::mem::transmute(*(vt.add(3))) };
    let (mut w, mut h) = (0u32, 0u32);
    let _ = get_size(wic, &mut w, &mut h);
    if w == 0 || h == 0 { return e_invalidarg(); }
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let copy: extern "win64" fn(*mut c_void, *const i32, u32, u32, *mut u8) -> i32 = unsafe { core::mem::transmute(*(vt.add(7))) };
    let _ = copy(wic, core::ptr::null(), w * 4, buf.len() as u32, buf.as_mut_ptr());
    // BGRA -> premultiplied BGR (our bitmap pixel format ignores alpha premult here).
    let mut px = vec![0u32; (w * h) as usize];
    for i in 0..(w * h) as usize { px[i] = ((buf[i*4+2] as u32) << 16) | ((buf[i*4+1] as u32) << 8) | buf[i*4] as u32; }
    let b = D2dBitmap1 { bmp: D2dBitmap { w, h, px, dpi: 96.0 }, options: 0, buf_id: 0, dxgi_tex: core::ptr::null_mut() };
    unsafe { *out = new_obj(vt_bitmap1(), K_BITMAP1, fac, Box::into_raw(Box::new(b)) as *mut u8); }
    0
}
/// P4: sync pixels of a Bitmap1 wrapped around a D3D11 texture (dxgi_tex)
/// from the texture into the D2D bitmap buffer / back after rendering.
fn b1_sync_from_tex(payload: *mut u8, px: &mut [u32]) {
    let b = unsafe { &*(payload as *const D2dBitmap1) };
    let tex = b.dxgi_tex;
    if tex.is_null() { return; }
    if let Some((w, h, ptr, len)) = super::d3d::texture_view(tex) {
        if w as usize * h as usize != px.len() { return; }
        let data = unsafe { core::slice::from_raw_parts(ptr, len) };
        for i in 0..px.len() {
            let o = i * 4;
            if o + 4 <= data.len() {
                px[i] = ((data[o] as u32) << 16) | ((data[o + 1] as u32) << 8) | data[o + 2] as u32;
            }
        }
    }
}
fn b1_sync_to_tex(payload: *mut u8, px: &[u32]) {
    let b = unsafe { &*(payload as *const D2dBitmap1) };
    let tex = b.dxgi_tex;
    if tex.is_null() { return; }
    if let Some((w, h, ptr, len)) = super::d3d::texture_view(tex) {
        if w as usize * h as usize != px.len() { return; }
        let data = unsafe { core::slice::from_raw_parts_mut(ptr, len) };
        for i in 0..px.len() {
            let o = i * 4;
            if o + 4 <= data.len() {
                let c = px[i];
                data[o] = ((c >> 16) & 0xff) as u8;
                data[o + 1] = ((c >> 8) & 0xff) as u8;
                data[o + 2] = (c & 0xff) as u8;
                data[o + 3] = 0xff;
            }
        }
    }
}
/// ID2D1DeviceContext::CreateBitmapFromDxgiSurface(slot 62): wrap an IDXGISurface
/// (our D3D11 texture) as an ID2D1Bitmap1.  Rendering into the bitmap through
/// SetTarget writes the pixels back into the D3D11 texture, so a D3D11
/// staging texture / Map (or Present) sees the D2D output.
extern "win64" fn dc_create_bitmap_from_dxgi_surface(this: *mut D2dObj, surface: *mut c_void, _props: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || surface.is_null() { return e_invalidarg(); }
    let Some((w, h, _, _)) = super::d3d::texture_view(surface) else { return e_invalidarg(); };
    if w == 0 || h == 0 { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut px = vec![0u32; (w * h) as usize];
    {
        let mut b = D2dBitmap1 { bmp: D2dBitmap { w, h, px: Vec::new(), dpi: 96.0 }, options: 0, buf_id: 0, dxgi_tex: surface };
        let p = &mut b as *mut D2dBitmap1 as *mut u8;
        b1_sync_from_tex(p, &mut px);
    }
    let b = D2dBitmap1 { bmp: D2dBitmap { w, h, px, dpi: 96.0 }, options: 0, buf_id: 0, dxgi_tex: surface };
    unsafe { *out = new_obj(vt_bitmap1(), K_BITMAP1, fac, Box::into_raw(Box::new(b)) as *mut u8); }
    0
}
extern "win64" fn dc_create_effect(this: *mut D2dObj, clsid: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() || clsid.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let mut c = [0u8; 16]; c.copy_from_slice(unsafe { core::slice::from_raw_parts(clsid, 16) });
    let props = effect_default_props(c);
    let e = D2dEffect { clsid: c, inputs: vec![core::ptr::null_mut(); 1], input_count: 1, props };
    unsafe { *out = new_obj(vt_effect(), K_EFFECT, fac, Box::into_raw(Box::new(e)) as *mut u8); }
    0
}
extern "win64" fn dc_set_target(this: *mut D2dObj, target: *mut D2dObj) {
    if this.is_null() { return; }
    rt_target_mut(this, |t| {
        if target.is_null() { t.surface = TargetSurface::Dc(0); return; }
        let (k, p) = obj_kind_payload(target);
        if k == K_BITMAP1 {
            let b = unsafe { &*(p as *const D2dBitmap1) };
            t.w = b.bmp.w as i32; t.h = b.bmp.h as i32;
            t.surface = TargetSurface::Bitmap(target as u64);
        } else if k == K_BITMAP {
            let b = unsafe { &*(p as *const D2dBitmap) };
            t.w = b.w as i32; t.h = b.h as i32;
            t.surface = TargetSurface::Bitmap(target as u64);
        }
    });
}
extern "win64" fn dc_get_target(this: *mut D2dObj, out: *mut *mut D2dObj) {
    if out.is_null() { return; }
    let id = rt_target(this).surface;
    let p = match id { TargetSurface::Bitmap(v) => v as *mut D2dObj, _ => core::ptr::null_mut() };
    unsafe { *out = p; }
}
extern "win64" fn dc_set_dpi(this: *mut D2dObj, dx: f32, dy: f32) { rt_target_mut(this, |t| { if dx > 0.0 { t.dpi_x = dx; } if dy > 0.0 { t.dpi_y = dy; } }); }
extern "win64" fn dc_get_dpi(this: *mut D2dObj, dx: *mut f32, dy: *mut f32) { let t = rt_target(this); unsafe { if !dx.is_null() { *dx = t.dpi_x; } if !dy.is_null() { *dy = t.dpi_y; } } }
extern "win64" fn dc_noop1(_a: u64) {}
extern "win64" fn dc_noop_out(_a: u64, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } e_notimpl() }
extern "win64" fn dc_get_size(this: *mut D2dObj, out: *mut u8) {
    let t = rt_target(this);
    unsafe { if !out.is_null() { *(out as *mut f32) = t.w as f32; *(out.add(4) as *mut f32) = t.h as f32; } }
}
extern "win64" fn dc_get_pixel_size(this: *mut D2dObj, out: *mut u8) {
    let t = rt_target(this);
    unsafe { if !out.is_null() { *(out as *mut u32) = t.w.max(0) as u32; *(out.add(4) as *mut u32) = t.h.max(0) as u32; } }
}
extern "win64" fn dc_create_solid_brush(this: *mut D2dObj, color: *const u8, _props: *const u8, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let c = ColorF { r: f32_at(color, 0), g: f32_at(color, 4), b: f32_at(color, 8), a: f32_at(color, 12) };
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let b = D2dBrush { color: c, opacity: 1.0, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
    unsafe { *out = new_obj(vt_solid_brush(), K_SOLID_BRUSH, fac, Box::into_raw(Box::new(b)) as *mut u8); }
    0
}
extern "win64" fn dc_clear(this: *mut D2dObj, color: *const u8) { rt_clear(this, color); }
extern "win64" fn dc_begin_draw(_this: *mut D2dObj) {}
extern "win64" fn dc_end_draw(_this: *mut D2dObj, _t1: *mut u64, _t2: *mut u64) -> i32 { 0 }
extern "win64" fn dc_fill_rect(this: *mut D2dObj, rc: *const u8, brush: *mut D2dObj) { rt_fill_rectangle(this, rc, brush); }
extern "win64" fn dc_draw_rect(this: *mut D2dObj, rc: *const u8, brush: *mut D2dObj, w: f32, st: u64) { rt_draw_rectangle(this, rc, brush, w, st); }
extern "win64" fn dc_fill_ellipse(this: *mut D2dObj, e: *const u8, brush: *mut D2dObj) { rt_fill_ellipse(this, e, brush); }
extern "win64" fn dc_draw_line(this: *mut D2dObj, p0: u64, p1: u64, brush: *mut D2dObj, w: f32, st: u64) { rt_draw_line(this, p0, p1, brush, w, st); }
extern "win64" fn dc_draw_geometry(this: *mut D2dObj, g: *mut D2dObj, brush: *mut D2dObj, w: f32, _st: u64) { rt_draw_geometry(this, g, brush, w); }
extern "win64" fn dc_fill_geometry(this: *mut D2dObj, g: *mut D2dObj, brush: *mut D2dObj, _op: *mut D2dObj) { rt_fill_geometry(this, g, brush); }
extern "win64" fn dc_draw_text_layout(this: *mut D2dObj, origin: u64, layout: *mut crate::win32k::dwrite::DwObj, brush: *mut D2dObj, _o: u32) { rt_draw_text_layout(this, origin, layout, brush, _o); }
extern "win64" fn dc_draw_bitmap(this: *mut D2dObj, bmp: *mut D2dObj, dst: *const u8, opacity: f32, interp: u32, src: *const u8) {
    // Accept Bitmap1 or Bitmap: both carry D2dBitmap first (Bitmap1 has
    // bmp at offset 0).
    if bmp.is_null() { return; }
    let (k, p) = obj_kind_payload(bmp);
    if k == K_BITMAP1 {
        let b = unsafe { &*(p as *const D2dBitmap1) };
        // Reuse rt_draw_bitmap via a temporary D2dObj view is awkward; do it inline.
        let tgt = rt_target(this);
        let (dl, dt, dr, db) = if dst.is_null() { (0.0, 0.0, b.bmp.w as f32, b.bmp.h as f32) } else { (f32_at(dst, 0), f32_at(dst, 4), f32_at(dst, 8), f32_at(dst, 12)) };
        let (x0, y0, x1, y1) = target_rect(&tgt, dl, dt, dr, db);
        let (dw, dh) = ((x1 - x0).max(1), (y1 - y0).max(1));
        let (sl, st, sr, sb) = if src.is_null() { (0.0, 0.0, b.bmp.w as f32, b.bmp.h as f32) } else { (f32_at(src, 0), f32_at(src, 4), f32_at(src, 8), f32_at(src, 12)) };
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0) as u32;
        with_target_dc(&tgt, |dc| {
            for y in 0..dh { for x in 0..dw {
                let sxp = sl + (x as f32 + 0.5) / dw as f32 * (sr - sl);
                let syp = st + (y as f32 + 0.5) / dh as f32 * (sb - st);
                let si = (syp.floor() as i32).clamp(0, b.bmp.h as i32 - 1) as usize * b.bmp.w as usize + (sxp.floor() as i32).clamp(0, b.bmp.w as i32 - 1) as usize;
                let c = b.bmp.px[si];
                let (dx, dy) = (x0 + x, y0 + y);
                if dx < 0 || dy < 0 || dx >= dc.w || dy >= dc.h { continue; }
                let di = (dy * dc.w + dx) as usize;
                dc.px[di] = blend(dc.px[di], c, alpha);
            } }
        });
        return;
    }
    rt_draw_bitmap(this, bmp, dst, opacity, interp, src);
}
/// DrawImage(image, targetOffset*, imageRectangle*, interpolationMode, compositeMode):
/// renders a bitmap or the output of an effect chain into the device context.
extern "win64" fn dc_draw_image(this: *mut D2dObj, image: *mut D2dObj, target_offset: *const u8, image_rect: *const u8, _interp: u32, _comp: u32) {
    if image.is_null() { return; }
    let (k, p) = obj_kind_payload(image);
    if k == K_BITMAP1 {
        dc_draw_bitmap(this, image, image_rect, 1.0, 0, core::ptr::null());
        return;
    }
    if k == K_BITMAP {
        rt_draw_bitmap(this, image, image_rect, 1.0, 0, core::ptr::null());
        return;
    }
    if k == K_EFFECT {
        // Evaluate the effect chain into an RGBA buffer of the DC's size,
        // then composite onto the target at targetOffset (default 0,0).
        let e = unsafe { &*(p as *const D2dEffect) };
        let tgt = rt_target(this);
        let (ox, oy) = if target_offset.is_null() { (0i32, 0i32) } else { (f32_at(target_offset, 0).round() as i32, f32_at(target_offset, 4).round() as i32) };
        // Source image = first input (bitmap or nested effect).
        let src_img = e.inputs.first().copied().unwrap_or(core::ptr::null_mut());
        let Some(mut src) = eval_image(src_img) else { return; };
        // Apply the effect to the buffer.
        apply_effect(e, &mut src);
        // Composite (premultiplied colour as straight after effects) at offset.
        let (sw, sh) = (src.w as i32, src.h as i32);
        with_target_dc(&tgt, |dc| {
            for y in 0..sh {
                for x in 0..sw {
                    let (dx, dy) = (ox + x, oy + y);
                    if dx < 0 || dy < 0 || dx >= dc.w || dy >= dc.h { continue; }
                    let s = (y * sw + x) as usize;
                    let px = src.px[s];
                    if px == 0 { continue; }
                    let di = (dy * dc.w + dx) as usize;
                    let (r, g, b, a) = ((px >> 16) & 0xff, (px >> 8) & 0xff, px & 0xff, (px >> 24) & 0xff);
                    if a == 255 { dc.px[di] = (r << 16) | (g << 8) | b; }
                    else { dc.px[di] = blend(dc.px[di], (r << 16) | (g << 8) | b, a); }
                }
            }
        });
        return;
    }
    if k == K_HWND_RT || k == K_DC_RT || k == K_DEVICE_CTX {
        // DrawImage(another render target): copy its pixels as a bitmap source.
        let st = rt_target(image);
        let tgt = rt_target(this);
        let (w, h) = (st.w.max(0), st.h.max(0));
        if w == 0 || h == 0 { return; }
        let mut buf = vec![0u32; (w * h) as usize];
        with_target_dc(&st, |dc| { for y in 0..h.min(dc.h) { for x in 0..w.min(dc.w) { buf[(y * w + x) as usize] = dc.px[(y * dc.w + x) as usize]; } } });
        let (ox, oy) = if target_offset.is_null() { (0, 0) } else { (f32_at(target_offset, 0).round() as i32, f32_at(target_offset, 4).round() as i32) };
        with_target_dc(&tgt, |dc| {
            for y in 0..h { for x in 0..w {
                let (dx, dy) = (ox + x, oy + y);
                if dx < 0 || dy < 0 || dx >= dc.w || dy >= dc.h { continue; }
                dc.px[(dy * dc.w + dx) as usize] = buf[(y * w + x) as usize];
            } }
        });
    }
}
/// Effect output buffer: copy of a bitmap's pixels (BGRA as 0xAARRGGBB, alpha 255).
struct EvalImage { w: u32, h: u32, px: Vec<u32> }
fn eval_image(image: *mut D2dObj) -> Option<EvalImage> {
    if image.is_null() { return None; }
    let (k, p) = obj_kind_payload(image);
    match k {
        K_BITMAP1 => { let b = unsafe { &*(p as *const D2dBitmap1) }; Some(EvalImage { w: b.bmp.w, h: b.bmp.h, px: b.bmp.px.iter().map(|&c| 0xFF00_0000 | (c & 0x00ff_ffff)).collect() }) }
        K_BITMAP => { let b = unsafe { &*(p as *const D2dBitmap) }; Some(EvalImage { w: b.w, h: b.h, px: b.px.iter().map(|&c| 0xFF00_0000 | (c & 0x00ff_ffff)).collect() }) }
        K_EFFECT => {
            let e = unsafe { &*(p as *const D2dEffect) };
            let src = e.inputs.first().copied().unwrap_or(core::ptr::null_mut());
            let mut img = eval_image(src)?;
            apply_effect(e, &mut img);
            Some(img)
        }
        K_HWND_RT | K_DC_RT | K_DEVICE_CTX => {
            let st = rt_target(image);
            let (w, h) = (st.w.max(0) as u32, st.h.max(0) as u32);
            if w == 0 || h == 0 { return None; }
            let mut px = vec![0u32; (w * h) as usize];
            with_target_dc(&st, |dc| { for y in 0..h.min(dc.h as u32) as usize { for x in 0..w.min(dc.w as u32) as usize { px[y * w as usize + x] = 0xFF00_0000 | (dc.px[y * dc.w as usize + x] & 0x00ff_ffff); } } });
            Some(EvalImage { w, h, px })
        }
        _ => None,
    }
}
fn prop_f32(e: &D2dEffect, name: &str, default: f32) -> f32 {
    e.props.iter().find(|p| p.name == name).and_then(|p| if p.data.len() >= 4 { Some(f32::from_le_bytes(p.data[0..4].try_into().unwrap())) } else { None }).unwrap_or(default)
}
fn apply_effect(e: &D2dEffect, img: &mut EvalImage) {
    let (w, h) = (img.w as i32, img.h as i32);
    if e.clsid == CLSID_BLUR || e.clsid == CLSID_SHADOW {
        let sigma = prop_f32(e, "StandardDeviation", prop_f32(e, "BlurStandardDeviation", 3.0)).max(0.1);
        let radius = (sigma * 2.0).ceil() as i32;
        // Separable Gaussian (horizontal then vertical).
        let mut tmp = vec![0u32; img.px.len()];
        let mut out = vec![0u32; img.px.len()];
        let mut kernel = vec![0f32; (radius * 2 + 1) as usize];
        let mut norm = 0f32;
        for i in -radius..=radius { let v = (-(i * i) as f32 / (2.0 * sigma * sigma)).exp(); kernel[(i + radius) as usize] = v; norm += v; }
        for k in kernel.iter_mut() { *k /= norm; }
        for y in 0..h { for x in 0..w {
            let mut acc = [0f32; 3];
            for i in -radius..=radius {
                let sx = (x + i).clamp(0, w - 1);
                let c = img.px[(y * w + sx) as usize];
                let kv = kernel[(i + radius) as usize];
                acc[0] += ((c >> 16) & 0xff) as f32 * kv; acc[1] += ((c >> 8) & 0xff) as f32 * kv; acc[2] += (c & 0xff) as f32 * kv;
            }
            tmp[(y * w + x) as usize] = 0xFF00_0000 | ((acc[0].round() as u32) << 16) | ((acc[1].round() as u32) << 8) | acc[2].round() as u32;
        } }
        for y in 0..h { for x in 0..w {
            let mut acc = [0f32; 3];
            for i in -radius..=radius {
                let sy = (y + i).clamp(0, h - 1);
                let c = tmp[(sy * w + x) as usize];
                let kv = kernel[(i + radius) as usize];
                acc[0] += ((c >> 16) & 0xff) as f32 * kv; acc[1] += ((c >> 8) & 0xff) as f32 * kv; acc[2] += (c & 0xff) as f32 * kv;
            }
            out[(y * w + x) as usize] = 0xFF00_0000 | ((acc[0].round() as u32) << 16) | ((acc[1].round() as u32) << 8) | acc[2].round() as u32;
        } }
        img.px = out;
    } else if e.clsid == CLSID_COLORMATRIX {
        let data = e.props.iter().find(|p| p.name == "ColorMatrix").map(|p| p.data.clone()).unwrap_or_default();
        if data.len() >= 80 {
            let mut m = [0f32; 20];
            for i in 0..20 { m[i] = f32::from_le_bytes(data[i*4..i*4+4].try_into().unwrap()); }
            for px in img.px.iter_mut() {
                let (r, g, b, a) = (((*px >> 16) & 0xff) as f32 / 255.0, ((*px >> 8) & 0xff) as f32 / 255.0, (*px & 0xff) as f32 / 255.0, ((*px >> 24) & 0xff) as f32 / 255.0);
                let cl = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
                let nr = cl(r * m[0] + g * m[1] + b * m[2] + a * m[3] + m[4]);
                let ng = cl(r * m[5] + g * m[6] + b * m[7] + a * m[8] + m[9]);
                let nb = cl(r * m[10] + g * m[11] + b * m[12] + a * m[13] + m[14]);
                let na = cl(r * m[15] + g * m[16] + b * m[17] + a * m[18] + m[19]);
                *px = (na << 24) | (nr << 16) | (ng << 8) | nb;
            }
        }
    } else if e.clsid == CLSID_OPACITY || e.clsid == CLSID_OPACITY_EFFECT {
        let op = prop_f32(e, "Opacity", 1.0).clamp(0.0, 1.0);
        for px in img.px.iter_mut() { let a = (((*px >> 24) & 0xff) as f32 * op).round() as u32; *px = (a << 24) | (*px & 0x00ff_ffff); }
    } else if e.clsid == CLSID_CROP {
        let rect = e.props.iter().find(|p| p.name == "Rect").map(|p| p.data.clone()).unwrap_or_default();
        if rect.len() >= 16 {
            let f = |i: usize| f32::from_le_bytes(rect[i*4..i*4+4].try_into().unwrap());
            let (l, t, r, b) = (f(0), f(1), f(2), f(3));
            let (x0, y0, x1, y1) = ((l * w as f32).round() as i32, (t * h as f32).round() as i32, (r * w as f32).round() as i32, (b * h as f32).round() as i32);
            let mut out = vec![0u32; img.px.len()];
            for y in y0.max(0)..y1.min(h) { for x in x0.max(0)..x1.min(w) { out[(y * w + x) as usize] = img.px[(y * w + x) as usize]; } }
            img.px = out;
        }
    } else if e.clsid == CLSID_SCALE {
        let rect = e.props.iter().find(|p| p.name == "Scale").map(|p| p.data.clone()).unwrap_or_default();
        if rect.len() >= 16 {
            let f = |i: usize| f32::from_le_bytes(rect[i*4..i*4+4].try_into().unwrap());
            let (sx, sy) = (f(2), f(3)); // rect = (offsetX, offsetY, scaleX, scaleY) in D2D1_SCALE
            if sx > 0.0 && sy > 0.0 {
                let (nw, nh) = (((w as f32 * sx).round() as i32).max(1), ((h as f32 * sy).round() as i32).max(1));
                let mut out = vec![0u32; (nw * nh) as usize];
                for y in 0..nh { for x in 0..nw {
                    let px = ((x as f32 / sx) as i32).clamp(0, w - 1); let py = ((y as f32 / sy) as i32).clamp(0, h - 1);
                    out[(y * nw + x) as usize] = img.px[(py * w + px) as usize];
                } }
                img.w = nw as u32; img.h = nh as u32; img.px = out;
            }
        }
    }
    // Composite (Over src + dst) and unknown effect CLSIDs fall through as-is.
}

// ---- Device -----------------------------------------------------------------
extern "win64" fn device_create_context(this: *mut D2dObj, _options: u32, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let t = D2dTarget { surface: TargetSurface::Dc(0), w: 0, h: 0, dpi_x: 96.0, dpi_y: 96.0, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], clip: None, clip_stack: Vec::new(), antialias: 0, pixel_format: 87, tag1: 0, tag2: 0, factory: fac };
    unsafe { *out = new_obj(vt_device_ctx(), K_DEVICE_CTX, fac, Box::into_raw(Box::new(t)) as *mut u8); }
    0
}
extern "win64" fn device_noop_out(_t: *mut D2dObj, _a: *mut c_void, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } e_notimpl() }
extern "win64" fn device_noop_u64(_t: *mut D2dObj, _v: u64) {}
extern "win64" fn device_get_u64(_t: *mut D2dObj) -> u64 { 0 }
extern "win64" fn device_noop_u32(_t: *mut D2dObj, _v: u32) {}
extern "win64" fn vt_device() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // ID2D1Device: IUnknown(3) + ID2D1Resource(1 GetFactory) + CreateDeviceContext,
        // CreatePrintControl, SetMaximumTextureMemory, GetMaximumTextureMemory, ClearResources.
        let v: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            dc_noop_out as usize, // GetFactory (simplified)
            device_create_context as usize, device_noop_out as usize,
            device_noop_u64 as usize, device_get_u64 as usize, device_noop_u32 as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn factory1_create_device(this: *mut D2dObj, _dxgi: *mut c_void, out: *mut *mut D2dObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let d = D2dDevice { factory: fac };
    unsafe { *out = new_obj(vt_device(), K_DEVICE, fac, Box::into_raw(Box::new(d)) as *mut u8); }
    0
}

// ---- Bitmap1 vtable: ID2D1Bitmap (IUnknown + ID2D1Resource + 9 bitmap slots)
// then GetColorContext, GetOptions, GetSurface, Map, Unmap -------------------
// ID2D1Bitmap: 0-2 IUnknown, 3 GetFactory, 4 GetSize, 5 GetPixelSize,
// 6 GetPixelFormat, 7 GetDpi, 8 GetPixelBitCount, ...
// We reuse the base K_BITMAP methods where possible via rt_create_bitmap's
// vtable; the Bitmap1 vtable below keeps the same layout up to slot 14.
extern "win64" fn b1_get_size(this: *mut D2dObj, out: *mut u8) {
    let (w, h) = obj_payload::<D2dBitmap1, _>(this, |b| (b.bmp.w, b.bmp.h)).unwrap_or((0, 0));
    unsafe { if !out.is_null() { *(out as *mut f32) = w as f32; *(out.add(4) as *mut f32) = h as f32; } }
}
extern "win64" fn b1_get_pixel_size(this: *mut D2dObj, out: *mut u8) {
    let (w, h) = obj_payload::<D2dBitmap1, _>(this, |b| (b.bmp.w, b.bmp.h)).unwrap_or((0, 0));
    unsafe { if !out.is_null() { *(out as *mut u32) = w; *(out.add(4) as *mut u32) = h; } }
}
extern "win64" fn b1_get_pixel_format(_this: *mut D2dObj, out: *mut u64) { if !out.is_null() { unsafe { *(out as *mut u64) = 87u64 | (1u64 << 32); } } }
extern "win64" fn b1_get_dpi(this: *mut D2dObj, dx: *mut f32, dy: *mut f32) {
    let d = obj_payload::<D2dBitmap1, _>(this, |b| b.bmp.dpi).unwrap_or(96.0);
    unsafe { if !dx.is_null() { *dx = d; } if !dy.is_null() { *dy = d; } }
}
extern "win64" fn b1_get_options(this: *mut D2dObj) -> u32 { obj_payload::<D2dBitmap1, _>(this, |b| b.options).unwrap_or(0) }
extern "win64" fn b1_get_color_context(_this: *mut D2dObj, out: *mut *mut c_void) { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } }
extern "win64" fn b1_get_surface(_this: *mut D2dObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } e_notimpl() }
/// Map(options, D2D1_MAPPED_RECT*): bits@0 (u32*), pitch@8 (u32).
extern "win64" fn b1_map(this: *mut D2dObj, _options: u32, mapped: *mut u8) -> i32 {
    if mapped.is_null() || this.is_null() { return e_invalidarg(); }
    let (kind, p) = obj_kind_payload(this);
    if kind != K_BITMAP1 || p.is_null() { return e_invalidarg(); }
    let b = unsafe { &mut *(p as *mut D2dBitmap1) };
    unsafe { *(mapped as *mut *mut u32) = b.bmp.px.as_mut_ptr(); *(mapped.add(8) as *mut u32) = b.bmp.w * 4; }
    0
}
extern "win64" fn b1_unmap(_this: *mut D2dObj) -> i32 { 0 }
extern "win64" fn b1_noop1(_a: *mut D2dObj) {}
extern "win64" fn b1_noop_copy(_a: *mut D2dObj, _b: *mut D2dObj, _c: *const u8) {}
extern "win64" fn b1_copy_from_bitmap(this: *mut D2dObj, src: *mut D2dObj, dst_pt: *const u8, src_rect: *const u8) {
    if this.is_null() || src.is_null() { return; }
    let Some(simg) = eval_image(src) else { return; };
    let (dx, dy) = if dst_pt.is_null() { (0, 0) } else { (f32_at(dst_pt, 0).round() as i32, f32_at(dst_pt, 4).round() as i32) };
    let (sx, sy, sw, sh) = if src_rect.is_null() { (0, 0, simg.w as i32, simg.h as i32) } else { (f32_at(src_rect, 0).round() as i32, f32_at(src_rect, 4).round() as i32, (f32_at(src_rect, 8) - f32_at(src_rect, 0)).round() as i32, (f32_at(src_rect, 12) - f32_at(src_rect, 4)).round() as i32) };
    obj_payload_mut::<D2dBitmap1>(this, |b| {
        for y in 0..sh { for x in 0..sw {
            let (tx, ty) = (dx + x, dy + y);
            let (px, py) = (sx + x, sy + y);
            if tx < 0 || ty < 0 || tx >= b.bmp.w as i32 || ty >= b.bmp.h as i32 || px < 0 || py < 0 || px >= simg.w as i32 || py >= simg.h as i32 { continue; }
            b.bmp.px[(ty * b.bmp.w as i32 + tx) as usize] = simg.px[(py * simg.w as i32 + px) as usize] & 0x00ff_ffff;
        } }
    });
}
extern "win64" fn vt_bitmap1() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // ID2D1Bitmap1 = ID2D1Bitmap (IUnknown + ID2D1Resource + bitmap slots
        // 4..13) + GetColorContext(14), GetOptions(15), GetSurface(16),
        // Map(17), Unmap(18).
        let v: Vec<usize> = vec![
            common_query_interface as usize, common_add_ref as usize, common_release as usize,
            dc_noop_out as usize, // 3 GetFactory
            b1_get_size as usize, b1_get_pixel_size as usize, b1_get_pixel_format as usize, b1_get_dpi as usize,
            b1_noop1 as usize, b1_noop_copy as usize, b1_copy_from_bitmap as usize, b1_noop_copy as usize,
            b1_noop_copy as usize, b1_noop_copy as usize,
            b1_get_color_context as usize, b1_get_options as usize, b1_get_surface as usize,
            b1_map as usize, b1_unmap as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

extern "win64" fn vt_device_ctx() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // ILayout: 57 base render-target slots + 1.1 extras at 57..
        let mut b: Vec<usize> = vec![dc_noop1 as usize; 96];
        b[0] = common_query_interface as usize; b[1] = common_add_ref as usize; b[2] = common_release as usize;
        b[3] = dc_noop_out as usize; // GetFactory
        b[8] = dc_create_solid_brush as usize;
        b[15] = dc_draw_line as usize; b[16] = dc_draw_rect as usize; b[17] = dc_fill_rect as usize;
        b[21] = dc_fill_ellipse as usize;
        b[22] = dc_draw_geometry as usize; b[23] = dc_fill_geometry as usize;
        b[26] = dc_draw_bitmap as usize;
        b[28] = dc_draw_text_layout as usize;
        b[47] = dc_clear as usize;
        b[48] = dc_begin_draw as usize; b[49] = dc_end_draw as usize;
        b[51] = dc_set_dpi as usize; b[52] = dc_get_dpi as usize;
        b[53] = dc_get_size as usize; b[54] = dc_get_pixel_size as usize;
        // 1.1 extras
        b[57] = dc_create_bitmap1 as usize;
        b[58] = dc_create_bitmap_from_wic as usize;
        b[62] = dc_create_bitmap_from_dxgi_surface as usize;
        b[63] = dc_create_effect as usize;
        b[75] = dc_fill_rect as usize; // FillOpacityMask analog placeholder
        b[76] = dc_noop_out as usize; // GetFactory
        b[78] = dc_set_target as usize; b[79] = dc_get_target as usize;
        b[86] = rt_draw_glyph_run as usize; // DrawGlyphRun
        b[87] = dc_draw_image as usize;     // DrawImage
        b[89] = dc_draw_bitmap as usize;    // DrawBitmap
        b[90] = b1_noop_copy as usize; b[91] = b1_noop1 as usize; // PushLayer/PopLayer
        while b.len() < 96 { b.push(dc_noop1 as usize); }
        Box::leak(b.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- P4.3: helpers for DirectComposition (dcomp.rs) ---------------------------
/// Snapshot a D2D object's pixels as premultiplied BGRA u32 (0xAARRGGBB) for
/// composition.  Works for ID2D1Bitmap1 and render targets.
pub(crate) fn dcomp_snapshot(content: *mut D2dObj) -> Option<(i32, i32, Vec<u32>)> {
    if content.is_null() { return None; }
    let (k, p) = obj_kind_payload(content);
    if p.is_null() { return None; }
    match k {
        K_BITMAP1 => {
            let b = unsafe { &*(p as *const D2dBitmap1) };
            Some((b.bmp.w as i32, b.bmp.h as i32, b.bmp.px.iter().map(|&c| 0xFF00_0000 | (c & 0x00ff_ffff)).collect()))
        }
        K_BITMAP => {
            let b = unsafe { &*(p as *const D2dBitmap) };
            Some((b.w as i32, b.h as i32, b.px.iter().map(|&c| 0xFF00_0000 | (c & 0x00ff_ffff)).collect()))
        }
        K_DEVICE_CTX | K_DC_RT | K_HWND_RT => {
            let st = rt_target(content);
            let (w, h) = (st.w.max(0) as u32, st.h.max(0) as u32);
            if w == 0 || h == 0 { return None; }
            let mut px = vec![0u32; (w * h) as usize];
            with_target_dc(&st, |dc| {
                for y in 0..h.min(dc.h as u32) as usize {
                    for x in 0..w.min(dc.w as u32) as usize {
                        px[y * w as usize + x] = 0xFF00_0000 | (dc.px[y * dc.w as usize + x] & 0x00ff_ffff);
                    }
                }
            });
            Some((w as i32, h as i32, px))
        }
        _ => None,
    }
}
/// Create an ID2D1Bitmap1 of the given size (for IDCompositionSurface backing).
pub(crate) fn dcomp_make_bitmap1(w: u32, h: u32) -> *mut D2dObj {
    let b = D2dBitmap1 { bmp: D2dBitmap { w, h, px: vec![0u32; (w * h) as usize], dpi: 96.0 }, options: 0, buf_id: 0, dxgi_tex: core::ptr::null_mut() };
    unsafe { new_obj(vt_bitmap1(), K_BITMAP1, core::ptr::null(), Box::into_raw(Box::new(b)) as *mut u8) }
}
/// Create an ID2D1DeviceContext not attached to any factory.
pub(crate) fn dcomp_make_dc() -> *mut D2dObj {
    let t = D2dTarget { surface: TargetSurface::Dc(0), w: 0, h: 0, dpi_x: 96.0, dpi_y: 96.0, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], clip: None, clip_stack: Vec::new(), antialias: 0, pixel_format: 87, tag1: 0, tag2: 0, factory: core::ptr::null() };
    unsafe { new_obj(vt_device_ctx(), K_DEVICE_CTX, core::ptr::null(), Box::into_raw(Box::new(t)) as *mut u8) }
}
pub(crate) fn dcomp_set_dc_target(dc: *mut D2dObj, target: *mut D2dObj) { dc_set_target(dc, target); }
pub(crate) fn dcomp_addref(o: *mut D2dObj) { if !o.is_null() { unsafe { (*o).refs.fetch_add(1, std::sync::atomic::Ordering::SeqCst); } } }


// ---- P5.18: helpers for the XAML visual renderer (winrt_modern.rs) --------------
// These wrap the regular D2D vtable calls on a device-context / bitmap in a
// C-ABI form so the WinRT layer does not need to know the D2dObj layout.
pub(crate) fn xaml_begin(dc: *mut c_void) {
    let d = dc as *mut D2dObj;
    if d.is_null() { return; }
    dc_begin_draw(d);
    let white = [1.0f32, 1.0, 1.0, 1.0];
    dc_clear(d, white.as_ptr() as *const u8);
}
pub(crate) fn xaml_end(dc: *mut c_void) {
    let d = dc as *mut D2dObj;
    if d.is_null() { return; }
    let _ = dc_end_draw(d, core::ptr::null_mut(), core::ptr::null_mut());
}
fn xaml_brush(dc: *mut D2dObj, rgb: u32) -> *mut D2dObj {
    let col = [((rgb >> 16) & 0xff) as f32 / 255.0, ((rgb >> 8) & 0xff) as f32 / 255.0, (rgb & 0xff) as f32 / 255.0, 1.0f32];
    let mut out: *mut D2dObj = core::ptr::null_mut();
    dc_create_solid_brush(dc, col.as_ptr() as *const u8, core::ptr::null(), &mut out);
    out
}
pub(crate) fn xaml_fill_rect(dc: *mut c_void, l: f32, t: f32, r: f32, b: f32, rgb: u32) {
    let d = dc as *mut D2dObj; if d.is_null() { return; }
    let br = xaml_brush(d, rgb); if br.is_null() { return; }
    let rc = [l, t, r, b];
    dc_fill_rect(d, rc.as_ptr() as *const u8, br);
    common_release(br);
}
/// Rounded-corner fill: pixels whose corner distance from the rounded-rect
/// boundary exceeds the radius are skipped (4x4 sub-pixel sampling).
pub(crate) fn xaml_fill_round_rect(dc: *mut c_void, l: f32, t: f32, r: f32, b: f32, radius: f32, rgb: u32) {
    let d = dc as *mut D2dObj; if d.is_null() { return; }
    let br = xaml_brush(d, rgb); if br.is_null() { return; }
    let (xa, xb) = (l.floor() as i32, r.ceil() as i32);
    let (ya, yb) = (t.floor() as i32, b.ceil() as i32);
    let rad = radius.max(0.0);
    let inside = |px: f32, py: f32| -> bool {
        if px < l || px >= r || py < t || py >= b { return false; }
        if rad <= 0.0 { return true; }
        let cx = if px < l + rad { l + rad } else if px > r - rad { r - rad } else { px };
        let cy = if py < t + rad { t + rad } else if py > b - rad { b - rad } else { py };
        let dx = px - cx; let dy = py - cy;
        dx * dx + dy * dy <= rad * rad
    };
    // Paint pixel rows as horizontal spans where the rounded shape covers the
    // pixel centre; this stays on the D2D FillRectangle path.
    for py in ya..yb {
        let mut start: Option<i32> = None;
        for px in xa..xb + 1 {
            let on = px < xb && inside(px as f32 + 0.5, py as f32 + 0.5);
            if on && start.is_none() { start = Some(px); }
            if !on {
                if let Some(s) = start {
                    let rc = [s as f32, py as f32, px as f32, py as f32 + 1.0];
                    dc_fill_rect(d, rc.as_ptr() as *const u8, br);
                    start = None;
                }
            }
        }
    }
    common_release(br);
}
/// Rounded-corner 1px outline (perimeter of xaml_fill_round_rect minus the
/// inner 1px shape).
pub(crate) fn xaml_draw_round_rect(dc: *mut c_void, l: f32, t: f32, r: f32, b: f32, radius: f32, rgb: u32) {
    let d = dc as *mut D2dObj; if d.is_null() { return; }
    let br = xaml_brush(d, rgb); if br.is_null() { return; }
    let (xa, xb) = (l.floor() as i32, r.ceil() as i32);
    let (ya, yb) = (t.floor() as i32, b.ceil() as i32);
    let rad = radius.max(0.0);
    let inside = |px: f32, py: f32, inset: f32| -> bool {
        let (l2, t2, r2, b2) = (l + inset, t + inset, r - inset, b - inset);
        if px < l2 || px >= r2 || py < t2 || py >= b2 { return false; }
        if rad <= inset { return true; }
        let rr = rad - inset;
        let cx = if px < l2 + rr { l2 + rr } else if px > r2 - rr { r2 - rr } else { px };
        let cy = if py < t2 + rr { t2 + rr } else if py > b2 - rr { b2 - rr } else { py };
        let dx = px - cx; let dy = py - cy;
        dx * dx + dy * dy <= rr * rr
    };
    for py in ya..yb {
        let mut start: Option<i32> = None;
        for px in xa..xb + 1 {
            let on = px < xb && inside(px as f32 + 0.5, py as f32 + 0.5, 0.0) && !inside(px as f32 + 0.5, py as f32 + 0.5, 1.0);
            if on && start.is_none() { start = Some(px); }
            if !on {
                if let Some(s) = start {
                    let rc = [s as f32, py as f32, px as f32, py as f32 + 1.0];
                    dc_fill_rect(d, rc.as_ptr() as *const u8, br);
                    start = None;
                }
            }
        }
    }
    common_release(br);
}
pub(crate) fn xaml_draw_rect(dc: *mut c_void, l: f32, t: f32, r: f32, b: f32, rgb: u32) {
    let d = dc as *mut D2dObj; if d.is_null() { return; }
    let br = xaml_brush(d, rgb); if br.is_null() { return; }
    let rc = [l, t, r, b];
    dc_draw_rect(d, rc.as_ptr() as *const u8, br, 1.0, 0);
    common_release(br);
}
/// Draw text at (x,y) in black: currently uses the built-in 8x8 bitmap font
/// (the DC text path), rasterized into the D2D target DC.
pub(crate) fn xaml_draw_text_color(dc: *mut c_void, x: f32, y: f32, hs: *const c_void, px: f32, rgb: u32) {
    let d = dc as *mut D2dObj; if d.is_null() { return; }
    // HSTRING layout matches winrt_modern::Hs { len: u32, buf: *mut u16 }
    if hs.is_null() { return; }
    let (len, buf) = unsafe { (*(hs as *const u32), *((hs as *const u8).add(8) as *const *const u16)) };
    if buf.is_null() || len == 0 { return; }
    let text = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(buf, len as usize) });
    let _ = px;
    let tgt = rt_target(d);
    let (bx, by) = target_apply(&tgt, x, y);
    with_target_dc(&tgt, |dc| {
        // simple 7px glyph advance using the DC built-in font
        let mut cx = bx;
        for ch in text.chars() {
            let s = ch.to_string();
            crate::win32k::draw_text(dc, cx, by, &s, rgb, None, 1);
            cx += 7;
        }
    });
}
pub(crate) fn xaml_draw_text(dc: *mut c_void, x: f32, y: f32, hs: *const c_void, px: f32) {
    xaml_draw_text_color(dc, x, y, hs, px, 0x000000);
}
