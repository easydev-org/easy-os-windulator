//! P3.1 Windows Imaging Component (windowscodecs.dll) — a real software WIC
//! stack over the host image codecs in `windulator_sys::codec` (gdk-pixbuf for
//! PNG/JPEG/GIF/TIFF/WebP/ICO; pure-Rust BMP fallback).
//!
//! Implemented COM objects (official vtable order from wincodec.h):
//!   IWICImagingFactory (28 slots), IWICStream (18), IWICBitmapDecoder (14),
//!   IWICBitmapFrameDecode (11), IWICBitmap (11), IWICBitmapLock (7),
//!   IWICFormatConverter (10), IWICBitmapScaler (9), IWICBitmapEncoder (13),
//!   IWICBitmapFrameEncode (14).
//! Images are stored as top-down BGRA (straight alpha) in `ImageData`.
//!
//! Class factory: `CoCreateInstance(CLSID_WICImagingFactory, ...)` creates an
//! IWICImagingFactory via `wic_create_factory` (hooked from com.rs).

use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

pub(crate) struct WicObj {
    vtbl: *const usize,
    refs: AtomicU32,
    kind: u32,
    data: *mut c_void,
}
impl WicObj {
    fn new(vtbl: *const usize, kind: u32, data: *mut c_void) -> *mut WicObj {
        Box::into_raw(Box::new(WicObj { vtbl, refs: AtomicU32::new(1), kind, data }))
    }
}
unsafe impl Send for WicObj {}
unsafe impl Sync for WicObj {}

const K_FACTORY: u32 = 1;
const K_STREAM: u32 = 2;
const K_DECODER: u32 = 3;
const K_FRAME_DECODE: u32 = 4;
const K_BITMAP: u32 = 5;
const K_LOCK: u32 = 6;
const K_CONVERTER: u32 = 7;
const K_SCALER: u32 = 8;
const K_ENCODER: u32 = 9;
const K_FRAME_ENCODE: u32 = 10;
const K_CLIPPER: u32 = 11;
const K_FLIPROTATOR: u32 = 12;
const K_COLOR_CONTEXT: u32 = 13;
const K_METADATA_READER: u32 = 14;

// GUIDs (Pascal layout compared as 4+4+8 raw bytes from the caller's pointer).
const IID_IWIC_IMAGING_FACTORY: [u8; 16] = [0xa9,0xc8,0x5e,0xec, 0x95,0xc3, 0x14,0x43, 0x9c,0x77,0x54,0xd7,0xa9,0x35,0xff,0x70];
const IID_IWIC_STREAM: [u8; 16] = [0x60,0xf8,0x5f,0x13, 0xb7,0x22, 0xdf,0x4d, 0xb0,0xf6,0x21,0x8f,0x4f,0x29,0x9a,0x43];
const IID_IWIC_BITMAP_DECODER: [u8; 16] = [0xe7,0xe9,0xdd,0x9e, 0xee,0x8d, 0xea,0x47, 0x99,0xdf,0xe6,0xfa,0xf2,0xed,0x44,0xbf];
const IID_IWIC_FRAME_DECODE: [u8; 16] = [0x1b,0x81,0x16,0x3b, 0x43,0x6a, 0xc9,0x4e, 0xa8,0x13,0x3d,0x93,0x0c,0x13,0xb9,0x40];
const IID_IWIC_BITMAP: [u8; 16] = [0x21,0x01,0x00,0x00, 0xf2,0xa8, 0x77,0x48, 0xba,0x0a,0xfd,0x2b,0x66,0x45,0xfb,0x94];
const IID_IWIC_BITMAP_LOCK: [u8; 16] = [0x04,0x01,0x00,0x00, 0xf2,0xa8, 0x77,0x48, 0xba,0x0a,0xfd,0x2b,0x66,0x45,0xfb,0x94];
const IID_IWIC_FORMAT_CONVERTER: [u8; 16] = [0x01,0x03,0x00,0x00, 0xf2,0xa8, 0x77,0x48, 0xba,0x0a,0xfd,0x2b,0x66,0x45,0xfb,0x94];
const IID_IWIC_BITMAP_SCALER: [u8; 16] = [0x02,0x03,0x00,0x00, 0xf2,0xa8, 0x77,0x48, 0xba,0x0a,0xfd,0x2b,0x66,0x45,0xfb,0x94];
const IID_IWIC_BITMAP_ENCODER: [u8; 16] = [0x03,0x01,0x00,0x00, 0xf2,0xa8, 0x77,0x48, 0xba,0x0a,0xfd,0x2b,0x66,0x45,0xfb,0x94];
const IID_IWIC_FRAME_ENCODE: [u8; 16] = [0x05,0x01,0x00,0x00, 0xf2,0xa8, 0x77,0x48, 0xba,0x0a,0xfd,0x2b,0x66,0x45,0xfb,0x94];
const IID_IUNKNOWN: [u8; 16] = [0,0,0,0, 0,0, 0,0, 0xc0,0,0,0,0,0,0,0x46];
// IID_IWICBitmapClipper {e4fbcf03-223d-4e81-9333-d635556dd1b5}
const IID_IWIC_BITMAP_CLIPPER: [u8; 16] = [0x03,0xcf,0xfb,0xe4, 0x3d,0x22, 0x81,0x4e, 0x93,0x33,0xd6,0x35,0x55,0x6d,0xd1,0xb5];
// IID_IWICBitmapFlipRotator {5009834f-2d6a-41ce-9e1b-17c5aff7a782}
const IID_IWIC_BITMAP_FLIP_ROTATOR: [u8; 16] = [0x4f,0x83,0x09,0x50, 0x6a,0x2d, 0xce,0x41, 0x9e,0x1b,0x17,0xc5,0xaf,0xf7,0xa7,0x82];
// IID_IWICColorContext {3c613a02-34b2-44ea-9a7c-45aea9c6fd6d}
const IID_IWIC_COLOR_CONTEXT: [u8; 16] = [0x02,0x3a,0x61,0x3c, 0xb2,0x34, 0xea,0x44, 0x9a,0x7c,0x45,0xae,0xa9,0xc6,0xfd,0x6d];
// IID_IWICMetadataQueryReader {30989668-e1c9-4597-b395-458eedb808df}
const IID_IWIC_METADATA_QUERY_READER: [u8; 16] = [0x68,0x96,0x98,0x30, 0xc9,0xe1, 0x97,0x45, 0xb3,0x95,0x45,0x8e,0xed,0xb8,0x08,0xdf];

const GUID_PIX_24BPP_BGR: [u8; 16] = [0x24,0xc3,0xdd,0x6f, 0x03,0x4e, 0xfe,0x4b, 0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x0c];
const GUID_PIX_32BPP_BGRA: [u8; 16] = [0x24,0xc3,0xdd,0x6f, 0x03,0x4e, 0xfe,0x4b, 0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x0f];
const GUID_PIX_32BPP_BGR: [u8; 16] = [0x24,0xc3,0xdd,0x6f, 0x03,0x4e, 0xfe,0x4b, 0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x0e];
const GUID_PIX_32BPP_RGBA: [u8; 16] = [0x2d,0xad,0xc7,0xf5, 0x8d,0x6a, 0xdd,0x43, 0xa7,0xa8,0xa2,0x99,0x35,0x26,0x1a,0xe9];
const GUID_PIX_32BPP_PBGRA: [u8; 16] = [0x24,0xc3,0xdd,0x6f, 0x03,0x4e, 0xfe,0x4b, 0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x10];
const GUID_PIX_8BPP: [u8; 16] = [0x24,0xc3,0xdd,0x6f, 0x03,0x4e, 0xfe,0x4b, 0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x04];
const GUID_PIX_24BPP_RGB: [u8; 16] = [0x24,0xc3,0xdd,0x6f, 0x03,0x4e, 0xfe,0x4b, 0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x0d];
const GUID_PIX_16BPP_GRAY: [u8; 16] = [0x24,0xc3,0xdd,0x6f, 0x03,0x4e, 0xfe,0x4b, 0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x11];

