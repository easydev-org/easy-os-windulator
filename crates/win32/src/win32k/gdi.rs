//! GDI software rasterizer and gdi32 exports (split from win32k.rs).
use super::*;

// ---- drawing primitives ----------------------------------------------------

pub(crate) fn colref(c: u32) -> u32 { ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff) }
pub(crate) fn plot(dc: &mut Dc, x: i32, y: i32, color: u32) {
    if x < 0 || y < 0 || x >= dc.w || y >= dc.h { return; }
    dc.px[(y * dc.w + x) as usize] = color & 0x00ff_ffff;
}
pub(crate) fn fill_rect(dc: &mut Dc, x0: i32, y0: i32, x1: i32, y1: i32, color: u32) {
    let (xa, xb) = (x0.min(x1), x0.max(x1));
    let (ya, yb) = (y0.min(y1), y0.max(y1));
    for y in ya..yb {
        if y < 0 || y >= dc.h { continue; }
        for x in xa..xb {
            if x < 0 || x >= dc.w { continue; }
            dc.px[(y * dc.w + x) as usize] = color & 0x00ff_ffff;
        }
    }
}
pub(crate) fn rect_outline(dc: &mut Dc, x0: i32, y0: i32, x1: i32, y1: i32, color: u32, w: i32) {
    let w = w.max(1);
    for t in 0..w {
        fill_rect(dc, x0 + t, y0 + t, x1 - t, y0 + t + 1, color);
        fill_rect(dc, x0 + t, y1 - t - 1, x1 - t, y1 - t, color);
        fill_rect(dc, x0 + t, y0 + t, x0 + t + 1, y1 - t, color);
        fill_rect(dc, x1 - t - 1, y0 + t, x1 - t, y1 - t, color);
    }
}
pub(crate) fn line(dc: &mut Dc, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: u32) {
    let dx = (x1 - x0).abs(); let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 }; let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        plot(dc, x0, y0, color);
        if x0 == x1 && y0 == y1 { break; }
        let e2 = 2 * err;
        if e2 >= dy { err += dy; x0 += sx; }
        if e2 <= dx { err += dx; y0 += sy; }
    }
}

/// Built-in 8x8 bitmap font for ASCII 0x20..0x7e (GLCD-style subset rendered
/// as codepoint-indexed glyph rows).
pub(crate) fn glyph(c: char) -> [u8; 8] {
    match c {
        ' ' => [0,0,0,0,0,0,0,0],
        '!' => [0x18,0x3c,0x3c,0x18,0x18,0x00,0x18,0x00],
        '0'..='9' => {
            let pats: [[u8; 8]; 10] = [
                [0x3c,0x66,0x6e,0x76,0x66,0x66,0x3c,0], [0x18,0x38,0x18,0x18,0x18,0x18,0x7e,0],
                [0x3c,0x66,0x06,0x1c,0x30,0x60,0x7e,0], [0x3c,0x66,0x06,0x1c,0x06,0x66,0x3c,0],
                [0x0c,0x1c,0x3c,0x6c,0x7e,0x0c,0x0c,0], [0x7e,0x60,0x7c,0x06,0x06,0x66,0x3c,0],
                [0x3c,0x66,0x60,0x7c,0x66,0x66,0x3c,0], [0x7e,0x66,0x0c,0x18,0x18,0x18,0x18,0],
                [0x3c,0x66,0x66,0x3c,0x66,0x66,0x3c,0], [0x3c,0x66,0x66,0x3e,0x06,0x66,0x3c,0],
            ];
            pats[(c as u8 - b'0') as usize]
        }
        'A'..='Z' | 'a'..='z' => {
            let up = c.to_ascii_uppercase();
            let pats: [[u8; 8]; 26] = [
                [0x18,0x3c,0x66,0x66,0x7e,0x66,0x66,0], [0x7c,0x66,0x66,0x7c,0x66,0x66,0x7c,0],
                [0x3c,0x66,0x60,0x60,0x60,0x66,0x3c,0], [0x78,0x6c,0x66,0x66,0x66,0x6c,0x78,0],
                [0x7e,0x60,0x60,0x78,0x60,0x60,0x7e,0], [0x7e,0x60,0x60,0x78,0x60,0x60,0x60,0],
                [0x3c,0x66,0x60,0x6e,0x66,0x66,0x3e,0], [0x66,0x66,0x66,0x7e,0x66,0x66,0x66,0],
                [0x3c,0x18,0x18,0x18,0x18,0x18,0x3c,0], [0x1e,0x0c,0x0c,0x0c,0x0c,0x6c,0x38,0],
                [0x66,0x6c,0x78,0x70,0x78,0x6c,0x66,0], [0x60,0x60,0x60,0x60,0x60,0x60,0x7e,0],
                [0x63,0x77,0x7f,0x6b,0x63,0x63,0x63,0], [0x66,0x76,0x7e,0x7e,0x6e,0x66,0x66,0],
                [0x3c,0x66,0x66,0x66,0x66,0x66,0x3c,0], [0x7c,0x66,0x66,0x7c,0x60,0x60,0x60,0],
                [0x3c,0x66,0x66,0x66,0x6a,0x6c,0x36,0], [0x7c,0x66,0x66,0x7c,0x6c,0x66,0x66,0],
                [0x3c,0x66,0x60,0x3c,0x06,0x66,0x3c,0], [0x7e,0x18,0x18,0x18,0x18,0x18,0x18,0],
                [0x66,0x66,0x66,0x66,0x66,0x66,0x3c,0], [0x66,0x66,0x66,0x66,0x66,0x3c,0x18,0],
                [0x63,0x63,0x63,0x6b,0x7f,0x77,0x63,0], [0x66,0x66,0x3c,0x18,0x3c,0x66,0x66,0],
                [0x66,0x66,0x66,0x3c,0x18,0x18,0x18,0], [0x7e,0x06,0x0c,0x18,0x30,0x60,0x7e,0],
            ];
            pats[(up as u8 - b'A') as usize]
        }
        '.' => [0,0,0,0,0,0,0x18,0x18],
        ',' => [0,0,0,0,0,0x18,0x18,0x30],
        ':' => [0,0x18,0x18,0,0x18,0x18,0,0],
        '-' => [0,0,0,0x7e,0,0,0,0],
        '_' => [0,0,0,0,0,0,0,0x7e],
        '/' => [0x06,0x0c,0x18,0x30,0x60,0xc0,0,0],
        '\\' => [0x60,0x30,0x18,0x0c,0x06,0x03,0,0],
        '(' => [0x0c,0x18,0x30,0x30,0x30,0x18,0x0c,0],
        ')' => [0x30,0x18,0x0c,0x0c,0x0c,0x18,0x30,0],
        '[' => [0x3c,0x30,0x30,0x30,0x30,0x30,0x3c,0],
        ']' => [0x3c,0x0c,0x0c,0x0c,0x0c,0x0c,0x3c,0],
        '=' => [0,0,0x7e,0,0x7e,0,0,0],
        '+' => [0,0x18,0x18,0x7e,0x18,0x18,0,0],
        '*' => [0,0x66,0x3c,0xff,0x3c,0x66,0,0],
        '?' => [0x3c,0x66,0x06,0x0c,0x18,0,0x18,0],
        '#' => [0x66,0xff,0x66,0x66,0xff,0x66,0,0],
        '%' => [0x63,0x66,0x0c,0x18,0x30,0x66,0x63,0],
        _ => [0x7e,0x42,0x42,0x42,0x42,0x42,0x7e,0],
    }
}
/// Text drawing: use the TrueType rasterizer when a system font is available
/// (DejaVu/Liberation via `crate::font`), otherwise the built-in 8x8 font.
pub(crate) fn draw_text(dc: &mut Dc, x: i32, y: i32, text: &str, color: u32, bg: Option<u32>, scale: i32) {
    if crate::font::font().is_some() && scale <= 1 {
        if let Some(bgc) = bg {
            let (tw, _th) = crate::font::measure(text, 16);
            fill_rect(dc, x, y, x + tw.max(1), y + 19, bgc);
        }
        let mut line_y = y;
        for line in text.split('\n') {
            // Collect glyph coverage first to avoid borrowing `dc` twice, then
            // alpha-blend the text colour over the existing pixel (real AA).
            let mut ops: Vec<(i32, i32, u32)> = Vec::new();
            let _ = crate::font::draw_cov(line, x, line_y, 16, None,
                |px, py, a| ops.push((px, py, a)), &mut |_a, _b, _c, _d, _e| {});
            for (px, py, a) in ops {
                if px >= 0 && py >= 0 && px < dc.w && py < dc.h {
                    let idx = (py * dc.w + px) as usize;
                    dc.px[idx] = crate::font::blend_over(dc.px[idx], color & 0x00ff_ffff, a);
                }
            }
            line_y += 19;
        }
        return;
    }
    let s = scale.max(1);
    let mut cx = x;
    for ch in text.chars() {
        if ch == '\n' { continue; }
        let g = glyph(ch);
        if let Some(bg) = bg { fill_rect(dc, cx, y, cx + 8 * s, y + 8 * s, bg); }
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8 {
                if bits & (0x80 >> col) != 0 {
                    fill_rect(dc, cx + col * s, y + row as i32 * s, cx + (col + 1) * s, y + (row as i32 + 1) * s, color);
                }
            }
        }
        cx += 8 * s;
    }
}


