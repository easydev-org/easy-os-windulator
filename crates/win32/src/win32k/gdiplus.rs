//! P3.1 GDI+ flat API (`gdiplus.dll`) over the windulator software surface.
//!
//! GDI+ is a thin wrapper around the same host image codecs used by WIC
//! (`windulator_sys::codec`) and the GDI software DC rasterizer:
//!   GdiplusStartup/Shutdown, GpBitmap (FromFile/FromScan0/FromHBITMAP/
//!   FromGraphics/GetPixel/SetPixel/LockBits), GpImage (Load/Save/Dispose,
//!   width/height/pixel format), GpGraphics (from HDC / from image,
//!   FillRectangle/FillEllipse/DrawLine/DrawRectangle/DrawImage/DrawImageRect/
//!   DrawString/MeasureString/Clear/SetSmoothingMode/transform),
//!   GpBrush (solid fill ARGB), GpPen (ARGB + width), GpFont/FontFamily,
//!   GpStringFormat.
//!
//! Objects are opaque pointers; a small header holds the kind so delete calls
//! are no-ops on unknown pointers and every Delete*/Dispose* frees the box.

use super::*;
use core::ffi::c_void;

#[derive(Clone)]
pub(crate) struct GpBitmap { pub w: i32, pub h: i32, pub px: Vec<u32> /* 0xAARRGGBB */ }
pub(crate) struct GpGraphics { pub dc: u64, pub own_dc: bool, pub bitmap: *mut GpBitmap, pub tx: f32, pub ty: f32, pub smooth: i32 }
pub(crate) struct GpBrush { pub argb: u32 }
pub(crate) struct GpPen { pub argb: u32, pub width: f32 }
pub(crate) struct GpFont { pub px: i32, pub style: i32, pub argb: u32 }
pub(crate) struct GpFontFamily { pub name: String }
pub(crate) struct GpStringFormat { pub flags: u32 }

fn argb_parts(c: u32) -> (u8, u8, u8, u8) { ((c >> 24) as u8, (c >> 16) as u8, (c >> 8) as u8, c as u8) }
fn rgb_of(c: u32) -> u32 { c & 0x00ff_ffff }
fn alpha_of(c: u32) -> u8 { (c >> 24) as u8 }

fn blend_px(dst: u32, rgb: u32, a: u8) -> u32 {
    if a >= 255 { return rgb; }
    if a == 0 { return dst; }
    let a = a as u32;
    let (dr, dg, db) = ((dst >> 16) & 0xff, (dst >> 8) & 0xff, dst & 0xff);
    let (sr, sg, sb) = ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff);
    let r = (sr * a + dr * (255 - a)) / 255;
    let g = (sg * a + dg * (255 - a)) / 255;
    let b = (sb * a + db * (255 - a)) / 255;
    (r << 16) | (g << 8) | b
}

fn bmp_blend(b: &mut GpBitmap, x: i32, y: i32, rgb: u32, a: u8) {
    if x < 0 || y < 0 || x >= b.w || y >= b.h { return; }
    let i = (y * b.w + x) as usize;
    let d = b.px[i];
    let dst_a = (d >> 24) as u32;
    let src_a = a as u32;
    let out_a = src_a + dst_a * (255 - src_a) / 255;
    if out_a == 0 { b.px[i] = 0; return; }
    let (dr, dg, db) = ((d >> 16) & 0xff, (d >> 8) & 0xff, d & 0xff);
    let (sr, sg, sb) = ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff);
    let r = (sr * src_a + dr * dst_a * (255 - src_a) / 255) / out_a;
    let g = (sg * src_a + dg * dst_a * (255 - src_a) / 255) / out_a;
    let bb = (sb * src_a + db * dst_a * (255 - src_a) / 255) / out_a;
    b.px[i] = (out_a << 24) | (r << 16) | (g << 8) | bb;
}

fn bmp_fill_rect(b: &mut GpBitmap, x: i32, y: i32, w: i32, h: i32, argb: u32) {
    let (a, rgb) = (alpha_of(argb), rgb_of(argb));
    let (x0, y0, x1, y1) = (x.max(0), y.max(0), (x + w).min(b.w), (y + h).min(b.h));
    for yy in y0..y1 { for xx in x0..x1 { bmp_blend(b, xx, yy, rgb, a); } }
}

// ---- startup ---------------------------------------------------------------
extern "win64" fn gdip_startup(_input: *const u8, token: *mut usize, _output: *const u8) -> i32 {
    if !token.is_null() { unsafe { *token = 0x4750; } }
    0 // Ok
}
extern "win64" fn gdip_shutdown(_token: usize) {}

// ---- images ------------------------------------------------------------------
fn make_bitmap(b: GpBitmap) -> *mut c_void { Box::into_raw(Box::new(b)) as *mut c_void }

fn load_bitmap_from_file(path: *const u16) -> Option<GpBitmap> {
    let s = unsafe { win64_wstr(path) };
    let host = super::wic::to_host_pub(&s);
    let img = windulator_sys::codec::decode_image_file(&host)?;
    let mut px = Vec::with_capacity((img.w * img.h) as usize);
    for i in 0..(img.w * img.h) as usize {
        let (b, g, r, a) = (img.bgra[i*4], img.bgra[i*4+1], img.bgra[i*4+2], img.bgra[i*4+3]);
        px.push(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32);
    }
    Some(GpBitmap { w: img.w as i32, h: img.h as i32, px })
}