const GUID_CF_PNG: [u8; 16] = [0xf4,0x7a,0x7c,0x1b, 0x71,0x3f, 0x3c,0x47, 0xbb,0xcd,0x61,0x37,0x42,0x5f,0xae,0xaf];
const GUID_CF_JPEG: [u8; 16] = [0xaa,0xa5,0xe4,0x19, 0x62,0x56, 0xc5,0x4f, 0xa0,0xc0,0x17,0x58,0x02,0x8e,0x10,0x57];
const GUID_CF_BMP: [u8; 16] = [0x7e,0xd8,0xf1,0x0a, 0xfe,0xfc, 0x88,0x41, 0xbd,0xeb,0xa7,0x90,0x64,0x71,0xcb,0xe3];
const GUID_CF_GIF: [u8; 16] = [0x01,0x56,0x8a,0x1f, 0x4d,0x7d, 0xbd,0x4c, 0x9c,0x82,0x1b,0xc8,0xd4,0xee,0xb9,0xa5];
const GUID_CF_TIFF: [u8; 16] = [0x6b,0x47,0x6f,0x16, 0x6f,0x55, 0x44,0x4b, 0x9b,0x86,0xe7,0x10,0x27,0x1a,0x6c,0x7a];

fn guid_eq(a: *const u8, b: &[u8; 16]) -> bool {
    if a.is_null() { return false; }
    unsafe { core::slice::from_raw_parts(a, 16) == b }
}
fn guid_is(a: *const u8, b: &[u8; 16]) -> bool { guid_eq(a, b) }

/// Pixel data of a WIC source (decoded frame, bitmap, converter, scaler).
#[derive(Clone)]
pub(crate) struct ImageData {
    pub w: u32,
    pub h: u32,
    /// Format GUID (raw 16 bytes of the WIC pixel format GUID).
    pub fmt: [u8; 16],
    /// BGRA, row-major top-down, 4 bytes per pixel.
    pub bgra: Vec<u8>,
    pub dpi_x: f32,
    pub dpi_y: f32,
    /// Raw container bytes + format for metadata queries (PNG/JPEG dimensions etc.)
    pub raw: Vec<u8>,
    pub container: [u8; 16],
}

impl ImageData {
    /// Output bytes for the current pixel format.
    fn convert(&self, out_fmt: &[u8; 16]) -> Option<Vec<u8>> {
        let n = (self.w * self.h) as usize;
        if *out_fmt == GUID_PIX_32BPP_BGRA || *out_fmt == GUID_PIX_32BPP_BGR || *out_fmt == GUID_PIX_32BPP_RGBA {
            let mut v = vec![0u8; n * 4];
            if *out_fmt == GUID_PIX_32BPP_RGBA {
                for i in 0..n { v[i*4] = self.bgra[i*4+2]; v[i*4+1] = self.bgra[i*4+1]; v[i*4+2] = self.bgra[i*4]; v[i*4+3] = self.bgra[i*4+3]; }
            } else {
                v.copy_from_slice(&self.bgra[..n*4]);
                if *out_fmt == GUID_PIX_32BPP_BGR { for i in 0..n { v[i*4+3] = 255; } }
            }
            Some(v)
        } else if *out_fmt == GUID_PIX_24BPP_BGR || *out_fmt == GUID_PIX_24BPP_RGB {
            let mut v = vec![0u8; n * 3];
            for i in 0..n {
                if *out_fmt == GUID_PIX_24BPP_BGR { v[i*3] = self.bgra[i*4]; v[i*3+1] = self.bgra[i*4+1]; v[i*3+2] = self.bgra[i*4+2]; }
                else { v[i*3] = self.bgra[i*4+2]; v[i*3+1] = self.bgra[i*4+1]; v[i*3+2] = self.bgra[i*4]; }
            }
            Some(v)
        } else if *out_fmt == GUID_PIX_8BPP || *out_fmt == GUID_PIX_16BPP_GRAY {
            None
        } else { None }
    }
    fn bpp(fmt: &[u8; 16]) -> u32 {
        if *fmt == GUID_PIX_32BPP_BGRA || *fmt == GUID_PIX_32BPP_BGR || *fmt == GUID_PIX_32BPP_RGBA || *fmt == GUID_PIX_32BPP_PBGRA { 32 }
        else if *fmt == GUID_PIX_24BPP_BGR || *fmt == GUID_PIX_24BPP_RGB { 24 } else { 32 }
    }
    fn stride(&self, fmt: &[u8; 16]) -> u32 { (self.w * Self::bpp(fmt) / 8 + 3) & !3 }
    /// Bytes starting at (x,y) of size (cw,ch), in `out_fmt`.
    fn copy_pixels(&self, x: u32, y: u32, cw: u32, ch: u32, out_fmt: &[u8; 16], stride: u32, buf: &mut [u8]) -> i32 {
        if x + cw > self.w || y + ch > self.h { return 0x8007_0057u32 as i32; }
        let sub = ImageData { w: cw, h: ch, fmt: self.fmt, dpi_x: self.dpi_x, dpi_y: self.dpi_y, raw: Vec::new(), container: self.container,
            bgra: { let mut v = Vec::with_capacity((cw * ch * 4) as usize);
                for row in 0..ch as usize { let s = ((y as usize + row) * self.w as usize + x as usize) * 4; v.extend_from_slice(&self.bgra[s..s + (cw as usize) * 4]); }
                v } };
        let Some(conv) = sub.convert(out_fmt) else { return 0x8000_4005u32 as i32; };
        let row_bytes = (cw * Self::bpp(out_fmt) / 8) as usize;
        let st = stride as usize;
        for row in 0..ch as usize {
            if row * st + row_bytes > buf.len() { return 0x8007_0057u32 as i32; }
            buf[row * st..row * st + row_bytes].copy_from_slice(&conv[row * row_bytes..(row + 1) * row_bytes]);
        }
        0
    }
}

#[derive(Clone)]
struct Stream { data: Vec<u8>, pos: usize, dirty: bool, filename: Option<String> }
struct Decoder { img: Option<ImageData>, container: [u8; 16], stream: *mut WicObj, snapshot: Vec<u8> }
struct Bitmap { img: ImageData }
struct Converter { src: *mut WicObj, img: Option<ImageData>, out_fmt: [u8; 16] }
struct Scaler { src: *mut WicObj, img: Option<ImageData>, w: u32, h: u32 }
struct Encoder { container: [u8; 16], stream: *mut WicObj }
struct FrameEncode { enc: *mut WicObj, w: u32, h: u32, fmt: [u8; 16], pixels: Option<Vec<u8>>, committed: bool }
struct Lock { w: u32, h: u32, stride: u32, fmt: [u8; 16], data: Vec<u8> }
struct Clipper { src: *mut WicObj, img: Option<ImageData> }
struct FlipRotator { src: *mut WicObj, img: Option<ImageData> }
struct ColorContext { bytes: Vec<u8>, kind: u32 }
struct MetadataReader { img: ImageData }

