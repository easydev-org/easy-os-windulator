//! Host-side image codecs for WIC/GDI+ (P3.1), isolated in windulator-sys.
//!
//! Pure-Rust decoders/encoders (no host image library is required):
//!   PNG  (8-bit, color types 0/2/3/4/6, non-interlaced; zlib via libz.so.1
//!         inflate/deflate, with a stored-block fallback encoder)
//!   JPEG (baseline sequential, 4:4:4/4:2:2/4:2:0, 8-bit)
//!   BMP  (24/32-bit BI_RGB decode, 24-bit encode)
//!   GIF  (LZW, first frame; global/local color table)
//!   ICO  (PNG or BMP entries)
//! zlib is loaded lazily with dlopen("libz.so.1") so the module still compiles
//! and works (stored-deflate) if libz is absent.

use core::ffi::{c_char, c_int, c_void};

// ---- zlib via dlopen --------------------------------------------------------
struct Zlib {
    uncompress: unsafe extern "C" fn(*mut u8, *mut usize, *const u8, usize) -> c_int,
    compress2: unsafe extern "C" fn(*mut u8, *mut usize, *const u8, usize, c_int) -> c_int,
    crc32: unsafe extern "C" fn(u64, *const u8, usize) -> u64,
    compress_bound: unsafe extern "C" fn(usize) -> usize,
}
unsafe impl Send for Zlib {}
unsafe impl Sync for Zlib {}
fn zlib() -> Option<&'static Zlib> {
    static Z: std::sync::OnceLock<Option<Zlib>> = std::sync::OnceLock::new();
    Z.get_or_init(|| unsafe {
        let name = std::ffi::CString::new("libz.so.1").unwrap();
        let h = crate::libc::dlopen(name.as_ptr(), 1);
        if h.is_null() { return None; }
        let sym = |n: &str| -> *mut c_void { let c = std::ffi::CString::new(n).unwrap(); crate::libc::dlsym(h, c.as_ptr()) };
        let (a, b, c, d) = (sym("uncompress"), sym("compress2"), sym("crc32"), sym("compressBound"));
        if a.is_null() || b.is_null() || c.is_null() || d.is_null() { return None; }
        Some(Zlib { uncompress: std::mem::transmute(a), compress2: std::mem::transmute(b), crc32: std::mem::transmute(c), compress_bound: std::mem::transmute(d) })
    }).as_ref()
}
fn crc32(data: &[u8]) -> u32 {
    if let Some(z) = zlib() { return unsafe { (z.crc32)(0, data.as_ptr(), data.len()) } as u32; }
    // Fallback CRC-32.
    let mut c = 0xffff_ffffu32;
    for &b in data { c ^= b as u32; for _ in 0..8 { c = if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 }; } }
    !c
}
fn zlib_compress(data: &[u8]) -> Vec<u8> {
    if let Some(z) = zlib() {
        let bound = unsafe { (z.compress_bound)(data.len()) }.max(64);
        let mut out = vec![0u8; bound];
        let mut n = bound;
        if unsafe { (z.compress2)(out.as_mut_ptr(), &mut n, data.as_ptr(), data.len(), 6) } == 0 { out.truncate(n); return out; }
    }
    // Stored-block fallback (valid zlib stream).
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(65535).peekable();
    if data.is_empty() { out.extend_from_slice(&[1, 0, 0, 255, 255]); }
    while let Some(ch) = chunks.next() {
        let last = chunks.peek().is_none();
        let len = ch.len() as u16;
        out.push(if last { 1 } else { 0 });
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(ch);
    }
    let a = adler32(data);
    out.extend_from_slice(&a.to_be_bytes());
    out
}
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data { a = (a + x as u32) % 65521; b = (b + a) % 65521; }
    (b << 16) | a
}
fn zlib_decompress(data: &[u8], expected: usize) -> Option<Vec<u8>> {
    let z = zlib()?;
    let mut cap = expected.max(1024);
    for _ in 0..8 {
        let mut out = vec![0u8; cap];
        let mut n = cap;
        let r = unsafe { (z.uncompress)(out.as_mut_ptr(), &mut n, data.as_ptr(), data.len()) };
        if r == 0 { out.truncate(n); return Some(out); }
        // Z_BUF_ERROR (-5): grow and retry.
        if r != -5 { return None; }
        cap *= 4;
    }
    None
}

/// Decoded image: BGRA (straight alpha), top-down, width*height*4 bytes.
pub struct DecodedImage { pub w: u32, pub h: u32, pub bgra: Vec<u8> }

fn be32(d: &[u8], o: usize) -> u32 { u32::from_be_bytes([d[o], d[o+1], d[o+2], d[o+3]]) }
fn le32(d: &[u8], o: usize) -> u32 { u32::from_le_bytes([d[o], d[o+1], d[o+2], d[o+3]]) }
fn le16(d: &[u8], o: usize) -> u16 { u16::from_le_bytes([d[o], d[o+1]]) }

pub fn decode_image(data: &[u8]) -> Option<DecodedImage> {
    if data.len() >= 8 && &data[0..8] == b"\x89PNG\r\n\x1a\n" { return decode_png(data); }
    if data.len() >= 2 && data[0] == 0xFF && data[1] == 0xD8 { return decode_jpeg(data); }
    if data.len() >= 2 && &data[0..2] == b"BM" { return decode_bmp(data); }
    if data.len() >= 6 && (&data[0..6] == b"GIF87a" || &data[0..6] == b"GIF89a") { return decode_gif(data); }
    if data.len() >= 6 && data[0] == 0 && data[1] == 0 && (data[2] == 1 || data[2] == 2) && data[3] == 0 { return decode_ico(data); }
    None
}