// ---- GDI32 ----------------------------------------------------------------

pub(crate) extern "win64" fn gdi_create_compatible_dc(_dc: HDC) -> HDC {
    let mut g = k().lock().unwrap();
    let (w, h) = g.dcs.get(&0).map(|_| (SCREEN_W, SCREEN_H)).unwrap_or((SCREEN_W, SCREEN_H));
    let d = g.new_dc(w, h, 0);
    d as HDC
}
pub(crate) extern "win64" fn gdi_create_compatible_bitmap(dc: HDC, w: i32, h: i32) -> u64 {
    let _ = dc;
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{}x{}", w, h) });
    let (w, h) = (w.max(1), h.max(1));
    g.bitmaps.insert(hb, Bitmap { w, h, px: vec![0xffffff; (w * h) as usize], dib: None, top_down: true });
    hb
}
pub(crate) extern "win64" fn gdi_create_solid_brush(color: u32) -> u64 {
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 1, color: colref(color), width: 0, face: String::new() })
}
pub(crate) extern "win64" fn gdi_create_pen(_style: i32, width: i32, color: u32) -> u64 {
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 2, color: colref(color), width: width.max(1), face: String::new() })
}
pub(crate) extern "win64" fn gdi_create_font_indirect_w(lf: *const u8) -> u64 {
    if lf.is_null() { return 0; }
    let mut face = String::new();
    unsafe {
        let fp = lf.add(28) as *const u16;
        let mut n = 0usize;
        while n < 32 && *fp.add(n) != 0 { n += 1; }
        face = String::from_utf16_lossy(core::slice::from_raw_parts(fp, n));
    }
    let mut g = k().lock().unwrap();
    // GdiObj.color stores the font pixel height (lfHeight; negative = em size).
    let hpx = unsafe { *(lf as *const i32) }.unsigned_abs().max(8);
    g.new_obj(GdiObj { kind: 3, color: hpx, width: 0, face })
}
pub(crate) extern "win64" fn gdi_create_font_w(h: i32, _w: i32, _e: i32, _o: i32, _weight: i32, _i: u32, _u: u32, _s: u32, _cs: u32, _op: u32, _cp: u32, _q: u32, _p: u32, face: *const u16) -> u64 {
    let f = win64_wstr(face);
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 3, color: h.unsigned_abs().max(8), width: 0, face: f })
}
pub(crate) fn flush_dc_bitmap(g: &mut K, dcid: u64) {
    let (prev, snap) = match g.dcs.get(&dcid) {
        Some(d) => (d.sel_bitmap, (d.w, d.h, d.px.clone())),
        None => return,
    };
    if prev == 0 { return; }
    let (dw, dh, dpx) = snap;
    if let Some(bm) = g.bitmaps.get_mut(&prev) {
        let w = dw.min(bm.w); let h = dh.min(bm.h);
        for y in 0..h { for x in 0..w {
            let c = dpx[(y * dw + x) as usize];
            bm.px[(y * bm.w + x) as usize] = c;
            if let Some(raw) = bm.dib {
                let ry = if bm.top_down { y } else { bm.h - 1 - y };
                let o = ((ry * bm.w + x) * 4) as usize;
                unsafe {
                    let p = raw as *mut u8;
                    *p.add(o) = (c & 0xff) as u8;
                    *p.add(o + 1) = ((c >> 8) & 0xff) as u8;
                    *p.add(o + 2) = ((c >> 16) & 0xff) as u8;
                    *p.add(o + 3) = 0xff;
                }
            }
        } }
    }
}
pub(crate) extern "win64" fn gdi_select_object(dc: HDC, obj: u64) -> u64 {
    let mut g = k().lock().unwrap();
    let dcid = dc as u64;
    if !g.dcs.contains_key(&dcid) { return 0; }
    let kind = g.gdi.get(&obj).map(|o| o.kind).unwrap_or(0);
    match kind {
        1 => { let d = g.dcs.get_mut(&dcid).unwrap(); let o = d.sel_brush; d.sel_brush = obj; o }
        2 => { let d = g.dcs.get_mut(&dcid).unwrap(); let o = d.sel_pen; d.sel_pen = obj; o }
        3 => { let d = g.dcs.get_mut(&dcid).unwrap(); let o = d.sel_font; d.sel_font = obj; o }
        4 => {
            let prev = g.dcs.get(&dcid).unwrap().sel_bitmap;
            flush_dc_bitmap(&mut g, dcid);
            // For DIB sections, refresh from the caller-writable pixel buffer.
            if let Some(bm) = g.bitmaps.get(&obj) {
                if let Some(raw) = bm.dib {
                    let (w, h, td) = (bm.w, bm.h, bm.top_down);
                    let p = raw as *const u8;
                    let mut px = vec![0u32; (w * h) as usize];
                    for i in 0..(w * h) as usize {
                        unsafe {
                            let b = *p.add(i * 4) as u32; let gg = *p.add(i * 4 + 1) as u32; let r = *p.add(i * 4 + 2) as u32;
                            let x = i as i32 % w;
                            let y = i as i32 / w;
                            let dy = if td { y } else { h - 1 - y };
                            px[(dy * w + x) as usize] = (r << 16) | (gg << 8) | b;
                        }
                    }
                    g.bitmaps.get_mut(&obj).unwrap().px = px;
                }
            }
            let new_px = match g.bitmaps.get(&obj) {
                Some(b) => (b.w, b.h, b.px.clone()),
                None => { let d = g.dcs.get(&dcid).unwrap(); (d.w, d.h, vec![0xffffff; (d.w * d.h) as usize]) }
            };
            let d = g.dcs.get_mut(&dcid).unwrap();
            for y in 0..new_px.1.min(d.h) { for x in 0..new_px.0.min(d.w) {
                d.px[(y * d.w + x) as usize] = new_px.2[(y * new_px.0 + x) as usize];
            } }
            d.sel_bitmap = if kind == 4 { obj } else { 0 };
            prev
        }
        _ => {
            // Selecting a non-bitmap object (or NULL) deselects the bitmap.
            let prev = g.dcs.get(&dcid).unwrap().sel_bitmap;
            flush_dc_bitmap(&mut g, dcid);
            g.dcs.get_mut(&dcid).unwrap().sel_bitmap = 0;
            prev
        }
    }
}
pub(crate) extern "win64" fn gdi_delete_object(obj: u64) -> i32 { k().lock().unwrap().gdi.remove(&obj); 1 }
pub(crate) extern "win64" fn gdi_delete_dc(dc: HDC) -> i32 { k().lock().unwrap().dcs.remove(&(dc as u64)); 1 }
pub(crate) extern "win64" fn gdi_rectangle(dc: HDC, l: i32, t: i32, r: i32, b: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let (brush, pen) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.sel_brush, d.sel_pen), None => return 0 };
    let (bcol, pcol, pw) = (g.gdi.get(&brush).map(|o| o.color).unwrap_or(0xffffff), g.gdi.get(&pen).map(|o| o.color).unwrap_or(0), g.gdi.get(&pen).map(|o| o.width).unwrap_or(1));
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        fill_rect(d, l + 1, t + 1, r, b, bcol);
        rect_outline(d, l, t, r, b, pcol, pw);
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
pub(crate) extern "win64" fn gdi_fill_rect(dc: HDC, rc: *const i32, brush: u64) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] FillRect dc={:p} rc={:?} brush={:#x}", dc, if rc.is_null() { None } else { Some(unsafe { [*rc, *rc.add(1), *rc.add(2), *rc.add(3)] }) }, brush); }
    if rc.is_null() { return 0; }
    let (l, t, r, b) = unsafe { (*rc, *rc.add(1), *rc.add(2), *rc.add(3)) };
    let mut g = k().lock().unwrap();
    let col = g.gdi.get(&brush).map(|o| o.color).unwrap_or(0xffffff);
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { fill_rect(d, l, t, r, b, col); }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
pub(crate) extern "win64" fn gdi_text_out_w(dc: HDC, x: i32, y: i32, text: *const u16, len: i32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] TextOutW dc={:p} x={} y={} len={}", dc, x, y, len); }
    let s = if len >= 0 && !text.is_null() {
        String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, len as usize) })
    } else { win64_wstr(text) };
    let mut g = k().lock().unwrap();
    let (tc, bk, bkm) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.text_color, d.bk_color, d.bk_mode), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        draw_text(d, x, y, &s, tc, if bkm == 2 { Some(bk) } else { None }, 1);
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
/// SaveDC / RestoreDC: we only track a single saved slot count; Scintilla uses
/// them around text measurement.  Returning the saved id (1).
pub(crate) extern "win64" fn gdi_save_dc(dc: HDC) -> i32 {
    let mut g = k().lock().unwrap();
    let Some(d) = g.dcs.get_mut(&(dc as u64)) else { return 0; };
    d.saved.push(super::SavedDc {
        sel_brush: d.sel_brush, sel_pen: d.sel_pen, sel_font: d.sel_font,
        text_color: d.text_color, bk_color: d.bk_color, bk_mode: d.bk_mode,
        cursor_x: d.cursor_x, cursor_y: d.cursor_y, sel_bitmap: d.sel_bitmap, text_align: d.text_align,
    });
    d.saved.len() as i32
}
pub(crate) extern "win64" fn gdi_restore_dc(dc: HDC, saved: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let Some(d) = g.dcs.get_mut(&(dc as u64)) else { return 0; };
    let idx = if saved < 0 { let n = d.saved.len() as i32 + saved; if n < 0 { return 0; } n as usize } else { (saved as usize).saturating_sub(1) };
    if idx >= d.saved.len() { return 0; }
    let sv = d.saved[idx];
    d.sel_brush = sv.sel_brush; d.sel_pen = sv.sel_pen; d.sel_font = sv.sel_font;
    d.text_color = sv.text_color; d.bk_color = sv.bk_color; d.bk_mode = sv.bk_mode;
    d.cursor_x = sv.cursor_x; d.cursor_y = sv.cursor_y; d.sel_bitmap = sv.sel_bitmap; d.text_align = sv.text_align;
    d.saved.truncate(idx);
    1
}
pub(crate) extern "win64" fn gdi_set_text_color(dc: HDC, color: u32) -> u32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.text_color; d.text_color = colref(color); colref(o) } else { 0 }
}
pub(crate) extern "win64" fn gdi_get_text_color(dc: HDC) -> u32 {
    let g = k().lock().unwrap();
    g.dcs.get(&(dc as u64)).map(|d| colref(d.text_color)).unwrap_or(0)
}
pub(crate) extern "win64" fn gdi_get_bk_color(dc: HDC) -> u32 {
    let g = k().lock().unwrap();
    g.dcs.get(&(dc as u64)).map(|d| colref(d.bk_color)).unwrap_or(0)
}
pub(crate) extern "win64" fn gdi_set_bk_color(dc: HDC, color: u32) -> u32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.bk_color; d.bk_color = colref(color); colref(o) } else { 0 }
}
pub(crate) extern "win64" fn gdi_set_bk_mode(dc: HDC, mode: i32) -> i32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.bk_mode; d.bk_mode = mode; o } else { 0 }
}
pub(crate) extern "win64" fn gdi_bit_blt(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, rop: u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] BitBlt dst={:p} ({},{},{},{}) src={:p} ({},{}) rop={:#x}", dst, x, y, w, h, src, sx, sy, rop); }
    let mut g = k().lock().unwrap();
    if rop == 0x00ff_0062 { // WHITENESS
        if let Some(d) = g.dcs.get_mut(&(dst as u64)) { fill_rect(d, x, y, x + w, y + h, 0xffffff); }
        flush_dc_bitmap(&mut g, dst as u64);
        return 1;
    }
    if rop == 0x0000_0042 { // BLACKNESS
        if let Some(d) = g.dcs.get_mut(&(dst as u64)) { fill_rect(d, x, y, x + w, y + h, 0x000000); }
        flush_dc_bitmap(&mut g, dst as u64);
        return 1;
    }
    let src_px = match g.dcs.get(&(src as u64)) { Some(d) => (d.w, d.h, d.px.clone()), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dst as u64)) {
        for yy in 0..h {
            for xx in 0..w {
                let (sxx, syy) = (sx + xx, sy + yy);
                if sxx < 0 || syy < 0 || sxx >= src_px.0 || syy >= src_px.1 { continue; }
                let c = src_px.2[(syy * src_px.0 + sxx) as usize];
                if rop == 0x0066_0046 { // SRCINVERT (XOR)
                    let dx = x + xx; let dy = y + yy;
                    if dx >= 0 && dy >= 0 && dx < d.w && dy < d.h {
                        let old = d.px[(dy * d.w + dx) as usize];
                        d.px[(dy * d.w + dx) as usize] = (old ^ c) & 0x00ff_ffff;
                    }
                } else {
                    plot(d, x + xx, y + yy, c);
                }
            }
        }
    }
    flush_dc_bitmap(&mut g, dst as u64);
    1
}
pub(crate) extern "win64" fn gdi_stretch_blt(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, sw: i32, sh: i32, _rop: u32) -> i32 {
    let mut g = k().lock().unwrap();
    let sp = match g.dcs.get(&(src as u64)) { Some(d) => (d.w, d.h, d.px.clone()), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dst as u64)) {
        for yy in 0..h {
            for xx in 0..w {
                let sx2 = sx + xx * sw / w.max(1);
                let sy2 = sy + yy * sh / h.max(1);
                if sx2 < 0 || sy2 < 0 || sx2 >= sp.0 || sy2 >= sp.1 { continue; }
                plot(d, x + xx, y + yy, sp.2[(sy2 * sp.0 + sx2) as usize]);
            }
        }
    }
    flush_dc_bitmap(&mut g, dst as u64);
    1
}
pub(crate) extern "win64" fn gdi_get_text_extent_point_32_w(_dc: HDC, text: *const u16, len: i32, size: *mut i32) -> i32 {
    if size.is_null() { return 0; }
    let s = if len >= 0 && !text.is_null() {
        String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, len as usize) })
    } else { win64_wstr(text) };
    if crate::font::font().is_some() {
        let (w, h) = crate::font::measure(&s, 16);
        unsafe { *size = w; *size.add(1) = h; }
    } else {
        unsafe { *size = s.chars().count() as i32 * 8; *size.add(1) = 12; }
    }
    1
}
/// ExtTextOutW(dc, x, y, options, lprc, text, count, lpDx): draw text with an
/// optional opaque clip rect; lpDx (inter-character spacing) is ignored.
pub(crate) extern "win64" fn gdi_ext_text_out_w(dc: HDC, x: i32, y: i32, options: u32, lprc: *const i32, text: *const u16, count: u32, _dx: *const i32) -> i32 {
    // Scintilla's SurfaceGDI fills rectangles with ExtTextOut(hdc, ..., ETO_OPAQUE,
    // &rc, "", 0, nullptr): an ETO_OPAQUE call with count == 0 is a fill.
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gui] ExtTextOutW dc={:p} x={} y={} opt={:#x} count={}", dc, x, y, options, count); }
    let mut g = k().lock().unwrap();
    let (tc, bk, bkm) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.text_color, d.bk_color, d.bk_mode), None => return 0 };
    if !lprc.is_null() && options & 0x0002 != 0 { // ETO_OPAQUE
        let (l, t, r, b) = unsafe { (*lprc, *lprc.add(1), *lprc.add(2), *lprc.add(3)) };
        // ETO_OPAQUE fills the rect with the current background colour, but
        // only when a background mode is OPAQUE (bkm == 2); in TRANSPARENT
        // mode Windows still fills the rect for ETO_OPAQUE?  Actually MSDN:
        // ETO_OPAQUE = "Fills the rectangle with the current background color
        // before writing the text" regardless of BkMode.  Scintilla relies on
        // this for its surface fills.
        let fillc = if bkm == 2 || count == 0 { bk } else { bk };
        if let Some(d) = g.dcs.get_mut(&(dc as u64)) { fill_rect(d, l, t, r, b, fillc); }
        flush_dc_bitmap(&mut g, dc as u64);
    }
    if count == 0 || text.is_null() { return 1; }
    let s = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, count as usize) });
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        let (dx, dy) = text_align_offset(d, x, y, &s);
        draw_text(d, dx, dy, &s, tc, if bkm == 2 { Some(bk) } else { None }, 1);
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
fn text_align_offset(d: &Dc, x: i32, y: i32, s: &str) -> (i32, i32) {
    // TA_NOUPDATECP(0) | TA_LEFT(0) | TA_TOP(0) | TA_UPDATECP(1) |
    // TA_RIGHT(2) | TA_CENTER(6) | TA_BOTTOM(8) | TA_BASELINE(24).
    let (w, h) = crate::font::measure(s, 16);
    let mut ox = x; let mut oy = y;
    let horiz = d.text_align & 0x6;
    if horiz == 2 { ox -= w; } else if horiz == 6 { ox -= w / 2; }
    let vert = d.text_align & 0x18;
    if vert == 0x18 { oy -= (h * 3) / 4; }        // TA_BASELINE: baseline at y
    else if vert == 8 { oy -= h; }                // TA_BOTTOM
    (ox, oy)
}
pub(crate) extern "win64" fn gdi_set_text_align(dc: HDC, mode: u32) -> u32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { let o = d.text_align; d.text_align = mode & 0x1F; o } else { 0 }
}
/// GetObjectW(h, cb, out): LOGFONTW (92 bytes) for fonts, BITMAP (32 bytes)
/// for bitmaps, DIBSECTION (104) for DIB sections, else 0.
pub(crate) extern "win64" fn gdi_get_object_w(obj: u64, cb: i32, out: *mut u8) -> i32 {
    if out.is_null() || cb <= 0 { return 0; }
    let g = k().lock().unwrap();
    if let Some(o) = g.gdi.get(&obj) {
        match o.kind {
            3 => { // font -> LOGFONTW
                let n = (cb as usize).min(92);
                unsafe { core::ptr::write_bytes(out, 0, n); }
                if n >= 92 {
                    unsafe {
                        *(out as *mut i32) = -16;                       // lfHeight
                        *(out.add(16) as *mut i32) = 400;               // lfWeight
                        *out.add(23) = 1;                               // DEFAULT_CHARSET
                        let face: Vec<u16> = o.face.encode_utf16().take(31).collect();
                        core::ptr::copy_nonoverlapping(face.as_ptr(), out.add(28) as *mut u16, face.len());
                    }
                }
                return n as i32;
            }
            1 | 2 => return 0,
            _ => {}
        }
    }
    if let Some(bm) = g.bitmaps.get(&obj) {
        let n = (cb as usize).min(32);
        unsafe { core::ptr::write_bytes(out, 0, n); }
        if n >= 32 {
            unsafe {
                *(out as *mut i32) = bm.w; *(out.add(4) as *mut i32) = bm.h;
                *(out.add(8) as *mut i32) = bm.w; *(out.add(12) as *mut u16) = 1;
                *(out.add(14) as *mut u16) = 32;
            }
        }
        return n as i32;
    }
    0
}
/// GetTextMetricsW(dc, tm): fill TEXTMETRICW (60 bytes).
pub(crate) extern "win64" fn gdi_get_text_metrics_w(dc: HDC, tm: *mut u8) -> i32 {
    if tm.is_null() { return 0; }
    unsafe { core::ptr::write_bytes(tm, 0, 60); }
    let (face, _) = { let g = k().lock().unwrap(); let f = g.dcs.get(&(dc as u64)).map(|d| d.sel_font).unwrap_or(0); (g.gdi.get(&f).map(|o| o.face.clone()).unwrap_or_default(), 0) };
    let _ = face;
    unsafe {
        *(tm as *mut i32) = 16;          // tmHeight
        *(tm.add(4) as *mut i32) = 12;   // tmAscent
        *(tm.add(8) as *mut i32) = 4;    // tmDescent
        *(tm.add(12) as *mut i32) = 0;   // tmInternalLeading
        *(tm.add(16) as *mut i32) = 12;  // tmExternalLeading
        *(tm.add(20) as *mut i32) = 8;   // tmAveCharWidth
        *(tm.add(24) as *mut i32) = 16;  // tmMaxCharWidth
        *(tm.add(28) as *mut i32) = 400; // tmWeight
        *tm.add(40) = 1;                 // tmItalic
        *tm.add(44) = 1;                 // tmCharSet = DEFAULT_CHARSET
        *(tm.add(48) as *mut i32) = 96;  // tmOverhang
        *(tm.add(52) as *mut i32) = 96;  // tmDigitizedAspectX
        *(tm.add(56) as *mut i32) = 96;  // tmDigitizedAspectY
    }
    1
}
/// GetTextExtentExPointW(dc, text, count, max, out_fit, out_dx, out_size).
pub(crate) extern "win64" fn gdi_get_text_extent_ex_point_w(dc: HDC, text: *const u16, count: i32, max_extent: i32, out_fit: *mut i32, out_dx: *mut i32, out_size: *mut i32) -> i32 {
    let _ = dc;
    if text.is_null() || count < 0 { return 0; }
    let s = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(text, count as usize) });
    let (w, h) = crate::font::measure(&s, 16);
    let mut fit = count;
    if max_extent > 0 && w > max_extent {
        // approximate: proportional to character count
        let n = s.chars().count().max(1) as i32;
        fit = ((max_extent as i64 * n as i64) / w.max(1) as i64).clamp(0, count as i64) as i32;
    }
    if !out_fit.is_null() { unsafe { *out_fit = fit; } }
    if !out_dx.is_null() {
        let cw = w / count.max(1);
        for i in 0..count { unsafe { *out_dx.add(i as usize) = cw * (i + 1); } }
    }
    if !out_size.is_null() { unsafe { *out_size = w; *out_size.add(1) = h; } }
    1
}
/// CreateRectRgn(l, t, r, b): a trivial region object (opaque handle).
pub(crate) extern "win64" fn gdi_create_rect_rgn(l: i32, t: i32, r: i32, b: i32) -> u64 {
    let mut g = k().lock().unwrap();
    let h = g.next_obj; g.next_obj += 1;
    g.gdi.insert(h, GdiObj { kind: 4, color: 0, width: (r - l).max(0), face: format!("{l},{t},{r},{b}") });
    let _ = b;
    h
}
pub(crate) extern "win64" fn gdi_draw_text_w(dc: HDC, text: *const u16, len: i32, rc: *mut i32, _flags: u32) -> i32 {
    if rc.is_null() { return 0; }
    let (l, t) = unsafe { (*rc, *rc.add(1)) };
    gdi_text_out_w(dc, l + 2, t + 2, text, len)
}
pub(crate) extern "win64" fn gdi_create_dib_section(_dc: HDC, bmih: *const c_void, _usage: u32, bits: *mut *mut c_void, _h: u64, _off: *mut u32) -> u64 {
    if bmih.is_null() { return 0; }
    let p = bmih as *const u8;
    let w = unsafe { *(p.add(4) as *const i32) };
    let h = unsafe { *(p.add(8) as *const i32) }.abs();
    let bpp = unsafe { *(p.add(14) as *const u16) } as i32;
    let (w, h) = (w.max(1), h.max(1));
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{}x{}", w, h) });
    let bi_height = unsafe { *(p.add(8) as *const i32) };
    let top_down = bi_height < 0;
    let bytes = if bpp == 32 { (w * h * 4) as usize } else if bpp == 24 { ((w * 3 + 3) & !3) as usize * h as usize } else { ((w * bpp + 31) / 32 * 4) as usize * h as usize };
    let buf = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(bytes.max(4), 4).unwrap()) };
    let mut px = vec![0u32; (w * h) as usize];
    if bpp == 32 {
        let src = unsafe { core::slice::from_raw_parts(buf as *const u32, (w * h) as usize) };
        for i in 0..(w * h) as usize {
            let c = src[i];
            let rgb = ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff);
            let y = if top_down { i as i32 / w } else { h - 1 - i as i32 / w };
            px[(y * w + i as i32 % w) as usize] = rgb;
        }
    }
    g.bitmaps.insert(hb, Bitmap { w, h, px, dib: Some(buf as usize), top_down });
    if !bits.is_null() { unsafe { *bits = buf as *mut c_void; } }
    hb
}
/// GdiFlush(): everything is rendered synchronously in software; return TRUE.
pub(crate) extern "win64" fn gdi_flush() -> i32 { 1 }
/// GetPixel(hdc, x, y): colour of a pixel on the DC's software surface
/// (CLR_INVALID = 0xFFFFFFFF when out of bounds).
pub(crate) extern "win64" fn gdi_get_pixel(hdc: HDC, x: i32, y: i32) -> u32 {
    let g = k().lock().unwrap();
    let dcid = hdc as u64;
    let Some(dc) = g.dcs.get(&dcid) else { return 0xFFFF_FFFF; };
    if x < 0 || y < 0 || x >= dc.w || y >= dc.h { return 0xFFFF_FFFF; }
    dc.px[(y * dc.w + x) as usize] & 0x00ff_ffff
}
/// GetDIBits(hdc, hbm, start, lines, bits, bmi, usage): copy bitmap pixels out.
pub(crate) extern "win64" fn gdi_get_dib_bits(_dc: HDC, hbm: u64, start: u32, lines: u32, bits: *mut c_void, bmi: *mut u8, _usage: u32) -> i32 {
    let g = k().lock().unwrap();
    let Some(bm) = g.bitmaps.get(&hbm) else { return 0; };
    let (w, h) = (bm.w, bm.h);
    // If this is a DIB section, copy from the caller-visible pixel buffer.
    if let Some(raw) = bm.dib {
        let (bw, bh) = (bm.w, bm.h);
        if bmi.is_null() || bits.is_null() { return bh; }
        let bi_height = unsafe { *(bmi.add(8) as *const i32) };
        let bi_bpp = unsafe { *(bmi.add(14) as *const u16) } as i32;
        let n = if lines == 0 { bh } else { lines.min(bh as u32) as i32 };
        let top_down = bi_height < 0;
        let out = bits as *mut u8;
        for row in 0..n {
            let y = if top_down { start as i32 + row } else { bh - 1 - (start as i32 + row) };
            if y < 0 || y >= bh { continue; }
            let ry = if bm.top_down { y } else { bh - 1 - y };
            for x in 0..bw {
                let c = unsafe { *(raw as *const u32).add((ry * bw + x) as usize) };
                let (r, gr, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
                if bi_bpp == 32 {
                    let o = ((row * bw + x) * 4) as usize;
                    unsafe { *out.add(o) = b as u8; *out.add(o + 1) = gr as u8; *out.add(o + 2) = r as u8; *out.add(o + 3) = 0xff; }
                } else if bi_bpp == 24 {
                    let stride = ((bw * 3 + 3) & !3) as usize;
                    let o = row as usize * stride + x as usize * 3;
                    unsafe { *out.add(o) = b as u8; *out.add(o + 1) = gr as u8; *out.add(o + 2) = r as u8; }
                }
            }
        }
        return n;
    }
    if bmi.is_null() || bits.is_null() { return h; }
    let bi_height = unsafe { *(bmi.add(8) as *const i32) };
    let bi_bpp = unsafe { *(bmi.add(14) as *const u16) } as i32;
    let n = if lines == 0 { h } else { lines.min(h as u32) as i32 };
    let top_down = bi_height < 0;
    let bits = bits as *mut u8;
    for row in 0..n {
        let y = if top_down { start as i32 + row } else { h - 1 - (start as i32 + row) };
        if y < 0 || y >= h { continue; }
        for x in 0..w {
            let c = bm.px[(y * w + x) as usize];
            let (r, gr, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
            if bi_bpp == 32 {
                let o = ((row * w + x) * 4) as usize;
                unsafe { *bits.add(o) = b as u8; *bits.add(o + 1) = gr as u8; *bits.add(o + 2) = r as u8; *bits.add(o + 3) = 0; }
            } else if bi_bpp == 24 {
                let stride = ((w * 3 + 3) & !3) as usize;
                let o = row as usize * stride + x as usize * 3;
                unsafe { *bits.add(o) = b as u8; *bits.add(o + 1) = gr as u8; *bits.add(o + 2) = r as u8; }
            }
        }
    }
    n
}
pub(crate) extern "win64" fn gdi_rectangle2(_dc: HDC, _l: i32, _t: i32, _r: i32, _b: i32) -> i32 { 1 }
pub(crate) extern "win64" fn gdi_get_stock_object(obj: i32) -> u64 { let mut g = k().lock().unwrap(); g.new_obj(GdiObj { kind: if obj == 0 { 1 } else { 2 }, color: 0xffffff, width: 1, face: String::new() }) }
pub(crate) extern "win64" fn gdi_create_bitmap(w: i32, h: i32, _planes: u32, _bpp: u32, bits: *const c_void) -> u64 {
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{w}x{h}") });
    let (w, h) = (w.max(1), h.max(1));
    let mut px = vec![0u32; (w * h) as usize];
    if !bits.is_null() {
        let src = unsafe { core::slice::from_raw_parts(bits as *const u32, (w * h) as usize) };
        for (i, &c) in src.iter().enumerate() { px[i] = c & 0x00ff_ffff; }
    }
    g.bitmaps.insert(hb, Bitmap { w, h, px, dib: None, top_down: true });
    hb
}
pub(crate) extern "win64" fn gdi_move_to_ex(dc: HDC, x: i32, y: i32, prev: *mut u32) -> u32 {
    let mut g = k().lock().unwrap();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        let ox = d.cursor_x; let oy = d.cursor_y;
        d.cursor_x = x; d.cursor_y = y;
        if !prev.is_null() { unsafe { *(prev as *mut i32) = ox; *(prev as *mut i32).add(1) = oy; } }
        1
    } else { 0 }
}
pub(crate) extern "win64" fn gdi_line_to(dc: HDC, x: i32, y: i32) -> i32 { let mut g = k().lock().unwrap(); let (cx, cy, pen) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.cursor_x, d.cursor_y, d.sel_pen), None => return 0 }; let col = g.gdi.get(&pen).map(|o| o.color).unwrap_or(0); if let Some(d) = g.dcs.get_mut(&(dc as u64)) { line(d, cx, cy, x, y, col); d.cursor_x = x; d.cursor_y = y; } flush_dc_bitmap(&mut g, dc as u64); 1 }
pub(crate) extern "win64" fn gdi_ellipse(dc: HDC, l: i32, t: i32, r: i32, b: i32) -> i32 {
    let mut g = k().lock().unwrap();
    let (bcol, pen) = match g.dcs.get(&(dc as u64)) { Some(d) => (d.sel_brush, d.sel_pen), None => return 0 };
    let bcol = g.gdi.get(&bcol).map(|o| o.color).unwrap_or(0xffffff);
    let pcol = g.gdi.get(&pen).map(|o| o.color).unwrap_or(0);
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) { fill_ellipse(d, l, t, r, b, bcol, pcol); }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
pub(crate) fn fill_ellipse(dc: &mut Dc, l: i32, t: i32, r: i32, b: i32, bcol: u32, pcol: u32) {
    let (cx, cy) = ((l + r) as f64 / 2.0, (t + b) as f64 / 2.0);
    let (rx, ry) = ((r - l).abs() as f64 / 2.0, (b - t).abs() as f64 / 2.0);
    if rx < 1.0 || ry < 1.0 { return; }
    for y in t..b {
        for x in l..r {
            let nx = (x as f64 - cx) / rx; let ny = (y as f64 - cy) / ry;
            let dd = nx * nx + ny * ny;
            if dd <= 1.0 {
                let edge = dd > 0.85;
                plot(dc, x, y, if edge { pcol } else { bcol });
            }
        }
    }
}
pub(crate) extern "win64" fn gdi_polygon(dc: HDC, pts: *const i32, n: i32) -> i32 {
    if pts.is_null() || n < 3 { return 0; }
    let mut g = k().lock().unwrap();
    let pen = g.dcs.get(&(dc as u64)).map(|d| d.sel_pen).unwrap_or(0);
    let col = g.gdi.get(&pen).map(|o| o.color).unwrap_or(0);
    let v: Vec<(i32, i32)> = (0..n as usize).map(|i| unsafe { (*pts.add(i * 2), *pts.add(i * 2 + 1)) }).collect();
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        for i in 0..v.len() { let j = (i + 1) % v.len(); line(d, v[i].0, v[i].1, v[j].0, v[j].1, col); }
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
pub(crate) extern "win64" fn gdi_get_dc_org(_dc: HDC, pt: *mut i32) -> i32 { if !pt.is_null() { unsafe { *pt = 0; *pt.add(1) = 0; } } 1 }
pub(crate) extern "win64" fn gdi_set_bk_mode2(dc: HDC, m: i32) -> i32 { gdi_set_bk_mode(dc, m) }
pub(crate) extern "win64" fn gdi_get_sys_color(idx: i32) -> u32 {
    // COLOR_* indices (winuser.h) with classic Windows colours.  Notably
    // COLOR_WINDOW (5) is white and COLOR_HIGHLIGHT (13) is the selection
    // blue: Scintilla's default text background comes from GetSysColor(5).
    match idx {
        0 => 0xc0c0c0,  // COLOR_SCROLLBAR
        1 => 0x008080,  // COLOR_BACKGROUND (desktop)
        2 => 0x000080,  // COLOR_ACTIVECAPTION
        3 => 0x808080,  // COLOR_INACTIVECAPTION
        4 => 0xc0c0c0,  // COLOR_MENU
        5 => 0xffffff,  // COLOR_WINDOW
        6 => 0x000000,  // COLOR_WINDOWFRAME
        7 => 0x000000,  // COLOR_MENUTEXT
        8 => 0x000000,  // COLOR_WINDOWTEXT
        9 => 0xffffff,  // COLOR_CAPTIONTEXT
        10 => 0xc0c0c0, // COLOR_ACTIVEBORDER
        11 => 0xc0c0c0, // COLOR_INACTIVEBORDER
        12 => 0x800000, // COLOR_APPWORKSPACE
        13 => 0x0078d7, // COLOR_HIGHLIGHT
        14 => 0xffffff, // COLOR_HIGHLIGHTTEXT
        15 => 0xc0c0c0, // COLOR_BTNFACE
        16 => 0x808080, // COLOR_BTNSHADOW
        17 => 0x808080, // COLOR_GRAYTEXT
        18 => 0x000000, // COLOR_BTNTEXT
        19 => 0xc0c0c0, // COLOR_INACTIVECAPTIONTEXT
        20 => 0xffffff, // COLOR_BTNHIGHLIGHT
        21 => 0x696969, // COLOR_3DDKSHADOW
        22 => 0xe3e3e3, // COLOR_3DLIGHT
        23 => 0x000000, // COLOR_INFOTEXT
        24 => 0xe1ffff, // COLOR_INFOBK
        25 => 0x0066cc, // COLOR_HOTLIGHT
        26 => 0x99b4d1, // COLOR_GRADIENTACTIVECAPTION
        27 => 0xc4d6e4, // COLOR_GRADIENTINACTIVECAPTION
        28 => 0x3399ff, // COLOR_MENUHILIGHT
        29 => 0xf0f0f0, // COLOR_MENUBAR
        30 => 0x008080, // COLOR_DESKTOP
        _ => 0xd4d0c8,
    }
}


// ---- COMCTL32 / COMDLG32 stubs --------------------------------------------

pub(crate) extern "win64" fn comctl_init_common_controls_ex(_icc: *const c_void) -> i32 { 1 }
pub(crate) extern "win64" fn comctl_init_common_controls() {}
/// OPENFILENAMEW (x64): hwndOwner@8, lpstrFile@48, nMaxFile@56,
/// lpstrFileTitle@64, nMaxFileTitle@72, lpstrInitialDir@80, lpstrTitle@88,
/// Flags@96.  Runs the modal file browser of the window manager (win32k
/// filedlg.rs: navigate folders, select a file or type a name; Enter confirms
/// and Esc cancels).
pub(crate) extern "win64" fn comdlg_fill(ofn: *mut u8, save: bool) -> i32 {
    if ofn.is_null() { return 0; }
    let owner = unsafe { *(ofn.add(8) as *const u64) };
    let file_ptr = unsafe { *(ofn.add(48) as *const *mut u16) };
    let max = unsafe { *(ofn.add(56) as *const u32) } as usize;
    if file_ptr.is_null() || max == 0 { return 0; }
    let init_dir_ptr = unsafe { *(ofn.add(80) as *const *mut u16) };
    let init_dir = if init_dir_ptr.is_null() { None } else { Some(win64_wstr(init_dir_ptr)) };
    // Pre-fill from the current lpstrFile (Save As default name), else empty.
    let default_name = if file_ptr.is_null() { String::new() } else { win64_wstr(file_ptr as *const u16) };
    let (ok, full) = crate::win32k::filedlg_entry(owner, save, init_dir.as_deref(), &default_name);
    if !ok { return 0; }
    let w: Vec<u16> = full.encode_utf16().collect();
    let c = w.len().min(max.saturating_sub(1));
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), file_ptr, c); *file_ptr.add(c) = 0; }
    let name = full.rsplit('\\').next().unwrap_or(&full).to_string();
    let title_ptr = unsafe { *(ofn.add(64) as *const *mut u16) };
    let title_max = unsafe { *(ofn.add(72) as *const u32) } as usize;
    if !title_ptr.is_null() && title_max > 0 {
        let tw: Vec<u16> = name.encode_utf16().collect();
        let tc = tw.len().min(title_max - 1);
        unsafe { core::ptr::copy_nonoverlapping(tw.as_ptr(), title_ptr, tc); *title_ptr.add(tc) = 0; }
    }
    1
}
pub(crate) extern "win64" fn comdlg_get_open_file_name_w(ofn: *mut u8) -> i32 { comdlg_fill(ofn, false) }
pub(crate) extern "win64" fn comdlg_get_save_file_name_w(ofn: *mut u8) -> i32 { comdlg_fill(ofn, true) }
pub(crate) extern "win64" fn comdlg_commdlg_extended_error() -> u32 { 0 }