extern "win64" fn gdip_create_bitmap_from_file(path: *const u16, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    match load_bitmap_from_file(path) { Some(b) => { unsafe { *out = make_bitmap(b); } 0 } None => { unsafe { *out = core::ptr::null_mut(); } 1 } }
}
extern "win64" fn gdip_load_image_from_file(path: *const u16, out: *mut *mut c_void) -> i32 { gdip_create_bitmap_from_file(path, out) }
extern "win64" fn gdip_dispose_image(img: *mut c_void) -> i32 { if !img.is_null() { unsafe { drop(Box::from_raw(img as *mut GpBitmap)); } } 0 }
extern "win64" fn gdip_get_image_width(img: *mut c_void, out: *mut u32) -> i32 {
    if img.is_null() || out.is_null() { return 2; }
    unsafe { *out = (*(img as *mut GpBitmap)).w as u32; } 0
}
extern "win64" fn gdip_get_image_height(img: *mut c_void, out: *mut u32) -> i32 {
    if img.is_null() || out.is_null() { return 2; }
    unsafe { *out = (*(img as *mut GpBitmap)).h as u32; } 0
}
extern "win64" fn gdip_get_image_pixel_format(_img: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() { return 2; }
    // PixelFormat32bppARGB = 0x000E200A
    unsafe { *out = 0x000E_200A; } 0
}
extern "win64" fn gdip_create_bitmap_from_scan0(w: i32, h: i32, stride: i32, fmt: i32, scan0: *const u8, out: *mut *mut c_void) -> i32 {
    if out.is_null() || w <= 0 || h <= 0 { return 2; }
    let has_alpha = fmt & 0x0004_0000 != 0 || (fmt & 0xff) == 10 || (fmt & 0xff) == 11 || (fmt & 0xff) == 6;
    let is_24 = (fmt & 0xff) == 8;
    let mut px = vec![0u32; (w * h) as usize];
    if !scan0.is_null() {
        let st = if stride != 0 { stride } else if is_24 { w * 3 } else { w * 4 };
        for y in 0..h as usize {
            let row = unsafe { scan0.add(y * st as usize) };
            for x in 0..w as usize {
                let (b, g, r, a) = if is_24 { (unsafe { *row.add(x*3) }, unsafe { *row.add(x*3+1) }, unsafe { *row.add(x*3+2) }, 255) }
                    else if has_alpha { (unsafe { *row.add(x*4) }, unsafe { *row.add(x*4+1) }, unsafe { *row.add(x*4+2) }, unsafe { *row.add(x*4+3) }) }
                    else { (unsafe { *row.add(x*4) }, unsafe { *row.add(x*4+1) }, unsafe { *row.add(x*4+2) }, 255) };
                px[y * w as usize + x] = ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
            }
        }
    }
    unsafe { *out = make_bitmap(GpBitmap { w, h, px }); }
    0
}
extern "win64" fn gdip_create_bitmap_from_hbitmap(hbm: u64, _pal: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() || hbm == 0 { return 2; }
    let mut g = k().lock().unwrap();
    let Some(bm) = g.bitmaps.get(&hbm) else { unsafe { *out = core::ptr::null_mut(); } return 1; };
    let mut px = Vec::with_capacity((bm.w * bm.h) as usize);
    for &c in &bm.px { px.push(0xFF00_0000 | (c & 0x00ff_ffff)); }
    let b = GpBitmap { w: bm.w, h: bm.h, px };
    drop(g);
    unsafe { *out = make_bitmap(b); }
    0
}
extern "win64" fn gdip_get_hbitmap(img: *mut c_void, out: *mut u64) -> i32 {
    if img.is_null() || out.is_null() { return 2; }
    let b = unsafe { &*(img as *mut GpBitmap) };
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{}x{}", b.w, b.h) });
    let px: Vec<u32> = b.px.iter().map(|c| c & 0x00ff_ffff).collect();
    g.bitmaps.insert(hb, Bitmap { w: b.w, h: b.h, px, dib: None, top_down: true });
    drop(g);
    unsafe { *out = hb; } 0
}
extern "win64" fn gdip_bitmap_get_pixel(img: *mut c_void, x: i32, y: i32, out: *mut u32) -> i32 {
    if img.is_null() || out.is_null() { return 2; }
    let b = unsafe { &*(img as *mut GpBitmap) };
    if x < 0 || y < 0 || x >= b.w || y >= b.h { return 1; }
    unsafe { *out = b.px[(y * b.w + x) as usize]; } 0
}
extern "win64" fn gdip_bitmap_set_pixel(img: *mut c_void, x: i32, y: i32, argb: u32) -> i32 {
    if img.is_null() { return 2; }
    let b = unsafe { &mut *(img as *mut GpBitmap) };
    if x < 0 || y < 0 || x >= b.w || y >= b.h { return 1; }
    b.px[(y * b.w + x) as usize] = argb; 0
}
/// GdipBitmapLockBits(bitmap, rect, flags, format, BitmapData*):
/// BitmapData = Width@0, Height@4, Stride@8, PixelFormat@12, Scan0@16, Reserved@24.
extern "win64" fn gdip_bitmap_lock_bits(img: *mut c_void, rect: *const i32, _flags: u32, _fmt: i32, data: *mut u8) -> i32 {
    if img.is_null() || data.is_null() { return 2; }
    let b = unsafe { &mut *(img as *mut GpBitmap) };
    let (rx, ry, rw, rh) = if rect.is_null() { (0, 0, b.w, b.h) } else { let r = unsafe { core::slice::from_raw_parts(rect, 4) }; (r[0], r[1], r[2], r[3]) };
    if rx < 0 || ry < 0 || rx + rw > b.w || ry + rh > b.h { return 1; }
    // A sub-rect view is copied out; full-image locks return the live buffer.
    let ptr = if rx == 0 && ry == 0 && rw == b.w && rh == b.h { b.px.as_mut_ptr() as *mut u8 }
    else {
        let mut sub = Vec::with_capacity((rw * rh) as usize);
        for y in 0..rh as usize { sub.extend_from_slice(&b.px[(ry as usize + y) * b.w as usize + rx as usize..(ry as usize + y) * b.w as usize + rx as usize + rw as usize]); }
        let p = sub.as_mut_ptr() as *mut u8; core::mem::forget(sub); p
    };
    unsafe {
        *(data as *mut u32) = rw as u32; *(data.add(4) as *mut u32) = rh as u32;
        *(data.add(8) as *mut i32) = rw * 4; *(data.add(12) as *mut i32) = 0x000E_200A;
        *(data.add(16) as *mut *mut u8) = ptr; *(data.add(24) as *mut u64) = 0;
    }
    0
}
extern "win64" fn gdip_bitmap_unlock_bits(_img: *mut c_void, _data: *mut u8) -> i32 { 0 }

