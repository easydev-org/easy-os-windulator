//! Pure-Rust TrueType font parser + glyph rasterizer for GDI text.
//!
//! Parses sfnt tables (`cmap` format 4/12, `head`, `hhea`, `hmtx`, `maxp`,
//! `loca`, `glyf`), decodes simple glyphs (quadratic outlines), flattens the
//! curves and rasterizes with 4x vertical supersampling into an 8-bit coverage
//! mask.  Loads a system TrueType font (DejaVu Sans / Liberation Sans) if
//! present; otherwise the caller falls back to the built-in 8x8 bitmap font.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

pub struct FontData {
    pub data: Vec<u8>,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub num_glyphs: u16,
    pub num_hmetrics: u16,
    pub loca: u32,
    pub loca_long: bool,
    pub glyf: u32,
    pub hmtx: u32,
    pub cmap_sub: u32, // offset of chosen cmap subtable
    pub cmap_fmt: u16,
    pub glyph_cache: Mutex<HashMap<(u32, i32), (i32, i32, i32, i32, Vec<u8>)>>,
}

impl FontData {
    fn u16(&self, off: usize) -> u16 { u16::from_be_bytes([self.data[off], self.data[off + 1]]) }
    fn i16(&self, off: usize) -> i16 { self.u16(off) as i16 }
    fn u32(&self, off: usize) -> u32 { u32::from_be_bytes([self.data[off], self.data[off + 1], self.data[off + 2], self.data[off + 3]]) }

    fn table(&self, tag: &[u8; 4]) -> Option<(u32, u32)> {
        let n = self.u16(4) as usize;
        for i in 0..n {
            let o = 12 + i * 16;
            if o + 16 > self.data.len() { break; }
            if &self.data[o..o + 4] == tag {
                return Some((self.u32(o + 8), self.u32(o + 12)));
            }
        }
        None
    }

    fn glyph_id(&self, ch: u32) -> u16 {
        let c = self.cmap_sub as usize;
        if c == 0 || c + 4 > self.data.len() { return 0; }
        if self.cmap_fmt == 4 {
            let seg_x2 = self.u16(c + 6) as usize;
            let seg = seg_x2 / 2;
            if seg == 0 { return 0; }
            let end_o = c + 14;
            let start_o = end_o + seg_x2 + 2;
            let delta_o = start_o + seg_x2;
            let range_o = delta_o + seg_x2;
            if ch > 0xffff { return 0; }
            let ch16 = ch as u16;
            for i in 0..seg {
                let end = self.u16(end_o + i * 2);
                if ch16 > end { continue; }
                let start = self.u16(start_o + i * 2);
                if ch16 < start { return 0; }
                let delta = self.u16(delta_o + i * 2);
                let ro_pos = range_o + i * 2;
                let ro = self.u16(ro_pos);
                if ro == 0 { return ch16.wrapping_add(delta); }
                let gi_off = ro_pos + ro as usize + (ch16 - start) as usize * 2;
                if gi_off + 2 > self.data.len() { return 0; }
                let g = self.u16(gi_off);
                if g == 0 { return 0; }
                return g.wrapping_add(delta);
            }
            0
        } else if self.cmap_fmt == 12 {
            let ngroups = self.u32(c + 12) as usize;
            for i in 0..ngroups {
                let g = c + 16 + i * 12;
                if g + 12 > self.data.len() { break; }
                let start = self.u32(g);
                let end = self.u32(g + 4);
                let sg = self.u32(g + 8);
                if ch >= start && ch <= end { return (sg + (ch - start)) as u16; }
            }
            0
        } else { 0 }
    }

    fn advance(&self, gid: u16) -> u16 {
        let h = self.hmtx as usize;
        if h == 0 || h + 4 > self.data.len() { return 0; }
        let idx = gid.min(self.num_hmetrics.saturating_sub(1)) as usize;
        let o = h + idx * 4;
        if o + 2 > self.data.len() { return 0; }
        self.u16(o)
    }