// ---- P1: GDI completeness ---------------------------------------------------

/// CreatePenIndirect(LOGPEN*): style@0(u32), width@4, color@8(COLORREF).
pub(crate) extern "win64" fn gdi_create_pen_indirect(lp: *const u8) -> u64 {
    if lp.is_null() { return 0; }
    let (style, width, color) = unsafe { (*(lp as *const u32), *(lp.add(4) as *const i32), *(lp.add(8) as *const u32)) };
    let _ = style;
    gdi_create_pen(0, width, color)
}
/// CreateFontIndirectExW(ENUMLOGFONTEXDVW*) and CreateFontIndirectA: both take
/// an ENUMLOGFONTW at offset 0 of the structure in practice; reuse the W path.
pub(crate) extern "win64" fn gdi_create_font_indirect_ex_w(lf: *const u8) -> u64 { gdi_create_font_indirect_w(lf) }
pub(crate) extern "win64" fn gdi_create_font_indirect_a(lf: *const u8) -> u64 {
    // LOGFONTA face name is at offset 28 as 32 ANSI bytes.
    if lf.is_null() { return 0; }
    let p = unsafe { lf.add(28) as *const u8 };
    let mut n = 0usize; unsafe { while n < 32 && *p.add(n) != 0 { n += 1; } }
    let face = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).trim_end_matches('\0').to_string();
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 3, color: 0, width: 0, face })
}
pub(crate) extern "win64" fn gdi_create_font_a(_h: i32, _w: i32, _e: i32, _o: i32, _weight: i32, _i: u32, _u: u32, _s: u32, _cs: u32, _op: u32, _cp: u32, _q: u32, _p: u32, face: *const u8) -> u64 {
    let f = win64_cstr(face);
    let mut g = k().lock().unwrap();
    g.new_obj(GdiObj { kind: 3, color: 0, width: 0, face: f })
}