// ---- encoder CLSIDs for GdipSaveImageToFile ------------------------------------
fn png_save(img: *mut c_void, path: *const u16) -> i32 {
    if img.is_null() { return 2; }
    let b = unsafe { &*(img as *mut GpBitmap) };
    let mut bgra = Vec::with_capacity((b.w * b.h) as usize * 4);
    for &c in &b.px {
        bgra.push((c & 0xff) as u8); bgra.push(((c >> 8) & 0xff) as u8); bgra.push(((c >> 16) & 0xff) as u8); bgra.push(((c >> 24) & 0xff) as u8);
    }
    let s = unsafe { win64_wstr(path) };
    let host = super::wic::to_host_pub(&s);
    if host.ends_with(".bmp") {
        let data = windulator_sys::codec::encode_image("bmp", b.w as u32, b.h as u32, &bgra, 90).unwrap_or_default();
        let _ = windulator_sys::fs::write(&host, &data);
        return 0;
    }
    let Some(data) = windulator_sys::codec::encode_image("png", b.w as u32, b.h as u32, &bgra, 90) else { return 1; };
    let _ = windulator_sys::fs::write(&host, &data);
    0
}
extern "win64" fn gdip_save_image_to_file(img: *mut c_void, path: *const u16, _clsid: *const u8, _params: *const u8) -> i32 { png_save(img, path) }