    /// Simple glyph outline: returns contours as lists of (x, y, on_curve) in
    /// font units.
    fn outline(&self, gid: u16) -> Vec<Vec<(f64, f64, bool)>> {
        let loca = self.loca as usize;
        if loca == 0 { return Vec::new(); }
        let (start, end) = if self.loca_long {
            let o = loca + gid as usize * 4;
            if o + 8 > self.data.len() { return Vec::new(); }
            (self.u32(o) as usize, self.u32(o + 4) as usize)
        } else {
            let o = loca + gid as usize * 2;
            if o + 4 > self.data.len() { return Vec::new(); }
            (self.u16(o) as usize * 2, self.u16(o + 2) as usize * 2)
        };
        if end <= start { return Vec::new(); }
        let g = self.glyf as usize + start;
        if g + 10 > self.data.len() { return Vec::new(); }
        let nc = self.i16(g) as i32;
        if nc < 0 {
            // Composite glyph: follow components with simple offsets.
            let mut out = Vec::new();
            let mut p = g + 10;
            loop {
                if p + 4 > self.data.len() { break; }
                let flags = self.u16(p);
                let cg = self.u16(p + 2);
                p += 4;
                let (dx, dy) = if flags & 0x0001 != 0 { // ARG_1_AND_2_ARE_WORDS
                    if p + 4 > self.data.len() { break; }
                    let a = self.i16(p) as f64; let b = self.i16(p + 2) as f64; p += 4;
                    if flags & 0x0002 != 0 { (a, b) } else { (a, b) }
                } else {
                    if p + 2 > self.data.len() { break; }
                    let a = self.data[p] as i8 as f64; let b = self.data[p + 1] as i8 as f64; p += 2;
                    (a, b)
                };
                // Skip transform fields.
                if flags & 0x0008 != 0 { p += 2; }
                else if flags & 0x0040 != 0 { p += 4; }
                else if flags & 0x0080 != 0 { p += 8; }
                for mut c in self.outline(cg) {
                    for pt in c.iter_mut() { pt.0 += dx; pt.1 += dy; }
                    out.push(c);
                }
                if flags & 0x0020 == 0 { break; } // MORE_COMPONENTS
            }
            return out;
        }
        let contours = nc as usize;
        let mut p = g + 10;
        if p + contours * 2 + 2 > self.data.len() { return Vec::new(); }
        let mut ends = Vec::with_capacity(contours);
        for i in 0..contours { ends.push(self.u16(p + i * 2) as usize); }
        p += contours * 2;
        let instr_len = self.u16(p) as usize; p += 2 + instr_len;
        let npts = ends.last().map(|e| e + 1).unwrap_or(0);
        let mut flags = Vec::with_capacity(npts);
        while flags.len() < npts {
            if p >= self.data.len() { break; }
            let f = self.data[p]; p += 1;
            flags.push(f);
            if f & 0x08 != 0 {
                if p >= self.data.len() { break; }
                let rep = self.data[p]; p += 1;
                for _ in 0..rep { if flags.len() < npts { flags.push(f); } }
            }
        }
        let mut xs = Vec::with_capacity(npts);
        let mut x = 0i32;
        for &f in &flags {
            if p >= self.data.len() { break; }
            let dx = if f & 0x02 != 0 {
                let v = self.data[p] as i32; p += 1;
                if f & 0x10 != 0 { v } else { -v }
            } else if f & 0x10 != 0 { 0 } else {
                if p + 2 > self.data.len() { 0 } else { let v = self.i16(p) as i32; p += 2; v }
            };
            x += dx;
            xs.push(x as f64);
        }
        let mut ys = Vec::with_capacity(npts);
        let mut y = 0i32;
        for &f in &flags {
            if p >= self.data.len() { break; }
            let dy = if f & 0x04 != 0 {
                let v = self.data[p] as i32; p += 1;
                if f & 0x20 != 0 { v } else { -v }
            } else if f & 0x20 != 0 { 0 } else {
                if p + 2 > self.data.len() { 0 } else { let v = self.i16(p) as i32; p += 2; v }
            };
            y += dy;
            ys.push(y as f64);
        }
        let mut contours_out = Vec::with_capacity(contours);
        let mut start = 0usize;
        for e in ends {
            if e >= xs.len() || e >= ys.len() { break; }
            let mut c = Vec::new();
            for i in start..=e {
                c.push((xs[i], ys[i], flags[i] & 1 != 0));
            }
            contours_out.push(c);
            start = e + 1;
        }
        contours_out
    }