// ---- common IUnknown ---------------------------------------------------------
extern "win64" fn wic_qi(this: *mut WicObj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if this.is_null() || riid.is_null() || out.is_null() { return 0x8007_0057u32 as i32; }
    let ok = if guid_is(riid, &IID_IUNKNOWN) { true } else {
        match unsafe { (*this).kind } {
            K_FACTORY => guid_is(riid, &IID_IWIC_IMAGING_FACTORY),
            K_STREAM => guid_is(riid, &IID_IWIC_STREAM),
            K_DECODER => guid_is(riid, &IID_IWIC_BITMAP_DECODER),
            K_FRAME_DECODE => guid_is(riid, &IID_IWIC_FRAME_DECODE),
            K_BITMAP => guid_is(riid, &IID_IWIC_BITMAP),
            K_LOCK => guid_is(riid, &IID_IWIC_BITMAP_LOCK),
            K_CONVERTER => guid_is(riid, &IID_IWIC_FORMAT_CONVERTER),
            K_SCALER => guid_is(riid, &IID_IWIC_BITMAP_SCALER),
            K_ENCODER => guid_is(riid, &IID_IWIC_BITMAP_ENCODER),
            K_FRAME_ENCODE => guid_is(riid, &IID_IWIC_FRAME_ENCODE),
            K_CLIPPER => guid_is(riid, &IID_IWIC_BITMAP_CLIPPER),
            K_FLIPROTATOR => guid_is(riid, &IID_IWIC_BITMAP_FLIP_ROTATOR),
            K_COLOR_CONTEXT => guid_is(riid, &IID_IWIC_COLOR_CONTEXT),
            K_METADATA_READER => guid_is(riid, &IID_IWIC_METADATA_QUERY_READER),
            _ => false,
        }
    };
    if ok { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = this as *mut c_void; } 0 }
    else { unsafe { *out = core::ptr::null_mut(); } 0x8000_4002u32 as i32 }
}
extern "win64" fn wic_addref(this: *mut WicObj) -> u32 { if this.is_null() { 0 } else { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } } }
extern "win64" fn wic_release(this: *mut WicObj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1 };
    if n == 0 {
        unsafe {
            let o = Box::from_raw(this);
            if !o.data.is_null() {
                match o.kind {
                    K_STREAM => drop(Box::from_raw(o.data as *mut Stream)),
                    K_DECODER => drop(Box::from_raw(o.data as *mut Decoder)),
                    K_FRAME_DECODE | K_BITMAP => drop(Box::from_raw(o.data as *mut ImageData)),
                    K_LOCK => drop(Box::from_raw(o.data as *mut Lock)),
                    K_CONVERTER => drop(Box::from_raw(o.data as *mut Converter)),
                    K_SCALER => drop(Box::from_raw(o.data as *mut Scaler)),
                    K_ENCODER => drop(Box::from_raw(o.data as *mut Encoder)),
                    K_FRAME_ENCODE => drop(Box::from_raw(o.data as *mut FrameEncode)),
                    K_CLIPPER => drop(Box::from_raw(o.data as *mut Clipper)),
                    K_FLIPROTATOR => drop(Box::from_raw(o.data as *mut FlipRotator)),
                    K_COLOR_CONTEXT => drop(Box::from_raw(o.data as *mut ColorContext)),
                    K_METADATA_READER => drop(Box::from_raw(o.data as *mut MetadataReader)),
                    _ => {}
                }
            }
        }
    }
    n
}

