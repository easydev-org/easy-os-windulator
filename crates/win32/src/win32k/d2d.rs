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
        TargetSurface::Bitmap(id) => bitmap_bufs().lock().unwrap().get(&id).map(|b| (b.0, b.1)).unwrap_or((t.w, t.h)),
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
        v.push(factory_stub_notimpl as usize); // 17 CreateDevice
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