/// Polyline(dc, pts, count): draw connected line segments with the selected pen.
pub(crate) extern "win64" fn gdi_polyline(dc: HDC, pts: *const i32, count: i32) -> i32 {
    if pts.is_null() || count < 2 { return 0; }
    let mut g = k().lock().unwrap();
    let pen = g.dcs.get(&(dc as u64)).map(|d| d.sel_pen).unwrap_or(0);
    let (pcol, pw) = (g.gdi.get(&pen).map(|o| o.color).unwrap_or(0), g.gdi.get(&pen).map(|o| o.width).unwrap_or(1));
    if let Some(d) = g.dcs.get_mut(&(dc as u64)) {
        for i in 0..(count - 1) {
            let (x0, y0) = unsafe { (*pts.add(i as usize * 2), *pts.add(i as usize * 2 + 1)) };
            let (x1, y1) = unsafe { (*pts.add(i as usize * 2 + 2), *pts.add(i as usize * 2 + 3)) };
            if pw <= 1 { line(d, x0, y0, x1, y1, pcol); }
            else {
                // Thick pen: stamp a filled square at each pixel along the line.
                let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
                for s in 0..=steps {
                    let xx = x0 + (x1 - x0) * s / steps; let yy = y0 + (y1 - y0) * s / steps;
                    fill_rect(d, xx - pw / 2, yy - pw / 2, xx - pw / 2 + pw, yy - pw / 2 + pw, pcol);
                }
            }
        }
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
/// PolyPolyline(dc, pts, counts, n): multiple polylines packed in one array.
pub(crate) extern "win64" fn gdi_poly_polyline(dc: HDC, pts: *const i32, counts: *const u32, n: i32) -> i32 {
    if pts.is_null() || counts.is_null() || n <= 0 { return 0; }
    let mut off = 0usize;
    for i in 0..n as usize {
        let c = unsafe { *counts.add(i) } as i32;
        if c >= 2 { gdi_polyline(dc, unsafe { pts.add(off * 2) }, c); }
        off += c as usize;
    }
    1
}

fn blend_pixel(dst: u32, src: u32, alpha: u32) -> u32 {
    crate::font::blend_over(dst, src, alpha)
}
/// AlphaBlend(hdcDst, x, y, w, h, hdcSrc, sx, sy, sw, sh, BLENDFUNCTION):
/// BLENDFUNCTION is 4 bytes: BlendOp, BlendFlags, SourceConstantAlpha, AlphaFormat.
pub(crate) extern "win64" fn gdi_alpha_blend(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, sw: i32, sh: i32, bf: u32) -> i32 {
    if w <= 0 || h <= 0 { return 0; }
    let const_a = ((bf >> 16) & 0xff) as u32;
    let alpha_fmt = (bf >> 24) & 0xff;
    let mut g = k().lock().unwrap();
    let sp = match g.dcs.get(&(src as u64)) { Some(d) => (d.w, d.h, d.px.clone()), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dst as u64)) {
        for yy in 0..h {
            for xx in 0..w {
                let sxx = sx + xx * sw / w.max(1);
                let syy = sy + yy * sh / h.max(1);
                if sxx < 0 || syy < 0 || sxx >= sp.0 || syy >= sp.1 { continue; }
                let dx = x + xx; let dy = y + yy;
                if dx < 0 || dy < 0 || dx >= d.w || dy >= d.h { continue; }
                let s = sp.2[(syy * sp.0 + sxx) as usize];
                let mut a = const_a;
                if alpha_fmt == 1 { // AC_SRC_ALPHA: the source pixel itself carries no alpha in our DCs
                    continue;
                }
                if a == 0 { a = 255; }
                let idx = (dy * d.w + dx) as usize;
                d.px[idx] = blend_pixel(d.px[idx], s, a);
            }
        }
    }
    flush_dc_bitmap(&mut g, dst as u64);
    1
}
/// TransparentBlt(hdcDst, x, y, w, h, hdcSrc, sx, sy, sw, sh, crTransparent).
pub(crate) extern "win64" fn gdi_transparent_blt(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, sw: i32, sh: i32, key: u32) -> i32 {
    if w <= 0 || h <= 0 { return 0; }
    let keyc = colref(key) & 0x00ff_ffff;
    let mut g = k().lock().unwrap();
    let sp = match g.dcs.get(&(src as u64)) { Some(d) => (d.w, d.h, d.px.clone()), None => return 0 };
    if let Some(d) = g.dcs.get_mut(&(dst as u64)) {
        for yy in 0..h {
            for xx in 0..w {
                let sxx = sx + xx * sw / w.max(1);
                let syy = sy + yy * sh / h.max(1);
                if sxx < 0 || syy < 0 || sxx >= sp.0 || syy >= sp.1 { continue; }
                let s = sp.2[(syy * sp.0 + sxx) as usize] & 0x00ff_ffff;
                if s == keyc { continue; }
                plot(d, x + xx, y + yy, s);
            }
        }
    }
    flush_dc_bitmap(&mut g, dst as u64);
    1
}
/// GradientFill(hdc, pVertex, dwNumVertex, pMesh, dwNumMesh, dwMode):
/// supports GRADIENT_FILL_RECT_H (0), GRADIENT_FILL_RECT_V (1) and
/// GRADIENT_FILL_TRIANGLE (2, approximated by its bounding box average).
/// TRIVERTEX x64: x(i32)@0, y(i32)@4, Red(u16)@8, Green(u16)@10, Blue(u16)@12,
/// Alpha(u16)@14 -> 16 bytes.  8-bit colour components are scaled to 16-bit.
pub(crate) extern "win64" fn gdi_gradient_fill(dc: HDC, verts: *const u8, nverts: u32, _mesh: *const u8, _nmesh: u32, mode: u32) -> i32 {
    if verts.is_null() || nverts < 2 { return 0; }
    let mut v: Vec<(i32, i32, u32, u32)> = Vec::new();
    for i in 0..nverts as usize {
        let p = unsafe { verts.add(i * 16) };
        let (x, y, r, g, b) = unsafe {
            (*(p as *const i32), *(p.add(4) as *const i32),
             *(p.add(8) as *const u16) as u32, *(p.add(10) as *const u16) as u32, *(p.add(12) as *const u16) as u32)
        };
        let (r, g, b) = ((r >> 8) & 0xff, (g >> 8) & 0xff, (b >> 8) & 0xff);
        v.push((x, y, (r << 16) | (g << 8) | b, 0));
    }
    let mut g = k().lock().unwrap();
    let Some(d) = g.dcs.get_mut(&(dc as u64)) else { return 0; };
    if mode == 0 { // RECT_H: vertices are (left,top) and (right,bottom) with colours
        let (x0, y0, c0, _) = v[0]; let (x1, y1, c1, _) = v[1];
        let (xa, xb) = (x0.min(x1), x0.max(x1));
        let (ya, yb) = (y0.min(y1), y0.max(y1));
        for x in xa..xb {
            let t = if xb > xa { ((x - xa) as f32 / (xb - xa) as f32) } else { 0.0 };
            let c = lerp_rgb(c0, c1, t);
            fill_rect(d, x, ya, x + 1, yb, c);
        }
    } else if mode == 1 { // RECT_V
        let (x0, y0, c0, _) = v[0]; let (x1, y1, c1, _) = v[1];
        let (xa, xb) = (x0.min(x1), x0.max(x1));
        let (ya, yb) = (y0.min(y1), y0.max(y1));
        for y in ya..yb {
            let t = if yb > ya { ((y - ya) as f32 / (yb - ya) as f32) } else { 0.0 };
            let c = lerp_rgb(c0, c1, t);
            fill_rect(d, xa, y, xb, y + 1, c);
        }
    } else {
        let (x0, y0, c0, _) = v[0]; let (x1, y1, c1, _) = v[1];
        fill_rect(d, x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1), lerp_rgb(c0, c1, 0.5));
    }
    flush_dc_bitmap(&mut g, dc as u64);
    1
}
fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| -> u32 {
        let ca = ((a >> s) & 0xff) as f32; let cb = ((b >> s) & 0xff) as f32;
        (ca + (cb - ca) * t).round() as u32 & 0xff
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// GetTextFaceW(dc, c, lp): copies the selected font's face name; returns len.
pub(crate) extern "win64" fn gdi_get_text_face_w(dc: HDC, c: i32, buf: *mut u16) -> i32 {
    let g = k().lock().unwrap();
    let f = g.dcs.get(&(dc as u64)).map(|d| d.sel_font).unwrap_or(0);
    let face = g.gdi.get(&f).map(|o| o.face.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "DejaVu Sans".to_string());
    let w: Vec<u16> = face.encode_utf16().collect();
    if !buf.is_null() && c > 0 {
        let n = w.len().min(c as usize - 1);
        unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    }
    w.len() as i32
}
pub(crate) extern "win64" fn gdi_get_text_face_a(dc: HDC, c: i32, buf: *mut u8) -> i32 {
    let g = k().lock().unwrap();
    let f = g.dcs.get(&(dc as u64)).map(|d| d.sel_font).unwrap_or(0);
    let face = g.gdi.get(&f).map(|o| o.face.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "DejaVu Sans".to_string());
    let b = face.as_bytes();
    if !buf.is_null() && c > 0 {
        let n = b.len().min(c as usize - 1);
        unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf, n); *buf.add(n) = 0; }
    }
    b.len() as i32
}