    /// Rasterize glyph at pixel size `px` (em height).  Returns (width, height,
    /// bearing_x, bearing_y, coverage) where (bearing_x, bearing_y) is the
    /// offset from the pen (baseline origin) to the top-left of the bitmap.
    pub fn rasterize(&self, ch: u32, px: i32) -> (i32, i32, i32, i32, Vec<u8>) {
        self.rasterize_gid(self.glyph_id(ch), px)
    }

    /// Rasterize a specific glyph id.  Cache key is (glyph id, px) so the
    /// fallback chain can share one FontData per face.
    pub fn rasterize_gid(&self, gid: u16, px: i32) -> (i32, i32, i32, i32, Vec<u8>) {
        let key = (gid as u32, px);
        if let Some(v) = self.glyph_cache.lock().unwrap().get(&key) { return v.clone(); }
        let scale = px as f64 / self.units_per_em as f64;
        let contours = self.outline(gid);
        if contours.is_empty() {
            // Blank glyph (e.g. space): zero-size bitmap, advance still applies.
            let res = (0, 0, 0, 0, Vec::new());
            self.glyph_cache.lock().unwrap().insert(key, res.clone());
            return res;
        }
        // Flatten quadratic beziers to line segments.  Walk the contour as a
        // cyclic sequence of on/off-curve points; a run of off-curve points
        // gets implied on-curve midpoints between consecutive controls.
        let mut poly: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut minx = f64::MAX; let mut maxx = f64::MIN; let mut miny = f64::MAX; let mut maxy = f64::MIN;
        for c in &contours {
            let n = c.len();
            if n == 0 { continue; }
            let mut pts: Vec<(f64, f64)> = Vec::new();
            let start_on = c.iter().position(|p| p.2);
            let mut idx0 = match start_on {
                Some(i) => i,
                None => {
                    // No on-curve point: synthesize the midpoint of p[n-1], p[0].
                    let m = ((c[n - 1].0 + c[0].0) / 2.0, (c[n - 1].1 + c[0].1) / 2.0);
                    pts.push(m);
                    0
                }
            };
            // Ensure the walk starts on an on-curve point.
            if start_on.is_some() {
                pts.push((c[idx0].0, c[idx0].1));
                idx0 += 1;
            }
            let mut cur = *pts.last().unwrap();
            let mut i = 0usize;
            let mut idx = idx0;
            while i < n {
                let p = c[idx % n];
                if p.2 {
                    cur = (p.0, p.1);
                    pts.push(cur);
                    idx += 1; i += 1;
                } else {
                    let nxt = c[(idx + 1) % n];
                    let (end, advance) = if nxt.2 {
                        ((nxt.0, nxt.1), 2usize)
                    } else {
                        (((p.0 + nxt.0) / 2.0, (p.1 + nxt.1) / 2.0), 1usize)
                    };
                    let (x0, y0) = cur; let (x1, y1) = (p.0, p.1); let (x2, y2) = end;
                    let steps = 8;
                    for s in 1..=steps {
                        let t = s as f64 / steps as f64;
                        let mt = 1.0 - t;
                        let qx = mt * mt * x0 + 2.0 * mt * t * x1 + t * t * x2;
                        let qy = mt * mt * y0 + 2.0 * mt * t * y1 + t * t * y2;
                        pts.push((qx, qy));
                    }
                    cur = end;
                    idx += advance; i += advance;
                }
            }
            for &(x, y) in &pts { if x < minx { minx = x; } if x > maxx { maxx = x; } if y < miny { miny = y; } if y > maxy { maxy = y; } }
            poly.push(pts);
        }
        let pad = 1i32;
        // Guard against absurd coordinates (corrupt outlines or huge px):
        // clamp the raster box so the coverage buffer cannot overflow.
        let clamp = |v: f64, lo: i32, hi: i32| -> i32 {
            if !v.is_finite() { return lo; }
            let x = v.floor();
            if x < lo as f64 { lo } else if x > hi as f64 { hi } else { x as i32 }
        };
        let bx0 = clamp(minx * scale, -4096, 4096) - pad;
        let bx1 = clamp(maxx * scale, -4096, 4096) + pad;
        let by0 = clamp(miny * scale, -4096, 4096) - pad;
        let by1 = clamp(maxy * scale, -4096, 4096) + pad;
        let w = (bx1 - bx0).clamp(1, 8192);
        let h = (by1 - by0).clamp(1, 8192);
        if (w as i64) * (h as i64) > 16 * 1024 * 1024 { return (0, 0, 0, 0, Vec::new()); }
        let mut cov = vec![0u8; (w * h) as usize];
        // Font y grows up; bitmap y grows down.  Baseline at bitmap row = -by0.
        let to_px = |x: f64, y: f64| -> (f64, f64) { (x * scale - bx0 as f64, -(y * scale) + by1 as f64) };
        let mut edges: Vec<(f64, f64, f64, f64)> = Vec::new();
        for pts in &poly {
            for i in 0..pts.len() {
                let a = pts[i]; let b = pts[(i + 1) % pts.len()];
                let (x0, y0) = to_px(a.0, a.1); let (x1, y1) = to_px(b.0, b.1);
                if (y0 - y1).abs() < 1e-9 { continue; }
                edges.push((x0, y0, x1, y1));
            }
        }
        let sub = 8;
        for row in 0..h {
            for s in 0..sub {
                let sy = row as f64 + (s as f64 + 0.5) / sub as f64;
                let mut xs: Vec<(f64, i32)> = Vec::new();
                for &(x0, y0, x1, y1) in &edges {
                    let (ya, yb, xa, xb, dir) = if y0 < y1 { (y0, y1, x0, x1, 1) } else { (y1, y0, x1, x0, -1) };
                    if sy >= ya && sy < yb {
                        let t = (sy - ya) / (yb - ya);
                        xs.push((xa + t * (xb - xa), dir));
                    }
                }
                xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let mut wind = 0i32;
                let mut prev_x = 0.0f64;
                for &(x, d) in &xs {
                    if wind != 0 {
                        let a = prev_x.max(0.0); let b = x.min(w as f64);
                        if b > a {
                            let start = a.floor() as i32; let end = (b.ceil() as i32).min(w);
                            for col in start..end {
                                let c0 = col as f64; let c1 = (col + 1) as f64;
                                let ov = (b.min(c1) - a.max(c0)).max(0.0);
                                let add = (ov * 255.0 / sub as f64).round() as u32;
                                let idx = (row * w + col) as usize;
                                cov[idx] = (cov[idx] as u32 + add).min(255) as u8;
                            }
                        }
                    }
                    wind += d;
                    prev_x = x;
                }
            }
        }
        // bearing: top-left of bitmap relative to the pen at the baseline.
        // Font y grows up, pixel y grows down: the top row is at font y = by1,
        // so the top-left is *above* the baseline by by1 pixels.
        let bearing_x = bx0;
        let bearing_y = -by1;
        let res = (w, h, bearing_x, bearing_y, cov);
        self.glyph_cache.lock().unwrap().insert(key, res.clone());
        res
    }
}


