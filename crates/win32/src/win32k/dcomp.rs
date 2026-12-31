//! P4.3 DirectComposition (dcomp.dll) — minimal real implementation.
//!
//! A DirectComposition device composes `IDCompositionVisual` trees onto a
//! window (`CreateTargetForHwnd`), with content supplied as an `ID2D1Bitmap1`
//! (or D2D render target) through `IDCompositionVisual::SetContent`.
//! `Commit` walks the visual tree and alpha-blends each visual's content into
//! the target window's backing DC at its offset, then composites the frame.
//!
//! Supported: `DCompositionCreateDevice`/`2`/`3`, `IDCompositionDevice`
//! (`Commit`, `WaitForCommitCompletion`, `CheckDeviceState`,
//! `CreateTargetForHwnd`, `CreateVisual`, `CreateSurface`), `IDCompositionTarget`
//! (`SetRoot`), `IDCompositionVisual` (`SetContent`, `SetOffsetX/Y`,
//! `SetTransform`, `SetClip`, `AddVisual`, `RemoveVisual`, `SetCompositeMode`,
//! `SetTransformParent`, `SetEffect`, ...), `IDCompositionSurface`
//! (`BeginDraw` -> `ID2D1DeviceContext` rendering into the surface bitmap,
//! `EndDraw`).

use super::*;
use super::d2d::D2dObj;
use std::sync::atomic::{AtomicU32, Ordering};

#[repr(C)]
pub struct CompObj {
    vtbl: *const usize,
    refs: AtomicU32,
    kind: u32,
    payload: *mut u8,
}
unsafe impl Send for CompObj {}
unsafe impl Sync for CompObj {}

const K_DEVICE: u32 = 1;
const K_TARGET: u32 = 2;
const K_VISUAL: u32 = 3;
const K_SURFACE: u32 = 4;
const K_ANIMATION: u32 = 5;
const K_EFFECT: u32 = 6;
const K_TRANSFORM: u32 = 7;
const K_CLIP: u32 = 8;

const IID_IUNKNOWN: [u8; 16] = [0,0,0,0,0,0,0,0,0xc0,0,0,0,0,0,0,0x46];
const IID_DCOMP_DEVICE: [u8; 16] = [0x3a,0xa9,0x7e,0xc3, 0xaa,0xe7, 0x0d,0x45, 0xb1,0x6f,0x97,0x46,0xcb,0x04,0x07,0xf3];
const IID_DCOMP_TARGET: [u8; 16] = [0x4c,0xd0,0xcd,0xea, 0x7e,0x11, 0x17,0x4e, 0x88,0xf4,0xd1,0xb1,0x2b,0x0e,0x3d,0x89];
const IID_DCOMP_VISUAL: [u8; 16] = [0x9d,0x05,0x93,0x4d, 0x7b,0x09, 0x51,0x46, 0x9a,0x60,0xf0,0xf2,0x51,0x16,0xe2,0xf3];
const IID_DCOMP_SURFACE: [u8; 16] = [0x53,0x49,0x8a,0xbb, 0x99,0x2c, 0x5a,0x4f, 0x96,0xf5,0x48,0x19,0x02,0x7f,0xa3,0xac];
const IID_DCOMP_ANIMATION: [u8; 16] = [0xd9,0x91,0xfd,0xcb, 0xb2,0x51, 0xe4,0x45, 0xb3,0xde,0xd1,0x9c,0xcf,0xb8,0x63,0xc5];
const IID_DCOMP_EFFECT: [u8; 16] = [0x74,0x9a,0x92,0xa7, 0xb2,0xe6, 0x4b,0xbd, 0x8b,0x95,0x40,0x40,0x11,0x9c,0xa3,0x4d];
const IID_DCOMP_TRANSFORM: [u8; 16] = [0xa7,0xfa,0x55,0xfd, 0xe0,0x37, 0x20,0x4c, 0x95,0xd2,0x9b,0xe4,0x5b,0xc3,0x3f,0x55];
const IID_DCOMP_TRANSLATE: [u8; 16] = [0x22,0x11,0x79,0x06, 0xf0,0xc6, 0x7d,0x41, 0x83,0x23,0x26,0x9e,0x98,0x7f,0x59,0x54];
const IID_DCOMP_SCALE: [u8; 16] = [0x14,0xe9,0xfd,0x71, 0xef,0x40, 0xef,0x45, 0xbd,0x51,0x68,0xb0,0x37,0xc3,0x39,0xf9];
const IID_DCOMP_MATRIX: [u8; 16] = [0x07,0xff,0xcd,0x16, 0x03,0xc5, 0x9c,0x41, 0x83,0xf2,0x09,0x65,0xc7,0xaf,0x1f,0xa6];
const IID_DCOMP_CLIP: [u8; 16] = [0x03,0x37,0xac,0x64, 0x3f,0x9d, 0xec,0x45, 0xa1,0x09,0x7c,0xac,0x0e,0x7a,0x13,0xa7];
const IID_DCOMP_RECTCLIP: [u8; 16] = [0x7d,0xad,0x42,0x98, 0xcf,0xd9, 0x08,0x49, 0xae,0xd7,0x48,0xb5,0x1d,0xa5,0xe7,0xc2];

struct Device { targets: Vec<*mut CompObj> }
struct Target { hwnd: u64, root: *mut CompObj }
struct Visual {
    offset_x: f32,
    offset_y: f32,
    offset_x_anim: *mut CompObj,
    offset_y_anim: *mut CompObj,
    clip: Option<(f32, f32, f32, f32)>,
    content: *mut D2dObj,
    children: Vec<*mut CompObj>,
    effect: *mut CompObj,
    transform: *mut CompObj,
    clip_obj: *mut CompObj,
    /// DCOMPOSITION_COMPOSITE_MODE: 0 = source over (default), 1 = destination invert.
    composite_mode: u32,
}
/// IDCompositionTransform family: translate / scale / rotate / matrix / group.
struct Transform {
    kind: u32, // 1 translate, 2 scale, 3 rotate, 4 matrix, 5 group
    ox: f32, oy: f32,
    sx: f32, sy: f32,
    cx: f32, cy: f32,
    angle: f32,
    m: [f32; 6],
    children: Vec<*mut CompObj>,
}
/// IDCompositionRectangleClip: left/top/right/bottom.
struct RectClip { left: f32, top: f32, right: f32, bottom: f32 }
struct Surface { w: u32, h: u32, bitmap: *mut D2dObj }
/// IDCompositionAnimation: piecewise cubic curve segments (AddCubic) plus an
/// optional final End value.  Evaluated at `elapsed_ms` since creation.
struct Animation {
    t0: u64,
    cubics: Vec<(f64, f32, f32, f32, f32)>, // (startTime, b, c, d, e)
    end: Option<(f64, f32)>,
}
impl Animation {
    fn eval(&self, now_ms: u64) -> f32 {
        let t = now_ms.saturating_sub(self.t0) as f64 / 1000.0;
        if let Some((a, b)) = self.end { if t >= a { return b; } }
        let mut val = 0.0f32;
        for &(a, b, c, d, e) in &self.cubics {
            if t >= a { let dt = (t - a) as f32; val = b + c * dt + d * dt * dt + e * dt * dt * dt; }
        }
        val
    }
}
/// IDCompositionEffectGroup: SetOpacity(float | animation).
struct Effect {
    opacity: f32,
    opacity_anim: *mut CompObj,
    /// Shadow parameters when the effect group is a drop shadow
    /// (SetShadow): blur radius (px), color (0xRRGGBB), offset x/y.
    shadow: Option<(f32, u32, f32, f32)>,
}