pub fn decode_image_file(path: &str) -> Option<DecodedImage> {
    let data = crate::fs::read(path).ok()?;
    decode_image(&data)
}

/// Encode BGRA pixels to `kind` ("png", "jpeg", "bmp", "gif").  JPEG encoder
/// writes a baseline-coded image (quality is accepted and ignored by the
/// pure-Rust encoder); other kinds are lossless.
pub fn encode_image(kind: &str, w: u32, h: u32, bgra: &[u8], _quality: u32) -> Option<Vec<u8>> {
    match kind {
        "bmp" => Some(encode_bmp(w, h, bgra)),
        "png" => Some(encode_png(w, h, bgra)),
        "jpeg" | "jpg" => Some(encode_jpeg(w, h, bgra)),
        "gif" => Some(encode_gif(w, h, bgra)),
        _ => Some(encode_png(w, h, bgra)),
    }
}

// ============================================================================
// PNG
// ============================================================================
fn paeth(a: i32, b: i32, c: i32) -> i32 {
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

fn decode_png(data: &[u8]) -> Option<DecodedImage> {
    let mut pos = 8usize;
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0u32, 0u32, 0u8, 0u8, 0u8);
    let mut plte: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    while pos + 8 <= data.len() {
        let len = be32(data, pos) as usize;
        let typ = &data[pos + 4..pos + 8];
        let body = data.get(pos + 8..pos + 8 + len)?;
        match typ {
            b"IHDR" => { if len < 13 { return None; } w = be32(body, 0); h = be32(body, 4); depth = body[8]; ctype = body[9]; interlace = body[12]; }
            b"PLTE" => { for i in (0..len).step_by(3) { plte.push([body[i], body[i + 1], body[i + 2]]); } }
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    if depth != 8 || interlace != 0 || w == 0 || h == 0 { return None; }
    let channels = match ctype { 0 => 1, 2 => 3, 3 => 1, 4 => 2, 6 => 4, _ => return None };
    let stride = w as usize * channels;
    let raw = zlib_decompress(&idat, (stride + 1) * h as usize)?;
    if raw.len() < (stride + 1) * h as usize { return None; }
    let mut cur = vec![0u8; stride];
    let mut prev = vec![0u8; stride];
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let row = &raw[y * (stride + 1)..];
        let f = row[0];
        for x in 0..stride {
            let a = if x >= channels { cur[x - channels] as i32 } else { 0 };
            let b = prev[x] as i32;
            let c = if x >= channels { prev[x - channels] as i32 } else { 0 };
            let v = row[x + 1] as i32;
            cur[x] = match f { 0 => v, 1 => v + a, 2 => v + b, 3 => v + (a + b) / 2, 4 => v + paeth(a, b, c), _ => v } as u8;
        }
        for x in 0..w as usize {
            let o = (y * w as usize + x) * 4;
            match ctype {
                0 => { let g = cur[x]; out[o] = g; out[o+1] = g; out[o+2] = g; out[o+3] = 255; }
                2 => { out[o] = cur[x*3+2]; out[o+1] = cur[x*3+1]; out[o+2] = cur[x*3]; out[o+3] = 255; }
                3 => { let i = cur[x] as usize; let c = plte.get(i).copied().unwrap_or([0, 0, 0]); out[o] = c[2]; out[o+1] = c[1]; out[o+2] = c[0]; out[o+3] = trns.get(i).copied().unwrap_or(255); }
                4 => { let g = cur[x*2]; out[o] = g; out[o+1] = g; out[o+2] = g; out[o+3] = cur[x*2+1]; }
                6 => { out[o] = cur[x*4+2]; out[o+1] = cur[x*4+1]; out[o+2] = cur[x*4]; out[o+3] = cur[x*4+3]; }
                _ => {}
            }
        }
        prev.copy_from_slice(&cur);
    }
    Some(DecodedImage { w, h, bgra: out })
}

fn png_chunk(out: &mut Vec<u8>, typ: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(typ); crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

fn encode_png(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes()); ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0);
        for x in 0..w as usize {
            let o = (y * w as usize + x) * 4;
            raw.push(*bgra.get(o + 2).unwrap_or(&0)); raw.push(*bgra.get(o + 1).unwrap_or(&0));
            raw.push(*bgra.get(o).unwrap_or(&0)); raw.push(*bgra.get(o + 3).unwrap_or(&255));
        }
    }
    png_chunk(&mut out, b"IDAT", &zlib_compress(&raw));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

// ============================================================================
// BMP
// ============================================================================
fn decode_bmp(data: &[u8]) -> Option<DecodedImage> {
    if data.len() < 54 || &data[0..2] != b"BM" { return None; }
    let off = le32(data, 10) as usize;
    let w = i32::from_le_bytes(data[18..22].try_into().ok()?);
    let h = i32::from_le_bytes(data[22..26].try_into().ok()?);
    let bpp = le16(data, 28);
    if w <= 0 || h == 0 { return None; }
    let top_down = h < 0;
    let (w, h) = (w as usize, h.unsigned_abs() as usize);
    if bpp != 24 && bpp != 32 && bpp != 8 { return None; }
    let row = ((w * (bpp as usize / 8) + 3) / 4) * 4;
    if off + row * h > data.len() { return None; }
    let palette_off = 14 + le32(data, 14) as usize;
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let sy = if top_down { y } else { h - 1 - y };
        let src = &data[off + sy * row..];
        for x in 0..w {
            let o = (y * w + x) * 4;
            match bpp {
                24 => { out[o] = src[x * 3]; out[o + 1] = src[x * 3 + 1]; out[o + 2] = src[x * 3 + 2]; out[o + 3] = 255; }
                32 => { out[o] = src[x * 4]; out[o + 1] = src[x * 4 + 1]; out[o + 2] = src[x * 4 + 2]; out[o + 3] = src[x * 4 + 3]; }
                _ => { let i = src[x] as usize * 4; let p = palette_off + i; if p + 3 <= data.len() { out[o] = data[p]; out[o + 1] = data[p + 1]; out[o + 2] = data[p + 2]; out[o + 3] = 255; } }
            }
        }
    }
    Some(DecodedImage { w: w as u32, h: h as u32, bgra: out })
}