fn parse_font(data: Vec<u8>) -> Option<FontData> {
    if data.len() < 12 { return None; }
    let be16 = |b: &[u8], o: usize| u16::from_be_bytes([b[o], b[o + 1]]);
    let be32 = |b: &[u8], o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let mut font = FontData {
        data, units_per_em: 0, ascender: 0, descender: 0, num_glyphs: 0, num_hmetrics: 0,
        loca: 0, loca_long: false, glyf: 0, hmtx: 0, cmap_sub: 0, cmap_fmt: 0,
        glyph_cache: Mutex::new(HashMap::new()),
    };
    let (head, _) = font.table(b"head")?;
    let (hhea, _) = font.table(b"hhea")?;
    let (maxp, _) = font.table(b"maxp")?;
    let (hmtx, _) = font.table(b"hmtx")?;
    let (loca, _) = font.table(b"loca")?;
    let (glyf, _) = font.table(b"glyf")?;
    let (cmap, _) = font.table(b"cmap")?;
    font.units_per_em = be16(&font.data, head as usize + 18);
    font.loca_long = be16(&font.data, head as usize + 50) != 0;
    font.ascender = be16(&font.data, hhea as usize + 4) as i16;
    font.descender = be16(&font.data, hhea as usize + 6) as i16;
    font.num_hmetrics = be16(&font.data, hhea as usize + 34);
    font.num_glyphs = be16(&font.data, maxp as usize + 4);
    font.hmtx = hmtx;
    font.loca = loca;
    font.glyf = glyf;
    // Pick the best cmap subtable: prefer format 12 (full Unicode), else format 4.
    let n = be16(&font.data, cmap as usize + 2) as usize;
    let mut best: Option<(u32, u16, i32)> = None;
    for i in 0..n {
        let r = cmap as usize + 4 + i * 8;
        if r + 8 > font.data.len() { break; }
        let plat = be16(&font.data, r);
        let enc = be16(&font.data, r + 2);
        let off = be32(&font.data, r + 4);
        let sub = cmap + off;
        if sub as usize + 4 > font.data.len() { continue; }
        let fmt = be16(&font.data, sub as usize);
        let score = match (fmt, plat, enc) {
            (12, 3, 10) => 100,
            (12, 0, _) => 90,
            (4, 3, 1) => 80,
            (4, 0, _) => 70,
            (12, _, _) => 60,
            (4, _, _) => 50,
            _ => 0,
        };
        if score > 0 && best.map(|b| score > b.2).unwrap_or(true) {
            best = Some((sub, fmt, score));
        }
    }
    let (sub, fmt, _) = best?;
    font.cmap_sub = sub;
    font.cmap_fmt = fmt;
    Some(font)
}