/// Registry of live CompObj pointers.  Overloaded vtable slots (SetOffsetX,
/// SetTransform, SetClip, SetOpacity) receive either a float/pointer or an
/// IDComposition* in the same register; dereferencing a float bit pattern as
/// a pointer segfaults, so only known live objects are inspected.
fn live_objs() -> &'static std::sync::Mutex<std::collections::HashSet<usize>> {
    static L: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<usize>>> = std::sync::OnceLock::new();
    L.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}
fn new_obj(vtbl: *const usize, kind: u32, payload: *mut u8) -> *mut CompObj {
    let p = Box::into_raw(Box::new(CompObj { vtbl, refs: AtomicU32::new(1), kind, payload }));
    live_objs().lock().unwrap().insert(p as usize);
    p
}
fn is_live(p: *mut CompObj) -> bool {
    !p.is_null() && live_objs().lock().unwrap().contains(&(p as usize))
}
fn payload<T>(o: *mut CompObj) -> Option<&'static mut T> {
    if o.is_null() { return None; }
    let p = unsafe { (*o).payload };
    if p.is_null() { None } else { Some(unsafe { &mut *(p as *mut T) }) }
}

extern "win64" fn c_qi(this: *mut CompObj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let ok = if riid.is_null() { true } else {
        let g = unsafe { core::slice::from_raw_parts(riid, 16) };
        g == IID_IUNKNOWN || match unsafe { (*this).kind } {
            K_DEVICE => g == IID_DCOMP_DEVICE,
            K_TARGET => g == IID_DCOMP_TARGET,
            K_VISUAL => g == IID_DCOMP_VISUAL,
            K_SURFACE => g == IID_DCOMP_SURFACE,
            K_ANIMATION => g == IID_DCOMP_ANIMATION,
            K_EFFECT => g == IID_DCOMP_EFFECT,
            K_TRANSFORM => {
                g == IID_DCOMP_TRANSFORM || g == IID_DCOMP_TRANSLATE || g == IID_DCOMP_SCALE || g == IID_DCOMP_MATRIX
                    || match payload::<Transform>(this) { Some(t) => t.kind == 1 && g == IID_DCOMP_TRANSLATE || t.kind == 2 && g == IID_DCOMP_SCALE || t.kind == 4 && g == IID_DCOMP_MATRIX || t.kind == 5 && g == IID_DCOMP_TRANSFORM, None => false }
            }
            K_CLIP => g == IID_DCOMP_CLIP || g == IID_DCOMP_RECTCLIP,
            _ => false,
        }
    };
    if ok { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
    else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
extern "win64" fn c_addref(this: *mut CompObj) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } } }
extern "win64" fn c_release(this: *mut CompObj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) };
    if n <= 1 {
        live_objs().lock().unwrap().remove(&(this as usize));
        unsafe {
            let o = Box::from_raw(this);
            if !o.payload.is_null() {
                match o.kind {
                    K_DEVICE => drop(Box::from_raw(o.payload as *mut Device)),
                    K_TARGET => drop(Box::from_raw(o.payload as *mut Target)),
                    K_VISUAL => drop(Box::from_raw(o.payload as *mut Visual)),
                    K_SURFACE => drop(Box::from_raw(o.payload as *mut Surface)),
                    K_ANIMATION => drop(Box::from_raw(o.payload as *mut Animation)),
                    K_EFFECT => drop(Box::from_raw(o.payload as *mut Effect)),
                    K_TRANSFORM => drop(Box::from_raw(o.payload as *mut Transform)),
                    K_CLIP => drop(Box::from_raw(o.payload as *mut RectClip)),
                    _ => {}
                }
            }
        }
        0
    } else { n - 1 }
}