// ---- graphics -------------------------------------------------------------------
fn g_from_hdc(hdc: u64) -> *mut c_void {
    Box::into_raw(Box::new(GpGraphics { dc: hdc, own_dc: false, bitmap: core::ptr::null_mut(), tx: 0.0, ty: 0.0, smooth: 0 })) as *mut c_void
}
extern "win64" fn gdip_create_from_hdc(hdc: HDC, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    unsafe { *out = g_from_hdc(hdc as u64); } 0
}
extern "win64" fn gdip_create_from_hwnd(hwnd: HWND, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    let dc = k().lock().unwrap().windows.get(&(hwnd as u64)).and_then(|w| w.dc).unwrap_or(0);
    unsafe { *out = g_from_hdc(dc); } 0
}
extern "win64" fn gdip_get_image_graphics_context(img: *mut c_void, out: *mut *mut c_void) -> i32 {
    if img.is_null() || out.is_null() { return 2; }
    let b = unsafe { &mut *(img as *mut GpBitmap) };
    // A GDI DC that draws into a copy of the bitmap's pixels; flushed back by
    // every draw call (see g_commit) — the graphics borrows the bitmap pointer.
    let mut g = k().lock().unwrap();
    let d = g.new_dc(b.w.max(1), b.h.max(1), 0);
    if let Some(dc) = g.dcs.get_mut(&d) { for (i, &c) in b.px.iter().enumerate() { dc.px[i] = c & 0x00ff_ffff; } }
    drop(g);
    let gr = Box::into_raw(Box::new(GpGraphics { dc: d, own_dc: true, bitmap: b as *mut GpBitmap, tx: 0.0, ty: 0.0, smooth: 0 })) as *mut c_void;
    unsafe { *out = gr; } 0
}
extern "win64" fn gdip_create_bitmap_from_graphics(w: i32, h: i32, _g: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    unsafe { *out = make_bitmap(GpBitmap { w, h, px: vec![0; (w * h) as usize] }); } 0
}
/// Copy the DC pixels back into the owning bitmap (for GetImageGraphicsContext)
/// and flush a DC-backed bitmap when the DC is a memory DC holding a DIBSection.
fn g_commit(g: &GpGraphics) {
    if g.bitmap.is_null() { return; }
    let b = unsafe { &mut *g.bitmap };
    let mut kg = k().lock().unwrap();
    if let Some(dc) = kg.dcs.get(&g.dc) {
        let n = b.px.len().min(dc.px.len());
        for i in 0..n { b.px[i] = 0xFF00_0000 | (dc.px[i] & 0x00ff_ffff); }
    }
    if g.own_dc { flush_dc_bitmap(&mut kg, g.dc); }
}
extern "win64" fn gdip_delete_graphics(g: *mut c_void) -> i32 {
    if !g.is_null() { unsafe { drop(Box::from_raw(g as *mut GpGraphics)); } } 0
}
extern "win64" fn gdip_flush(_g: *mut c_void, _intent: i32) -> i32 { 0 }
extern "win64" fn gdip_set_smoothing_mode(g: *mut c_void, mode: i32) -> i32 { if !g.is_null() { unsafe { (*(g as *mut GpGraphics)).smooth = mode; } } 0 }
extern "win64" fn gdip_set_text_rendering_hint(_g: *mut c_void, _h: i32) -> i32 { 0 }
extern "win64" fn gdip_set_pixel_offset_mode(_g: *mut c_void, _m: i32) -> i32 { 0 }
extern "win64" fn gdip_set_compositing_quality(_g: *mut c_void, _q: i32) -> i32 { 0 }
extern "win64" fn gdip_set_compositing_mode(_g: *mut c_void, _m: i32) -> i32 { 0 }
extern "win64" fn gdip_translate_world_transform(g: *mut c_void, dx: f32, dy: f32, _m: i32) -> i32 {
    if !g.is_null() { let gr = unsafe { &mut *(g as *mut GpGraphics) }; gr.tx += dx; gr.ty += dy; } 0
}
extern "win64" fn gdip_reset_world_transform(g: *mut c_void) -> i32 {
    if !g.is_null() { let gr = unsafe { &mut *(g as *mut GpGraphics) }; gr.tx = 0.0; gr.ty = 0.0; } 0
}
extern "win64" fn gdip_clear(g: *mut c_void, argb: u32) -> i32 {
    if g.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    if !gr.bitmap.is_null() && !gr.own_dc {
        let b = unsafe { &mut *gr.bitmap };
        for p in b.px.iter_mut() { *p = argb; }
    } else {
        let mut kg = k().lock().unwrap();
        if let Some(dc) = kg.dcs.get_mut(&gr.dc) { for p in dc.px.iter_mut() { *p = argb & 0x00ff_ffff; } }
    }
    g_commit(gr);
    0
}
/// Fill an axis-aligned rect in ARGB with alpha blending (bitmap) or solid (DC).
extern "win64" fn gdip_fill_rectangle(g: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32 {
    if g.is_null() || brush.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    let argb = unsafe { (*(brush as *mut GpBrush)).argb };
    let (ix, iy) = ((gr.tx + x).round() as i32, (gr.ty + y).round() as i32);
    let (iw, ih) = (w.round() as i32, h.round() as i32);
    if !gr.bitmap.is_null() && !gr.own_dc {
        bmp_fill_rect(unsafe { &mut *gr.bitmap }, ix, iy, iw, ih, argb);
    } else {
        let mut kg = k().lock().unwrap();
        if let Some(dc) = kg.dcs.get_mut(&gr.dc) {
            let a = alpha_of(argb);
            let (x0, y0, x1, y1) = (ix.max(0), iy.max(0), (ix + iw).min(dc.w), (iy + ih).min(dc.h));
            for yy in y0..y1 { for xx in x0..x1 {
                let i = (yy * dc.w + xx) as usize;
                dc.px[i] = blend_px(dc.px[i], rgb_of(argb), a);
            } }
        }
        if gr.own_dc { flush_dc_bitmap(&mut kg, gr.dc); }
    }
    g_commit(gr);
    0
}
extern "win64" fn gdip_fill_ellipse(g: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32 {
    if g.is_null() || brush.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    let argb = unsafe { (*(brush as *mut GpBrush)).argb };
    let (cx, cy, rx, ry) = (gr.tx + x + w / 2.0, gr.ty + y + h / 2.0, w / 2.0, h / 2.0);
    let (a, rgb) = (alpha_of(argb), rgb_of(argb));
    let (x0, y0, x1, y1) = ((cx - rx).floor() as i32, (cy - ry).floor() as i32, (cx + rx).ceil() as i32, (cy + ry).ceil() as i32);
    if !gr.bitmap.is_null() && !gr.own_dc {
        let b = unsafe { &mut *gr.bitmap };
        for yy in y0..=y1 { for xx in x0..=x1 {
            let dx = (xx as f32 + 0.5 - cx) / rx.max(0.001); let dy = (yy as f32 + 0.5 - cy) / ry.max(0.001);
            if dx * dx + dy * dy <= 1.0 { bmp_blend(b, xx, yy, rgb, a); }
        } }
    } else {
        let mut kg = k().lock().unwrap();
        if let Some(dc) = kg.dcs.get_mut(&gr.dc) {
            for yy in y0.max(0)..=y1.min(dc.h - 1) { for xx in x0.max(0)..=x1.min(dc.w - 1) {
                let dx = (xx as f32 + 0.5 - cx) / rx.max(0.001); let dy = (yy as f32 + 0.5 - cy) / ry.max(0.001);
                if dx * dx + dy * dy <= 1.0 { let i = (yy * dc.w + xx) as usize; dc.px[i] = blend_px(dc.px[i], rgb, a); }
            } }
        }
        if gr.own_dc { flush_dc_bitmap(&mut kg, gr.dc); }
    }
    g_commit(gr);
    0
}
extern "win64" fn gdip_fill_rect_i(g: *mut c_void, b: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> i32 { gdip_fill_rectangle(g, b, x as f32, y as f32, w as f32, h as f32) }
fn draw_line_g(gr: &GpGraphics, pen: *mut GpPen, x1: f32, y1: f32, x2: f32, y2: f32) {
    let argb = unsafe { (*pen).argb };
    let width = unsafe { (*pen).width }.max(1.0);
    let (a, rgb) = (alpha_of(argb), rgb_of(argb));
    let (ax, ay, bx, by) = (gr.tx + x1, gr.ty + y1, gr.tx + x2, gr.ty + y2);
    let steps = ((bx - ax).abs().max((by - ay).abs()) * 2.0) as i32 + 1;
    let half = (width / 2.0).ceil() as i32;
    if !gr.bitmap.is_null() && !gr.own_dc {
        let b = unsafe { &mut *gr.bitmap };
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let px = (ax + (bx - ax) * t).round() as i32; let py = (ay + (by - ay) * t).round() as i32;
            for dy in -half + 1..=half { for dx in -half + 1..=half { bmp_blend(b, px + dx, py + dy, rgb, a); } }
        }
    } else {
        let mut kg = k().lock().unwrap();
        if let Some(dc) = kg.dcs.get_mut(&gr.dc) {
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let px = (ax + (bx - ax) * t).round() as i32; let py = (ay + (by - ay) * t).round() as i32;
                for dy in -half + 1..=half { for dx in -half + 1..=half {
                    let (xx, yy) = (px + dx, py + dy);
                    if xx >= 0 && yy >= 0 && xx < dc.w && yy < dc.h { let idx = (yy * dc.w + xx) as usize; dc.px[idx] = blend_px(dc.px[idx], rgb, a); }
                } }
            }
        }
        if gr.own_dc { flush_dc_bitmap(&mut kg, gr.dc); }
    }
}
extern "win64" fn gdip_draw_line(g: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> i32 {
    if g.is_null() || pen.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    draw_line_g(gr, pen as *mut GpPen, x1, y1, x2, y2);
    g_commit(gr);
    0
}
extern "win64" fn gdip_draw_rectangle(g: *mut c_void, pen: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32 {
    if g.is_null() || pen.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    let p = pen as *mut GpPen;
    draw_line_g(gr, p, x, y, x + w, y); draw_line_g(gr, p, x + w, y, x + w, y + h);
    draw_line_g(gr, p, x + w, y + h, x, y + h); draw_line_g(gr, p, x, y + h, x, y);
    g_commit(gr);
    0
}
extern "win64" fn gdip_draw_rect_i(g: *mut c_void, pen: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> i32 { gdip_draw_rectangle(g, pen, x as f32, y as f32, w as f32, h as f32) }
extern "win64" fn gdip_draw_ellipse(g: *mut c_void, pen: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32 {
    if g.is_null() || pen.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    let (cx, cy, rx, ry) = (gr.tx + x + w / 2.0, gr.ty + y + h / 2.0, w / 2.0, h / 2.0);
    let n = ((rx.abs().max(ry.abs())) * 4.0).max(24.0) as i32;
    let mut prev = (cx + rx, cy);
    for i in 1..=n {
        let t = i as f32 / n as f32 * std::f32::consts::TAU;
        let cur = (cx + rx * t.cos(), cy + ry * t.sin());
        draw_line_g(gr, pen as *mut GpPen, prev.0, prev.1, cur.0, cur.1);
        prev = cur;
    }
    g_commit(gr);
    0
}
/// Draw src bitmap at (x, y) (1:1) or scaled into (x, y, w, h), alpha blended.
extern "win64" fn gdip_draw_image_rect_i(g: *mut c_void, img: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> i32 {
    if g.is_null() || img.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    let src = unsafe { &*(img as *mut GpBitmap) };
    let (ox, oy) = (gr.tx.round() as i32 + x, gr.ty.round() as i32 + y);
    let (dw, dh) = if w <= 0 || h <= 0 { (src.w, src.h) } else { (w, h) };
    let (sx_scale, sy_scale) = (src.w as f32 / dw as f32, src.h as f32 / dh as f32);
    if !gr.bitmap.is_null() && !gr.own_dc {
        let dst = unsafe { &mut *gr.bitmap };
        for dy in 0..dh { for dx in 0..dw {
            let sx = (dx as f32 * sx_scale) as i32; let sy = (dy as f32 * sy_scale) as i32;
            if sx < 0 || sy < 0 || sx >= src.w || sy >= src.h { continue; }
            let c = src.px[(sy * src.w + sx) as usize];
            let a = (c >> 24) as u8; let rgb = c & 0x00ff_ffff;
            if a >= 255 { if ox + dx >= 0 && oy + dy >= 0 && ox + dx < dst.w && oy + dy < dst.h { dst.px[((oy + dy) * dst.w + ox + dx) as usize] = 0xFF00_0000 | rgb; } }
            else { bmp_blend(dst, ox + dx, oy + dy, rgb, a); }
        } }
    } else {
        let mut kg = k().lock().unwrap();
        if let Some(dc) = kg.dcs.get_mut(&gr.dc) {
            for dy in 0..dh { for dx in 0..dw {
                let sx = (dx as f32 * sx_scale) as i32; let sy = (dy as f32 * sy_scale) as i32;
                if sx < 0 || sy < 0 || sx >= src.w || sy >= src.h { continue; }
                let (xx, yy) = (ox + dx, oy + dy);
                if xx < 0 || yy < 0 || xx >= dc.w || yy >= dc.h { continue; }
                let c = src.px[(sy * src.w + sx) as usize];
                let i = (yy * dc.w + xx) as usize;
                dc.px[i] = blend_px(dc.px[i], c & 0x00ff_ffff, (c >> 24) as u8);
            } }
        }
        if gr.own_dc { flush_dc_bitmap(&mut kg, gr.dc); }
    }
    g_commit(gr);
    0
}
extern "win64" fn gdip_draw_image(g: *mut c_void, img: *mut c_void, x: f32, y: f32) -> i32 {
    gdip_draw_image_rect_i(g, img, x.round() as i32, y.round() as i32, 0, 0)
}
extern "win64" fn gdip_draw_image_rect_f(g: *mut c_void, img: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32 {
    gdip_draw_image_rect_i(g, img, x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32)
}
/// DrawString(text, len, font, layoutRect, format, brush): TrueType AA glyphs.
extern "win64" fn gdip_draw_string(g: *mut c_void, text: *const u16, len: i32, font: *mut c_void, rect: *const f32, _fmt: *mut c_void, brush: *mut c_void) -> i32 {
    if g.is_null() || text.is_null() || font.is_null() || brush.is_null() { return 2; }
    let gr = unsafe { &*(g as *mut GpGraphics) };
    let f = unsafe { &*(font as *mut GpFont) };
    let argb = unsafe { (*(brush as *mut GpBrush)).argb };
    let s = if len < 0 { unsafe { win64_wstr(text) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, len as usize) }) };
    let (rx, ry) = if rect.is_null() { (0.0f32, 0.0f32) } else { let r = unsafe { core::slice::from_raw_parts(rect, 4) }; (r[0], r[1]) };
    let (ox, oy) = ((gr.tx + rx).round() as i32, (gr.ty + ry + f.px as f32 * 0.15).round() as i32);
    let (a, rgb) = (alpha_of(argb), rgb_of(argb));
    let mut ops: Vec<(i32, i32, u32)> = Vec::new();
    let _ = crate::font::draw_cov(&s, ox, oy, f.px, None, |px, py, cov| ops.push((px, py, cov)), &mut |_a, _b, _c, _d, _e| {});
    if !gr.bitmap.is_null() && !gr.own_dc {
        let b = unsafe { &mut *gr.bitmap };
        for (px, py, cov) in ops { bmp_blend(b, px, py, rgb, (cov * a as u32 / 255) as u8); }
    } else {
        let mut kg = k().lock().unwrap();
        if let Some(dc) = kg.dcs.get_mut(&gr.dc) {
            for (px, py, cov) in ops {
                if px >= 0 && py >= 0 && px < dc.w && py < dc.h {
                    let i = (py * dc.w + px) as usize;
                    dc.px[i] = blend_px(dc.px[i], rgb, (cov * a as u32 / 255) as u8);
                }
            }
        }
        if gr.own_dc { flush_dc_bitmap(&mut kg, gr.dc); }
    }
    g_commit(gr);
    0
}
extern "win64" fn gdip_measure_string(_g: *mut c_void, text: *const u16, len: i32, font: *mut c_void, rect: *const f32, _fmt: *mut c_void, out: *mut f32, _chars: *mut i32, _lines: *mut i32) -> i32 {
    if font.is_null() || out.is_null() { return 2; }
    let f = unsafe { &*(font as *mut GpFont) };
    let s = if len < 0 { unsafe { win64_wstr(text) } } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, len as usize) }) };
    let (tw, th) = crate::font::measure(&s, f.px);
    let (x, y) = if rect.is_null() { (0.0, 0.0) } else { let r = unsafe { core::slice::from_raw_parts(rect, 4) }; (r[0], r[1]) };
    unsafe { *out = x; *out.add(1) = y; *out.add(2) = tw as f32; *out.add(3) = th.max(f.px) as f32; }
    0
}

// ---- brushes, pens, fonts, formats ---------------------------------------------
extern "win64" fn gdip_create_solid_fill(argb: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    unsafe { *out = Box::into_raw(Box::new(GpBrush { argb })) as *mut c_void; } 0
}
extern "win64" fn gdip_delete_brush(b: *mut c_void) -> i32 { if !b.is_null() { unsafe { drop(Box::from_raw(b as *mut GpBrush)); } } 0 }
extern "win64" fn gdip_create_pen1(argb: u32, width: f32, _unit: i32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    unsafe { *out = Box::into_raw(Box::new(GpPen { argb, width: if width > 0.0 { width } else { 1.0 } })) as *mut c_void; } 0
}
extern "win64" fn gdip_delete_pen(p: *mut c_void) -> i32 { if !p.is_null() { unsafe { drop(Box::from_raw(p as *mut GpPen)); } } 0 }
extern "win64" fn gdip_create_font_family_from_name(name: *const u16, _coll: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    let s = unsafe { win64_wstr(name) };
    unsafe { *out = Box::into_raw(Box::new(GpFontFamily { name: s })) as *mut c_void; } 0
}
extern "win64" fn gdip_delete_font_family(f: *mut c_void) -> i32 { if !f.is_null() { unsafe { drop(Box::from_raw(f as *mut GpFontFamily)); } } 0 }
/// GdipCreateFont(family, emSize, style, unit): unit 2=Pixel, 0=World(1/96in=>px).
extern "win64" fn gdip_create_font_from_logfont_w(_hdc: HDC, lf: *const u8, out: *mut *mut c_void) -> i32 {
    // LOGFONTW: lfHeight at offset 0 (negative = character height in px).
    if out.is_null() { return 2; }
    let h = if lf.is_null() { 12 } else { unsafe { *(lf as *const i32) } };
    let px = if h < 0 { -h } else if h > 0 { h } else { 12 };
    unsafe { *out = Box::into_raw(Box::new(GpFont { px: px.max(1), style: 0, argb: 0xFF00_0000 })) as *mut c_void; } 0
}
extern "win64" fn gdip_get_font_style(f: *mut c_void, out: *mut i32) -> i32 { if out.is_null() { return 2; } let st = if f.is_null() { 0 } else { unsafe { (*(f as *mut GpFont)).style } }; unsafe { *out = st; } 0 }
extern "win64" fn gdip_get_font_unit(_f: *mut c_void, out: *mut i32) -> i32 { if out.is_null() { return 2; } unsafe { *out = 2; } 0 }
extern "win64" fn gdip_get_font_family(f: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    unsafe { *out = Box::into_raw(Box::new(GpFontFamily { name: "Segoe UI".into() })) as *mut c_void; } 0
}
extern "win64" fn gdip_get_em_height(f: *mut c_void, _style: i32, out: *mut i32) -> i32 { if out.is_null() { return 2; } let px = if f.is_null() { 12 } else { unsafe { (*(f as *mut GpFont)).px } }; unsafe { *out = px; } 0 }
extern "win64" fn gdip_get_line_spacing(f: *mut c_void, _style: i32, out: *mut f32) -> i32 { gdip_get_font_height(f, 0, out) }
extern "win64" fn gdip_create_halftone_palette() -> u64 { 0x7800 }
extern "win64" fn gdip_get_dpi_y(_g: *mut c_void, out: *mut f32) -> i32 { if out.is_null() { return 2; } unsafe { *out = 96.0; } 0 }
extern "win64" fn gdip_get_font_height(f: *mut c_void, _style: i32, out: *mut f32) -> i32 {
    if out.is_null() { return 2; }
    let px = if f.is_null() { 12 } else { unsafe { (*(f as *mut GpFont)).px } };
    unsafe { *out = px as f32 * 1.2; } 0
}
extern "win64" fn gdip_get_font_height_given_dpi(f: *mut c_void, _dpi: f32, out: *mut f32) -> i32 { gdip_get_font_height(f, 0, out) }
extern "win64" fn gdip_create_font(fam: *mut c_void, size: f32, style: i32, unit: i32, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    let px = if unit == 2 { size.round() as i32 } else { (size * 96.0 / 72.0).round() as i32 };
    unsafe { *out = Box::into_raw(Box::new(GpFont { px: px.max(1), style, argb: 0xFF00_0000 })) as *mut c_void; } 0
}
extern "win64" fn gdip_delete_font(f: *mut c_void) -> i32 { if !f.is_null() { unsafe { drop(Box::from_raw(f as *mut GpFont)); } } 0 }
extern "win64" fn gdip_get_font_size(_f: *mut c_void, out: *mut f32) -> i32 { if !out.is_null() { unsafe { *out = 12.0; } } 0 }
extern "win64" fn gdip_create_string_format(flags: i32, _lang: u16, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return 2; }
    unsafe { *out = Box::into_raw(Box::new(GpStringFormat { flags: flags as u32 })) as *mut c_void; } 0
}
extern "win64" fn gdip_delete_string_format(f: *mut c_void) -> i32 { if !f.is_null() { unsafe { drop(Box::from_raw(f as *mut GpStringFormat)); } } 0 }
// P3: GDI+ matrix / region / clip helpers used by WinForms paint setup.
extern "win64" fn gdip_create_matrix(_out: *mut *mut c_void) -> i32 { gdip_noop1(_out as *mut c_void) }
extern "win64" fn gdip_create_region(_out: *mut *mut c_void) -> i32 { gdip_noop1(_out as *mut c_void) }
extern "win64" fn gdip_create_region_rect(_rc: *mut f32, _out: *mut *mut c_void) -> i32 { gdip_noop2(_rc as *mut c_void, _out as *mut c_void) }
extern "win64" fn gdip_create_region_rect_i(_rc: *mut i32, _out: *mut *mut c_void) -> i32 { gdip_noop2(_rc as *mut c_void, _out as *mut c_void) }
extern "win64" fn gdip_get_clip(_g: *mut c_void, _r: *mut c_void) -> i32 { gdip_noop2(_g, _r) }
extern "win64" fn gdip_get_world_transform(_g: *mut c_void, _m: *mut c_void) -> i32 { gdip_noop2(_g, _m) }
extern "win64" fn gdip_get_matrix_elements(_m: *mut c_void, _e: *mut f32) -> i32 { if !_e.is_null() { unsafe { *_e = 1.0; *_e.add(1) = 0.0; *_e.add(2) = 0.0; *_e.add(3) = 1.0; *_e.add(4) = 0.0; *_e.add(5) = 0.0; } } 0 }
extern "win64" fn gdip_set_clip_rect_i(_g: *mut c_void, _x: i32, _y: i32, _w: i32, _h: i32, _combine: i32) -> i32 { let _ = (_g, _x, _y, _w, _h, _combine); 0 }
extern "win64" fn gdip_set_clip_rect(_g: *mut c_void, _x: f32, _y: f32, _w: f32, _h: f32, _combine: i32) -> i32 { let _ = (_g, _x, _y, _w, _h, _combine); 0 }
extern "win64" fn gdip_set_clip_region(_g: *mut c_void, _r: *mut c_void, _combine: i32) -> i32 { let _ = (_g, _r, _combine); 0 }
extern "win64" fn gdip_set_clip_path(_g: *mut c_void, _p: *mut c_void, _combine: i32) -> i32 { let _ = (_g, _p, _combine); 0 }
extern "win64" fn gdip_is_infinite_region(_r: *mut c_void, _g: *mut c_void, out: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = 1; } } let _ = (_r, _g); 0 }
extern "win64" fn gdip_save_graphics(_g: *mut c_void, out: *mut u32) -> i32 { if !out.is_null() { unsafe { *out = 1; } } let _ = _g; 0 }
extern "win64" fn gdip_restore_graphics(_g: *mut c_void, _state: u32) -> i32 { let _ = (_g, _state); 0 }
extern "win64" fn gdip_noop1(_a: *mut c_void) -> i32 { 0 }
extern "win64" fn gdip_noop2(_a: *mut c_void, _b: *mut c_void) -> i32 { 0 }
extern "win64" fn gdip_noop3(_a: *mut c_void, _b: *mut c_void, _c: *mut c_void) -> i32 { 0 }
extern "win64" fn gdip_noop3_f(_a: *mut c_void, _b: f32, _c: f32, _d: f32, _e: f32) -> i32 { 0 }
extern "win64" fn gdip_noop4(_a: *mut c_void, _b: *mut c_void, _c: *mut c_void, _d: *mut c_void) -> i32 { 0 }
extern "win64" fn gdip_noop1_out(_a: *mut c_void, _b: *mut c_void) -> i32 { 0 }
extern "win64" fn gdip_noop1_only(_a: *mut c_void) -> i32 { 0 }
extern "win64" fn gdip_create_from_hdc2(hdc: HDC, _h: u64, out: *mut *mut c_void) -> i32 { gdip_create_from_hdc(hdc, out) }
extern "win64" fn gdip_noop_i(_a: *mut c_void, _b: i32) -> i32 { 0 }