/// EnumFontFamiliesExW(dc, lf, proc, lparam, flags): calls the callback once
/// with the primary face (and a monospace/fixed-pitch second entry), returning
/// the callback's last result (Windows: nonzero to continue, 0 to stop).
pub(crate) extern "win64" fn gdi_enum_font_families_ex_w(dc: HDC, lf: *const u8, proc: u64, lparam: u64, _flags: u32) -> i32 {
    let _ = (dc, lf);
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gdi] EnumFontFamiliesEx proc={:#x} lparam={:#x}", proc, lparam); }
    if proc == 0 { return 0; }
    let cb: extern "win64" fn(*const u8, *const u8, u32, u64) -> i32 = unsafe { core::mem::transmute(proc) };
    // ENUMLOGFONTEXW: LOGFONTW (92 bytes) then full/script/style names; we
    // fill a 320-byte buffer with the face name in lfFaceName (offset 28).
    let mut logfont = [0u8; 320];
    let face = "DejaVu Sans";
    let w: Vec<u16> = face.encode_utf16().chain(Some(0)).collect();
    for (i, c) in w.iter().enumerate() { if 28 + i * 2 + 2 <= logfont.len() { logfont[28 + i * 2..30 + i * 2].copy_from_slice(&c.to_le_bytes()); } }
    unsafe { *(logfont.as_mut_ptr() as *mut i32) = 16; *(logfont.as_mut_ptr().add(4) as *mut i32) = 400; }
    // NEWTEXTMETRICEXW: NEWTEXTMETRICW (60) + FONTSIGNATURE (28) = 88 bytes.
    let mut tm = [0u8; 88];
    unsafe {
        let p = tm.as_mut_ptr();
        *(p as *mut i32) = 16; *(p.add(4) as *mut i32) = 12; *(p.add(8) as *mut i32) = 4;
        *(p.add(20) as *mut i32) = 8; *(p.add(28) as *mut i32) = 400;
    }
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gdi] EnumFontFamiliesEx calling cb"); }
    let r = cb(logfont.as_ptr(), tm.as_ptr(), 0 /* TRUETYPE_FONTTYPE */, lparam);
    if std::env::var_os("WINDULATOR_TRACE_GUI").is_some() { eprintln!("[gdi] EnumFontFamiliesEx cb returned {}", r); }
    if r != 0 {
        let face2 = "DejaVu Sans Mono";
        let w2: Vec<u16> = face2.encode_utf16().chain(Some(0)).collect();
        for i in 28..logfont.len() { logfont[i] = 0; }
        for (i, c) in w2.iter().enumerate() { if 28 + i * 2 + 2 <= logfont.len() { logfont[28 + i * 2..30 + i * 2].copy_from_slice(&c.to_le_bytes()); } }
        unsafe { *(tm.as_mut_ptr().add(40) as *mut u8) = 1; } // TMPF_FIXED_PITCH
        cb(logfont.as_ptr(), tm.as_ptr(), 0, lparam)
    } else { 0 }
}
pub(crate) extern "win64" fn gdi_enum_font_families_ex_a(dc: HDC, lf: *const u8, proc: u64, lparam: u64, flags: u32) -> i32 {
    gdi_enum_font_families_ex_w(dc, lf, proc, lparam, flags)
}
pub(crate) extern "win64" fn gdi_enum_font_families_w(dc: HDC, face: *const u8, proc: u64, lparam: u64) -> i32 {
    gdi_enum_font_families_ex_w(dc, core::ptr::null(), proc, lparam, 0)
}
pub(crate) extern "win64" fn gdi_enum_font_families_a(dc: HDC, face: *const u8, proc: u64, lparam: u64) -> i32 {
    gdi_enum_font_families_ex_w(dc, core::ptr::null(), proc, lparam, 0)
}