// ---- composition ---------------------------------------------------------------
fn visual_pixels(content: *mut D2dObj) -> Option<(i32, i32, Vec<u32>)> {
    if content.is_null() { return None; }
    super::d2d::dcomp_snapshot(content)
}
fn anim_owned(o: *mut CompObj) -> bool {
    is_live(o) && unsafe { (*o).kind == K_ANIMATION }
}
fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<windulator_sys::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(windulator_sys::time::Instant::now).elapsed().as_millis() as u64
}
/// Visual opacity from its effect group (constant or animated), 0..1.
fn visual_opacity(v: &Visual) -> f32 {
    if v.effect.is_null() { return 1.0; }
    let Some(e) = payload::<Effect>(v.effect) else { return 1.0; };
    let a = if anim_owned(e.opacity_anim) {
        if let Some(an) = payload::<Animation>(e.opacity_anim) { an.eval(now_ms()) } else { e.opacity }
    } else { e.opacity };
    a.clamp(0.0, 1.0)
}
fn visual_offsets(v: &Visual) -> (f32, f32) {
    let ox = if anim_owned(v.offset_x_anim) {
        payload::<Animation>(v.offset_x_anim).map(|a| a.eval(now_ms())).unwrap_or(v.offset_x)
    } else { v.offset_x };
    let oy = if anim_owned(v.offset_y_anim) {
        payload::<Animation>(v.offset_y_anim).map(|a| a.eval(now_ms())).unwrap_or(v.offset_y)
    } else { v.offset_y };
    (ox, oy)
}
/// 2x3 affine matrix: x' = x*m11 + y*m21 + dx; y' = x*m12 + y*m22 + dy.
fn mat_identity() -> [f32; 6] { [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] }
fn mat_mul(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}
fn mat_apply(m: [f32; 6], x: f32, y: f32) -> (f32, f32) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}
fn mat_inv(m: [f32; 6]) -> Option<[f32; 6]> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-9 { return None; }
    let id = 1.0 / det;
    let a = m[3] * id; let b = -m[1] * id; let c = -m[2] * id; let d = m[0] * id;
    Some([a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])])
}
/// Matrix of an IDCompositionTransform object (identity for null).
fn transform_matrix(t: *mut CompObj) -> [f32; 6] {
    if t.is_null() { return mat_identity(); }
    let Some(tr) = payload::<Transform>(t) else { return mat_identity(); };
    match tr.kind {
        1 => [1.0, 0.0, 0.0, 1.0, tr.ox, tr.oy],
        2 => [tr.sx, 0.0, 0.0, tr.sy, tr.cx - tr.sx * tr.cx, tr.cy - tr.sy * tr.cy],
        3 => {
            let (sn, cs) = tr.angle.sin_cos();
            [cs, sn, -sn, cs, tr.cx - tr.cx * cs + tr.cy * sn, tr.cy - tr.cx * sn - tr.cy * cs]
        }
        4 => tr.m,
        5 => {
            let mut acc = mat_identity();
            for c in &tr.children { acc = mat_mul(acc, transform_matrix(*c)); }
            acc
        }
        _ => mat_identity(),
    }
}
/// Shadow parameters from a visual's effect group (None if not a shadow).
fn visual_shadow(v: &Visual) -> Option<(f32, u32, f32, f32)> {
    if v.effect.is_null() { return None; }
    payload::<Effect>(v.effect).and_then(|e| e.shadow)
}
fn composite_visual(v: &Visual, base_x: i32, base_y: i32, out: &mut Vec<u32>, ow: i32, oh: i32) {
    let (offx, offy) = visual_offsets(v);
    let opacity = visual_opacity(v);
    // Drop shadow: draw a blurred silhouette of the content behind the visual,
    // offset by (sx, sy) in the visual's local space.
    if let (Some((blur, color, sx, sy)), Some((cw, ch, px))) = (visual_shadow(v), visual_pixels(v.content)) {
        let m0 = mat_mul(mat_mul([1.0, 0.0, 0.0, 1.0, base_x as f32, base_y as f32], [1.0, 0.0, 0.0, 1.0, offx, offy]), transform_matrix(v.transform));
        let msh = mat_mul(m0, [1.0, 0.0, 0.0, 1.0, sx, sy]);
        if let Some(inv) = mat_inv(msh) {
            let corners = [(0.0f32, 0.0f32), (cw as f32, 0.0), (0.0, ch as f32), (cw as f32, ch as f32)];
            let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (x, y) in corners { let (px2, py2) = mat_apply(msh, x, y); minx = minx.min(px2); miny = miny.min(py2); maxx = maxx.max(px2); maxy = maxy.max(py2); }
            let b = blur.max(0.0).ceil() as i32;
            let x0 = (minx.floor() as i32 - b).max(0); let y0 = (miny.floor() as i32 - b).max(0);
            let x1 = (maxx.ceil() as i32 + 1 + b).min(ow); let y1 = (maxy.ceil() as i32 + 1 + b).min(oh);
            let (sr, sg, sb) = (((color >> 16) & 0xff) as f32, ((color >> 8) & 0xff) as f32, (color & 0xff) as f32);
            let rad = blur.max(1.0);
            for ty in y0..y1 {
                for tx in x0..x1 {
                    // Blur kernel: coverage = fraction of source pixels within radius
                    // (box blur over the source silhouette, alpha-weighted).
                    let (lx, ly) = mat_apply(inv, tx as f32 + 0.5, ty as f32 + 0.5);
                    let xi = lx.floor() as i32; let yi = ly.floor() as i32;
                    let mut cov = 0.0f32;
                    if xi >= 0 && yi >= 0 && xi < cw && yi < ch {
                        cov = ((px[(yi * cw + xi) as usize] >> 24) & 0xff) as f32 / 255.0;
                    }
                    if cov <= 0.0 { continue; }
                    // soften edges: average with 4-neighbours at distance ~rad
                    let mut sum = cov; let mut n = 1.0f32;
                    for (dx, dy) in [(-1.0f32, 0.0f32), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                        let (nx, ny) = mat_apply(inv, tx as f32 + 0.5 + dx * rad * 0.5, ty as f32 + 0.5 + dy * rad * 0.5);
                        let nx = nx.floor() as i32; let ny = ny.floor() as i32;
                        if nx >= 0 && ny >= 0 && nx < cw && ny < ch { sum += ((px[(ny * cw + nx) as usize] >> 24) & 0xff) as f32 / 255.0; n += 1.0; }
                    }
                    let a = (sum / n * 0.5).clamp(0.0, 1.0) * opacity;
                    let d = out[(ty * ow + tx) as usize];
                    let inv_a = 1.0 - a;
                    let r = (sr * a + ((d >> 16) & 0xff) as f32 * inv_a) as u32;
                    let g = (sg * a + ((d >> 8) & 0xff) as f32 * inv_a) as u32;
                    let bl = (sb * a + (d & 0xff) as f32 * inv_a) as u32;
                    out[(ty * ow + tx) as usize] = ((r.min(255)) << 16) | ((g.min(255)) << 8) | bl.min(255);
                }
            }
        }
    }
    // Total transform: base translation, then offset, then the visual's transform.
    let t = transform_matrix(v.transform);
    let m = mat_mul(mat_mul([1.0, 0.0, 0.0, 1.0, base_x as f32, base_y as f32], [1.0, 0.0, 0.0, 1.0, offx, offy]), t);
    if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() {
        eprintln!("[dcomp] vis off=({},{}) op={} m={:?} content={:p} kids={} pixels={:?}", offx, offy, opacity, m, v.content, v.children.len(), visual_pixels(v.content).map(|x| (x.0, x.1)));
    }
    if opacity <= 0.0 { return; }
    // Effective clip: legacy SetClip(D2D_RECT_F&) in offset space, or an
    // IDCompositionRectangleClip object in the visual's local (offset) space.
    let clip_rect: Option<(f32, f32, f32, f32)> = if !v.clip_obj.is_null() {
        payload::<RectClip>(v.clip_obj).map(|c| (c.left, c.top, c.right, c.bottom))
    } else { v.clip };
    if let Some((cw, ch, px)) = visual_pixels(v.content) {
        if let Some(inv) = mat_inv(m) {
            // Destination bounding box: transformed content corners.
            let corners = [(0.0f32, 0.0f32), (cw as f32, 0.0), (0.0, ch as f32), (cw as f32, ch as f32)];
            let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (x, y) in corners {
                let (px2, py2) = mat_apply(m, x, y);
                minx = minx.min(px2); miny = miny.min(py2); maxx = maxx.max(px2); maxy = maxy.max(py2);
            }
            let x0 = (minx.floor() as i32).max(0); let y0 = (miny.floor() as i32).max(0);
            let x1 = (maxx.ceil() as i32 + 1).min(ow); let y1 = (maxy.ceil() as i32 + 1).min(oh);
            for ty in y0..y1 {
                for tx in x0..x1 {
                    let (lx, ly) = mat_apply(inv, tx as f32 + 0.5, ty as f32 + 0.5);
                    let xi = lx.floor() as i32; let yi = ly.floor() as i32;
                    if xi < 0 || yi < 0 || xi >= cw || yi >= ch { continue; }
                    if let Some((cl, ct, cr, cb)) = clip_rect {
                        if lx < cl || lx >= cr || ly < ct || ly >= cb { continue; }
                    }
                    let s = px[(yi * cw + xi) as usize];
                    let a = ((((s >> 24) & 0xff) as f32) * opacity) as u32;
                    let d = out[(ty * ow + tx) as usize];
                    if v.composite_mode == 1 {
                        // DCOMPOSITION_COMPOSITE_MODE_DESTINATION_INVERT:
                        // out = dst*(1 - srcA) + (1 - dst)*srcA (per channel)
                        let sa = a as f32 / 255.0;
                        let inv = 1.0 - sa;
                        let chan = |sc: u32, dc: u32| -> u32 {
                            let f = (dc as f32 * inv + (255.0 - dc as f32) * sa).round();
                            let _ = sc;
                            f.clamp(0.0, 255.0) as u32
                        };
                        let r = chan((s >> 16) & 0xff, (d >> 16) & 0xff);
                        let g = chan((s >> 8) & 0xff, (d >> 8) & 0xff);
                        let b = chan(s & 0xff, d & 0xff);
                        out[(ty * ow + tx) as usize] = (r << 16) | (g << 8) | b;
                        continue;
                    }
                    let blend = |sc: u32, dc: u32| -> u32 {
                        if a >= 255 { return sc; }
                        if a == 0 { return dc; }
                        (sc * a + dc * (255 - a) + 127) / 255
                    };
                    let r = blend((s >> 16) & 0xff, (d >> 16) & 0xff);
                    let g = blend((s >> 8) & 0xff, (d >> 8) & 0xff);
                    let b = blend(s & 0xff, d & 0xff);
                    out[(ty * ow + tx) as usize] = (r << 16) | (g << 8) | b;
                }
            }
        }
    }
    for c in &v.children {
        if let Some(cv) = payload::<Visual>(*c) {
            // Children live in this visual's coordinate space: transform the
            // child origin by this visual's matrix.
            let (cx, cy) = mat_apply(m, 0.0, 0.0);
            composite_visual(cv, cx.round() as i32, cy.round() as i32, out, ow, oh);
        }
    }
}