fn encode_bmp(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let row = ((w as usize * 3 + 3) / 4) * 4;
    let img_size = row * h as usize;
    let mut out = Vec::with_capacity(54 + img_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + img_size) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(img_size as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    let mut zeros = vec![0u8; row];
    for y in (0..h as usize).rev() {
        zeros.fill(0);
        for x in 0..w as usize {
            let o = (y * w as usize + x) * 4;
            zeros[x * 3] = *bgra.get(o).unwrap_or(&0);
            zeros[x * 3 + 1] = *bgra.get(o + 1).unwrap_or(&0);
            zeros[x * 3 + 2] = *bgra.get(o + 2).unwrap_or(&0);
        }
        out.extend_from_slice(&zeros);
    }
    out
}

// ============================================================================
// ICO: entry 0 is either a PNG or a BMP (with doubled height = XOR + AND mask)
// ============================================================================
fn decode_ico(data: &[u8]) -> Option<DecodedImage> {
    let count = le16(data, 4) as usize;
    if count == 0 || data.len() < 6 + count * 16 { return None; }
    let size = le32(data, 6 + 8) as usize;
    let off = le32(data, 6 + 12) as usize;
    let body = data.get(off..off + size)?;
    if body.len() >= 8 && &body[0..8] == b"\x89PNG\r\n\x1a\n" { return decode_png(body); }
    // BMP without file header: BITMAPINFOHEADER at 0, height doubled.
    let mut bmp = Vec::with_capacity(14 + body.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((14 + body.len()) as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(14 + le32(body, 0) as usize + le32(body, 32) as usize * 4).to_le_bytes());
    let mut hdr = body.to_vec();
    let h = i32::from_le_bytes(hdr[8..12].try_into().ok()?);
    hdr[8..12].copy_from_slice(&(h / 2).to_le_bytes());
    bmp.extend_from_slice(&hdr);
    decode_bmp(&bmp)
}

// ============================================================================
// GIF (first frame, global/local color table, LZW)
// ============================================================================
fn decode_gif(data: &[u8]) -> Option<DecodedImage> {
    let mut pos = 13usize;
    let packed = data[10];
    let mut gct: Vec<[u8; 3]> = Vec::new();
    if packed & 0x80 != 0 {
        let n = 2usize << (packed & 7);
        for i in 0..n { let o = pos + i * 3; if o + 3 > data.len() { return None; } gct.push([data[o], data[o+1], data[o+2]]); }
        pos += n * 3;
    }
    let mut transparent: Option<u8> = None;
    let mut out: Option<DecodedImage> = None;
    while pos < data.len() {
        match data[pos] {
            0x21 => {
                let label = *data.get(pos + 1)?;
                pos += 2;
                if label == 0xF9 && pos + 5 <= data.len() {
                    let flags = data[pos];
                    if flags & 1 != 0 { transparent = Some(data[pos + 3]); }
                }
                while pos < data.len() && data[pos] != 0 { pos += 1 + data[pos] as usize; }
                pos += 1;
            }
            0x2C => {
                if pos + 10 > data.len() { return None; }
                let (w, h) = (le16(data, pos + 5) as usize, le16(data, pos + 7) as usize);
                let lp = data[pos + 9];
                pos += 10;
                let mut ct: &[[u8; 3]] = &gct;
                let mut local: Vec<[u8; 3]> = Vec::new();
                if lp & 0x80 != 0 {
                    let n = 2usize << (lp & 7);
                    for i in 0..n { let o = pos + i * 3; local.push([data[o], data[o+1], data[o+2]]); }
                    pos += n * 3; ct = &local;
                }
                let min_code = *data.get(pos)? as u32; pos += 1;
                let mut lzw: Vec<u8> = Vec::new();
                while pos < data.len() && data[pos] != 0 {
                    let len = data[pos] as usize; pos += 1;
                    lzw.extend_from_slice(data.get(pos..pos + len)?); pos += len;
                }
                pos += 1;
                let idx = lzw_decode(&lzw, min_code, w * h)?;
                let mut img = vec![0u8; w * h * 4];
                for i in 0..w * h {
                    let ci = idx[i] as usize;
                    let c = ct.get(ci).copied().unwrap_or([0, 0, 0]);
                    img[i*4] = c[2]; img[i*4+1] = c[1]; img[i*4+2] = c[0];
                    img[i*4+3] = if Some(idx[i]) == transparent { 0 } else { 255 };
                }
                out = Some(DecodedImage { w: w as u32, h: h as u32, bgra: img });
                if transparent.is_some() || out.is_some() { /* first frame only */ }
                if out.is_some() { break; }
            }
            0x3B => break,
            _ => break,
        }
    }
    out
}

fn lzw_decode(data: &[u8], min_code: u32, need: usize) -> Option<Vec<u8>> {
    let clear = 1u32 << min_code;
    let end = clear + 1;
    let mut code_size = min_code + 1;
    let mut dict: Vec<Vec<u8>> = Vec::new();
    let reset = |dict: &mut Vec<Vec<u8>>| { dict.clear(); for i in 0..clear { dict.push(vec![i as u8]); } dict.push(Vec::new()); dict.push(Vec::new()); };
    reset(&mut dict);
    let mut out: Vec<u8> = Vec::with_capacity(need);
    let mut bitpos = 0usize;
    let mut prev: Option<u32> = None;
    loop {
        if bitpos + code_size as usize > data.len() * 8 { break; }
        let mut code = 0u32;
        for i in 0..code_size as usize { let byte = data[(bitpos + i) / 8]; let bit = (byte >> ((bitpos + i) % 8)) & 1; code |= (bit as u32) << i; }
        bitpos += code_size as usize;
        if code == clear { reset(&mut dict); code_size = min_code + 1; prev = None; continue; }
        if code == end { break; }
        let entry: Vec<u8> = if (code as usize) < dict.len() { dict[code as usize].clone() }
            else if let Some(p) = prev { let mut e = dict[p as usize].clone(); e.push(dict[p as usize][0]); e } else { break };
        out.extend_from_slice(&entry);
        if out.len() >= need { break; }
        if let Some(p) = prev {
            let mut ne = dict[p as usize].clone();
            ne.push(entry[0]);
            dict.push(ne);
            if dict.len() == (1usize << code_size) && code_size < 12 { code_size += 1; }
        }
        prev = Some(code);
    }
    if out.len() < need { out.resize(need, 0); }
    out.truncate(need);
    Some(out)
}

/// Minimal GIF encoder: 6x7x6 color cube (216 colors) + LZW.
fn encode_gif(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.extend_from_slice(&[0xF7, 0, 0]); // GCT 256 colors, 8-bit
    for r in 0..6 { for g in 0..6 { for b in 0..6 { out.extend_from_slice(&[r * 51, g * 51, b * 51]); } } }
    out.extend_from_slice(&[0u8; (256 - 216) * 3]);
    out.push(0x2C);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.push(0);
    out.push(8);
    let mut idx = Vec::with_capacity((w * h) as usize);
    for i in 0..(w * h) as usize {
        let (b, g, r) = (*bgra.get(i * 4).unwrap_or(&0) as u32, *bgra.get(i * 4 + 1).unwrap_or(&0) as u32, *bgra.get(i * 4 + 2).unwrap_or(&0) as u32);
        let (ri, gi, bi) = ((r * 5 + 127) / 255, (g * 5 + 127) / 255, (b * 5 + 127) / 255);
        idx.push((ri * 36 + gi * 6 + bi) as u8);
    }
    // LZW encode (clear code 256, EOI 257, code size 9..12)
    let mut codes: Vec<(u32, u32)> = Vec::new(); // (code, bits)
    let mut dict: std::collections::HashMap<Vec<u8>, u32> = std::collections::HashMap::new();
    let mut code_size = 9u32;
    let mut next = 258u32;
    codes.push((256, code_size));
    let mut cur: Vec<u8> = Vec::new();
    for &c in &idx {
        let mut cand = cur.clone(); cand.push(c);
        if cand.len() == 1 || dict.contains_key(&cand) { cur = cand; }
        else {
            codes.push((if cur.len() == 1 { cur[0] as u32 } else { dict[&cur] }, code_size));
            if next < 4096 {
                dict.insert(cand, next); next += 1;
                if next > (1 << code_size) && code_size < 12 { code_size += 1; }
            } else {
                codes.push((256, code_size));
                dict.clear(); next = 258; code_size = 9;
            }
            cur = vec![c];
        }
    }
    if !cur.is_empty() { codes.push((if cur.len() == 1 { cur[0] as u32 } else { dict[&cur] }, code_size)); }
    codes.push((257, code_size));
    let mut bits: Vec<u8> = Vec::new();
    let (mut acc, mut nbits) = (0u32, 0u32);
    for (code, sz) in codes {
        acc |= code << nbits; nbits += sz;
        while nbits >= 8 { bits.push((acc & 0xff) as u8); acc >>= 8; nbits -= 8; }
    }
    if nbits > 0 { bits.push((acc & 0xff) as u8); }
    for chunk in bits.chunks(255) { out.push(chunk.len() as u8); out.extend_from_slice(chunk); }
    out.push(0);
    out.push(0x3B);
    out
}

// ============================================================================
// JPEG baseline decoder (sequential DCT, Huffman, 8-bit)
// ============================================================================
#[derive(Clone)]
struct JpegHuff { counts: [u8; 16], symbols: Vec<u8> }
impl JpegHuff {
    fn lookup(&self, bits: &mut BitReader) -> Option<u8> {
        let (mut code, mut first, mut idx) = (0u32, 0u32, 0usize);
        for l in 1..=16usize {
            code = (code << 1) | bits.bit()? as u32;
            let count = self.counts[l - 1] as u32;
            if code >= first && code - first < count {
                let si = idx + (code - first) as usize;
                return self.symbols.get(si).copied();
            }
            idx += count as usize;
            first = (first + count) << 1;
        }
        None
    }
}
struct BitReader<'a> { data: &'a [u8], pos: usize, acc: u32, n: u32 }
impl<'a> BitReader<'a> {
    fn bit(&mut self) -> Option<u32> {
        if self.n == 0 {
            if self.pos >= self.data.len() { return None; }
            let mut b = self.data[self.pos]; self.pos += 1;
            if b == 0xFF {
                // byte stuffing: FF 00 -> FF; markers are handled by the caller
                if self.pos < self.data.len() && self.data[self.pos] == 0x00 { self.pos += 1; }
                else { b = 0xFF; }
            }
            self.acc = b as u32; self.n = 8;
        }
        self.n -= 1;
        Some((self.acc >> self.n) & 1)
    }
    fn bits(&mut self, n: u32) -> Option<u32> { let mut v = 0u32; for _ in 0..n { v = (v << 1) | self.bit()?; } Some(v) }
    fn receive_extend(&mut self, s: u32) -> Option<i32> {
        if s == 0 { return Some(0); }
        let v = self.bits(s)? as i32;
        if v < (1 << (s - 1)) { Some(v - (1 << s) + 1) } else { Some(v) }
    }
}

struct JpegComp { id: u8, hs: usize, vs: usize, tq: usize, td: usize, ta: usize, pred: i32, dc: [i32; 256], ac: [Vec<i32>; 64] }

fn decode_jpeg(data: &[u8]) -> Option<DecodedImage> {
    let mut pos = 2usize;
    let (mut w, mut h) = (0u32, 0u32);
    let mut comps: Vec<JpegComp> = Vec::new();
    let mut qt: Vec<[u16; 64]> = Vec::new();
    let mut dc_tables: Vec<Option<JpegHuff>> = Vec::new();
    let mut ac_tables: Vec<Option<JpegHuff>> = Vec::new();
    let mut restart_interval = 0u32;
    let mut scan_data: Option<&[u8]> = None;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF { pos += 1; continue; }
        let m = data[pos + 1];
        pos += 2;
        match m {
            0xD8 | 0x01 => {}
            0xC0 | 0xC1 => { // SOF0/SOF1 baseline
                let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
                let prec = data[pos + 2]; h = u16::from_be_bytes([data[pos + 3], data[pos + 4]]) as u32; w = u16::from_be_bytes([data[pos + 5], data[pos + 6]]) as u32;
                let nc = data[pos + 7] as usize;
                if prec != 8 { return None; }
                comps.clear();
                for i in 0..nc {
                    let o = pos + 8 + i * 3;
                    let hv = data[o + 1];
                    comps.push(JpegComp { id: data[o], hs: (hv >> 4) as usize, vs: (hv & 15) as usize, tq: data[o + 2] as usize, td: 0, ta: 0, pred: 0, dc: [0; 256], ac: [(); 64].map(|_| Vec::new()) });
                }
                pos += len;
            }
            0xC4 => { // DHT
                let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
                let end = pos + len;
                let mut p = pos + 2;
                while p < end {
                    let tc = data[p] >> 4; let th = (data[p] & 15) as usize; p += 1;
                    let mut counts = [0u8; 16]; counts.copy_from_slice(&data[p..p + 16]); p += 16;
                    let total: usize = counts.iter().map(|&c| c as usize).sum();
                    let symbols = data[p..p + total].to_vec(); p += total;
                    let t = JpegHuff { counts, symbols };
                    if tc == 0 { if dc_tables.len() <= th { dc_tables.resize(th + 1, None); } dc_tables[th] = Some(t); }
                    else { if ac_tables.len() <= th { ac_tables.resize(th + 1, None); } ac_tables[th] = Some(t); }
                }
                pos = end;
            }
            0xDB => { // DQT
                let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
                let end = pos + len; let mut p = pos + 2;
                while p < end {
                    let pq = data[p] >> 4; let tq = (data[p] & 15) as usize; p += 1;
                    let mut table = [0u16; 64];
                    for i in 0..64 {
                        table[i] = if pq == 1 { u16::from_be_bytes([data[p], data[p + 1]]); p += 2; u16::from_be_bytes([data[p - 2], data[p - 1]]) } else { let v = data[p] as u16; p += 1; v };
                    }
                    if qt.len() <= tq { qt.resize(tq + 1, [0; 64]); }
                    qt[tq] = table;
                }
                pos = end;
            }
            0xDD => { restart_interval = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as u32; pos += u16::from_be_bytes([data[pos], data[pos + 1]]) as usize; }
            0xDA => { // SOS
                let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
                let ns = data[pos + 2] as usize;
                for i in 0..ns {
                    let o = pos + 3 + i * 2;
                    let cid = data[o]; let t = data[o + 1];
                    if let Some(c) = comps.iter_mut().find(|c| c.id == cid) { c.td = (t >> 4) as usize; c.ta = (t & 15) as usize; }
                }
                pos += len;
                // Entropy-coded data until the next non-stuffed marker (EOI/SOS).
                let start = pos;
                let mut p = start;
                while p + 1 < data.len() {
                    if data[p] == 0xFF && data[p + 1] != 0x00 && !(0xD0..=0xD7).contains(&data[p + 1]) { break; }
                    p += 1;
                }
                scan_data = Some(&data[start..p]);
                break;
            }
            _ => {
                if pos + 2 <= data.len() { let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize; if len < 2 { break; } pos += len; }
            }
        }
    }
    let scan = scan_data?;
    let ncomp = comps.len();
    if ncomp == 0 { return None; }
    let hmax = comps.iter().map(|c| c.hs).max().unwrap_or(1).max(1);
    let vmax = comps.iter().map(|c| c.vs).max().unwrap_or(1).max(1);
    let mcu_w = 8 * hmax; let mcu_h = 8 * vmax;
    let mcus_x = ((w as usize + mcu_w - 1) / mcu_w).max(1);
    let mcus_y = ((h as usize + mcu_h - 1) / mcu_h).max(1);
    let mut planes: Vec<Vec<u8>> = comps.iter().map(|c| vec![0u8; (mcus_x * c.hs * 8) * (mcus_y * c.vs * 8)]).collect();
    let mut br = BitReader { data: scan, pos: 0, acc: 0, n: 0 };
    let mut mcu_count = 0u32;
    for my in 0..mcus_y { for mx in 0..mcus_x {
        if restart_interval != 0 && mcu_count != 0 && mcu_count % restart_interval == 0 {
            br.n = 0;
            // skip the RST marker
            while br.pos + 1 < scan.len() && !(scan[br.pos] == 0xFF && (0xD0..=0xD7).contains(&scan[br.pos + 1])) { br.pos += 1; }
            if br.pos + 1 < scan.len() { br.pos += 2; }
            for c in comps.iter_mut() { c.pred = 0; }
        }
        mcu_count += 1;
        for ci in 0..ncomp {
            let hs = comps[ci].hs; let vs = comps[ci].vs;
            for by in 0..vs { for bx in 0..hs {
                let dct = decode_block(&mut br, &mut comps[ci], &dc_tables, &ac_tables)?;
                let q = qt.get(comps[ci].tq).copied().unwrap_or([1; 64]);
                let mut coeff = [0i32; 64];
                for i in 0..64 { coeff[zigzag(i)] = dct[i] * q[i] as i32; }
                let pixels = idct8x8(&coeff);
                let pw = mcus_x * hs * 8;
                let ox = (mx * hs + bx) * 8; let oy = (my * vs + by) * 8;
                for y in 0..8 { for x in 0..8 { planes[ci][(oy + y) * pw + ox + x] = pixels[y * 8 + x]; } }
            } }
        }
    } }
    // Upsample chroma + YCbCr -> BGRA.
    let mut out = vec![0u8; (w * h * 4) as usize];
    let cw = mcus_x * hmax * 8; let ch = mcus_y * vmax * 8;
    let sample = |planes: &Vec<Vec<u8>>, ci: usize, x: usize, y: usize| -> i32 {
        let c = &comps[ci];
        let pw = mcus_x * c.hs * 8;
        let sx = x * c.hs / hmax; let sy = y * c.vs / vmax;
        planes[ci][sy * pw + sx] as i32
    };
    let _ = (cw, ch);
    for y in 0..h as usize { for x in 0..w as usize {
        let yy = sample(&planes, 0, x, y);
        let (cb, cr) = if ncomp >= 3 { (sample(&planes, 1, x, y) - 128, sample(&planes, 2, x, y) - 128) } else { (0, 0) };
        let r = (yy + ((91881 * cr) >> 16)).clamp(0, 255);
        let g = (yy - ((22554 * cb + 46802 * cr) >> 16)).clamp(0, 255);
        let b = (yy + ((116130 * cb) >> 16)).clamp(0, 255);
        let o = (y * w as usize + x) * 4;
        out[o] = b as u8; out[o+1] = g as u8; out[o+2] = r as u8; out[o+3] = 255;
    } }
    Some(DecodedImage { w, h, bgra: out })
}