/// GetGlyphOutlineW(dc, ch, format, gm, cb, buf, mat2):
///  - GGO_METRICS (0) / GGO_BITMAP (1): fills GLYPHMETRICS
///    (gmBlackBoxX@0, gmBlackBoxY@4, gmptGlyphOrigin.x@8, .y@12,
///    gmCellIncX@16, gmCellIncY@18).
///  - GGO_BITMAP / GGO_GRAY*_BITMAP: writes a 1bpp (or coverage) bitmap into
///    buf (padded to 4-byte rows for GGO_BITMAP, coverage bytes for GGO_GRAY8).
pub(crate) extern "win64" fn gdi_get_glyph_outline_w(dc: HDC, ch: u32, format: u32, gm: *mut u8, cb: u32, buf: *mut u8, _mat2: *const u8) -> u32 {
    // Use the DC's selected font pixel height (GdiObj.color for kind 3); 16 default.
    let px = {
        let g = k().lock().unwrap();
        let f = g.dcs.get(&(dc as u64)).map(|d| d.sel_font).unwrap_or(0);
        g.gdi.get(&f).map(|o| o.color).filter(|&h| h > 0).unwrap_or(16) as i32
    };
    let (mut w, mut h, bx, by, cov) = crate::font::glyph_bitmap(ch, px);
    // glyph origin relative to the baseline-left cell origin
    let origin_y = -by; // distance from baseline up to the bitmap top
    let adv = crate::font::advance(ch, px);
    if !gm.is_null() && format == 0 {
        unsafe {
            *(gm as *mut u32) = w as u32; *(gm.add(4) as *mut u32) = h as u32;
            *(gm.add(8) as *mut i32) = bx; *(gm.add(12) as *mut i32) = origin_y;
            *(gm.add(16) as *mut i16) = adv as i16; *(gm.add(18) as *mut i16) = 0;
        }
        return 1;
    }
    // Bitmap formats: 1 = GGO_BITMAP (1bpp), 2..5 = GGO_GRAY2/4/8 (coverage,
    // padded to 4-byte rows in Windows; GGO_GRAY8 = 4).
    let stride = if format == 1 { ((w + 31) / 32) * 4 } else { (w + 3) & !3 };
    let size = (stride * h) as u32;
    if !gm.is_null() {
        unsafe {
            *(gm as *mut u32) = w as u32; *(gm.add(4) as *mut u32) = h as u32;
            *(gm.add(8) as *mut i32) = bx; *(gm.add(12) as *mut i32) = origin_y;
            *(gm.add(16) as *mut i16) = adv as i16; *(gm.add(18) as *mut i16) = 0;
        }
    }
    if buf.is_null() || cb < size { if w == 0 { w = 0; } return size; }
    unsafe { core::ptr::write_bytes(buf, 0, size as usize); }
    for yy in 0..h {
        for xx in 0..w {
            let a = cov[(yy * w + xx) as usize];
            if a == 0 { continue; }
            if format == 1 {
                if a >= 128 {
                    unsafe { *buf.add((yy * stride + xx / 8) as usize) |= 0x80 >> (xx % 8); }
                }
            } else if format == 4 {
                unsafe { *buf.add((yy * stride + xx) as usize) = a; }
            }
        }
    }
    size
}

/// Create an HBITMAP from 0x00RRGGBB pixels (used by shell_extra thumbnails).
pub(crate) fn gdi_create_bitmap_pub(w: i32, h: i32, px: &[u32]) -> u64 {
    let mut g = k().lock().unwrap();
    let hb = g.new_obj(GdiObj { kind: 4, color: 0, width: 0, face: format!("{w}x{h}") });
    g.bitmaps.insert(hb, Bitmap { w: w.max(1), h: h.max(1), px: px.to_vec(), dib: None, top_down: true });
    hb
}