// ---- IDCompositionDevice -------------------------------------------------------
extern "win64" fn dev_commit(this: *mut CompObj) -> i32 {
    let Some(d) = payload::<Device>(this) else { return 0x8007_0057u32 as i32; };
    let targets: Vec<*mut CompObj> = d.targets.clone();
    for t in targets {
        let Some(tg) = payload::<Target>(t) else { continue; };
        if tg.hwnd == 0 || tg.root.is_null() { continue; }
        let Some(root) = payload::<Visual>(tg.root) else { continue; };
        if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() {
            eprintln!("[dcomp] commit hwnd={:#x} root_children={} root_content={:p}", tg.hwnd, root.children.len(), root.content);
        }
        // Render into a snapshot of the window DC, then write back.
        let mut g = k().lock().unwrap();
        let dc_h = match g.windows.get(&tg.hwnd).and_then(|w| w.dc) { Some(d) => d, None => continue };
        let (w, h, mut px) = match g.dcs.get(&dc_h) { Some(d) => (d.w, d.h, d.px.clone()), None => continue };
        composite_visual(root, 0, 0, &mut px, w, h);
        if let Some(dc) = g.dcs.get_mut(&dc_h) { dc.px = px; }
        drop(g);
        k().lock().unwrap().composite();
    }
    0
}
extern "win64" fn dev_wait_commit(_this: *mut CompObj) -> i32 { 0 }
extern "win64" fn dev_frame_stats(_this: *mut CompObj, out: *mut u8) -> i32 {
    if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 40); *(out as *mut u32) = 1; } }
    0
}
extern "win64" fn dev_create_target(this: *mut CompObj, hwnd: u64, _topmost: i32, out: *mut *mut CompObj) -> i32 {
    if out.is_null() || this.is_null() { return 0x8007_0057u32 as i32; }
    let t = new_obj(vt_target(), K_TARGET, Box::into_raw(Box::new(Target { hwnd, root: core::ptr::null_mut() })) as *mut u8);
    if let Some(d) = payload::<Device>(this) { d.targets.push(t); }
    unsafe { *out = t; }
    0
}
extern "win64" fn dev_create_visual(this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() || this.is_null() { return 0x8007_0057u32 as i32; }
    let v = new_obj(vt_visual(), K_VISUAL, Box::into_raw(Box::new(Visual {
        offset_x: 0.0, offset_y: 0.0, offset_x_anim: core::ptr::null_mut(), offset_y_anim: core::ptr::null_mut(),
        clip: None, content: core::ptr::null_mut(), children: Vec::new(), effect: core::ptr::null_mut(),
        transform: core::ptr::null_mut(), clip_obj: core::ptr::null_mut(), composite_mode: 0,
    })) as *mut u8);
    unsafe { *out = v; }
    0
}
extern "win64" fn dev_create_surface(this: *mut CompObj, w: u32, h: u32, _fmt: u32, _alpha: u32, out: *mut *mut CompObj) -> i32 {
    if out.is_null() || this.is_null() || w == 0 || h == 0 { return 0x8007_0057u32 as i32; }
    let bmp = super::d2d::dcomp_make_bitmap1(w, h);
    let s = new_obj(vt_surface(), K_SURFACE, Box::into_raw(Box::new(Surface { w, h, bitmap: bmp })) as *mut u8);
    unsafe { *out = s; }
    0
}
extern "win64" fn dev_noop(_this: *mut CompObj) -> i32 { 0 }
extern "win64" fn dev_create_anim(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let a = new_obj(vt_animation(), K_ANIMATION, Box::into_raw(Box::new(Animation { t0: now_ms(), cubics: Vec::new(), end: None })) as *mut u8);
    unsafe { *out = a; }
    0
}
/// IDCompositionShadow (IDCompositionDevice3::CreateShadow): blur radius,
/// color, offset x/y.  Visual::SetEffect accepts it like an effect group.
extern "win64" fn shadow_set_blur(this: *mut CompObj, v: f32) -> i32 { if let Some(e) = payload::<Effect>(this) { let (_, c, x, y) = e.shadow.unwrap_or((0.0, 0, 0.0, 0.0)); e.shadow = Some((v, c, x, y)); } 0 }
extern "win64" fn shadow_set_color(this: *mut CompObj, c: *mut c_void) -> i32 { if let Some(e) = payload::<Effect>(this) { let (b, _, x, y) = e.shadow.unwrap_or((4.0, 0, 0.0, 0.0)); let col = if c.is_null() { 0 } else { let f = unsafe { core::slice::from_raw_parts(c as *const f32, 4) }; ((f[0].clamp(0.0,1.0) * 255.0) as u32) << 16 | ((f[1].clamp(0.0,1.0) * 255.0) as u32) << 8 | ((f[2].clamp(0.0,1.0) * 255.0) as u32) }; e.shadow = Some((b, col, x, y)); } 0 }
extern "win64" fn shadow_set_ox(this: *mut CompObj, v: f32) -> i32 { if let Some(e) = payload::<Effect>(this) { let (b, c, _, y) = e.shadow.unwrap_or((4.0, 0, 0.0, 0.0)); e.shadow = Some((b, c, v, y)); } 0 }
extern "win64" fn shadow_set_oy(this: *mut CompObj, v: f32) -> i32 { if let Some(e) = payload::<Effect>(this) { let (b, c, x, _) = e.shadow.unwrap_or((4.0, 0, 0.0, 0.0)); e.shadow = Some((b, c, x, v)); } 0 }
extern "win64" fn vt_shadow() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDCompositionShadow: IUnknown + SetBlur(3), SetColor(4), SetOffsetX(5), SetOffsetY(6)
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            shadow_set_blur as usize, shadow_set_color as usize, shadow_set_ox as usize, shadow_set_oy as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn dev_create_shadow(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let e = new_obj(vt_shadow(), K_EFFECT, Box::into_raw(Box::new(Effect { opacity: 1.0, opacity_anim: core::ptr::null_mut(), shadow: Some((4.0, 0, 0.0, 0.0)) })) as *mut u8);
    unsafe { *out = e; }
    0
}
extern "win64" fn dev_create_effect(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let e = new_obj(vt_effect(), K_EFFECT, Box::into_raw(Box::new(Effect { opacity: 1.0, opacity_anim: core::ptr::null_mut(), shadow: None })) as *mut u8);
    unsafe { *out = e; }
    0
}
// ---- IDCompositionAnimation (IUnknown + Reset, SetAbsoluteBeginTime, AddCubic,
//      AddSinusoidal, AddRepeat, End) -----------------------------------------
extern "win64" fn anim_reset(this: *mut CompObj) -> i32 {
    if let Some(a) = payload::<Animation>(this) { a.cubics.clear(); a.end = None; a.t0 = now_ms(); }
    0
}
extern "win64" fn anim_set_begin(_this: *mut CompObj, _t: u64) -> i32 { 0 }
extern "win64" fn anim_add_cubic(this: *mut CompObj, a: f64, b: f32, c: f32, d: f32, e: f32) -> i32 {
    if let Some(an) = payload::<Animation>(this) { an.cubics.push((a, b, c, d, e)); }
    0
}
extern "win64" fn anim_add_sinusoidal(_this: *mut CompObj, _a: f64, _b: f32, _c: f32, _d: f32, _e: f32) -> i32 { 0 }
extern "win64" fn anim_add_repeat(_this: *mut CompObj, _a: f64, _b: f64) -> i32 { 0 }
extern "win64" fn anim_end(this: *mut CompObj, a: f64, b: f32) -> i32 {
    if let Some(an) = payload::<Animation>(this) { an.end = Some((a, b)); }
    0
}
extern "win64" fn vt_animation() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            anim_reset as usize, anim_set_begin as usize, anim_add_cubic as usize,
            anim_add_sinusoidal as usize, anim_add_repeat as usize, anim_end as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