// ---- IWICImagingFactory (28 slots) ---------------------------------------------
extern "win64" fn fac_create_decoder_from_filename(_f: *mut WicObj, _fn: *const u16, _access: u32, _meta: *const u8, _opts: u32, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = core::ptr::null_mut(); }
    0x8000_4005u32 as i32 // E_NOTIMPL for filename path; the stream path is the supported one
}
extern "win64" fn fac_create_decoder_from_stream(this: *mut WicObj, stream: *mut WicObj, _meta: *const u8, _opts: u32, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { *out = core::ptr::null_mut(); }
    if stream.is_null() { return 0x8007_0057u32 as i32; }
    let kind = unsafe { (*stream).kind };
    if kind != K_STREAM { return 0x8000_4002u32 as i32; }
    let st = unsafe { &mut *((*stream).data as *mut Stream) };
    let data = st.data[st.pos.min(st.data.len())..].to_vec();
    let Some(img) = windulator_sys::codec::decode_image(&data) else { return 0x8898_2C20u32 as i32 /* WINCODEC_ERR_UNKNOWNIMAGEFORMAT */ };
    let container = if data.len() >= 8 && &data[0..8] == b"\x89PNG\r\n\x1a\n" { GUID_CF_PNG }
        else if data.len() >= 2 && &data[0..2] == [0xFF, 0xD8] { GUID_CF_JPEG }
        else if data.len() >= 2 && &data[0..2] == b"BM" { GUID_CF_BMP }
        else if data.len() >= 4 && &data[0..4] == b"GIF8" { GUID_CF_GIF } else { [0u8; 16] };
    let dec = Box::into_raw(Box::new(Decoder {
        img: Some(ImageData { w: img.w, h: img.h, fmt: GUID_PIX_32BPP_BGRA, bgra: img.bgra, dpi_x: 96.0, dpi_y: 96.0, raw: data.clone(), container }),
        container, stream, snapshot: Vec::new(),
    }));
    unsafe { (*dec).snapshot = data; }
    unsafe { (*stream).refs.fetch_add(1, Ordering::SeqCst); *out = WicObj::new(vt_decoder(), K_DECODER, dec as *mut c_void); }
    0
}
extern "win64" fn fac_create_encoder(this: *mut WicObj, container: *const u8, out: *mut *mut WicObj) -> i32 {
    if out.is_null() || container.is_null() { return 0x8007_0057u32 as i32; }
    let g = unsafe { core::slice::from_raw_parts(container, 16) };
    let mut c = [0u8; 16]; c.copy_from_slice(g);
    let enc = Box::into_raw(Box::new(Encoder { container: c, stream: core::ptr::null_mut() }));
    unsafe { *out = WicObj::new(vt_encoder(), K_ENCODER, enc as *mut c_void); }
    0
}
extern "win64" fn fac_create_stream(this: *mut WicObj, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let st = Box::into_raw(Box::new(Stream { data: Vec::new(), pos: 0, dirty: false, filename: None }));
    unsafe { *out = WicObj::new(vt_stream(), K_STREAM, st as *mut c_void); }
    0
}
extern "win64" fn fac_create_format_converter(this: *mut WicObj, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let c = Box::into_raw(Box::new(Converter { src: core::ptr::null_mut(), img: None, out_fmt: GUID_PIX_32BPP_BGRA }));
    unsafe { *out = WicObj::new(vt_converter(), K_CONVERTER, c as *mut c_void); }
    0
}
extern "win64" fn fac_create_bitmap_scaler(this: *mut WicObj, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let s = Box::into_raw(Box::new(Scaler { src: core::ptr::null_mut(), img: None, w: 0, h: 0 }));
    unsafe { *out = WicObj::new(vt_scaler(), K_SCALER, s as *mut c_void); }
    0
}
extern "win64" fn fac_create_bitmap_clipper(_f: *mut WicObj, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let c = Box::into_raw(Box::new(Clipper { src: core::ptr::null_mut(), img: None }));
    unsafe { *out = WicObj::new(vt_clipper(), K_CLIPPER, c as *mut c_void); }
    0
}
extern "win64" fn fac_create_bitmap_flip_rotator(_f: *mut WicObj, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let c = Box::into_raw(Box::new(FlipRotator { src: core::ptr::null_mut(), img: None }));
    unsafe { *out = WicObj::new(vt_flip_rotator(), K_FLIPROTATOR, c as *mut c_void); }
    0
}
extern "win64" fn fac_create_color_context(_f: *mut WicObj, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let c = Box::into_raw(Box::new(ColorContext { bytes: Vec::new(), kind: 0 }));
    unsafe { *out = WicObj::new(vt_color_context(), K_COLOR_CONTEXT, c as *mut c_void); }
    0
}
extern "win64" fn fac_create_bitmap(this: *mut WicObj, w: u32, h: u32, fmt: *const u8, mode: u32, out: *mut *mut WicObj) -> i32 {
    if out.is_null() || fmt.is_null() { return 0x8007_0057u32 as i32; }
    let _ = (mode,);
    let mut f = [0u8; 16]; f.copy_from_slice(unsafe { core::slice::from_raw_parts(fmt, 16) });
    let img = ImageData { w, h, fmt: f, bgra: vec![0u8; (w * h * 4) as usize], dpi_x: 96.0, dpi_y: 96.0, raw: Vec::new(), container: [0u8; 16] };
    unsafe { *out = WicObj::new(vt_bitmap(), K_BITMAP, Box::into_raw(Box::new(img)) as *mut c_void); }
    0
}
extern "win64" fn fac_create_bitmap_from_memory(this: *mut WicObj, w: u32, h: u32, stride: u32, size: u32, buf: *const u8, out: *mut *mut WicObj) -> i32 {
    if out.is_null() || buf.is_null() { return 0x8007_0057u32 as i32; }
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let s = y * stride as usize;
        if s + w as usize * 4 > size as usize { break; }
        bgra[y * w as usize * 4..(y + 1) * w as usize * 4].copy_from_slice(&unsafe { core::slice::from_raw_parts(buf.add(s), w as usize * 4) });
    }
    let img = ImageData { w, h, fmt: GUID_PIX_32BPP_BGRA, bgra, dpi_x: 96.0, dpi_y: 96.0, raw: Vec::new(), container: [0u8; 16] };
    unsafe { *out = WicObj::new(vt_bitmap(), K_BITMAP, Box::into_raw(Box::new(img)) as *mut c_void); }
    0
}
extern "win64" fn fac_create_bitmap_from_source(this: *mut WicObj, src: *mut WicObj, _opt: u32, out: *mut *mut WicObj) -> i32 {
    if out.is_null() || src.is_null() { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(src) else { return 0x8000_4005u32 as i32; };
    unsafe { *out = WicObj::new(vt_bitmap(), K_BITMAP, Box::into_raw(Box::new(img)) as *mut c_void); }
    0
}
extern "win64" fn fac_create_bitmap_from_hbitmap(_f: *mut WicObj, _hb: *mut c_void, _pal: *mut c_void, out: *mut *mut WicObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}
extern "win64" fn fac_create_bitmap_from_hicon(_f: *mut WicObj, _hi: *mut c_void, out: *mut *mut WicObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}
extern "win64" fn fac_noop2(_f: *mut WicObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn fac_noop3(_f: *mut WicObj, _a: *mut c_void, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn fac_noop4(_f: *mut WicObj, _a: *mut c_void, _b: *mut c_void, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }

extern "win64" fn vt_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![wic_qi as usize, wic_addref as usize, wic_release as usize];
        // 3 CreateDecoderFromFilename, 4 CreateDecoderFromStream, 5 CreateDecoderFromFileHandle
        v.push(fac_create_decoder_from_filename as usize);
        v.push(fac_create_decoder_from_stream as usize);
        v.push(fac_create_decoder_from_filename as usize); // file handle variant (unsupported)
        // 6 CreateComponentInfo, 7 CreateDecoder, 8 CreateEncoder
        v.push(fac_noop2 as usize);
        v.push(fac_noop2 as usize);
        v.push(fac_create_encoder as usize);
        // 9 CreatePalette, 10 CreateFormatConverter, 11 CreateBitmapScaler,
        // 12 CreateBitmapClipper, 13 CreateBitmapFlipRotator, 14 CreateStream
        v.push(fac_noop2 as usize);
        v.push(fac_create_format_converter as usize);
        v.push(fac_create_bitmap_scaler as usize);
        v.push(fac_create_bitmap_clipper as usize);
        v.push(fac_create_bitmap_flip_rotator as usize);
        v.push(fac_create_stream as usize);
        // 15 CreateColorContext, 16 CreateColorTransformer, 17 CreateBitmap
        v.push(fac_create_color_context as usize);
        v.push(fac_noop2 as usize);
        v.push(fac_create_bitmap as usize);
        // 18 CreateBitmapFromSource, 19 FromSourceRect, 20 FromMemory, 21 FromHBITMAP, 22 FromHICON
        v.push(fac_create_bitmap_from_source as usize);
        v.push(fac_noop4 as usize);
        v.push(fac_create_bitmap_from_memory as usize);
        v.push(fac_create_bitmap_from_hbitmap as usize);
        v.push(fac_create_bitmap_from_hicon as usize);
        // 23..27 component enumerators / fast metadata / query writers
        for _ in 0..5 { v.push(fac_noop3 as usize); }
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICStream (18 slots) ------------------------------------------------------
struct WicStreamVtHack;
extern "win64" fn stream_read(this: *mut WicObj, buf: *mut c_void, cb: u32, read: *mut u32) -> i32 {
    let st = unsafe { &mut *((*this).data as *mut Stream) };
    let n = (st.data.len().saturating_sub(st.pos)).min(cb as usize);
    if !buf.is_null() && n > 0 { unsafe { core::ptr::copy_nonoverlapping(st.data.as_ptr().add(st.pos), buf as *mut u8, n); } }
    st.pos += n;
    if !read.is_null() { unsafe { *read = n as u32; } }
    0
}
extern "win64" fn stream_write(this: *mut WicObj, buf: *const c_void, cb: u32, written: *mut u32) -> i32 {
    let st = unsafe { &mut *((*this).data as *mut Stream) };
    let n = cb as usize;
    if buf.is_null() { return 0x8007_0057u32 as i32; }
    if st.pos + n > st.data.len() { st.data.resize(st.pos + n, 0); }
    unsafe { core::ptr::copy_nonoverlapping(buf as *const u8, st.data.as_mut_ptr().add(st.pos), n); }
    st.pos += n; st.dirty = true;
    if !written.is_null() { unsafe { *written = cb; } }
    0
}
extern "win64" fn stream_seek(this: *mut WicObj, move_: i64, origin: u32, newpos: *mut u64) -> i32 {
    let st = unsafe { &mut *((*this).data as *mut Stream) };
    let base = match origin { 0 => 0i64, 1 => st.pos as i64, 2 => st.data.len() as i64, 3 => { st.pos = move_.clamp(0, st.data.len() as i64) as usize; move_; return 0; }, _ => 0 };
    let np = (base + move_).clamp(0, st.data.len() as i64) as usize;
    st.pos = np;
    if !newpos.is_null() { unsafe { *newpos = np as u64; } }
    0
}
extern "win64" fn stream_setsize(this: *mut WicObj, size: u64) -> i32 {
    let st = unsafe { &mut *((*this).data as *mut Stream) };
    st.data.resize(size as usize, 0); st.dirty = true; 0
}
extern "win64" fn stream_copytothis(_this: *mut WicObj, _s: *mut c_void, _cb: u64, _a: *mut u64, _b: *mut u64) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn stream_commit(this: *mut WicObj) -> i32 {
    let st = unsafe { &mut *((*this).data as *mut Stream) };
    if let Some(f) = &st.filename {
        if st.dirty { let _ = windulator_sys::fs::write(f, &st.data); st.dirty = false; }
    }
    0
}
extern "win64" fn stream_revert(this: *mut WicObj) -> i32 {
    let st = unsafe { &mut *((*this).data as *mut Stream) };
    if let Some(f) = &st.filename { if let Ok(d) = windulator_sys::fs::read(f) { st.data = d; st.pos = 0; } }
    0
}
extern "win64" fn stream_init_from_filename(this: *mut WicObj, filename: *const u16, access: u32) -> i32 {
    let s = unsafe { wstr(filename) };
    let host = to_host(&s);
    match windulator_sys::fs::read(&host) {
        Ok(d) => {
            let st = unsafe { &mut *((*this).data as *mut Stream) };
            st.data = d; st.pos = 0; st.filename = Some(host);
            let _ = access;
            0
        }
        Err(_) => {
            // create/truncate for write access
            let st = unsafe { &mut *((*this).data as *mut Stream) };
            st.data.clear(); st.pos = 0; st.filename = Some(host); st.dirty = true;
            0
        }
    }
}
extern "win64" fn stream_init_from_memory(this: *mut WicObj, buf: *mut c_void, cb: u32) -> i32 {
    let d = if buf.is_null() || cb == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(buf as *const u8, cb as usize).to_vec() } };
    let st = unsafe { &mut *((*this).data as *mut Stream) };
    st.data = d; st.pos = 0; st.filename = None; 0
}
extern "win64" fn stream_noop_init(_this: *mut WicObj, _a: *mut c_void, _b: *mut c_void, _c: *mut c_void, _d: *mut c_void) -> i32 { 0x8000_4005u32 as i32 }

extern "win64" fn vt_stream() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 0-2 IUnknown, 3 Read, 4 Write, 5 Seek, 6 SetSize, 7 CopyTo, 8 Commit,
        // 9 Revert, 10 LockRegion, 11 UnlockRegion, 12 Stat, 13 Clone,
        // 14 InitializeFromIStream, 15 InitializeFromFilename, 16 InitializeFromMemory,
        // 17 InitializeFromIStreamRegion
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            stream_read as usize, stream_write as usize, stream_seek as usize, stream_setsize as usize,
            stream_copytothis as usize, stream_commit as usize, stream_revert as usize,
            stream_noop_init as usize, stream_noop_init as usize, stream_noop_init as usize, stream_noop_init as usize,
            stream_noop_init as usize, stream_init_from_filename as usize, stream_init_from_memory as usize, stream_noop_init as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- source_image helper ---------------------------------------------------------
fn source_image(o: *mut WicObj) -> Option<ImageData> {
    if o.is_null() { return None; }
    unsafe {
        match (*o).kind {
            K_FRAME_DECODE | K_BITMAP => { let img = &*((*o).data as *const ImageData); Some(img.clone()) }
            K_DECODER => { let d = &*((*o).data as *const Decoder); d.img.clone() }
            K_CONVERTER => { let c = &*((*o).data as *const Converter); c.img.clone() }
            K_SCALER => { let s = &*((*o).data as *const Scaler); s.img.clone() }
            K_CLIPPER => { let c = &*((*o).data as *const Clipper); c.img.clone() }
            K_FLIPROTATOR => { let c = &*((*o).data as *const FlipRotator); c.img.clone() }
            K_METADATA_READER => { let m = &*((*o).data as *const MetadataReader); Some(m.img.clone()) }
            _ => None,
        }
    }
}

// ---- IWICBitmapDecoder (14 slots) -------------------------------------------------
extern "win64" fn dec_query_capability(_this: *mut WicObj, _cap: u32) -> i32 { 0 /* S_OK */ }
extern "win64" fn dec_initialize(_this: *mut WicObj, _s: *mut WicObj, _o: u32) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn dec_get_container_format(this: *mut WicObj, out: *mut u8) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &*((*this).data as *const Decoder) };
    unsafe { core::ptr::copy_nonoverlapping(d.container.as_ptr(), out, 16); }
    0
}
extern "win64" fn dec_get_frame_count(this: *mut WicObj) -> u32 { let d = unsafe { &*((*this).data as *const Decoder) }; if d.img.is_some() { 1 } else { 0 } }
extern "win64" fn dec_get_frame(this: *mut WicObj, idx: u32, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let d = unsafe { &mut *((*this).data as *mut Decoder) };
    if idx != 0 { unsafe { *out = core::ptr::null_mut(); } return 0x8898_2C22u32 as i32 /* WINCODEC_ERR_FRAMEMISSING */; }
    let Some(img) = d.img.clone() else { unsafe { *out = core::ptr::null_mut(); } return 0x8898_2C22u32 as i32; };
    unsafe { *out = WicObj::new(vt_frame_decode(), K_FRAME_DECODE, Box::into_raw(Box::new(img)) as *mut c_void); }
    0
}
extern "win64" fn dec_noop_out(_this: *mut WicObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn dec_noop_out2(_this: *mut WicObj, _a: u32, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn dec_noop_out3(_this: *mut WicObj, _a: *mut c_void, _b: *mut c_void, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn vt_decoder() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 3 QueryCapability, 4 Initialize, 5 GetContainerFormat, 6 GetDecoderInfo,
        // 7 CopyPalette, 8 GetMetadataQueryReader, 9 GetPreview, 10 GetColorContexts,
        // 11 GetThumbnail, 12 GetFrameCount, 13 GetFrame
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            dec_query_capability as usize, dec_initialize as usize, dec_get_container_format as usize,
            dec_noop_out as usize, dec_noop_out as usize, make_metadata_reader as usize,
            dec_noop_out3 as usize, dec_noop_out3 as usize, dec_noop_out2 as usize,
            dec_get_frame_count as usize, dec_get_frame as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICBitmapFrameDecode / IWICBitmap bitmap source shared slots -----------------
extern "win64" fn src_get_size(this: *mut WicObj, w: *mut u32, h: *mut u32) -> i32 {
    let Some(img) = source_image(this) else { return 0x8000_4005u32 as i32; };
    if !w.is_null() { unsafe { *w = img.w; } }
    if !h.is_null() { unsafe { *h = img.h; } }
    0
}
extern "win64" fn src_get_pixel_format(this: *mut WicObj, out: *mut u8) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(this) else { return 0x8000_4005u32 as i32; };
    unsafe { core::ptr::copy_nonoverlapping(img.fmt.as_ptr(), out, 16); }
    0
}
extern "win64" fn src_get_resolution(this: *mut WicObj, dx: *mut f64, dy: *mut f64) -> i32 {
    let Some(img) = source_image(this) else { return 0x8000_4005u32 as i32; };
    if !dx.is_null() { unsafe { *dx = img.dpi_x as f64; } }
    if !dy.is_null() { unsafe { *dy = img.dpi_y as f64; } }
    0
}
extern "win64" fn src_copy_palette(_this: *mut WicObj, _p: *mut c_void) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn src_copy_pixels(this: *mut WicObj, rc: *const i32, stride: u32, size: u32, buf: *mut u8) -> i32 {
    if buf.is_null() { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(this) else { return 0x8000_4005u32 as i32; };
    let (x, y, cw, ch) = if rc.is_null() { (0, 0, img.w, img.h) } else {
        let r = unsafe { core::slice::from_raw_parts(rc, 4) };
        (r[0].max(0) as u32, r[1].max(0) as u32, (r[2] - r[0]).max(0) as u32, (r[3] - r[1]).max(0) as u32)
    };
    let fmt = img.fmt;
    let out = unsafe { core::slice::from_raw_parts_mut(buf, size as usize) };
    img.copy_pixels(x, y, cw, ch, &fmt, stride, out)
}
extern "win64" fn src_noop_out(_this: *mut WicObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn src_noop3(_this: *mut WicObj, _a: *mut c_void, _b: *mut c_void, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }

extern "win64" fn vt_frame_decode() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWICBitmapFrameDecode: 3 GetSize 4 GetPixelFormat 5 GetResolution
        // 6 CopyPalette 7 CopyPixels 8 GetMetadataQueryReader 9 GetColorContexts 10 GetThumbnail
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            src_get_size as usize, src_get_pixel_format as usize, src_get_resolution as usize,
            src_copy_palette as usize, src_copy_pixels as usize,
            make_metadata_reader as usize, src_noop3 as usize, src_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICBitmap (11 slots): source + Lock/SetPalette/SetResolution -------------------
extern "win64" fn bmp_lock(this: *mut WicObj, rc: *const i32, flags: u32, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(this) else { return 0x8000_4005u32 as i32; };
    let (x, y, cw, ch) = if rc.is_null() { (0, 0, img.w, img.h) } else {
        let r = unsafe { core::slice::from_raw_parts(rc, 4) };
        (r[0].max(0) as u32, r[1].max(0) as u32, (r[2] - r[0]).max(0) as u32, (r[3] - r[1]).max(0) as u32)
    };
    if x + cw > img.w || y + ch > img.h { return 0x8007_0057u32 as i32; }
    let mut data = Vec::with_capacity((cw * ch * 4) as usize);
    for row in 0..ch as usize {
        let s = ((y as usize + row) * img.w as usize + x as usize) * 4;
        data.extend_from_slice(&img.bgra[s..s + cw as usize * 4]);
    }
    let fmt = img.fmt;
    let lock = Box::into_raw(Box::new(Lock { w: cw, h: ch, stride: cw * 4, fmt, data }));
    unsafe { *out = WicObj::new(vt_lock(), K_LOCK, lock as *mut c_void); }
    let _ = flags;
    0
}
extern "win64" fn bmp_set_noop(_this: *mut WicObj, _a: *mut c_void) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn bmp_set_resolution(_this: *mut WicObj, _dx: f64, _dy: f64) -> i32 { 0 }
extern "win64" fn vt_bitmap() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWICBitmap: 3 GetSize 4 GetPixelFormat 5 GetResolution 6 CopyPalette
        // 7 CopyPixels 8 Lock 9 SetPalette 10 SetResolution
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            src_get_size as usize, src_get_pixel_format as usize, src_get_resolution as usize,
            src_copy_palette as usize, src_copy_pixels as usize,
            bmp_lock as usize, bmp_set_noop as usize, bmp_set_resolution as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICBitmapLock (7 slots) -------------------------------------------------------
extern "win64" fn lock_get_size(this: *mut WicObj, w: *mut u32, h: *mut u32) -> i32 {
    let l = unsafe { &*((*this).data as *const Lock) };
    if !w.is_null() { unsafe { *w = l.w; } } if !h.is_null() { unsafe { *h = l.h; } } 0
}
extern "win64" fn lock_get_stride(this: *mut WicObj, s: *mut u32) -> i32 {
    let l = unsafe { &*((*this).data as *const Lock) };
    if !s.is_null() { unsafe { *s = l.stride; } } 0
}
extern "win64" fn lock_get_data_pointer(this: *mut WicObj, out: *mut *mut u8) -> i32 {
    let l = unsafe { &mut *((*this).data as *mut Lock) };
    if !out.is_null() { unsafe { *out = l.data.as_mut_ptr(); } } 0
}
extern "win64" fn lock_get_pixel_format(this: *mut WicObj, out: *mut u8) -> i32 {
    let l = unsafe { &*((*this).data as *const Lock) };
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { core::ptr::copy_nonoverlapping(l.fmt.as_ptr(), out, 16); } 0
}
extern "win64" fn vt_lock() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 3 GetSize 4 GetStride 5 GetDataPointer 6 GetPixelFormat
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            lock_get_size as usize, lock_get_stride as usize, lock_get_data_pointer as usize, lock_get_pixel_format as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICFormatConverter (10 slots) --------------------------------------------------
extern "win64" fn conv_can_convert(_this: *mut WicObj, _fmt: *const u8) -> i32 { 1 /* S_OK */ }
extern "win64" fn conv_initialize(this: *mut WicObj, src: *mut WicObj, dst_fmt: *const u8, _dither: u32, _pal: *mut c_void, _alpha_threshold: f64, _pal_type: u32) -> i32 {
    if src.is_null() || dst_fmt.is_null() { return 0x8007_0057u32 as i32; }
    let Some(mut img) = source_image(src) else { return 0x8000_4005u32 as i32; };
    let mut f = [0u8; 16]; f.copy_from_slice(unsafe { core::slice::from_raw_parts(dst_fmt, 16) });
    // The image stays internally BGRA; only the reported format changes.
    img.fmt = f;
    let c = unsafe { &mut *((*this).data as *mut Converter) };
    c.src = src; unsafe { (*src).refs.fetch_add(1, Ordering::SeqCst); }
    c.img = Some(img); c.out_fmt = f;
    0
}
extern "win64" fn vt_converter() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWICFormatConverter: 3-7 source, 8 Initialize, 9 CanConvert
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            src_get_size as usize, src_get_pixel_format as usize, src_get_resolution as usize,
            src_copy_palette as usize, src_copy_pixels as usize,
            conv_initialize as usize, conv_can_convert as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICBitmapScaler (9 slots) ------------------------------------------------------
extern "win64" fn scaler_initialize(this: *mut WicObj, src: *mut WicObj, w: u32, h: u32, _mode: u32) -> i32 {
    if src.is_null() || w == 0 || h == 0 { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(src) else { return 0x8000_4005u32 as i32; };
    // Bilinear resample of BGRA.
    let (sw, sh) = (img.w as usize, img.h as usize);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let sy = (y as f32 + 0.5) * sh as f32 / h as f32 - 0.5;
        let y0 = sy.floor().max(0.0) as usize; let y1 = (y0 + 1).min(sh - 1); let fy = (sy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..w as usize {
            let sx = (x as f32 + 0.5) * sw as f32 / w as f32 - 0.5;
            let x0 = sx.floor().max(0.0) as usize; let x1 = (x0 + 1).min(sw - 1); let fx = (sx - x0 as f32).clamp(0.0, 1.0);
            for c in 0..4 {
                let p00 = img.bgra[(y0 * sw + x0) * 4 + c] as f32; let p01 = img.bgra[(y0 * sw + x1) * 4 + c] as f32;
                let p10 = img.bgra[(y1 * sw + x0) * 4 + c] as f32; let p11 = img.bgra[(y1 * sw + x1) * 4 + c] as f32;
                let v = (p00 * (1.0 - fx) + p01 * fx) * (1.0 - fy) + (p10 * (1.0 - fx) + p11 * fx) * fy;
                out[(y * w as usize + x) * 4 + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    let s = unsafe { &mut *((*this).data as *mut Scaler) };
    s.src = src; unsafe { (*src).refs.fetch_add(1, Ordering::SeqCst); }
    s.img = Some(ImageData { w, h, fmt: GUID_PIX_32BPP_BGRA, bgra: out, dpi_x: img.dpi_x, dpi_y: img.dpi_y, raw: img.raw.clone(), container: img.container });
    s.w = w; s.h = h;
    0
}
extern "win64" fn vt_scaler() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWICBitmapScaler: 3-7 source, 8 Initialize
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            src_get_size as usize, src_get_pixel_format as usize, src_get_resolution as usize,
            src_copy_palette as usize, src_copy_pixels as usize,
            scaler_initialize as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICBitmapEncoder (13 slots) ----------------------------------------------------
extern "win64" fn enc_initialize(this: *mut WicObj, stream: *mut WicObj, _cache: u32) -> i32 {
    if stream.is_null() || unsafe { (*stream).kind } != K_STREAM { return 0x8007_0057u32 as i32; }
    let e = unsafe { &mut *((*this).data as *mut Encoder) };
    e.stream = stream; unsafe { (*stream).refs.fetch_add(1, Ordering::SeqCst); }
    0
}
extern "win64" fn enc_get_container_format(this: *mut WicObj, out: *mut u8) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let e = unsafe { &*((*this).data as *const Encoder) };
    unsafe { core::ptr::copy_nonoverlapping(e.container.as_ptr(), out, 16); } 0
}
extern "win64" fn enc_create_new_frame(this: *mut WicObj, out: *mut *mut WicObj, _opts: *mut *mut c_void) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let e = unsafe { &mut *((*this).data as *mut Encoder) };
    let f = Box::into_raw(Box::new(FrameEncode { enc: this, w: 0, h: 0, fmt: GUID_PIX_32BPP_BGRA, pixels: None, committed: false }));
    unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst); *out = WicObj::new(vt_frame_encode(), K_FRAME_ENCODE, f as *mut c_void); }
    let _ = e;
    0
}
extern "win64" fn enc_commit(this: *mut WicObj) -> i32 {
    let e = unsafe { &*((*this).data as *const Encoder) };
    if e.stream.is_null() { return 0x8000_4001u32 as i32; }
    // Encoding happens in frame Commit; encoder Commit flushes the stream.
    let st = unsafe { &mut *((*e.stream).data as *mut Stream) };
    st.dirty = true;
    if let Some(f) = &st.filename { if st.dirty { let _ = windulator_sys::fs::write(f, &st.data); st.dirty = false; } }
    0
}
extern "win64" fn enc_noop_out(_this: *mut WicObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn enc_noop3(_this: *mut WicObj, _a: *mut c_void, _b: *mut c_void, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn enc_set_noop(_this: *mut WicObj, _a: *mut c_void, _b: u32) -> i32 { 0x8000_4005u32 as i32 }
extern "win64" fn enc_set_thumb(_this: *mut WicObj, _a: *mut c_void) -> i32 { 0x8000_4005u32 as i32 }
// ---- IWICBitmapClipper (9 slots) ----------------------------------------------------
extern "win64" fn clipper_initialize(this: *mut WicObj, src: *mut WicObj, rc: *const i32) -> i32 {
    if src.is_null() { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(src) else { return 0x8000_4005u32 as i32; };
    let (x, y, x2, y2) = if rc.is_null() { (0, 0, img.w as i32, img.h as i32) } else {
        let r = unsafe { core::slice::from_raw_parts(rc, 4) }; (r[0].max(0), r[1].max(0), r[2].max(0), r[3].max(0))
    };
    let (x, y) = (x.min(img.w as i32) as u32, y.min(img.h as i32) as u32);
    let (cw, ch) = ((x2.max(0) as u32).min(img.w).saturating_sub(x), (y2.max(0) as u32).min(img.h).saturating_sub(y));
    if cw == 0 || ch == 0 { return 0x8007_0057u32 as i32; }
    let mut bgra = Vec::with_capacity((cw * ch * 4) as usize);
    for row in 0..ch as usize { let s = ((y as usize + row) * img.w as usize + x as usize) * 4; bgra.extend_from_slice(&img.bgra[s..s + cw as usize * 4]); }
    let c = unsafe { &mut *((*this).data as *mut Clipper) };
    c.src = src; unsafe { (*src).refs.fetch_add(1, Ordering::SeqCst); }
    c.img = Some(ImageData { w: cw, h: ch, fmt: img.fmt, bgra, dpi_x: img.dpi_x, dpi_y: img.dpi_y, raw: Vec::new(), container: img.container });
    0
}
extern "win64" fn vt_clipper() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWICBitmapClipper: 3-7 IWICBitmapSource, 8 Initialize
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            src_get_size as usize, src_get_pixel_format as usize, src_get_resolution as usize,
            src_copy_palette as usize, src_copy_pixels as usize, clipper_initialize as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICBitmapFlipRotator (9 slots) ---------------------------------------------------
/// WICBitmapTransformOptions bits: ROTATE90=1, ROTATE180=2, ROTATE270=3,
/// FLIPHORIZONTAL=4, FLIPVERTICAL=8.
extern "win64" fn fliprot_initialize(this: *mut WicObj, src: *mut WicObj, options: u32) -> i32 {
    if src.is_null() { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(src) else { return 0x8000_4005u32 as i32; };
    let rot = options & 3;
    let fh = options & 4 != 0; let fv = options & 8 != 0;
    let (sw, sh) = (img.w as usize, img.h as usize);
    let (dw, dh) = if rot == 1 || rot == 3 { (sh, sw) } else { (sw, sh) };
    let mut bgra = vec![0u8; dw * dh * 4];
    for y in 0..sh { for x in 0..sw {
        let (mut dx, mut dy) = match rot { 1 => (sh - 1 - y, x), 2 => (sw - 1 - x, sh - 1 - y), 3 => (y, sw - 1 - x), _ => (x, y) };
        if fh { dx = dw - 1 - dx; }
        if fv { dy = dh - 1 - dy; }
        let s = (y * sw + x) * 4; let d = (dy * dw + dx) * 4;
        bgra[d..d + 4].copy_from_slice(&img.bgra[s..s + 4]);
    } }
    let c = unsafe { &mut *((*this).data as *mut FlipRotator) };
    c.src = src; unsafe { (*src).refs.fetch_add(1, Ordering::SeqCst); }
    c.img = Some(ImageData { w: dw as u32, h: dh as u32, fmt: img.fmt, bgra, dpi_x: img.dpi_x, dpi_y: img.dpi_y, raw: Vec::new(), container: img.container });
    0
}
extern "win64" fn vt_flip_rotator() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            src_get_size as usize, src_get_pixel_format as usize, src_get_resolution as usize,
            src_copy_palette as usize, src_copy_pixels as usize, fliprot_initialize as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICColorContext (9 slots) ---------------------------------------------------------
extern "win64" fn cc_initialize_from_memory(this: *mut WicObj, buf: *const u8, len: u32) -> i32 {
    let c = unsafe { &mut *((*this).data as *mut ColorContext) };
    c.bytes = if buf.is_null() || len == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(buf, len as usize).to_vec() } };
    c.kind = 2 /* WICColorContextProfile */;
    0
}
extern "win64" fn cc_initialize_from_filename(this: *mut WicObj, filename: *const u16) -> i32 {
    let s = unsafe { wstr(filename) };
    match windulator_sys::fs::read(&to_host(&s)) {
        Ok(d) => { let c = unsafe { &mut *((*this).data as *mut ColorContext) }; c.bytes = d; c.kind = 2; 0 }
        Err(_) => 0x8007_0057u32 as i32,
    }
}
extern "win64" fn cc_initialize_from_exif(this: *mut WicObj, value: u32) -> i32 {
    let c = unsafe { &mut *((*this).data as *mut ColorContext) };
    c.kind = 1 /* WICColorContextExifColorSpace */;
    c.bytes = value.to_le_bytes().to_vec();
    0
}
extern "win64" fn cc_get_type(this: *mut WicObj, out: *mut u32) -> i32 {
    let c = unsafe { &*((*this).data as *const ColorContext) };
    if !out.is_null() { unsafe { *out = c.kind; } }
    0
}
extern "win64" fn cc_get_profile_bytes(this: *mut WicObj, cap: u32, buf: *mut u8, actual: *mut u32) -> i32 {
    let c = unsafe { &*((*this).data as *const ColorContext) };
    if !actual.is_null() { unsafe { *actual = c.bytes.len() as u32; } }
    if buf.is_null() || cap < c.bytes.len() as u32 { return 0x8007_0057u32 as i32; }
    unsafe { core::ptr::copy_nonoverlapping(c.bytes.as_ptr(), buf, c.bytes.len()); }
    0
}
extern "win64" fn cc_get_exif(this: *mut WicObj, out: *mut u32) -> i32 {
    let c = unsafe { &*((*this).data as *const ColorContext) };
    if !out.is_null() { unsafe { *out = if c.bytes.len() >= 4 { u32::from_le_bytes(c.bytes[0..4].try_into().unwrap()) } else { 0 }; } }
    0
}
extern "win64" fn vt_color_context() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 3 InitializeFromFilename, 4 FromMemory, 5 FromExifColorSpace,
        // 6 GetType, 7 GetProfileBytes, 8 GetExifColorSpace
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            cc_initialize_from_filename as usize, cc_initialize_from_memory as usize, cc_initialize_from_exif as usize,
            cc_get_type as usize, cc_get_profile_bytes as usize, cc_get_exif as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICMetadataQueryReader (7 slots) ----------------------------------------------------
extern "win64" fn mr_get_container_format(this: *mut WicObj, out: *mut u8) -> i32 {
    let m = unsafe { &*((*this).data as *const MetadataReader) };
    if out.is_null() { return 0x8007_0057u32 as i32; }
    unsafe { core::ptr::copy_nonoverlapping(m.img.container.as_ptr(), out, 16); }
    0
}
extern "win64" fn mr_get_location(this: *mut WicObj, cap: u32, buf: *mut u16, actual: *mut u32) -> i32 {
    let m = unsafe { &*((*this).data as *const MetadataReader) };
    let loc: Vec<u16> = if m.img.container == GUID_CF_PNG { "/".encode_utf16().collect() } else if m.img.container == GUID_CF_JPEG { "/app0".encode_utf16().collect() } else { "/".encode_utf16().collect() };
    if !actual.is_null() { unsafe { *actual = loc.len() as u32; } }
    if buf.is_null() || cap == 0 { return 0; }
    let n = loc.len().min(cap as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(loc.as_ptr(), buf, n); *buf.add(n) = 0; }
    0
}
/// PROPVARIANT x64: vt@0, wReserved@2, ... union@8.  VARTYPE: VT_UI4=19,
/// VT_LPWSTR=31, VT_BLOB=65.
extern "win64" fn mr_get_metadata_by_name(this: *mut WicObj, name: *const u16, pvar: *mut u8) -> i32 {
    if pvar.is_null() { return 0x8007_0057u32 as i32; }
    let m = unsafe { &*((*this).data as *const MetadataReader) };
    let key = unsafe { wstr(name) }.to_ascii_lowercase();
    // Dimensions from the real container bytes.
    let (w, h) = (m.img.w, m.img.h);
    let (val_u32, val_str): (Option<u32>, Option<String>) = if m.img.container == GUID_CF_PNG {
        match key.as_str() {
            "/ihdr/width" | "system.image.horizontalSize" | "/width" => (Some(w), None),
            "/ihdr/height" | "system.image.verticalSize" | "/height" => (Some(h), None),
            "/ihdr/bitdepth" => (Some(8), None),
            "/ihdr/colortype" => (Some(6), None),
            _ => (None, None),
        }
    } else if m.img.container == GUID_CF_JPEG {
        match key.as_str() {
            "system.image.horizontalSize" | "/width" => (Some(w), None),
            "system.image.verticalSize" | "/height" => (Some(h), None),
            _ => (None, None),
        }
    } else { (None, None) };
    unsafe {
        for i in 0..32 { *pvar.add(i) = 0; }
        if let Some(v) = val_u32 { *(pvar as *mut u16) = 19 /* VT_UI4 */; *(pvar.add(8) as *mut u32) = v; return 0; }
        if let Some(s) = val_str {
            *(pvar as *mut u16) = 31 /* VT_LPWSTR */;
            let wt: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
            let p = windulator_sys::libc::malloc(wt.len() * 2) as *mut u16;
            if !p.is_null() { core::ptr::copy_nonoverlapping(wt.as_ptr(), p, wt.len()); }
            *(pvar.add(8) as *mut *mut u16) = p;
            return 0;
        }
    }
    // Unsupported property: WINCODEC_ERR_PROPERTYNOTFOUND
    0x8898_2C40u32 as i32
}
extern "win64" fn mr_noop_out(_this: *mut WicObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0x8000_4005u32 as i32 }
extern "win64" fn vt_metadata_reader() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // 3 GetContainerFormat, 4 GetLocation, 5 GetMetadataByName, 6 GetEnumerator
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            mr_get_container_format as usize, mr_get_location as usize, mr_get_metadata_by_name as usize, mr_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn make_metadata_reader(src: *mut WicObj, out: *mut *mut WicObj) -> i32 {
    if out.is_null() { return 0x8007_0057u32 as i32; }
    let Some(img) = source_image(src) else { unsafe { *out = core::ptr::null_mut(); } return 0x8000_4005u32 as i32; };
    unsafe { *out = WicObj::new(vt_metadata_reader(), K_METADATA_READER, Box::into_raw(Box::new(MetadataReader { img })) as *mut c_void); }
    0
}
extern "win64" fn vt_encoder() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWICBitmapEncoder: 3 Initialize 4 GetContainerFormat 5 GetEncoderInfo
        // 6 SetColorContexts 7 SetPalette 8 SetThumbnail 9 SetPreview
        // 10 CreateNewFrame 11 Commit 12 GetMetadataQueryWriter
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            enc_initialize as usize, enc_get_container_format as usize, enc_noop_out as usize,
            enc_noop3 as usize, enc_set_thumb as usize, enc_set_thumb as usize, enc_set_thumb as usize,
            enc_create_new_frame as usize, enc_commit as usize, enc_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- IWICBitmapFrameEncode (14 slots) ------------------------------------------------
extern "win64" fn fenc_initialize(_this: *mut WicObj, _opts: *mut c_void) -> i32 { 0 }
extern "win64" fn fenc_set_size(this: *mut WicObj, w: u32, h: u32) -> i32 {
    let f = unsafe { &mut *((*this).data as *mut FrameEncode) }; f.w = w; f.h = h; 0
}
extern "win64" fn fenc_set_resolution(this: *mut WicObj, _dx: f64, _dy: f64) -> i32 { 0 }
extern "win64" fn fenc_set_pixel_format(this: *mut WicObj, fmt: *mut u8) -> i32 {
    let f = unsafe { &mut *((*this).data as *mut FrameEncode) };
    if !fmt.is_null() { f.fmt.copy_from_slice(unsafe { core::slice::from_raw_parts(fmt, 16) }); }
    0
}
extern "win64" fn fenc_write_pixels(this: *mut WicObj, count: u32, stride: u32, buf: *const u8) -> i32 {
    if buf.is_null() { return 0x8007_0057u32 as i32; }
    let f = unsafe { &mut *((*this).data as *mut FrameEncode) };
    if f.w == 0 || f.h == 0 { return 0x8007_0057u32 as i32; }
    let bpp = ImageData::bpp(&f.fmt) / 8;
    let rows = (count / f.w.max(1)).max(1).min(f.h);
    let px = f.pixels.get_or_insert_with(|| vec![0u8; (f.w * f.h * 4) as usize]);
    for y in 0..rows as usize {
        let s = y * stride as usize;
        for x in 0..f.w as usize {
            let o = (y * f.w as usize + x) * 4;
            let p = s + x * bpp as usize;
            if p + bpp as usize > (count as usize * stride as usize).max(stride as usize) { continue; }
            unsafe {
                let r = *buf.add(p); let g = *buf.add(p + 1); let b = *buf.add(p + 2);
                if f.fmt == GUID_PIX_32BPP_RGBA { px[o] = b; px[o + 1] = g; px[o + 2] = r; px[o + 3] = if bpp == 4 { *buf.add(p + 3) } else { 255 }; }
                else { px[o] = if bpp == 4 { r } else { r }; px[o + 1] = g; px[o + 2] = if bpp == 4 { b } else { r }; px[o + 3] = if bpp == 4 { *buf.add(p + 3) } else { 255 }; }
            }
        }
    }
    0
}
extern "win64" fn fenc_write_source(this: *mut WicObj, src: *mut WicObj, rc: *const i32) -> i32 {
    let Some(img) = source_image(src) else { return 0x8000_4005u32 as i32; };
    let f = unsafe { &mut *((*this).data as *mut FrameEncode) };
    if f.w == 0 { f.w = img.w; } if f.h == 0 { f.h = img.h; }
    if f.w == img.w && f.h == img.h && rc.is_null() { f.pixels = Some(img.bgra.clone()); return 0; }
    // Cropped/scaled write: nearest-neighbour copy from the rect into f.w x f.h.
    let (rx, ry) = if rc.is_null() { (0i32, 0i32) } else { let r = unsafe { core::slice::from_raw_parts(rc, 4) }; (r[0], r[1]) };
    let (rw, rh) = if rc.is_null() { (img.w as i32, img.h as i32) } else { let r = unsafe { core::slice::from_raw_parts(rc, 4) }; (r[2] - r[0], r[3] - r[1]) };
    let mut px = vec![0u8; (f.w * f.h * 4) as usize];
    for y in 0..f.h as usize { for x in 0..f.w as usize {
        let sx = (rx + (x as i32 * rw / f.w as i32)).clamp(0, img.w as i32 - 1) as usize;
        let sy = (ry + (y as i32 * rh / f.h as i32)).clamp(0, img.h as i32 - 1) as usize;
        let s = (sy * img.w as usize + sx) * 4; let d = (y * f.w as usize + x) * 4;
        px[d..d + 4].copy_from_slice(&img.bgra[s..s + 4]);
    } }
    f.pixels = Some(px);
    0
}
extern "win64" fn fenc_commit(this: *mut WicObj) -> i32 {
    let f = unsafe { &mut *((*this).data as *mut FrameEncode) };
    if f.committed { return 0; }
    let Some(px) = f.pixels.clone() else { return 0x8000_4001u32 as i32; };
    let enc = f.enc;
    if enc.is_null() { return 0x8000_4001u32 as i32; }
    let e = unsafe { &*((*enc).data as *const Encoder) };
    if e.stream.is_null() { return 0x8000_4001u32 as i32; }
    let kind = if e.container == GUID_CF_PNG { "png" } else if e.container == GUID_CF_JPEG { "jpeg" }
        else if e.container == GUID_CF_BMP { "bmp" } else if e.container == GUID_CF_GIF { "gif" }
        else if e.container == GUID_CF_TIFF { "tiff" } else { "png" };
    let Some(encoded) = windulator_sys::codec::encode_image(kind, f.w, f.h, &px, 90) else { return 0x8000_4005u32 as i32; };
    let st = unsafe { &mut *((*e.stream).data as *mut Stream) };
    st.data = encoded; st.pos = 0; st.dirty = true;
    f.committed = true;
    0
}
extern "win64" fn vt_frame_encode() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IWICBitmapFrameEncode: 3 Initialize 4 SetSize 5 SetResolution
        // 6 SetPixelFormat 7 SetColorContexts 8 SetPalette 9 SetThumbnail
        // 10 WritePixels 11 WriteSource 12 Commit 13 GetMetadataQueryWriter
        let v: Vec<usize> = vec![
            wic_qi as usize, wic_addref as usize, wic_release as usize,
            fenc_initialize as usize, fenc_set_size as usize, fenc_set_resolution as usize,
            fenc_set_pixel_format as usize, enc_noop3 as usize, enc_set_thumb as usize, enc_set_thumb as usize,
            fenc_write_pixels as usize, fenc_write_source as usize, fenc_commit as usize, enc_noop_out as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- helpers ---------------------------------------------------------------------------
unsafe fn wstr(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let mut n = 0usize; while *p.add(n) != 0 { n += 1; }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
}
/// Windows path -> host path (C:\... maps to /...), same rule as the CRT.
fn to_host(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        s = s[2..].to_string(); if s.is_empty() { s = "/".into(); } if !s.starts_with('/') { s.insert(0, '/'); }
    }
    s
}

pub(crate) fn to_host_pub(p: &str) -> String { to_host(p) }
/// Create an IWICImagingFactory (called from com.rs CoCreateInstance for
/// CLSID_WICImagingFactory).
pub(crate) fn create_factory() -> *mut c_void {
    WicObj::new(vt_factory(), K_FACTORY, core::ptr::null_mut()) as *mut c_void
}