static FONTS: OnceLock<Vec<FontData>> = OnceLock::new();

/// Candidate font files in priority order: the user-selected font, the Latin
/// primary face, and symbol/CJK fallbacks if they are installed.
fn font_candidates() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(f) = std::env::var("WINDULATOR_FONT") { if !f.is_empty() { v.push(f); } }
    for f in [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
        // fallbacks for symbols / CJK
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansSymbols-Regular.ttf",
        "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf",
    ] {
        v.push(f.to_string());
    }
    v
}

fn load_fonts() -> Vec<FontData> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for c in font_candidates() {
        if seen.contains(&c) { continue; }
        seen.push(c.clone());
        if let Ok(data) = windulator_sys::fs::read(&c) {
            if data.len() > 12 {
                if let Some(f) = parse_font(data) { out.push(f); }
            }
        }
    }
    out
}

/// All loaded faces (primary first, then fallbacks).
pub fn fonts() -> &'static [FontData] { FONTS.get_or_init(load_fonts) }

/// Pick the face that can render `ch`: primary if it has a glyph, otherwise
/// the first fallback that does.  Returns (face, glyph id, whether the face is
/// the primary one).
fn pick(ch: u32) -> Option<(&'static FontData, u16, bool)> {
    let list = fonts();
    let primary = list.first()?;
    let g = primary.glyph_id(ch);
    if g != 0 || ch == ' ' as u32 { return Some((primary, g, true)); }
    for f in list.iter().skip(1) {
        let g = f.glyph_id(ch);
        if g != 0 { return Some((f, g, false)); }
    }
    Some((primary, 0, true))
}

pub fn font() -> Option<&'static FontData> { fonts().first() }

/// Render `text` into an RGBA-free coverage overlay at (x, y) baseline origin.
/// Returns (advance width, height).
pub fn measure(text: &str, px: i32) -> (i32, i32) {
    let Some(_) = font() else { return (text.chars().count() as i32 * 8, px.max(8)); };
    let mut adv = 0.0f64;
    for ch in text.chars() {
        let Some((f, gid, _)) = pick(ch as u32) else { continue };
        let scale = px as f64 / f.units_per_em.max(1) as f64;
        adv += f.advance(gid) as f64 * scale;
    }
    (adv.round() as i32, px)
}