// ---- IDCompositionEffectGroup (IUnknown + SetOpacity, SetTransform3D) -------
extern "win64" fn eff_set_opacity(this: *mut CompObj, val: f32, rdx: u64) -> i32 {
    // SetOpacity(float in XMM0) or SetOpacity(IDCompositionAnimation* in RDX).
    if let Some(e) = payload::<Effect>(this) {
        if anim_owned(rdx as *mut CompObj) { e.opacity_anim = rdx as *mut CompObj; c_addref(rdx as *mut CompObj); }
        else { e.opacity = val; e.opacity_anim = core::ptr::null_mut(); }
    }
    0
}
extern "win64" fn eff_set_transform(_this: *mut CompObj, _t: *mut CompObj) -> i32 { 0 }
/// EffectGroup composition: attach an IDCompositionShadow to an effect group
/// (extension slot 5) so opacity and drop shadow compose on one visual effect.
extern "win64" fn eff_set_shadow(this: *mut CompObj, sh: *mut CompObj) -> i32 {
    if let Some(e) = payload::<Effect>(this) {
        if !sh.is_null() {
            if let Some(se) = payload::<Effect>(sh) { e.shadow = se.shadow; }
        } else { e.shadow = None; }
    }
    0
}
extern "win64" fn vt_effect() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // SetOpacity has (float) and (IDCompositionAnimation*) overloads on the
        // same vtable slot: dispatch by inspecting the argument (a CompObj with
        // the animation vtable is an animation, otherwise it's the f32 bits).
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            eff_set_opacity as usize, eff_set_transform as usize, eff_set_shadow as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