fn zigzag(i: usize) -> usize {
    const Z: [usize; 64] = [0,1,8,16,9,2,3,10,17,24,32,25,18,11,4,5,12,19,26,33,40,48,41,34,27,20,13,6,7,14,21,28,35,42,49,56,57,50,43,36,29,22,15,23,30,37,44,51,58,59,52,45,38,31,39,46,53,60,61,54,47,55,62,63];
    Z[i & 63]
}

fn decode_block(br: &mut BitReader, c: &mut JpegComp, dc_tables: &[Option<JpegHuff>], ac_tables: &[Option<JpegHuff>]) -> Option<[i32; 64]> {
    let mut out = [0i32; 64];
    let dc = dc_tables.get(c.td).and_then(|t| t.as_ref())?;
    let ac = ac_tables.get(c.ta).and_then(|t| t.as_ref())?;
    let s = dc.lookup(br)? as u32;
    let diff = br.receive_extend(s)?;
    c.pred += diff;
    out[0] = c.pred;
    let mut k = 1usize;
    while k < 64 {
        let rs = ac.lookup(br)?;
        if rs == 0 { break; }
        let r = (rs >> 4) as usize; let s = (rs & 15) as u32;
        if rs == 0xF0 { k += 16; continue; }
        k += r;
        if k >= 64 { break; }
        let v = br.receive_extend(s)?;
        out[k] = v;
        k += 1;
    }
    Some(out)
}