/// Draw text onto an RGBA pixel buffer.  `plot(x, y, color)` receives absolute
/// pixel coordinates.  `bg` optionally clears the glyph cells first.
pub fn draw(text: &str, x: i32, y: i32, px: i32, color: u32, bg: Option<u32>,
            mut plot: impl FnMut(i32, i32, u32), mut fill: impl FnMut(i32, i32, i32, i32, u32)) -> i32 {
    draw_cov(text, x, y, px, bg, |gx, gy, a| {
        plot(gx, gy, blend(color, a));
    }, &mut fill)
}

/// Draw text reporting raw glyph coverage `a` (0..255) per pixel, letting the
/// caller alpha-composite the colour over whatever is already in the surface
/// (real anti-aliased GDI text over a background).
pub fn draw_cov(text: &str, x: i32, y: i32, px: i32, bg: Option<u32>,
                mut cov_plot: impl FnMut(i32, i32, u32), fill: &mut impl FnMut(i32, i32, i32, i32, u32)) -> i32 {
    if font().is_none() { return 0; }
    let mut pen_x = x as f64;
    let baseline = y + (px as f64 * 0.8).round() as i32;
    for ch in text.chars() {
        let Some((f, gid, _)) = pick(ch as u32) else { continue };
        let scale = px as f64 / f.units_per_em.max(1) as f64;
        let (w, h, bx, by, cov) = f.rasterize_gid(gid, px);
        let gx = pen_x.round() as i32 + bx;
        let gy = baseline + by;
        if let Some(bgc) = bg {
            fill(gx, gy, gx + w, gy + h, bgc);
        }
        if cov.len() < (w * h).max(0) as usize { pen_x += f.advance(gid) as f64 * scale; continue; }
        for row in 0..h {
            for col in 0..w {
                let a = cov[(row * w + col) as usize] as u32;
                if a == 0 { continue; }
                cov_plot(gx + col, gy + row, a);
            }
        }
        pen_x += f.advance(gid) as f64 * scale;
    }
    pen_x.round() as i32 - x
}

/// Horizontal advance of `ch` at `px` pixels using the fallback chain.
pub fn advance(ch: u32, px: i32) -> i32 {
    match pick(ch) {
        Some((f, gid, _)) => (f.advance(gid) as f64 * px as f64 / f.units_per_em.max(1) as f64).round() as i32,
        None => px / 2,
    }
}

/// Glyph outline coverage (for GetGlyphOutlineW): returns the same raster
/// bitmap that draw() would use: (w, h, bx, by, coverage).
pub fn glyph_bitmap(ch: u32, px: i32) -> (i32, i32, i32, i32, Vec<u8>) {
    match pick(ch) {
        Some((f, gid, _)) => {
            let r = f.rasterize_gid(gid, px);
            if std::env::var_os("WINDULATOR_TRACE_FONT").is_some() {
                eprintln!("[font] glyph_bitmap ch={} px={} gid={} upem={} w={} h={} bx={} by={}", ch as u8 as char, px, gid, f.units_per_em, r.0, r.1, r.2, r.3);
            }
            r
        }
        None => (0, 0, 0, 0, Vec::new()),
    }
}

/// Blend `color` (0x00RRGGBB) with coverage `a` (0..255) onto a light
/// background by returning an opaque color approximating alpha compositing
/// (used only when no per-pixel background is known; the caller's plot handles
/// the actual pixel blend if needed).
fn blend(color: u32, a: u32) -> u32 {
    let (r, g, b) = ((color >> 16) & 0xff, (color >> 8) & 0xff, color & 0xff);
    let inv = 255 - a;
    let br = (r * a + 255 * inv) / 255;
    let bg = (g * a + 255 * inv) / 255;
    let bb = (b * a + 255 * inv) / 255;
    (br << 16) | (bg << 8) | bb
}

/// Blend `color` over an existing pixel with coverage `a`.
pub fn blend_over(dst: u32, color: u32, a: u32) -> u32 {
    let (dr, dg, db) = ((dst >> 16) & 0xff, (dst >> 8) & 0xff, dst & 0xff);
    let (sr, sg, sb) = ((color >> 16) & 0xff, (color >> 8) & 0xff, color & 0xff);
    let r = (sr * a + dr * (255 - a)) / 255;
    let g = (sg * a + dg * (255 - a)) / 255;
    let b = (sb * a + db * (255 - a)) / 255;
    (r << 16) | (g << 8) | b
}