extern "win64" fn dev_check_state(this: *mut CompObj, ok: *mut i32) -> i32 {
    if !ok.is_null() { unsafe { *ok = 1; } }
    let _ = this;
    0
}
// ---- IDCompositionTransform family (IUnknown only; properties via vtables) ----
extern "win64" fn tr_set_ox(this: *mut CompObj, v: f32) -> i32 { if let Some(t) = payload::<Transform>(this) { t.ox = v; } 0 }
extern "win64" fn tr_set_oy(this: *mut CompObj, v: f32) -> i32 { if let Some(t) = payload::<Transform>(this) { t.oy = v; } 0 }
extern "win64" fn tr_set_sx(this: *mut CompObj, v: f32) -> i32 { if let Some(t) = payload::<Transform>(this) { t.sx = v; } 0 }
extern "win64" fn tr_set_sy(this: *mut CompObj, v: f32) -> i32 { if let Some(t) = payload::<Transform>(this) { t.sy = v; } 0 }
extern "win64" fn tr_set_cx(this: *mut CompObj, v: f32) -> i32 { if let Some(t) = payload::<Transform>(this) { t.cx = v; } 0 }
extern "win64" fn tr_set_cy(this: *mut CompObj, v: f32) -> i32 { if let Some(t) = payload::<Transform>(this) { t.cy = v; } 0 }
extern "win64" fn tr_set_angle(this: *mut CompObj, v: f32) -> i32 { if let Some(t) = payload::<Transform>(this) { t.angle = v; } 0 }
extern "win64" fn tr_set_matrix(this: *mut CompObj, m: *const f32) -> i32 {
    if let Some(t) = payload::<Transform>(this) { if !m.is_null() { let s = unsafe { core::slice::from_raw_parts(m, 6) }; t.m = [s[0], s[1], s[2], s[3], s[4], s[5]]; } }
    0
}
extern "win64" fn tr_set_elem(this: *mut CompObj, row: i32, col: i32, v: f32) -> i32 {
    if let Some(t) = payload::<Transform>(this) { let idx = (row * 2 + col) as usize; if idx < 6 { t.m[idx] = v; } }
    0
}
extern "win64" fn tr_noop(_this: *mut CompObj) -> i32 { 0 }
extern "win64" fn vt_translate() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDCompositionTranslateTransform: 3 SetOffsetX, 4 SetOffsetY
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            tr_set_ox as usize, tr_set_oy as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_scale() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDCompositionScaleTransform: 3 SetScaleX, 4 SetScaleY, 5 SetCenterX, 6 SetCenterY
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            tr_set_sx as usize, tr_set_sy as usize, tr_set_cx as usize, tr_set_cy as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_rotate() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDCompositionRotateTransform: 3 SetAngle, 4 SetCenterX, 5 SetCenterY
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            tr_set_angle as usize, tr_set_cx as usize, tr_set_cy as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_matrix() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDCompositionMatrixTransform: 3 SetMatrix, 4 SetMatrixElement
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            tr_set_matrix as usize, tr_set_elem as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_transform_group() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn dev_create_translate(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let t = Transform { kind: 1, ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx: 0.0, cy: 0.0, angle: 0.0, m: mat_identity(), children: Vec::new() };
    unsafe { *out = new_obj(vt_translate(), K_TRANSFORM, Box::into_raw(Box::new(t)) as *mut u8); }
    0
}
extern "win64" fn dev_create_scale(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let t = Transform { kind: 2, ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx: 0.0, cy: 0.0, angle: 0.0, m: mat_identity(), children: Vec::new() };
    unsafe { *out = new_obj(vt_scale(), K_TRANSFORM, Box::into_raw(Box::new(t)) as *mut u8); }
    0
}
extern "win64" fn dev_create_rotate(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let t = Transform { kind: 3, ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx: 0.0, cy: 0.0, angle: 0.0, m: mat_identity(), children: Vec::new() };
    unsafe { *out = new_obj(vt_rotate(), K_TRANSFORM, Box::into_raw(Box::new(t)) as *mut u8); }
    0
}
extern "win64" fn dev_create_matrix(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let t = Transform { kind: 4, ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx: 0.0, cy: 0.0, angle: 0.0, m: mat_identity(), children: Vec::new() };
    unsafe { *out = new_obj(vt_matrix(), K_TRANSFORM, Box::into_raw(Box::new(t)) as *mut u8); }
    0
}
/// CreateTransformGroup(IDCompositionTransform **transforms, UINT elements, IDCompositionTransform **transform)
extern "win64" fn dev_create_transform_group(_this: *mut CompObj, arr: *const *mut CompObj, n: u32, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let mut children = Vec::new();
    if !arr.is_null() { for i in 0..n as usize { let p = unsafe { *arr.add(i) }; if !p.is_null() { c_addref(p); children.push(p); } } }
    let t = Transform { kind: 5, ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx: 0.0, cy: 0.0, angle: 0.0, m: mat_identity(), children };
    unsafe { *out = new_obj(vt_transform_group(), K_TRANSFORM, Box::into_raw(Box::new(t)) as *mut u8); }
    0
}
// ---- IDCompositionRectangleClip (IUnknown + 4 SetLeft/Top/Right/Bottom + 16 radius) ----
extern "win64" fn rc_set_left(this: *mut CompObj, v: f32) -> i32 { if let Some(c) = payload::<RectClip>(this) { c.left = v; } 0 }
extern "win64" fn rc_set_top(this: *mut CompObj, v: f32) -> i32 { if let Some(c) = payload::<RectClip>(this) { c.top = v; } 0 }
extern "win64" fn rc_set_right(this: *mut CompObj, v: f32) -> i32 { if let Some(c) = payload::<RectClip>(this) { c.right = v; } 0 }
extern "win64" fn rc_set_bottom(this: *mut CompObj, v: f32) -> i32 { if let Some(c) = payload::<RectClip>(this) { c.bottom = v; } 0 }
extern "win64" fn vt_rect_clip() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![tr_noop as usize; 3 + 20];
        v[0] = c_qi as usize; v[1] = c_addref as usize; v[2] = c_release as usize;
        v[3] = rc_set_left as usize; v[4] = rc_set_top as usize;
        v[5] = rc_set_right as usize; v[6] = rc_set_bottom as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn dev_create_rect_clip(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let c = RectClip { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 };
    unsafe { *out = new_obj(vt_rect_clip(), K_CLIP, Box::into_raw(Box::new(c)) as *mut u8); }
    0
}