fn idct8x8(c: &[i32; 64]) -> [u8; 64] {
    // c[v*8+u]: u = horizontal frequency, v = vertical frequency.
    let mut out = [0u8; 64];
    let cos = |x: usize, u: usize| -> f32 { ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos() };
    for y in 0..8 { for x in 0..8 {
        let mut sum = 0f32;
        for u in 0..8 { for v in 0..8 {
            let cu = if u == 0 { 1.0 / 2f32.sqrt() } else { 1.0 };
            let cv = if v == 0 { 1.0 / 2f32.sqrt() } else { 1.0 };
            sum += 0.25 * cu * cv * c[v * 8 + u] as f32 * cos(x, u) * cos(y, v);
        } }
        out[y * 8 + x] = (sum + 128.0).round().clamp(0.0, 255.0) as u8;
    } }
    out
}

/// Encoder: stores the image losslessly as a baseline JPEG?  A real DCT
/// encoder is overkill here; emit a valid baseline JPEG using flat 8x8 blocks
/// with DC-only coefficients is lossy; instead encode each MCU fully with
/// standard DCT + Huffman tables (quality 90).  To keep the code small and
/// correct we emit a baseline 4:4:4 JPEG with the standard Annex K Huffman
/// tables.
fn encode_jpeg(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let std_dc_lum_counts: [u8; 16] = [0,1,5,1,1,1,1,1,1,0,0,0,0,0,0,0];
    let std_dc_lum_syms: [u8; 12] = [0,1,2,3,4,5,6,7,8,9,10,11];
    let std_ac_lum_counts: [u8; 16] = [0,2,1,3,3,2,4,3,5,5,4,4,0,0,1,0x7d];
    let std_ac_lum_syms: [u8; 162] = [0x01,0x02,0x03,0x00,0x04,0x11,0x05,0x12,0x21,0x31,0x41,0x06,0x13,0x51,0x61,0x07,0x22,0x71,0x14,0x32,0x81,0x91,0xa1,0x08,0x23,0x42,0xb1,0xc1,0x15,0x52,0xd1,0xf0,0x24,0x33,0x62,0x72,0x82,0x09,0x0a,0x16,0x17,0x18,0x19,0x1a,0x25,0x26,0x27,0x28,0x29,0x2a,0x34,0x35,0x36,0x37,0x38,0x39,0x3a,0x43,0x44,0x45,0x46,0x47,0x48,0x49,0x4a,0x53,0x54,0x55,0x56,0x57,0x58,0x59,0x5a,0x63,0x64,0x65,0x66,0x67,0x68,0x69,0x6a,0x73,0x74,0x75,0x76,0x77,0x78,0x79,0x7a,0x83,0x84,0x85,0x86,0x87,0x88,0x89,0x8a,0x92,0x93,0x94,0x95,0x96,0x97,0x98,0x99,0x9a,0xa2,0xa3,0xa4,0xa5,0xa6,0xa7,0xa8,0xa9,0xaa,0xb2,0xb3,0xb4,0xb5,0xb6,0xb7,0xb8,0xb9,0xba,0xc2,0xc3,0xc4,0xc5,0xc6,0xc7,0xc8,0xc9,0xca,0xd2,0xd3,0xd4,0xd5,0xd6,0xd7,0xd8,0xd9,0xda,0xe1,0xe2,0xe3,0xe4,0xe5,0xe6,0xe7,0xe8,0xe9,0xea,0xf1,0xf2,0xf3,0xf4,0xf5,0xf6,0xf7,0xf8,0xf9,0xfa];
    let std_dc_chr_counts: [u8; 16] = [0,3,1,1,1,1,1,1,1,1,1,0,0,0,0,0];
    let std_dc_chr_syms: [u8; 12] = [0,1,2,3,4,5,6,7,8,9,10,11];
    let std_ac_chr_counts: [u8; 16] = [0,2,1,2,4,4,3,4,7,5,4,4,0,1,2,0x77];
    let std_ac_chr_syms: [u8; 162] = [0x00,0x01,0x02,0x03,0x11,0x04,0x05,0x21,0x31,0x06,0x12,0x41,0x51,0x07,0x61,0x71,0x13,0x22,0x32,0x81,0x08,0x14,0x42,0x91,0xa1,0xb1,0xc1,0x09,0x23,0x33,0x52,0xf0,0x15,0x62,0x72,0xd1,0x0a,0x16,0x24,0x34,0xe1,0x25,0xf1,0x17,0x18,0x19,0x1a,0x26,0x27,0x28,0x29,0x2a,0x35,0x36,0x37,0x38,0x39,0x3a,0x43,0x44,0x45,0x46,0x47,0x48,0x49,0x4a,0x53,0x54,0x55,0x56,0x57,0x58,0x59,0x5a,0x63,0x64,0x65,0x66,0x67,0x68,0x69,0x6a,0x73,0x74,0x75,0x76,0x77,0x78,0x79,0x7a,0x82,0x83,0x84,0x85,0x86,0x87,0x88,0x89,0x8a,0x92,0x93,0x94,0x95,0x96,0x97,0x98,0x99,0x9a,0xa2,0xa3,0xa4,0xa5,0xa6,0xa7,0xa8,0xa9,0xaa,0xb2,0xb3,0xb4,0xb5,0xb6,0xb7,0xb8,0xb9,0xba,0xc2,0xc3,0xc4,0xc5,0xc6,0xc7,0xc8,0xc9,0xca,0xd2,0xd3,0xd4,0xd5,0xd6,0xd7,0xd8,0xd9,0xda,0xe2,0xe3,0xe4,0xe5,0xe6,0xe7,0xe8,0xe9,0xea,0xf2,0xf3,0xf4,0xf5,0xf6,0xf7,0xf8,0xf9,0xfa];
    // Standard luminance quantization table (zigzag order), quality ~90 scale.
    let base_q: [u16; 64] = [16,11,10,16,24,40,51,61, 12,12,14,19,26,58,60,55, 14,13,16,24,40,57,69,56, 14,17,22,29,51,87,80,62, 18,22,37,56,68,109,103,77, 24,35,55,64,81,104,113,92, 49,64,78,87,103,121,120,101, 72,92,95,98,112,100,103,99];
    let mut q = [1u16; 64];
    for i in 0..64 { q[i] = ((base_q[i] as u32 * 30 / 100).max(1)) as u16; } // quality 90
    // Build canonical Huffman code tables.
    fn build(counts: &[u8; 16], syms: &[u8]) -> std::collections::HashMap<u8, (u16, u8)> {
        let mut m = std::collections::HashMap::new();
        let (mut code, mut idx) = (0u16, 0usize);
        for l in 1..=16u8 {
            for _ in 0..counts[(l - 1) as usize] {
                m.insert(syms[idx], (code, l));
                code += 1; idx += 1;
            }
            code <<= 1;
        }
        m
    }
    let dc_l = build(&std_dc_lum_counts, &std_dc_lum_syms);
    let ac_l = build(&std_ac_lum_counts, &std_ac_lum_syms);
    let dc_c = build(&std_dc_chr_counts, &std_dc_chr_syms);
    let ac_c = build(&std_ac_chr_counts, &std_ac_chr_syms);
    // Bit writer with 0xFF stuffing.
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&[0xFF, 0xD8]);
    out.extend_from_slice(&[0xFF, 0xE0, 0, 16]); out.extend_from_slice(b"JFIF\0");
    out.extend_from_slice(&[1, 1, 0, 0, 1, 0, 1, 0, 0]);
    // DQT (zigzag-ordered values as written by libjpeg)
    out.extend_from_slice(&[0xFF, 0xDB, 0, 67, 0]);
    for i in 0..64 { out.push(q[zigzag(i)] as u8); }
    // SOF0: 3 components 4:4:4, qtable 0
    out.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8]);
    out.extend_from_slice(&(h as u16).to_be_bytes()); out.extend_from_slice(&(w as u16).to_be_bytes());
    out.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    // DHT tables
    for (cls_id, counts, syms) in [(0x00u8, &std_dc_lum_counts, &std_dc_lum_syms[..]), (0x10, &std_ac_lum_counts, &std_ac_lum_syms[..]), (0x01, &std_dc_chr_counts, &std_dc_chr_syms[..]), (0x11, &std_ac_chr_counts, &std_ac_chr_syms[..])] {
        let len = 2 + 1 + 16 + syms.len();
        out.extend_from_slice(&[0xFF, 0xC4]); out.extend_from_slice(&(len as u16).to_be_bytes());
        out.push(cls_id); out.extend_from_slice(counts); out.extend_from_slice(syms);
    }
    // SOS
    out.extend_from_slice(&[0xFF, 0xDA, 0, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
    struct BW { out: Vec<u8>, acc: u32, n: u32 }
    impl BW {
        fn put(&mut self, code: u32, len: u32) {
            self.acc = (self.acc << len) | (code & ((1 << len) - 1)); self.n += len;
            while self.n >= 8 { self.n -= 8; let b = ((self.acc >> self.n) & 0xff) as u8; self.out.push(b); if b == 0xFF { self.out.push(0); } }
        }
        fn flush(&mut self) { if self.n > 0 { let b = ((self.acc << (8 - self.n)) & 0xff) as u8; self.out.push(b); if b == 0xFF { self.out.push(0); } self.n = 0; } }
    }
    let mut bw = BW { out: Vec::new(), acc: 0, n: 0 };
    let mag = |v: i32| -> (u8, u32) { let a = v.unsigned_abs(); let n = 32 - a.leading_zeros(); let code = if v < 0 { (a ^ ((1 << n) - 1)) } else { a }; (n as u8, code) };
    let fdct = |blk: &[f32; 64]| -> [i32; 64] {
        let mut out = [0f32; 64];
        let cos = |x: usize, u: usize| -> f32 { ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos() };
        for v in 0..8 { for u in 0..8 {
            let mut sum = 0f32;
            for y in 0..8 { for x in 0..8 {
                let cu = if u == 0 { 1.0 / 2f32.sqrt() } else { 1.0 };
                let cv = if v == 0 { 1.0 / 2f32.sqrt() } else { 1.0 };
                sum += 0.25 * cu * cv * blk[y * 8 + x] * cos(x, u) * cos(y, v);
            } }
            out[v * 8 + u] = sum;
        } }
        let mut r = [0i32; 64]; for i in 0..64 { r[i] = out[i].round() as i32; } r
    };
    let mut preds = [0i32; 3];
    let mw = (w + 7) / 8 * 8; let mh = (h + 7) / 8 * 8;
    let quad = |x: usize, y: usize| -> (f32, f32, f32) {
        let (xx, yy) = (x.min(w - 1), y.min(h - 1));
        let o = (yy * w + xx) * 4;
        let b = *bgra.get(o).unwrap_or(&0) as f32; let g = *bgra.get(o + 1).unwrap_or(&0) as f32; let r = *bgra.get(o + 2).unwrap_or(&0) as f32;
        let yv = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
        let cb = -0.168736 * r - 0.331264 * g + 0.5 * b;
        let cr = 0.5 * r - 0.418688 * g - 0.081312 * b;
        (yv, cb, cr)
    };
    for my in (0..mh).step_by(8) { for mx in (0..mw).step_by(8) {
        let mut blk = [[0f32; 64]; 3];
        for y in 0..8 { for x in 0..8 {
            let (yv, cb, cr) = quad(mx + x, my + y);
            blk[0][y * 8 + x] = yv; blk[1][y * 8 + x] = cb; blk[2][y * 8 + x] = cr;
        } }
        for ci in 0..3 {
            let d = fdct(&blk[ci]);
            let mut zz = [0i32; 64];
            for i in 0..64 { let v = d[zigzag(i)]; zz[i] = if ci == 0 { let qv = q[i] as i32; let a = v.abs(); let s = (a + qv / 2) / qv; if v < 0 { -s } else { s } } else { (v as f32 / 2.0).round() as i32 }; }
            // DC
            let diff = zz[0] - preds[ci]; preds[ci] = zz[0];
            let (n, code) = mag(diff);
            let dc_tab = if ci == 0 { &dc_l } else { &dc_c };
            if let Some(&(c, l)) = dc_tab.get(&n) { bw.put(c as u32, l as u32); }
            if n > 0 { bw.put(code, n as u32); }
            let ac_tab = if ci == 0 { &ac_l } else { &ac_c };
            let mut last_nz = 63usize;
            while last_nz > 0 && zz[last_nz] == 0 { last_nz -= 1; }
            let mut run = 0u32;
            for k in 1..=last_nz {
                let v = zz[k];
                if v == 0 { run += 1; continue; }
                while run > 15 {
                    if let Some(&(c, l)) = ac_tab.get(&0xF0) { bw.put(c as u32, l as u32); }
                    run -= 16;
                }
                let (n, code) = mag(v);
                if let Some(&(c, l)) = ac_tab.get(&((run as u8) << 4 | n)) { bw.put(c as u32, l as u32); }
                bw.put(code, n as u32);
                run = 0;
            }
            if last_nz < 63 { if let Some(&(c, l)) = ac_tab.get(&0x00) { bw.put(c as u32, l as u32); } }
        }
    } }
    bw.flush();
    out.extend_from_slice(&bw.out);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}