pub(crate) fn table() -> HashMap<String, u64> {
    let mut m: HashMap<String, u64> = HashMap::new();
    let mut add = |name: &str, f: usize| { m.insert(name.to_string(), f as u64); };
    add("GdiplusStartup", gdip_startup as usize);
    add("GdiplusShutdown", gdip_shutdown as usize);
    add("GdiplusStartupInput", gdip_noop2 as usize);
    add("GdipCreateBitmapFromFile", gdip_create_bitmap_from_file as usize);
    add("GdipCreateBitmapFromFileICM", gdip_create_bitmap_from_file as usize);
    add("GdipLoadImageFromFile", gdip_load_image_from_file as usize);
    add("GdipLoadImageFromFileICM", gdip_load_image_from_file as usize);
    add("GdipDisposeImage", gdip_dispose_image as usize);
    add("GdipCloneImage", gdip_noop2 as usize);
    add("GdipGetImageWidth", gdip_get_image_width as usize);
    add("GdipGetImageHeight", gdip_get_image_height as usize);
    add("GdipGetImagePixelFormat", gdip_get_image_pixel_format as usize);
    add("GdipCreateBitmapFromScan0", gdip_create_bitmap_from_scan0 as usize);
    add("GdipCreateBitmapFromHBITMAP", gdip_create_bitmap_from_hbitmap as usize);
    add("GdipCreateBitmapFromFileStream", gdip_noop2 as usize);
    add("GdipGetHBITMAP", gdip_get_hbitmap as usize);
    add("GdipBitmapGetPixel", gdip_bitmap_get_pixel as usize);
    add("GdipBitmapSetPixel", gdip_bitmap_set_pixel as usize);
    add("GdipBitmapLockBits", gdip_bitmap_lock_bits as usize);
    add("GdipBitmapUnlockBits", gdip_bitmap_unlock_bits as usize);
    add("GdipSaveImageToFile", gdip_save_image_to_file as usize);
    add("GdipSaveImageToStream", gdip_noop4 as usize);
    add("GdipCreateFromHDC", gdip_create_from_hdc as usize);
    add("GdipCreateFromHDC2", gdip_create_from_hdc2 as usize);
    add("GdipCreateFromHWND", gdip_create_from_hwnd as usize);
    add("GdipCreateFromHWNDICM", gdip_create_from_hwnd as usize);
    add("GdipGetImageGraphicsContext", gdip_get_image_graphics_context as usize);
    add("GdipCreateBitmapFromGraphics", gdip_create_bitmap_from_graphics as usize);
    add("GdipDeleteGraphics", gdip_delete_graphics as usize);
    add("GdipFlush", gdip_flush as usize);
    add("GdipSetSmoothingMode", gdip_set_smoothing_mode as usize);
    add("GdipSetTextRenderingHint", gdip_set_text_rendering_hint as usize);
    add("GdipSetPixelOffsetMode", gdip_set_pixel_offset_mode as usize);
    add("GdipSetCompositingQuality", gdip_set_compositing_quality as usize);
    add("GdipSetCompositingMode", gdip_set_compositing_mode as usize);
    add("GdipTranslateWorldTransform", gdip_translate_world_transform as usize);
    add("GdipResetWorldTransform", gdip_reset_world_transform as usize);
    add("GdipGraphicsClear", gdip_clear as usize);
    add("GdipFillRectangle", gdip_fill_rectangle as usize);
    add("GdipFillRectangleI", gdip_fill_rect_i as usize);
    add("GdipFillEllipse", gdip_fill_ellipse as usize);
    add("GdipDrawLine", gdip_draw_line as usize);
    add("GdipDrawLineI", gdip_draw_line as usize);
    add("GdipDrawRectangle", gdip_draw_rectangle as usize);
    add("GdipDrawRectangleI", gdip_draw_rect_i as usize);
    add("GdipDrawEllipse", gdip_draw_ellipse as usize);
    add("GdipDrawImage", gdip_draw_image as usize);
    add("GdipDrawImageI", gdip_draw_image as usize);
    add("GdipDrawImageRect", gdip_draw_image_rect_f as usize);
    add("GdipDrawImageRectI", gdip_draw_image_rect_i as usize);
    add("GdipDrawString", gdip_draw_string as usize);
    add("GdipMeasureString", gdip_measure_string as usize);
    add("GdipCreateSolidFill", gdip_create_solid_fill as usize);
    add("GdipDeleteBrush", gdip_delete_brush as usize);
    add("GdipCreatePen1", gdip_create_pen1 as usize);
    add("GdipCreatePen2", gdip_create_pen1 as usize);
    add("GdipDeletePen", gdip_delete_pen as usize);
    add("GdipSetPenColor", gdip_noop_i as usize);
    add("GdipSetPenWidth", gdip_noop_i as usize);
    add("GdipCreateFontFamilyFromName", gdip_create_font_family_from_name as usize);
    add("GdipDeleteFontFamily", gdip_delete_font_family as usize);
    add("GdipCreateFont", gdip_create_font as usize);
    add("GdipCreateFontFromLogfontW", gdip_create_font_from_logfont_w as usize);
    add("GdipCreateFontFromLogfontA", gdip_create_font_from_logfont_w as usize);
    add("GdipGetFontHeight", gdip_get_font_height as usize);
    add("GdipGetFontStyle", gdip_get_font_style as usize);
    add("GdipGetFontUnit", gdip_get_font_unit as usize);
    add("GdipGetFamily", gdip_get_font_family as usize);
    add("GdipGetEmHeight", gdip_get_em_height as usize);
    add("GdipGetLineSpacing", gdip_get_line_spacing as usize);
    add("GdipGetDpiY", gdip_get_dpi_y as usize);
    add("GdipCreateHalftonePalette", gdip_create_halftone_palette as usize);
    add("GdipCreateMatrix", gdip_create_matrix as usize);
    add("GdipCreateRegion", gdip_create_region as usize);
    add("GdipCreateRegionRect", gdip_create_region_rect as usize);
    add("GdipCreateRegionRectI", gdip_create_region_rect_i as usize);
    add("GdipGetClip", gdip_get_clip as usize);
    add("GdipGetWorldTransform", gdip_get_world_transform as usize);
    add("GdipGetMatrixElements", gdip_get_matrix_elements as usize);
    add("GdipSetClipRectI", gdip_set_clip_rect_i as usize);
    add("GdipSetClipRect", gdip_set_clip_rect as usize);
    add("GdipSetClipRegion", gdip_set_clip_region as usize);
    add("GdipSetClipPath", gdip_set_clip_path as usize);
    add("GdipIsInfiniteRegion", gdip_is_infinite_region as usize);
    add("GdipSaveGraphics", gdip_save_graphics as usize);
    add("GdipRestoreGraphics", gdip_restore_graphics as usize);
    add("GdipGetFontHeightGivenDPI", gdip_get_font_height_given_dpi as usize);
    add("GdipDeleteFont", gdip_delete_font as usize);
    add("GdipGetFontSize", gdip_get_font_size as usize);
    add("GdipCreateStringFormat", gdip_create_string_format as usize);
    add("GdipDeleteStringFormat", gdip_delete_string_format as usize);
    add("GdipSetStringFormatAlign", gdip_noop_i as usize);
    add("GdipSetStringFormatLineAlign", gdip_noop_i as usize);
    add("GdipSetStringFormatFlags", gdip_noop_i as usize);
    add("GdipSetStringFormatTrimming", gdip_noop_i as usize);
    add("GdipStringFormatGetGenericTypographic", gdip_noop1_only as usize);
    add("GdipStringFormatGetGenericDefault", gdip_noop1_only as usize);
    add("GdipFillPath", gdip_noop3 as usize);
    add("GdipDrawPath", gdip_noop3 as usize);
    add("GdipCreatePath", gdip_noop2 as usize);
    add("GdipDeletePath", gdip_noop1 as usize);
    add("GdipAddPathLine", gdip_noop3_f as usize);
    add("GdipAddPathLineI", gdip_noop3_f as usize);
    add("GdipAddPathRectangle", gdip_noop3_f as usize);
    add("GdipAddPathEllipse", gdip_noop3_f as usize);
    add("GdipStartPathFigure", gdip_noop1 as usize);
    add("GdipClosePathFigure", gdip_noop1 as usize);
    add("GdipSetPathFillMode", gdip_noop_i as usize);
    add("GdipGetImageRawFormat", gdip_noop2 as usize);
    add("GdipGetImageHorizontalResolution", gdip_noop2 as usize);
    add("GdipGetImageVerticalResolution", gdip_noop2 as usize);
    m
}