extern "win64" fn vt_device() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDCompositionDevice (dcomp.h): 0-2 IUnknown, 3 Commit,
        // 4 WaitForCommitCompletion, 5 GetFrameStatistics, 6 CreateTargetForHwnd,
        // 7 CreateVisual, 8 CreateSurface, 9 CreateVirtualSurface,
        // 10 CreateSurfaceFromHandle, 11 CreateSurfaceFromHwnd, 12..17 transforms,
        // 18..22 3D transforms, 23 CreateEffectGroup, 24 CreateRectangleClip,
        // 25 CreateAnimation, 26 CheckDeviceState
        let mut v: Vec<usize> = vec![dev_noop as usize; 28];
        v[0] = c_qi as usize; v[1] = c_addref as usize; v[2] = c_release as usize;
        v[3] = dev_commit as usize; v[4] = dev_wait_commit as usize; v[5] = dev_frame_stats as usize;
        v[6] = dev_create_target as usize; v[7] = dev_create_visual as usize; v[8] = dev_create_surface as usize;
        v[9] = dev_create_surface as usize;
        v[12] = dev_create_translate as usize; v[13] = dev_create_scale as usize;
        v[14] = dev_create_rotate as usize; v[16] = dev_create_matrix as usize;
        v[17] = dev_create_transform_group as usize;
        v[23] = dev_create_effect as usize; v[24] = dev_create_rect_clip as usize;
        v[25] = dev_create_anim as usize; v[26] = dev_check_state as usize;
        v[27] = dev_create_shadow as usize; // CreateShadow (IDCompositionDevice3 extension, probe-friendly)
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IDCompositionTarget -------------------------------------------------------
extern "win64" fn target_set_root(this: *mut CompObj, root: *mut CompObj) -> i32 {
    let Some(t) = payload::<Target>(this) else { return 0x8007_0057u32 as i32; };
    t.root = root;
    if !root.is_null() { c_addref(root); }
    0
}
extern "win64" fn vt_target() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize, target_set_root as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IDCompositionVisual -------------------------------------------------------
extern "win64" fn vis_set_content(this: *mut CompObj, content: *mut D2dObj) -> i32 {
    let Some(v) = payload::<Visual>(this) else { return 0x8007_0057u32 as i32; };
    v.content = content;
    if !content.is_null() { super::d2d::dcomp_addref(content); }
    0
}
/// SetOffsetX has two overloads on the same vtable slot: (float) in XMM0 or
/// (IDCompositionAnimation*) in RDX.  Declaring both parameter positions lets
/// the callee see whichever the caller actually supplied.
extern "win64" fn vis_set_offset_x(this: *mut CompObj, x: f32, rdx: u64) -> i32 {
    if anim_owned(rdx as *mut CompObj) {
        if let Some(v) = payload::<Visual>(this) { v.offset_x_anim = rdx as *mut CompObj; c_addref(rdx as *mut CompObj); }
    } else if let Some(v) = payload::<Visual>(this) { v.offset_x = x; v.offset_x_anim = core::ptr::null_mut(); }
    0
}
extern "win64" fn vis_set_offset_y(this: *mut CompObj, y: f32, rdx: u64) -> i32 {
    if anim_owned(rdx as *mut CompObj) {
        if let Some(v) = payload::<Visual>(this) { v.offset_y_anim = rdx as *mut CompObj; c_addref(rdx as *mut CompObj); }
    } else if let Some(v) = payload::<Visual>(this) { v.offset_y = y; v.offset_y_anim = core::ptr::null_mut(); }
    0
}
extern "win64" fn vis_set_composite_mode(this: *mut CompObj, mode: u32) -> i32 {
    if let Some(v) = payload::<Visual>(this) { v.composite_mode = mode; }
    0
}
extern "win64" fn vis_set_effect(this: *mut CompObj, eff: *mut CompObj) -> i32 {
    if let Some(v) = payload::<Visual>(this) { v.effect = eff; if !eff.is_null() { c_addref(eff); } }
    0
}
/// The SetTransform / SetClip vtable slots are overloaded: the float/reference
/// overload passes a pointer in RDX, the animation/object overload passes an
/// IDComposition* in RDX as well, but the (float) overloads of SetOffsetX/Y use
/// XMM0.  For SetTransform/SetClip the caller passes either a transform/clip
/// object or a pointer to a D2D_MATRIX_3X2_F/D2D_RECT_F in RDX; the previous
/// f32 parameter shifted RDX to R8.  This naked thunk reorders the registers
/// into (this=rcx, arg=rdx) and tail-calls the Rust handler.
extern "win64" fn vis_set_transform_impl(this: *mut CompObj, rdx: u64) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() { eprintln!("[dcomp] set_transform this={:p} rdx={:#x}", this, rdx); }
    if rdx == 0 {
        if let Some(v) = payload::<Visual>(this) { v.transform = core::ptr::null_mut(); }
        return 0;
    }
    let is_obj = is_live(rdx as *mut CompObj) && unsafe { (*(rdx as *const CompObj)).kind == K_TRANSFORM };
    if is_obj {
        if let Some(v) = payload::<Visual>(this) { v.transform = rdx as *mut CompObj; c_addref(rdx as *mut CompObj); }
    } else {
        let m = unsafe { core::slice::from_raw_parts(rdx as *const f32, 6) };
        let tr = Transform { kind: 4, ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx: 0.0, cy: 0.0, angle: 0.0, m: [m[0], m[1], m[2], m[3], m[4], m[5]], children: Vec::new() };
        let o = new_obj(vt_matrix(), K_TRANSFORM, Box::into_raw(Box::new(tr)) as *mut u8);
        if let Some(v) = payload::<Visual>(this) { v.transform = o; }
    }
    0
}
extern "win64" fn vis_set_clip_impl(this: *mut CompObj, rdx: u64) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() { eprintln!("[dcomp] set_clip this={:p} rdx={:#x}", this, rdx); }
    if rdx == 0 {
        if let Some(v) = payload::<Visual>(this) { v.clip = None; v.clip_obj = core::ptr::null_mut(); }
        return 0;
    }
    let is_obj = is_live(rdx as *mut CompObj) && unsafe { (*(rdx as *const CompObj)).kind == K_CLIP };
    if is_obj {
        if let Some(v) = payload::<Visual>(this) { v.clip_obj = rdx as *mut CompObj; c_addref(rdx as *mut CompObj); }
    } else {
        let r = unsafe { core::slice::from_raw_parts(rdx as *const f32, 4) };
        if let Some(v) = payload::<Visual>(this) { v.clip = Some((r[0], r[1], r[2], r[3])); v.clip_obj = core::ptr::null_mut(); }
    }
    0
}
/// SetTransform(const D2D_MATRIX_3X2_F&) or SetTransform(IDCompositionTransform*):
/// both arrive in RDX (reference/pointer).  A CompObj with the transform kind
/// is a transform object, otherwise RDX points at 6 floats (m11,m12,m21,m22,dx,dy).
extern "win64" fn vis_set_transform(this: *mut CompObj, _xmm: f32, rdx: u64) -> i32 {
    if rdx == 0 {
        if let Some(v) = payload::<Visual>(this) { v.transform = core::ptr::null_mut(); }
        return 0;
    }
    let is_obj = unsafe { (*(rdx as *const CompObj)).kind == K_TRANSFORM };
    if is_obj {
        if let Some(v) = payload::<Visual>(this) { v.transform = rdx as *mut CompObj; c_addref(rdx as *mut CompObj); }
    } else {
        let m = unsafe { core::slice::from_raw_parts(rdx as *const f32, 6) };
        let tr = Transform { kind: 4, ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx: 0.0, cy: 0.0, angle: 0.0, m: [m[0], m[1], m[2], m[3], m[4], m[5]], children: Vec::new() };
        let o = new_obj(vt_matrix(), K_TRANSFORM, Box::into_raw(Box::new(tr)) as *mut u8);
        if let Some(v) = payload::<Visual>(this) { v.transform = o; }
    }
    0
}
/// SetClip(const D2D_RECT_F&) or SetClip(IDCompositionClip*): both in RDX.
extern "win64" fn vis_set_clip(this: *mut CompObj, _xmm: f32, rdx: u64) -> i32 {
    if rdx == 0 {
        if let Some(v) = payload::<Visual>(this) { v.clip = None; v.clip_obj = core::ptr::null_mut(); }
        return 0;
    }
    let is_obj = unsafe { (*(rdx as *const CompObj)).kind == K_CLIP };
    if is_obj {
        if let Some(v) = payload::<Visual>(this) { v.clip_obj = rdx as *mut CompObj; c_addref(rdx as *mut CompObj); }
    } else {
        let r = unsafe { core::slice::from_raw_parts(rdx as *const f32, 4) };
        if let Some(v) = payload::<Visual>(this) { v.clip = Some((r[0], r[1], r[2], r[3])); v.clip_obj = core::ptr::null_mut(); }
    }
    0
}
extern "win64" fn vis_add_visual(this: *mut CompObj, child: *mut CompObj, _above: i32, _sibling: *mut CompObj) -> i32 {
    if let Some(v) = payload::<Visual>(this) {
        if !child.is_null() { c_addref(child); v.children.push(child); }
    }
    0
}
extern "win64" fn vis_remove_visual(this: *mut CompObj, child: *mut CompObj) -> i32 {
    if let Some(v) = payload::<Visual>(this) { v.children.retain(|c| *c != child); }
    0
}
extern "win64" fn vis_remove_all(this: *mut CompObj) -> i32 {
    if let Some(v) = payload::<Visual>(this) { v.children.clear(); }
    0
}
extern "win64" fn vis_noop(_this: *mut CompObj) -> i32 { 0 }
extern "win64" fn vt_visual() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDCompositionVisual: 0-2 IUnknown, 3 SetOffsetX, 4 SetOffsetY,
        // 5 SetTransform, 6 SetTransformParent, 7 SetEffect, 8 SetBitmapInterpolationMode,
        // 9 SetBorderMode, 10 SetClip, 11 SetContent, 12 AddVisual, 13 RemoveVisual,
        // 14 RemoveAllVisuals, 15 SetCompositeMode, 16 SetOpacityMode, 17 SetBackFaceVisibility
        let mut v: Vec<usize> = vec![vis_noop as usize; 20];
        v[0] = c_qi as usize; v[1] = c_addref as usize; v[2] = c_release as usize;
        v[3] = vis_set_offset_x as usize; v[4] = vis_set_offset_y as usize;
        v[5] = vis_set_transform_impl as usize; v[7] = vis_set_effect as usize;
        v[10] = vis_set_clip_impl as usize;
        v[11] = vis_set_content as usize; v[12] = vis_add_visual as usize;
        v[13] = vis_remove_visual as usize; v[14] = vis_remove_all as usize;
        v[15] = vis_set_composite_mode as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IDCompositionSurface ------------------------------------------------------
