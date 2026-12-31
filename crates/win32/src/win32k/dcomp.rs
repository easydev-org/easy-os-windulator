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

const IID_IUNKNOWN: [u8; 16] = [0,0,0,0,0,0,0,0,0xc0,0,0,0,0,0,0,0x46];
const IID_DCOMP_DEVICE: [u8; 16] = [0x3a,0xa9,0x7e,0xc3, 0xaa,0xe7, 0x0d,0x45, 0xb1,0x6f,0x97,0x46,0xcb,0x04,0x07,0xf3];
const IID_DCOMP_TARGET: [u8; 16] = [0x4c,0xd0,0xcd,0xea, 0x7e,0x11, 0x17,0x4e, 0x88,0xf4,0xd1,0xb1,0x2b,0x0e,0x3d,0x89];
const IID_DCOMP_VISUAL: [u8; 16] = [0x9d,0x05,0x93,0x4d, 0x7b,0x09, 0x51,0x46, 0x9a,0x60,0xf0,0xf2,0x51,0x16,0xe2,0xf3];
const IID_DCOMP_SURFACE: [u8; 16] = [0x53,0x49,0x8a,0xbb, 0x99,0x2c, 0x5a,0x4f, 0x96,0xf5,0x48,0x19,0x02,0x7f,0xa3,0xac];
const IID_DCOMP_ANIMATION: [u8; 16] = [0xd9,0x91,0xfd,0xcb, 0xb2,0x51, 0xe4,0x45, 0xb3,0xde,0xd1,0x9c,0xcf,0xb8,0x63,0xc5];
const IID_DCOMP_EFFECT: [u8; 16] = [0x74,0x9a,0x92,0xa7, 0xb2,0xe6, 0x4b,0xbd, 0x8b,0x95,0x40,0x40,0x11,0x9c,0xa3,0x4d];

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
}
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
struct Effect { opacity: f32, opacity_anim: *mut CompObj }

fn new_obj(vtbl: *const usize, kind: u32, payload: *mut u8) -> *mut CompObj {
    Box::into_raw(Box::new(CompObj { vtbl, refs: AtomicU32::new(1), kind, payload }))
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
    !o.is_null() && unsafe { (*o).kind == K_ANIMATION }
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
fn composite_visual(v: &Visual, base_x: i32, base_y: i32, out: &mut Vec<u32>, ow: i32, oh: i32) {
    let (offx, offy) = visual_offsets(v);
    let opacity = visual_opacity(v);
    if std::env::var_os("WINDULATOR_TRACE_DCOMP").is_some() {
        eprintln!("[dcomp] vis off=({},{}) op={} content={:p} kids={} pixels={:?}", offx, offy, opacity, v.content, v.children.len(), visual_pixels(v.content).map(|x| (x.0, x.1)));
    }
    if opacity <= 0.0 { return; }
    if let Some((cw, ch, px)) = visual_pixels(v.content) {
        let ox = base_x + offx.round() as i32;
        let oy = base_y + offy.round() as i32;
        for y in 0..ch {
            let ty = oy + y;
            if ty < 0 || ty >= oh { continue; }
            for x in 0..cw {
                let tx = ox + x;
                if tx < 0 || tx >= ow { continue; }
                if let Some((cl, ct, cr, cb)) = v.clip {
                    let rx = (offx + x as f32); let ry = (offy + y as f32);
                    if rx < cl || rx >= cr || ry < ct || ry >= cb { continue; }
                }
                let s = px[(y * cw + x) as usize];
                let a = ((((s >> 24) & 0xff) as f32) * opacity) as u32;
                let d = out[(ty * ow + tx) as usize];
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
    for c in &v.children {
        if let Some(cv) = payload::<Visual>(*c) {
            composite_visual(cv, base_x + offx.round() as i32, base_y + offy.round() as i32, out, ow, oh);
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
extern "win64" fn dev_create_effect(_this: *mut CompObj, out: *mut *mut CompObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let e = new_obj(vt_effect(), K_EFFECT, Box::into_raw(Box::new(Effect { opacity: 1.0, opacity_anim: core::ptr::null_mut() })) as *mut u8);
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
extern "win64" fn vt_effect() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // SetOpacity has (float) and (IDCompositionAnimation*) overloads on the
        // same vtable slot: dispatch by inspecting the argument (a CompObj with
        // the animation vtable is an animation, otherwise it's the f32 bits).
        let v: Vec<usize> = vec![c_qi as usize, c_addref as usize, c_release as usize,
            eff_set_opacity as usize, eff_set_transform as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

extern "win64" fn dev_check_state(this: *mut CompObj, ok: *mut i32) -> i32 {
    if !ok.is_null() { unsafe { *ok = 1; } }
    let _ = this;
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
        let mut v: Vec<usize> = vec![dev_noop as usize; 27];
        v[0] = c_qi as usize; v[1] = c_addref as usize; v[2] = c_release as usize;
        v[3] = dev_commit as usize; v[4] = dev_wait_commit as usize; v[5] = dev_frame_stats as usize;
        v[6] = dev_create_target as usize; v[7] = dev_create_visual as usize; v[8] = dev_create_surface as usize;
        v[9] = dev_create_surface as usize;
        v[23] = dev_create_effect as usize; v[25] = dev_create_anim as usize; v[26] = dev_check_state as usize;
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
extern "win64" fn vis_set_effect(this: *mut CompObj, eff: *mut CompObj) -> i32 {
    if let Some(v) = payload::<Visual>(this) { v.effect = eff; if !eff.is_null() { c_addref(eff); } }
    0
}
extern "win64" fn vis_set_transform(this: *mut CompObj, _m: *const u8) -> i32 { let _ = this; 0 }
extern "win64" fn vis_set_clip(this: *mut CompObj, rc: *const f32) -> i32 {
    if let Some(v) = payload::<Visual>(this) {
        if rc.is_null() { v.clip = None; } else {
            let r = unsafe { core::slice::from_raw_parts(rc, 4) };
            v.clip = Some((r[0], r[1], r[2], r[3]));
        }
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
        v[5] = vis_set_transform as usize; v[7] = vis_set_effect as usize;
        v[10] = vis_set_clip as usize;
        v[11] = vis_set_content as usize; v[12] = vis_add_visual as usize;
        v[13] = vis_remove_visual as usize; v[14] = vis_remove_all as usize;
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
        if d.visual.is_null() { d.visual = new_obj(vt_visual(), K_VISUAL, Box::into_raw(Box::new(Visual { offset_x: 0.0, offset_y: 0.0, offset_x_anim: core::ptr::null_mut(), offset_y_anim: core::ptr::null_mut(), clip: None, content: core::ptr::null_mut(), children: Vec::new(), effect: core::ptr::null_mut() })) as *mut u8); }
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