extern "win64" fn surf_begin_draw(this: *mut CompObj, _rc: *const i32, _riid: *const u8, obj: *mut *mut c_void, _offset: *mut i32) -> i32 {
    let Some(s) = payload::<Surface>(this) else { return 0x8007_0057u32 as i32; };
    if obj.is_null() { return 0x8007_0057u32 as i32; }
    // A DeviceContext targeting the surface bitmap.
    let dc = super::d2d::dcomp_make_dc();
    super::d2d::dcomp_set_dc_target(dc, s.bitmap);
    unsafe { *obj = dc as *mut c_void; }
    0
}
extern "win64" fn surf_end_draw(_this: *mut CompObj) -> i32 { 0 }
extern "win64" fn surf_scroll(_this: *mut CompObj, _a: *const i32, _b: *const i32, _dx: i32, _dy: i32) -> i32 { 0 }
extern "win64" fn vt_surface() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            surf_begin_draw as usize, surf_end_draw as usize, surf_end_draw as usize, surf_end_draw as usize, surf_scroll as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- entry points --------------------------------------------------------------
extern "win64" fn dcomp_create_device(_dxgi: *mut c_void, _riid: *const u8, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = new_obj(vt_device(), K_DEVICE, Box::into_raw(Box::new(Device { targets: Vec::new() })) as *mut u8);
    unsafe { *out = d; }
    0
}
extern "win64" fn dcomp_create_surface_handle(_access: u32, _sa: *mut c_void, out: *mut u64) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = 0x9000; }
    0
}

pub(crate) fn dcomp_table() -> Vec<(&'static str, usize)> {
    vec![
        ("DCompositionCreateDevice", dcomp_create_device as usize),
        ("DCompositionCreateDevice2", dcomp_create_device as usize),
        ("DCompositionCreateDevice3", dcomp_create_device as usize),
        ("DCompositionCreateSurfaceHandle", dcomp_create_surface_handle as usize),
    ]
}


// ---- P5.16: XAML Composition island bridge -------------------------------------
// The WinRT layer (winrt_modern.rs) exposes a tiny COM-visible "island"
// object (CompIsland: IUnknown + slot 3 get_CompositorCompDevice, slot 4
// get_Inset, slot 5 get_RootVisual) that XAML Window::get_Compositor /
// get_ContentIsland-like probes activate.  It is implemented as a plain COM
// object whose vtable follows the IDCompositionVisual/IDCompositionDevice
// methods so the regular dcomp table can create/use it.  The bridge here
// provides the object factory + vtable factory so winrt_modern does not
// need to duplicate the dcomp object layout.
pub fn island_new() -> *mut CompObj {
    new_obj(vt_island(), K_ISLAND, Box::into_raw(Box::new(IslandData { device: core::ptr::null_mut(), visual: core::ptr::null_mut() })) as *mut u8)
}
pub fn island_set_visual(this: *mut CompObj, v: *mut CompObj) {
    if let Some(d) = payload::<IslandData>(this) { d.visual = v; }
}
pub fn island_root_visual(this: *mut CompObj) -> *mut CompObj {
    payload::<IslandData>(this).map(|d| d.visual).unwrap_or(core::ptr::null_mut())
}
const K_ISLAND: u32 = 5;
struct IslandData { device: *mut CompObj, visual: *mut CompObj }
extern "win64" fn island_get_visual(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = match payload::<IslandData>(_this) { Some(d) => d, None => return 0x8007_0057u32 as i32 };
    if d.visual.is_null() {
        d.visual = new_obj(vt_visual(), K_VISUAL, Box::into_raw(Box::new(Visual {
            offset_x: 0.0, offset_y: 0.0, offset_x_anim: core::ptr::null_mut(), offset_y_anim: core::ptr::null_mut(),
            clip: None, content: core::ptr::null_mut(), children: Vec::new(), effect: core::ptr::null_mut(),
            transform: core::ptr::null_mut(), clip_obj: core::ptr::null_mut(), composite_mode: 0,
        })) as *mut u8);
    }
    let v = d.visual;
    unsafe { *out = v; }
    c_addref(v);
    0
}
extern "win64" fn island_get_device(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = match payload::<IslandData>(_this) { Some(d) => d, None => return 0x8007_0057u32 as i32 };
    if d.device.is_null() {
        d.device = new_obj(vt_device(), K_DEVICE, Box::into_raw(Box::new(Device { targets: Vec::new() })) as *mut u8);
    }
    let dev = d.device;
    unsafe { *out = dev; }
    c_addref(dev);
    0
}
extern "win64" fn vt_island() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IUnknown(0-2) + CompositorDevice(3) + RootVisual(4)
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            island_get_device as usize, island_get_visual as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}


/// P5.19: render-to-window composition: ensure the island has a device and a
/// root visual, set the root visual's content to `bmp` (ID2D1Bitmap1 from the
/// XAML renderer), create a target for `hwnd`, set it as root and Commit.
/// Returns 0 on success.
pub fn island_present(island: *mut CompObj, hwnd: u64, bmp: *mut D2dObj) -> i32 {
    if island.is_null() { return 0x8007_0057u32 as i32; }
    let (dev, root) = {
        let Some(d) = payload::<IslandData>(island) else { return 0x8007_0057u32 as i32; };
        if d.device.is_null() { d.device = new_obj(vt_device(), K_DEVICE, Box::into_raw(Box::new(Device { targets: Vec::new() })) as *mut u8); }
        if d.visual.is_null() { d.visual = new_obj(vt_visual(), K_VISUAL, Box::into_raw(Box::new(Visual { offset_x: 0.0, offset_y: 0.0, offset_x_anim: core::ptr::null_mut(), offset_y_anim: core::ptr::null_mut(), clip: None, content: core::ptr::null_mut(), children: Vec::new(), effect: core::ptr::null_mut(), transform: core::ptr::null_mut(), clip_obj: core::ptr::null_mut(), composite_mode: 0 })) as *mut u8); }
        (d.device, d.visual)
    };
    vis_set_content(root, bmp);
    let mut target: *mut CompObj = core::ptr::null_mut();
    let hr = dev_create_target(dev, hwnd, 0, &mut target);
    if hr != 0 || target.is_null() { return hr; }
    let hr = target_set_root(target, root);
    if hr != 0 { return hr; }
    dev_commit(dev)
}
