//! P2b: software `dwrite.dll` (DirectWrite) on top of the font engine.
//!
//! Implements the DirectWrite object family that text-rendering apps use:
//!   IDWriteFactory (GetSystemFontCollection, CreateTextFormat, CreateTextLayout,
//!                   CreateGdiCompatibleTextLayout, CreateTypography, ...)
//!   IDWriteTextFormat (alignment / wrapping / font family / size / weight /
//!                      style / stretch / locale / line spacing getters+setters)
//!   IDWriteTextLayout (all formatting methods of IDWriteTextFormat plus
//!                      SetMaxWidth/Height, GetMetrics, GetLineMetrics,
//!                      HitTestTextPosition, GetOverhangMetrics, ...)
//!   IDWriteFontCollection / IDWriteFontFamily / IDWriteFontList / IDWriteFont
//!   IDWriteTypography / IDWriteInlineObject (minimal)
//!   IDWriteGdiInterop (CreateFontFromLOGFONT / ConvertFontToLOGFONT)
//!
//! Text is laid out with the same TrueType metrics as GDI; ID2D1RenderTarget
//! draws through this module's shared layout helper (`layout_lines`).

#![allow(non_snake_case)]
use super::*;

fn e_invalidarg() -> i32 { 0x8007_0057u32 as i32 }
fn e_nointerface() -> i32 { 0x8000_4002u32 as i32 }
fn e_notimpl() -> i32 { 0x8000_4001u32 as i32 }
fn e_outofmemory() -> i32 { 0x8007_000Eu32 as i32 }

extern "win64" fn guid_eq(a: *const u8, b: [u32; 4]) -> bool {
    if a.is_null() { return false; }
    let w = unsafe { core::slice::from_raw_parts(a as *const u32, 4) };
    w[0] == b[0] && w[1] == b[1] && w[2] == b[2] && w[3] == b[3]
}
extern "win64" fn u32_at(p: *const u8, o: usize) -> u32 { unsafe { *(p.add(o) as *const u32) } }
extern "win64" fn i32_at(p: *const u8, o: usize) -> i32 { unsafe { *(p.add(o) as *const i32) } }
extern "win64" fn f32_at(p: *const u8, o: usize) -> f32 { unsafe { *(p.add(o) as *const f32) } }

// {b859ee5a-d838-4b5b-a2e8-1adc7d93db48} IDWriteFactory
const IID_IDWRITEFACTORY: [u32; 4] = [0xb859_ee5a, 0x4b5b_d838, 0xdc1a_e8a2, 0x48db_937d];
// {30572f99-dac6-41db-a16e-0486307e606a} IDWriteFactory1
const IID_IDWRITEFACTORY1: [u32; 4] = [0x3057_2f99, 0x41db_dac6, 0x8604_6ea1, 0x6a60_7e30];
// {0439fc60-ca44-4994-8dee-3a9af7b732ec} IDWriteFactory2
const IID_IDWRITEFACTORY2: [u32; 4] = [0x0439_fc60, 0x4994_ca44, 0x9a3a_ee8d, 0xec32_b7f7];
// {9a1b41c3-d3bb-466a-87fc-fe67556a3b65} IDWriteFactory3
const IID_IDWRITEFACTORY3: [u32; 4] = [0x9a1b_41c3, 0x466a_d3bb, 0x67fe_fc87, 0x653b_6a55];
/// True when `riid` names IDWriteFactory or a derived factory interface
/// (Factory1/2/3).  The factory object exposes the base vtable; newer slots
/// are no-ops/not-implemented so callers degrade cleanly.
pub(crate) fn is_dwrite_factory_iid(riid: *const u8) -> bool {
    guid_eq(riid, IID_IDWRITEFACTORY) || guid_eq(riid, IID_IDWRITEFACTORY1)
        || guid_eq(riid, IID_IDWRITEFACTORY2) || guid_eq(riid, IID_IDWRITEFACTORY3)
}
const IID_IUNKNOWN: [u32; 4] = [0, 0, 0x0000_00C0, 0x4600_0000];

// ---- objects ---------------------------------------------------------------

#[repr(C)]
pub(crate) struct DwObj {
    pub vtbl: *const usize,
    pub refs: std::sync::atomic::AtomicU32,
    pub factory: *const u8,
    pub kind: u32,
    pub payload: *mut u8,
}
unsafe impl Send for DwObj {}
unsafe impl Sync for DwObj {}

pub(crate) const K_DW_FACTORY: u32 = 1;
pub(crate) const K_DW_FORMAT: u32 = 2;
pub(crate) const K_DW_LAYOUT: u32 = 3;
pub(crate) const K_DW_COLLECTION: u32 = 4;
pub(crate) const K_DW_FAMILY: u32 = 5;
pub(crate) const K_DW_FONT: u32 = 6;
pub(crate) const K_DW_FONTFILE: u32 = 17;
pub(crate) const K_DW_TEXTANALYZER: u32 = 18;
pub(crate) const K_DW_NUMSUB: u32 = 19;
pub(crate) const K_DW_LOADER: u32 = 20;
pub(crate) const K_DW_TYPOGRAPHY: u32 = 7;
pub(crate) const K_DW_INLINE: u32 = 8;
pub(crate) const K_DW_GDIIOP: u32 = 9;
pub(crate) const K_DW_RENDERING: u32 = 10;
pub(crate) const K_DW_GLYPHANALYSIS: u32 = 11;
pub(crate) const K_DW_STRINGS: u32 = 12;
pub(crate) const K_DW_FACEFACE: u32 = 13;
pub(crate) const K_DW_FALLBACK: u32 = 14;
/// IDWriteFontFace payload (family/weight; software metrics).
pub(crate) struct DwFace { pub family: String, pub weight: u32 }
/// IDWriteFontFallback payload.
pub(crate) struct DwFallback { pub family: String }
/// IDWriteLocalizedStrings payload: (locale, string) entries.
pub(crate) struct DwStrings { pub items: Vec<(String, String)> }
/// IDWriteFontFamily payload: family name.
pub(crate) struct DwFamily { pub name: String }
/// IDWriteFont payload: family name + weight.
pub(crate) struct DwFont { pub family: String, pub weight: u32 }

/// Shared text formatting state (IDWriteTextFormat, and the base of
/// IDWriteTextLayout which adds max width/height + metrics).
#[derive(Clone)]
pub(crate) struct DwTextFormat {
    pub family: String,
    pub size: f32,           // DIPs (1/96 inch = px at 96 DPI)
    pub weight: u32,
    pub style: u32,
    pub stretch: u32,
    pub text_align: u32,
    pub para_align: u32,
    pub wrapping: u32,
    pub reading_dir: u32,
    pub flow_dir: u32,
    pub locale: String,
    pub tab_stop: f32,
    pub line_method: u32,    // 0 = DEFAULT, 1 = UNIFORM, 2 = PROPORTIONAL
    pub line_spacing: f32,
    pub baseline: f32,
    pub leading_before: f32,
    pub max_width: f32,
    pub max_height: f32,
    pub text: String,
    pub is_layout: bool,
    /// Extra character spacing in DIPs (IDWriteTextLayout1::SetCharacterSpacing).
    pub char_spacing: f32,
    /// Pair kerning enabled (IDWriteTextLayout1::SetPairKerning).
    pub pair_kerning: bool,
    pub underline: bool,
    pub strikethrough: bool,
}
impl Default for DwTextFormat {
    fn default() -> Self {
        DwTextFormat { family: "DejaVu Sans".into(), size: 16.0, weight: 400, style: 0, stretch: 5,
            text_align: 0, para_align: 0, wrapping: 0, reading_dir: 0, flow_dir: 0, locale: "en-us".into(),
            tab_stop: 0.0, line_method: 0, line_spacing: 0.0, baseline: 0.0, leading_before: 0.0,
            max_width: 0.0, max_height: 0.0, text: String::new(), is_layout: false, char_spacing: 0.0, pair_kerning: false, underline: false, strikethrough: false }
    }
}

/// Layout result: wrapped lines with x offsets (alignment applied).
pub(crate) struct DwLayoutResult {
    pub lines: Vec<String>,
    pub line_height: f32,
    pub width: f32,
    pub height: f32,
}

fn px_size(f: &DwTextFormat) -> i32 { (f.size.round() as i32).clamp(4, 400) }

extern "win64" fn dw_line_height(px: i32) -> f32 { (px as f32 * 1.25).round().max(px as f32) }

/// Wrap `text` into `maxw` pixels using the font advance; '\n' forces a break.
extern "win64" fn wrap_text(text: &str, px: i32, maxw: f32, wrap: bool) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        if !wrap || maxw <= 0.0 { lines.push(raw.to_string()); continue; }
        let mut cur = String::new();
        let mut curw = 0.0f32;
        // word-aware wrapping
        let mut it = raw.split_inclusive(' ');
        while let Some(part) = it.next() {
            let pw = crate::font::measure(part, px).0 as f32;
            if curw + pw > maxw && !cur.is_empty() {
                lines.push(cur.trim_end().to_string());
                cur = part.trim_start().to_string();
                curw = crate::font::measure(&cur, px).0 as f32;
            } else {
                cur.push_str(part);
                curw += pw;
            }
        }
        lines.push(cur.trim_end().to_string());
    }
    lines
}

/// Compute the layout of `text` with format `f`.
pub(crate) extern "win64" fn layout_text(f: &DwTextFormat, maxw: f32) -> DwLayoutResult {
    let px = px_size(f);
    let lh = dw_line_height(px);
    let wrap = f.wrapping == 0 /* WRAP */;
    let lines = wrap_text(&f.text, px, maxw, wrap);
    let width = lines.iter().map(|l| crate::font::measure(l, px).0 as f32).fold(0.0f32, f32::max);
    let mut height = lines.len() as f32 * lh;
    if f.line_method == 1 && f.line_spacing > 0.0 { height = lines.len() as f32 * f.line_spacing + f.leading_before; }
    DwLayoutResult { lines, line_height: lh, width, height }
}

extern "win64" fn new_obj(vtbl: *const usize, kind: u32, factory: *const u8, payload: *mut u8) -> *mut DwObj {
    Box::into_raw(Box::new(DwObj { vtbl, refs: std::sync::atomic::AtomicU32::new(1), factory, kind, payload }))
}
extern "win64" fn add_ref(o: *mut DwObj) -> u32 { unsafe { (*o).refs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 } }
extern "win64" fn common_add_ref(this: *mut DwObj) -> u32 { if this.is_null() { 0 } else { add_ref(this) } }
extern "win64" fn common_release(this: *mut DwObj) -> u32 {
    if this.is_null() { return 0; }
    let n = unsafe { (*this).refs.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) };
    if n <= 1 {
        unsafe {
            let o = Box::from_raw(this);
            if !o.payload.is_null() {
                match o.kind {
                    K_DW_FORMAT | K_DW_LAYOUT => drop(Box::from_raw(o.payload as *mut DwTextFormat)),
                    K_DW_STRINGS => drop(Box::from_raw(o.payload as *mut DwStrings)),
                    K_DW_FACEFACE => drop(Box::from_raw(o.payload as *mut DwFace)),
                    K_DW_FALLBACK => drop(Box::from_raw(o.payload as *mut DwFallback)),
                    K_DW_FAMILY => drop(Box::from_raw(o.payload as *mut DwFamily)),
                    K_DW_FONT => drop(Box::from_raw(o.payload as *mut DwFont)),
                    K_DW_FONTFILE => drop(Box::from_raw(o.payload as *mut DwFontFile)),
                    K_DW_TEXTANALYZER | K_DW_NUMSUB | K_DW_LOADER => {}
                    K_DW_COLLECTION | K_DW_TYPOGRAPHY | K_DW_INLINE | K_DW_GDIIOP | K_DW_FACTORY | K_DW_RENDERING | K_DW_GLYPHANALYSIS => {
                        if o.kind != K_DW_FACTORY { drop(Box::from_raw(o.payload as *mut u8)); }
                    }
                    _ => {}
                }
            }
        }
        0
    } else { n - 1 }
}
extern "win64" fn common_qi(this: *mut DwObj, riid: *const u8, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    if this.is_null() { unsafe { *out = core::ptr::null_mut(); } return e_nointerface(); }
    let kind = unsafe { (*this).kind };
    let ok = guid_eq(riid, IID_IUNKNOWN) || match kind {
        K_DW_FACTORY => is_dwrite_factory_iid(riid),
        _ => true,
    };
    if ok { add_ref(this); unsafe { *out = this as *mut c_void; } 0 } else { unsafe { *out = core::ptr::null_mut(); } e_nointerface() }
}

extern "win64" fn obj_fmt(o: *mut DwObj) -> Option<&'static mut DwTextFormat> {
    if o.is_null() { return None; }
    let (k, p) = unsafe { ((*o).kind, (*o).payload) };
    if (k == K_DW_FORMAT || k == K_DW_LAYOUT) && !p.is_null() { Some(unsafe { &mut *(p as *mut DwTextFormat) }) } else { None }
}

// ---- helper: utf16 ptr -> String -------------------------------------------------

extern "win64" fn u16s(p: *const u16, len: i32) -> String {
    if p.is_null() { return String::new(); }
    if len < 0 { win64_wstr(p) } else { String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, len as usize) }) }
}

// ---- IDWriteTextFormat / IDWriteTextLayout shared method bodies -----------------

/// The 28 methods after IUnknown (slots 3..30) are shared between
/// IDWriteTextFormat and IDWriteTextLayout.  The layout adds 38 more.
extern "win64" fn fmt_set_text_alignment(this: *mut DwObj, a: u32) -> i32 { obj_fmt(this).map(|f| f.text_align = a); 0 }
extern "win64" fn fmt_set_paragraph_alignment(this: *mut DwObj, a: u32) -> i32 { obj_fmt(this).map(|f| f.para_align = a); 0 }
extern "win64" fn fmt_set_word_wrapping(this: *mut DwObj, a: u32) -> i32 { obj_fmt(this).map(|f| f.wrapping = a); 0 }
extern "win64" fn fmt_set_reading_direction(this: *mut DwObj, a: u32) -> i32 { obj_fmt(this).map(|f| f.reading_dir = a); 0 }
extern "win64" fn fmt_set_flow_direction(this: *mut DwObj, a: u32) -> i32 { obj_fmt(this).map(|f| f.flow_dir = a); 0 }
extern "win64" fn fmt_set_tab_stop(this: *mut DwObj, a: f32) -> i32 { obj_fmt(this).map(|f| f.tab_stop = a); 0 }
extern "win64" fn fmt_set_trimming(this: *mut DwObj, _t: *const u8) -> i32 { 0 }
extern "win64" fn fmt_set_line_spacing(this: *mut DwObj, method: u32, spacing: f32, baseline: f32) -> i32 { obj_fmt(this).map(|f| { f.line_method = method; f.line_spacing = spacing; f.baseline = baseline; }); 0 }
extern "win64" fn fmt_get_text_alignment(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.text_align).unwrap_or(0) }
extern "win64" fn fmt_get_paragraph_alignment(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.para_align).unwrap_or(0) }
extern "win64" fn fmt_get_word_wrapping(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.wrapping).unwrap_or(0) }
extern "win64" fn fmt_get_reading_direction(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.reading_dir).unwrap_or(0) }
extern "win64" fn fmt_get_flow_direction(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.flow_dir).unwrap_or(0) }
extern "win64" fn fmt_get_tab_stop(this: *mut DwObj) -> f32 { obj_fmt(this).map(|f| f.tab_stop).unwrap_or(0.0) }
extern "win64" fn fmt_get_trimming(this: *mut DwObj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 8); } } 0 }
extern "win64" fn fmt_get_line_spacing(this: *mut DwObj, method: *mut u32, spacing: *mut f32, baseline: *mut f32) -> i32 {
    if let Some(f) = obj_fmt(this) { unsafe { if !method.is_null() { *method = f.line_method; } if !spacing.is_null() { *spacing = f.line_spacing; } if !baseline.is_null() { *baseline = f.baseline; } } }
    0
}
extern "win64" fn fmt_get_font_collection(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let c = new_obj(vt_collection(), K_DW_COLLECTION, fac, Box::into_raw(Box::new(0u8)) as *mut u8);
    unsafe { *out = c; }
    0
}
extern "win64" fn fmt_get_font_family_name_length(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.family.encode_utf16().count() as u32).unwrap_or(0) }
extern "win64" fn fmt_get_font_family_name(this: *mut DwObj, buf: *mut u16, len: u32) -> i32 {
    let Some(f) = obj_fmt(this) else { return e_invalidarg(); };
    let w: Vec<u16> = f.family.encode_utf16().collect();
    if !buf.is_null() && len > 0 { let n = w.len().min(len as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; } }
    0
}
extern "win64" fn fmt_get_font_weight(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.weight).unwrap_or(400) }
extern "win64" fn fmt_get_font_style(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.style).unwrap_or(0) }
extern "win64" fn fmt_get_font_stretch(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.stretch).unwrap_or(5) }
extern "win64" fn fmt_get_font_size(this: *mut DwObj) -> f32 { obj_fmt(this).map(|f| f.size).unwrap_or(16.0) }
extern "win64" fn fmt_get_locale_name_length(this: *mut DwObj) -> u32 { obj_fmt(this).map(|f| f.locale.encode_utf16().count() as u32).unwrap_or(0) }
extern "win64" fn fmt_get_locale_name(this: *mut DwObj, buf: *mut u16, len: u32) -> i32 {
    let Some(f) = obj_fmt(this) else { return e_invalidarg(); };
    let w: Vec<u16> = f.locale.encode_utf16().collect();
    if !buf.is_null() && len > 0 { let n = w.len().min(len as usize); unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; } }
    0
}

// ---- IDWriteTextLayout extras (slots 31..) ---------------------------------------
extern "win64" fn lay_set_max_width(this: *mut DwObj, w: f32) -> i32 { obj_fmt(this).map(|f| f.max_width = w); 0 }
extern "win64" fn lay_set_max_height(this: *mut DwObj, h: f32) -> i32 { obj_fmt(this).map(|f| f.max_height = h); 0 }
extern "win64" fn lay_noop_i32(_this: *mut DwObj, _a: u32) -> i32 { 0 }
extern "win64" fn lay_noop_f32(_this: *mut DwObj, _a: f32) -> i32 { 0 }
extern "win64" fn lay_noop_ptr(_this: *mut DwObj, _a: *const c_void) -> i32 { 0 }
extern "win64" fn lay_noop_2ptr(_this: *mut DwObj, _a: *const c_void, _b: u32) -> i32 { 0 }
extern "win64" fn lay_get_max_width(this: *mut DwObj) -> f32 { obj_fmt(this).map(|f| f.max_width).unwrap_or(0.0) }
extern "win64" fn lay_get_max_height(this: *mut DwObj) -> f32 { obj_fmt(this).map(|f| f.max_height).unwrap_or(0.0) }
extern "win64" fn lay_noop_ret(this: *mut DwObj, _a: *const c_void, _b: u32, _c: *mut c_void) -> i32 { 0 }

/// DWRITE_TEXT_METRICS (72 bytes): left@0, top@4, width@8, widthIncludingTrailingWhitespace@12,
/// height@16, layoutWidth@20, layoutHeight@24, maxBidiReorderingDepth@28, lineCount@32.
extern "win64" fn lay_get_metrics(this: *mut DwObj, out: *mut u8) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let Some(f) = obj_fmt(this) else { return e_invalidarg(); };
    let r = layout_text(f, if f.max_width > 0.0 { f.max_width } else { 0.0 });
    unsafe {
        core::ptr::write_bytes(out, 0, 72);
        *(out as *mut f32) = 0.0;
        *(out.add(4) as *mut f32) = 0.0;
        *(out.add(8) as *mut f32) = r.width;
        *(out.add(12) as *mut f32) = r.width;
        *(out.add(16) as *mut f32) = r.height;
        *(out.add(20) as *mut f32) = if f.max_width > 0.0 { f.max_width } else { r.width };
        *(out.add(24) as *mut f32) = if f.max_height > 0.0 { f.max_height } else { r.height };
        *(out.add(28) as *mut u32) = 1;
        *(out.add(32) as *mut u32) = r.lines.len() as u32;
    }
    0
}
/// DWRITE_LINE_METRICS (40 bytes): length@0, trailingWhitespaceLength@4,
/// newlineLength@8, height@12, baseline@16, isTrimmed@20.  Fills up to `count`.
extern "win64" fn lay_get_line_metrics(this: *mut DwObj, out: *mut u8, count: u32, actual: *mut u32) -> i32 {
    let Some(f) = obj_fmt(this) else { return e_invalidarg(); };
    let r = layout_text(f, if f.max_width > 0.0 { f.max_width } else { 0.0 });
    let n = (r.lines.len() as u32).min(count);
    if !out.is_null() {
        for i in 0..n as usize {
            let p = unsafe { out.add(i * 40) };
            unsafe {
                core::ptr::write_bytes(p, 0, 40);
                *(p as *mut u32) = r.lines[i].encode_utf16().count() as u32;
                *(p.add(12) as *mut f32) = r.line_height;
                *(p.add(16) as *mut f32) = r.line_height * 0.8;
            }
        }
    }
    if !actual.is_null() { unsafe { *actual = r.lines.len() as u32; } }
    0
}
/// DWRITE_OVERHANG_METRICS (16 bytes): 0.
extern "win64" fn lay_get_overhang_metrics(_this: *mut DwObj, out: *mut u8) -> i32 { if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 16); } } 0 }
extern "win64" fn lay_determine_min_width(_this: *mut DwObj, out: *mut f32) -> i32 { if !out.is_null() { unsafe { *out = 0.0; } } 0 }
/// HitTestTextPosition(layout, textPosition, isTrailingHit, caretMetrics, hitTestMetrics)
/// DWRITE_HIT_TEST_METRICS (48 bytes): textPosition@0, length@4, left@8, top@12,
/// width@16, height@20, bidiLevel@24, isTextRTL@28, isTrailingHit@32 ...
extern "win64" fn lay_hit_test_text_position(this: *mut DwObj, pos: u32, _trailing: i32, caret: *mut u8, hit: *mut u8) -> i32 {
    let Some(f) = obj_fmt(this) else { return e_invalidarg(); };
    let r = layout_text(f, if f.max_width > 0.0 { f.max_width } else { 0.0 });
    let mut rem = pos as usize;
    let mut line_idx = 0usize;
    for (i, l) in r.lines.iter().enumerate() {
        let n = l.chars().count();
        if rem <= n { line_idx = i; break; }
        rem -= n;
        line_idx = i;
    }
    let line = r.lines.get(line_idx).cloned().unwrap_or_default();
    let prefix: String = line.chars().take(rem.min(line.chars().count())).collect();
    let x = crate::font::measure(&prefix, px_size(f)).0 as f32;
    let y = line_idx as f32 * r.line_height;
    if !hit.is_null() {
        unsafe {
            core::ptr::write_bytes(hit, 0, 48);
            *(hit as *mut u32) = pos;
            *(hit.add(8) as *mut f32) = x;
            *(hit.add(12) as *mut f32) = y;
            *(hit.add(16) as *mut f32) = (crate::font::measure(&line, px_size(f)).0 as f32 - x).max(0.0);
            *(hit.add(20) as *mut f32) = r.line_height;
        }
    }
    if !caret.is_null() {
        unsafe {
            core::ptr::write_bytes(caret, 0, 16);
            *(caret as *mut f32) = x;       // left
            *(caret.add(4) as *mut f32) = y; // top
            *(caret.add(8) as *mut f32) = 1.0; // width
            *(caret.add(12) as *mut f32) = r.line_height; // height
            *(caret.add(16) as *mut u32) = 1; // caretOrientationHorizontal
        }
    }
    0
}

// ---- IDWriteFactory methods -----------------------------------------------------

extern "win64" fn fac_get_system_font_collection(this: *mut DwObj, out: *mut *mut DwObj, _updates: i32) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let c = new_obj(vt_collection(), K_DW_COLLECTION, this as *const u8, Box::into_raw(Box::new(0u8)) as *mut u8);
    unsafe { *out = c; }
    0
}
extern "win64" fn fac_create_text_format(this: *mut DwObj, family: *const u16, _coll: *mut DwObj, weight: u32, style: u32, stretch: u32, size: f32, locale: *const u16, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let mut f = DwTextFormat::default();
    f.family = u16s(family, -1);
    if f.family.is_empty() { f.family = "DejaVu Sans".into(); }
    f.weight = weight; f.style = style; f.stretch = stretch; f.size = if size > 0.0 { size } else { 16.0 };
    let loc = u16s(locale, -1);
    if !loc.is_empty() { f.locale = loc; }
    let o = new_obj(vt_text_format(), K_DW_FORMAT, this as *const u8, Box::into_raw(Box::new(f)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn fac_create_text_layout(this: *mut DwObj, string: *const u16, len: u32, fmt: *mut DwObj, maxw: f32, maxh: f32, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let mut f = obj_fmt(fmt).cloned().unwrap_or_default();
    f.is_layout = true;
    // len < 0 (u32::MAX) means NUL-terminated.
    f.text = if len == u32::MAX { u16s(string, -1) } else { u16s(string, len as i32) };
    f.max_width = maxw; f.max_height = maxh;
    let o = new_obj(vt_text_layout(), K_DW_LAYOUT, this as *const u8, Box::into_raw(Box::new(f)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn fac_create_gdi_compatible_text_layout(this: *mut DwObj, string: *const u16, len: u32, fmt: *mut DwObj, maxw: f32, maxh: f32, _dpi: f32, _flags: u32, _meas: u32, out: *mut *mut DwObj) -> i32 {
    fac_create_text_layout(this, string, len, fmt, maxw, maxh, out)
}
extern "win64" fn fac_create_typography(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let o = new_obj(vt_typography(), K_DW_TYPOGRAPHY, this as *const u8, Box::into_raw(Box::new(0u8)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn fac_get_gdi_interop(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let o = new_obj(vt_gdiinterop(), K_DW_GDIIOP, this as *const u8, Box::into_raw(Box::new(0u8)) as *mut u8);
    unsafe { *out = o; }
    0
}
extern "win64" fn fac_create_glyph_run_analysis(this: *mut DwObj, _a: *const c_void, _b: u32, _c: *const c_void, _d: u32, _e: *const c_void, _f: u32, _g: *const c_void, _h: *const c_void, out: *mut *mut DwObj) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    e_notimpl()
}
extern "win64" fn fac_create_monitor_rendering_params(this: *mut DwObj, _m: u64, out: *mut *mut DwObj) -> i32 {
    if !out.is_null() { unsafe { *out = new_obj(vt_rendering(), K_DW_RENDERING, this as *const u8, Box::into_raw(Box::new(0u8)) as *mut u8); } }
    0
}
extern "win64" fn fac_create_rendering_params(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if !out.is_null() { unsafe { *out = new_obj(vt_rendering(), K_DW_RENDERING, this as *const u8, Box::into_raw(Box::new(0u8)) as *mut u8); } }
    0
}

// ---- font family table ---------------------------------------------------------
/// Families exposed by the system font collection (the faces the software
/// font engine can actually find, DejaVu first).
pub(crate) const FONT_FAMILIES: [&str; 5] = ["DejaVu Sans", "DejaVu Sans Mono", "DejaVu Serif", "Liberation Sans", "Noto Sans"];

fn make_strings(fac: *const u8, items: Vec<(String, String)>) -> *mut DwObj {
    new_obj(vt_strings(), K_DW_STRINGS, fac, Box::into_raw(Box::new(DwStrings { items })) as *mut u8)
}
fn make_family(fac: *const u8, name: &str) -> *mut DwObj {
    new_obj(vt_family(), K_DW_FAMILY, fac, Box::into_raw(Box::new(DwFamily { name: name.to_string() })) as *mut u8)
}
fn new_font_obj(fac: *const u8, family: &str, weight: u32) -> *mut DwObj { make_font(fac, family, weight) }
fn make_font(fac: *const u8, family: &str, weight: u32) -> *mut DwObj {
    new_obj(vt_font(), K_DW_FONT, fac, Box::into_raw(Box::new(DwFont { family: family.to_string(), weight })) as *mut u8)
}
extern "win64" fn fam_name_of(o: *mut DwObj) -> String {
    if o.is_null() { return String::new(); }
    let (k, p) = unsafe { ((*o).kind, (*o).payload) };
    if k == K_DW_FAMILY && !p.is_null() { return unsafe { &*(p as *const DwFamily) }.name.clone(); }
    if k == K_DW_FONT && !p.is_null() { return unsafe { &*(p as *const DwFont) }.family.clone(); }
    String::new()
}

// ---- IDWriteLocalizedStrings (7 slots) ------------------------------------------
extern "win64" fn strings_get_count(this: *mut DwObj) -> u32 {
    let (k, p) = if this.is_null() { (0, core::ptr::null_mut()) } else { unsafe { ((*this).kind, (*this).payload) } };
    if k == K_DW_STRINGS && !p.is_null() { unsafe { &*(p as *const DwStrings) }.items.len() as u32 } else { 0 }
}
extern "win64" fn strings_find_locale_name(this: *mut DwObj, locale: *const u16, index: *mut u32, exists: *mut i32) -> i32 {
    let want = u16s(locale, -1).to_lowercase();
    let mut found: Option<usize> = None;
    let (k, p) = if this.is_null() { (0, core::ptr::null_mut()) } else { unsafe { ((*this).kind, (*this).payload) } };
    if k == K_DW_STRINGS && !p.is_null() {
        let items = &unsafe { &*(p as *const DwStrings) }.items;
        for (i, (loc, _)) in items.iter().enumerate() {
            if !want.is_empty() && loc.to_lowercase().starts_with(&want[..want.len().min(2)]) { found = Some(i); break; }
        }
        if found.is_none() && !items.is_empty() { found = Some(0); }
    }
    if !index.is_null() { unsafe { *index = found.unwrap_or(0) as u32; } }
    if !exists.is_null() { unsafe { *exists = if found.is_some() { 1 } else { 0 }; } }
    0
}
extern "win64" fn strings_get_string_length(this: *mut DwObj, index: u32, len: *mut u32) -> i32 {
    if len.is_null() { return e_invalidarg(); }
    let (k, p) = if this.is_null() { (0, core::ptr::null_mut()) } else { unsafe { ((*this).kind, (*this).payload) } };
    let n = if k == K_DW_STRINGS && !p.is_null() {
        unsafe { &*(p as *const DwStrings) }.items.get(index as usize).map(|(_, s)| s.encode_utf16().count() as u32).unwrap_or(0)
    } else { 0 };
    unsafe { *len = n; }
    0
}
extern "win64" fn strings_get_string(this: *mut DwObj, index: u32, buf: *mut u16, size: u32) -> i32 {
    if buf.is_null() || size == 0 { return e_invalidarg(); }
    let (k, p) = if this.is_null() { (0, core::ptr::null_mut()) } else { unsafe { ((*this).kind, (*this).payload) } };
    let s = if k == K_DW_STRINGS && !p.is_null() {
        unsafe { &*(p as *const DwStrings) }.items.get(index as usize).map(|(_, s)| s.clone()).unwrap_or_default()
    } else { String::new() };
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    0
}

// ---- IDWriteFontCollection ------------------------------------------------------
extern "win64" fn coll_get_font_family_count(_this: *mut DwObj) -> u32 { FONT_FAMILIES.len() as u32 }
extern "win64" fn coll_get_font_family(this: *mut DwObj, idx: u32, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let name = FONT_FAMILIES.get(idx as usize).copied().unwrap_or(FONT_FAMILIES[0]);
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    unsafe { *out = make_family(fac, name); }
    0
}
/// Windows font names WPF asks for by default (Segoe UI etc.) that do not
/// exist in the Linux software font table: alias them to the first family
/// (DejaVu Sans) so WPF's FontFamily/Typeface lookups succeed instead of
/// falling through to a fail-fast.  `exists` is reported 1 for aliases.
fn font_alias(want: &str) -> Option<&'static str> {
    let w = want.to_ascii_lowercase();
    for n in ["segoe ui", "segoe ui symbol", "segoe ui emoji", "arial", "arial narrow", "calibri",
              "cambria", "candara", "consolas", "corbel", "courier new", "georgia", "impact",
              "lucida console", "microsoft sans serif", "ms shell dlg", "ms shell dlg 2", "palatino linotype",
              "simsun", "tahoma", "times new roman", "trebuchet ms", "verdana", "wingdings",
              "microsoft yahei", "malgun gothic", "meiryo", "yugothic", "global user interface",
              "global sans serif", "global serif", "global monospace", "system"] {
        if w == n { return Some(FONT_FAMILIES[0]); }
    }
    None
}
extern "win64" fn coll_find_family_name(this: *mut DwObj, name: *const u16, index: *mut u32, exists: *mut i32) -> i32 {
    let want = u16s(name, -1);
    let pos = FONT_FAMILIES.iter().position(|f| f.eq_ignore_ascii_case(&want))
        .or_else(|| font_alias(&want).and_then(|a| FONT_FAMILIES.iter().position(|f| *f == a)));
    if !index.is_null() { unsafe { *index = pos.unwrap_or(0) as u32; } }
    if !exists.is_null() { unsafe { *exists = if pos.is_some() { 1 } else { 0 }; } }
    0
}
/// GetFontFromFontFace(IDWriteFontFace*, IDWriteFont**): wrap the face's
/// family/weight into an IDWriteFont (WPF GlyphTypeface.Initialize uses it).
extern "win64" fn coll_get_font_from_font_face(_this: *mut DwObj, face: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let (fam, w) = if !face.is_null() {
        let (k, p) = unsafe { ((*face).kind, (*face).payload) };
        if k == K_DW_FACEFACE && !p.is_null() { let f = unsafe { &*(p as *const DwFace) }; (f.family.clone(), f.weight) } else { (FONT_FAMILIES[0].to_string(), 400) }
    } else { (FONT_FAMILIES[0].to_string(), 400) };
    let fac = if _this.is_null() { core::ptr::null() } else { unsafe { (*_this).factory } };
    unsafe { *out = make_font(fac, &fam, w); }
    0
}

// ---- IDWriteFontFamily / IDWriteFontList / IDWriteFont -----------------------------
extern "win64" fn fam_get_font_collection(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    unsafe { *out = new_obj(vt_collection(), K_DW_COLLECTION, fac, Box::into_raw(Box::new(0u8)) as *mut u8); } 0
}
extern "win64" fn fam_get_font_count(_this: *mut DwObj) -> u32 { 1 }
extern "win64" fn fam_get_font(this: *mut DwObj, _idx: u32, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let name = fam_name_of(this);
    unsafe { *out = make_font(fac, if name.is_empty() { FONT_FAMILIES[0] } else { &name }, 400); } 0
}
extern "win64" fn fam_get_family_names(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let name = fam_name_of(this);
    unsafe { *out = make_strings(fac, vec![("en-us".into(), if name.is_empty() { FONT_FAMILIES[0].into() } else { name })]); }
    0
}
extern "win64" fn fam_get_first_matching_font(this: *mut DwObj, w: u32, _s: u32, _st: u32, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let name = fam_name_of(this);
    unsafe { *out = make_font(fac, if name.is_empty() { FONT_FAMILIES[0] } else { &name }, w); } 0
}
extern "win64" fn fam_get_matching_fonts(this: *mut DwObj, w: u32, s: u32, st: u32, out: *mut *mut DwObj) -> i32 { fam_get_first_matching_font(this, w, s, st, out) }

// ---- IDWriteTypography / InlineObject -------------------------------------------------
extern "win64" fn typo_noop1(_this: *mut DwObj, _a: u32) -> i32 { 0 }
extern "win64" fn typo_noop2(_this: *mut DwObj, _a: u32, _b: *const c_void) -> i32 { 0 }
extern "win64" fn typo_get_count(_this: *mut DwObj) -> u32 { 0 }
extern "win64" fn typo_get_feature(_this: *mut DwObj, _a: u32, _b: *mut c_void) -> i32 { 0 }

// ---- IDWriteGdiInterop ---------------------------------------------------------------
extern "win64" fn gdi_create_font_from_logfont(_this: *mut DwObj, lf: *const u8, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let _ = lf;
    unsafe { *out = new_font_obj(core::ptr::null(), FONT_FAMILIES[0], 400); }
    0
}
extern "win64" fn gdi_convert_font_to_logfont(_this: *mut DwObj, _font: *mut DwObj, lf: *mut u8) -> i32 {
    if !lf.is_null() { unsafe { core::ptr::write_bytes(lf, 0, 92); *(lf as *mut i32) = -16; *(lf.add(16) as *mut i32) = 400; } }
    0
}
extern "win64" fn gdi_create_font_face(_this: *mut DwObj, _font: *mut DwObj, out: *mut *mut DwObj) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } e_notimpl() }

// ---- vtables ---------------------------------------------------------------------------

/// IDWriteFontFile (IUnknown + 6 slots): GetReferenceKey(3), GetLoader(4),
/// Analyze(5).  WPF passes the font file object to CreateFontFace; the
/// software implementation does not read the file.
struct DwFontFile { path: String }
extern "win64" fn ff_analyze(_this: *mut DwObj, is_supported: *mut i32, file_type: *mut u32, face_type: *mut u32, _n: *mut u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] ff_analyze"); }
    // Report a valid TrueType font file with one face (WPF checks is_supported).
    if !is_supported.is_null() { unsafe { *is_supported = 1; } }
    if !file_type.is_null() { unsafe { *file_type = 0 /* DWRITE_FONT_FILE_TYPE_UNKNOWN? use TRUETYPE=1 */; *file_type = 1; } }
    if !face_type.is_null() { unsafe { *face_type = 0 /* DWRITE_FONT_FACE_TYPE_CFF=0; TRUETYPE=2 */; *face_type = 2; } }
    if !_n.is_null() { unsafe { *_n = 1; } }
    0
}
extern "win64" fn ff_get_key(_this: *mut DwObj, key: *mut *mut c_void, size: *mut u32) -> i32 {
    // GetReferenceKey(const void **fontFileReferenceKey, UINT32 *fontFileReferenceKeySize)
    static KEY: [u8; 16] = [0x44,0x65,0x6a,0x61,0x56,0x75,0x53,0x61,0x6e,0x73,0x00,0x00,0x00,0x00,0x00,0x01];
    if !key.is_null() { unsafe { *key = KEY.as_ptr() as *mut c_void; } }
    if !size.is_null() { unsafe { *size = 16; } }
    0
}
/// IDWriteLocalFontFileLoader: IUnknown + CreateStreamFromKey(3),
/// GetFilePathLengthFromKey(4), GetFilePathFromKey(5), GetLastWriteTimeFromKey(6).
/// WPF's FontFile.GetUriPath QIs the loader for IID_IDWriteLocalFontFileLoader
/// (b2d9f3ec-c9fe-4a11-a2ec-d86208f7c0a2) and asks for the file path; we
/// report a fixed software font path.
const FONT_PATH_W: &str = "C:\\Windows\\Fonts\\DejaVuSans.ttf";
fn font_path_utf16() -> Vec<u16> { FONT_PATH_W.encode_utf16().chain(core::iter::once(0)).collect() }
extern "win64" fn lfl_qi(this: *mut DwObj, _riid: *const u8, out: *mut *mut c_void) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    unsafe { *out = this as *mut c_void; }
    common_add_ref(this);
    0
}
extern "win64" fn lfl_create_stream(_this: *mut DwObj, _key: *const c_void, _ks: u32, out: *mut *mut c_void) -> i32 {
    if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } }
    0x8000_4005u32 as i32
}
extern "win64" fn lfl_get_path_len(_this: *mut DwObj, _key: *const c_void, _ks: u32, out: *mut u32) -> i32 {
    if !out.is_null() { unsafe { *out = FONT_PATH_W.encode_utf16().count() as u32; } }
    0
}
extern "win64" fn lfl_get_path(_this: *mut DwObj, _key: *const c_void, _ks: u32, buf: *mut u16, len: u32) -> i32 {
    if buf.is_null() || len == 0 { return e_invalidarg(); }
    let v = font_path_utf16();
    let n = (len as usize).min(v.len());
    unsafe { for i in 0..n { *buf.add(i) = v[i]; } }
    0
}
extern "win64" fn lfl_get_time(_this: *mut DwObj, _key: *const c_void, _ks: u32, out: *mut u64) -> i32 {
    if !out.is_null() { unsafe { *out = 0x01D0_0000_0000_0000u64; } }
    0
}
extern "win64" fn vt_local_loader() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![lfl_qi as usize, common_add_ref as usize, common_release as usize,
            lfl_create_stream as usize, lfl_get_path_len as usize, lfl_get_path as usize, lfl_get_time as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn ff_get_loader(this: *mut DwObj, out: *mut *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] ff_get_loader"); }
    if !out.is_null() {
        let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
        let o = new_obj(vt_local_loader(), K_DW_LOADER, fac, core::ptr::null_mut());
        unsafe { *out = o as *mut c_void; }
    }
    0
}
extern "win64" fn vt_fontfile() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![common_qi as usize, common_add_ref as usize, common_release as usize,
            ff_get_key as usize, ff_get_loader as usize, ff_analyze as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

/// IDWriteTextAnalyzer (IUnknown + 10 slots + 1.x extras): minimal software
/// implementation used by WPF's TextFormatter (MS.Internal.TextFormatting).
/// Analyze* return S_OK with trivial results; GetGlyphs/GetGlyphPlacements
/// report one cluster per character with a zero glyph (WPF only needs the
/// line metrics/width to lay out).
#[repr(C)]
struct GlyphRunOut { text_len: u32, glyph_len: u32, cluster_len: u32 }
fn ta_call_sink(sink: *mut c_void, slot: usize, a: u64, b: u32, c: u64, d: u64) -> i32 {
    if sink.is_null() { return 0; }
    let vt = unsafe { *(sink as *const *const usize) };
    if vt.is_null() { return 0; }
    let f: extern "win64" fn(*mut c_void, u64, u32, u64, u64, u64) -> i32 = unsafe { core::mem::transmute(*(vt.add(slot))) };
    f(sink, a, b, c, d, 0)
}
/// IDWriteTextAnalyzer::AnalyzeScript(source, position, length, sink): calls
/// sink->SetScriptAnalysis(position, length, &{script=0, shapingLevel=0}).
extern "win64" fn ta_analyze_script(_this: *mut DwObj, _source: *mut c_void, pos: u32, len: u32, sink: *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] textanalyzer AnalyzeScript pos={} len={} sink={:p}", pos, len, sink); }
    let sa = [0u16, 0u16];
    let r = ta_call_sink(sink, 3, pos as u64, len, sa.as_ptr() as u64, 0);
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] SetScriptAnalysis ret={:#x}", r); }
    r
}
/// AnalyzeBidi(source, position, length, sink): sink->SetBidiLevel(pos, len, 0, 0).
extern "win64" fn ta_analyze_bidi(_this: *mut DwObj, _source: *mut c_void, pos: u32, len: u32, sink: *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] textanalyzer AnalyzeBidi pos={} len={}", pos, len); }
    let r = ta_call_sink(sink, 5, pos as u64, len, 0, 0);
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] SetBidiLevel ret={:#x}", r); }
    r
}
/// AnalyzeNumberSubstitution(source, position, length, sink): sink->SetNumberSubstitution(pos, len, &default).
extern "win64" fn ta_analyze_number(_this: *mut DwObj, _source: *mut c_void, pos: u32, len: u32, sink: *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] textanalyzer AnalyzeNumberSubstitution pos={} len={}", pos, len); }
    // IDWriteNumberSubstitution is a COM object (IUnknown only); WPF's sink
    // stores the pointer and later passes it to GetGlyphs.
    let ns = new_obj(vt_numsub(), K_DW_NUMSUB, _this as *const u8, core::ptr::null_mut());
    let ns_ptr = ns as u64;
    let r = ta_call_sink(sink, 6, pos as u64, len, ns_ptr, 0);
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] SetNumberSubstitution ret={:#x}", r); }
    r
}
/// AnalyzeLineBreakpoints(source, position, length, sink): sink->SetLineBreakpoints(pos, len, array).
extern "win64" fn ta_analyze_line_breakpoints(_this: *mut DwObj, _source: *mut c_void, pos: u32, len: u32, sink: *mut c_void) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] textanalyzer AnalyzeLineBreakpoints pos={} len={}", pos, len); }
    let n = len as usize;
    let mut buf = vec![0u8; n * 2];
    for i in 0..n { buf[i * 2] = 1; } // allowed = 1
    let r = ta_call_sink(sink, 4, pos as u64, len, buf.as_ptr() as u64, 0);
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] SetLineBreakpoints ret={:#x}", r); }
    r
}
extern "win64" fn ta_get_glyphs(_this: *mut DwObj, text_len: u32, text: *const u16, _fnt_face: *mut DwObj, _cl: *mut u32, _cll: u32, _clp: *mut u32, _glyphs: *mut u16, _props: *mut c_void, _gi: *mut u16, _gl: *mut u32, _glc: *mut u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] textanalyzer GetGlyphs len={}", text_len); }
    if text.is_null() || _glyphs.is_null() || _gl.is_null() { return e_invalidarg(); }
    unsafe {
        for i in 0..text_len as usize { *_glyphs.add(i) = 0; }
        *_gl = text_len;
        if !_cl.is_null() { for i in 0..text_len as usize { *(_cl as *mut u32).add(i) = *text.add(i) as u32; } }
    }
    let _ = (_cll, _clp, _props, _gi, _fnt_face, _glc);
    0
}
extern "win64" fn ta_get_glyph_placements(_this: *mut DwObj, _text_len: u32, _glyphs: *const u16, _gl: u32, _props: *mut c_void, _script: *mut c_void, _fnt_face: *mut DwObj, _adv: *mut f32, _off: *mut c_void, _cl: *const u32, _cll: u32, _clp: *mut u32, _gi: *mut u16, _gl2: *mut u32, _flags: u32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] textanalyzer GetGlyphPlacements glyphs={}", _gl); }
    if !_adv.is_null() { for i in 0.._gl as usize { unsafe { *_adv.add(i) = 7.0; } } }
    if !_off.is_null() { unsafe { core::ptr::write_bytes(_off as *mut u8, 0, _gl as usize * 8); } }
    0
}
extern "win64" fn vt_text_analyzer() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IUnknown(0-2) AnalyzeScript(3) AnalyzeBidi(4) AnalyzeNumberSubstitution(5)
        // AnalyzeLineBreakpoints(6) GetGlyphs(7) GetGlyphPlacements(8)
        let v: Vec<usize> = vec![common_qi as usize, common_add_ref as usize, common_release as usize,
            ta_analyze_script as usize, ta_analyze_bidi as usize, ta_analyze_number as usize,
            ta_analyze_line_breakpoints as usize, ta_get_glyphs as usize, ta_get_glyph_placements as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_numsub() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![common_qi as usize, common_add_ref as usize, common_release as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn fac_create_text_analyzer(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    unsafe { *out = new_obj(vt_text_analyzer(), K_DW_TEXTANALYZER, this as *const u8, core::ptr::null_mut()); }
    0
}
extern "win64" fn vt_factory() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDWriteFactory2 vtable has 31 slots (IUnknown + IDWriteFactory 24 + Factory1 2 + Factory2 5).
        let mut v: Vec<usize> = vec![0; 31];
        v[0] = common_qi as usize; v[1] = common_add_ref as usize; v[2] = common_release as usize;
        // Official IDWriteFactory vtable order (dwrite.h):
        //  3 GetSystemFontCollection        4 CreateCustomFontCollection
        //  5 RegisterFontCollectionLoader   6 UnregisterFontCollectionLoader
        //  7 CreateFontFileReference        8 CreateCustomFontFileReference
        //  9 CreateFontFace                 10 CreateRenderingParams
        // 11 CreateMonitorRenderingParams   12 CreateCustomRenderingParams
        // 13 RegisterFontFileLoader         14 UnregisterFontFileLoader
        // 15 CreateTextFormat               16 CreateTypography
        // 17 GetGdiInterop                  18 CreateTextLayout
        // 19 CreateGdiCompatibleTextLayout  20 CreateEllipsisTrimmingSign
        // 21 CreateTextAnalyzer             22 CreateNumberSubstitution
        // 23 CreateGlyphRunAnalysis
        v[3] = fac_get_system_font_collection as usize;
        v[4] = fac_create_custom_collection as usize;
        v[5] = fac_register_loader as usize;       // RegisterFontCollectionLoader
        v[6] = fac_register_loader as usize;       // UnregisterFontCollectionLoader
        v[7] = fac_create_font_file_ref as usize;  // CreateFontFileReference
        v[8] = fac_create_font_file_ref as usize;  // CreateCustomFontFileReference
        v[9] = fac_create_font_face_slot9 as usize; // CreateFontFace
        v[10] = fac_create_rendering_params as usize;
        v[11] = fac_create_monitor_rendering_params as usize;
        v[12] = fac_create_custom_rendering_params as usize;
        v[13] = fac_register_file_loader as usize; // RegisterFontFileLoader
        v[14] = fac_register_file_loader as usize; // UnregisterFontFileLoader
        v[15] = fac_create_text_format as usize;
        v[16] = fac_create_typography as usize;
        v[17] = fac_get_gdi_interop as usize;
        v[18] = fac_create_text_layout as usize;
        v[19] = fac_create_gdi_compatible_text_layout as usize;
        v[20] = fac_s20 as usize; // CreateEllipsisTrimmingSign
        v[21] = fac_create_text_analyzer as usize; // CreateTextAnalyzer
        v[22] = fac_s22 as usize; // CreateNumberSubstitution
        v[23] = fac_create_glyph_run_analysis as usize;
        // IDWriteFactory1/2 extras (verified against dwrite_1/2.h vtable order):
        //   24 GetEudcFontCollection
        //   25 IDWriteFactory1::CreateCustomRenderingParams (overload)
        //   26 GetSystemFontFallback            (IDWriteFactory2 slot 0xd0 = 26*8)
        //   27 CreateFontFallbackBuilder
        //   28 TranslateColorGlyphRun
        //   29 CreateCustomRenderingParams (Factory2 overload)
        //   30 CreateGlyphRunAnalysis (Factory2 overload)
        v[24] = fac_get_eudc_font_collection as usize;
        v[25] = fac_s25 as usize;
        v[26] = fac_get_system_font_fallback as usize; // IDWriteFactory2 slot 26 (0xd0)
        v[27] = fac_create_font_fallback_builder as usize;
        v[28] = fac_s28 as usize;
        v[29] = fac_s29 as usize;
        v[30] = fac_s30 as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn fac_stub24(_a: u64, _b: u64, _c: u64, _d: u64) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() {
        eprintln!("[dwrite] fac_stub24 this={:#x} a={:#x} b={:#x} c={:#x} d={:#x}", _a, _b, _c, _d, 0u64);
    }
    e_notimpl()
}
macro_rules! fac_slot {
    ($name:ident, $slot:expr) => {
        extern "win64" fn $name(_a: u64, _b: u64, _c: u64, _d: u64) -> i32 {
            if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() {
                eprintln!("[dwrite] factory slot {} called this={:#x} a={:#x} b={:#x} c={:#x}", $slot, _a, _b, _c, _d);
            }
            e_notimpl()
        }
    };
}
fac_slot!(fac_s4, 4); fac_slot!(fac_s5, 5); fac_slot!(fac_s6, 6); fac_slot!(fac_s8, 8);
fac_slot!(fac_s12, 12); fac_slot!(fac_s13, 13); fac_slot!(fac_s14, 14);
fac_slot!(fac_s20, 20); fac_slot!(fac_s21, 21); fac_slot!(fac_s22, 22);
extern "win64" fn fac_s25(_a: u64, _b: u64, _c: u64, _d: u64, _e: u64, _f: u64) -> i32 { e_notimpl() }
extern "win64" fn fac_s28(_a: u64, _b: u64, _c: u64, _d: u64) -> i32 { e_notimpl() }
extern "win64" fn fac_s29(_a: u64, _b: u64, _c: u64, _d: u64) -> i32 { e_notimpl() }
extern "win64" fn fac_s30(_a: u64, _b: u64, _c: u64, _d: u64) -> i32 { e_notimpl() }
/// IDWriteFactory1::GetEudcFontCollection(out, checkForUpdates): return the
/// same software collection (EUDC-specific coverage is not modeled).
extern "win64" fn fac_get_eudc_font_collection(this: *mut DwObj, out: *mut *mut DwObj, _updates: i32) -> i32 {
    fac_get_system_font_collection(this, out, 0)
}
/// IDWriteFactory2::CreateFontFallbackBuilder(out): a minimal builder object
/// (AddMapping/AddMappingWithFallback return S_OK with no mappings).
extern "win64" fn fac_create_font_fallback_builder(_this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    unsafe { *out = new_obj(vt_fallback_builder(), K_DW_FALLBACK, core::ptr::null(), Box::into_raw(Box::new(0u8)) as *mut u8); }
    0
}
extern "win64" fn vt_fallback_builder() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDWriteFontFallbackBuilder: IUnknown(0-2), AddMapping(3),
        // AddMappingWithFallback(4), CreateFontFallback(5).
        let v: Vec<usize> = vec![
            common_qi as usize, common_add_ref as usize, common_release as usize,
            fb_add_mapping as usize, fb_add_mapping2 as usize, fb_create_fallback as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn fb_add_mapping(_this: *mut DwObj, _ranges: *const c_void, _n: u32, _fam: *const u16, _coll: *mut c_void, _scale: f32) -> i32 { 0 }
extern "win64" fn fb_add_mapping2(_this: *mut DwObj, _ranges: *const c_void, _n: u32, _fallback: *mut c_void) -> i32 { 0 }
extern "win64" fn fb_create_fallback(this: *mut DwObj, _locale: *const u16, _base: *mut c_void, _out: *mut *mut DwObj) -> i32 {
    fac_get_system_font_fallback(this, _out)
}
// P3: WPF's FontFamily..cctor (MS.Internal.FontCache.DWriteFactory) calls the
// factory's font-loader registration slots while building its IDWriteFactory
// wrappers:
//   6  RegisterFontCollectionLoader, 8 UnregisterFontCollectionLoader,
//   12 RegisterFontFileLoader, 13 UnregisterFontFileLoader,
//   14 CreateFontFileReference, 20 CreateCustomFontCollection,
//   21 CreateCustomFontSet, 22 CreateFontFace? (kept E_NOTIMPL where absent)
// These registrations succeed on Windows (the loader objects are only invoked
// later when a custom font collection is enumerated); returning E_NOTIMPL
// here makes WPF's DWriteFactory..cctor throw TypeInitializationException.
extern "win64" fn fac_register_loader(_this: *mut DwObj, _loader: *mut c_void) -> i32 { 0 }
/// CreateCustomFontCollection(loader, key, keySize, out): returns the same
/// software font collection as GetSystemFontCollection (WPF uses it for
/// packaged font files).
extern "win64" fn fac_create_custom_collection(this: *mut DwObj, _loader: *mut c_void, _key: *const c_void, _key_len: u32, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    fac_get_system_font_collection(this, out, 0)
}
/// CreateCustomRenderingParams(gamma, contrast, level, clearTypeLevel, pixelGeometry, renderingMode, out)
extern "win64" fn fac_create_custom_rendering_params(this: *mut DwObj, _g: f32, _c: f32, _l: f32, _ct: f32, _pg: u32, _rm: u32, out: *mut *mut DwObj) -> i32 {
    if !out.is_null() { unsafe { *out = new_obj(vt_rendering(), K_DW_RENDERING, this as *const u8, Box::into_raw(Box::new(0u8)) as *mut u8); } }
    0
}
extern "win64" fn fac_register_file_loader(_this: *mut DwObj, _loader: *mut c_void) -> i32 { 0 }
extern "win64" fn fac_create_font_file_ref(this: *mut DwObj, path: *const u16, _loader: *mut c_void, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let p = u16s(path, -1);
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] CreateFontFileReference path={:?}", p); }
    let o = new_obj(vt_fontfile(), K_DW_FONTFILE, this as *const u8, Box::into_raw(Box::new(DwFontFile { path: p })) as *mut u8);
    unsafe { *out = o; }
    0
}

extern "win64" fn vt_text_format() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let mut v: Vec<usize> = vec![0; 28];
        v[0] = common_qi as usize; v[1] = common_add_ref as usize; v[2] = common_release as usize;
        v[3] = fmt_set_text_alignment as usize;
        v[4] = fmt_set_paragraph_alignment as usize;
        v[5] = fmt_set_word_wrapping as usize;
        v[6] = fmt_set_reading_direction as usize;
        v[7] = fmt_set_flow_direction as usize;
        v[8] = fmt_set_tab_stop as usize;
        v[9] = fmt_set_trimming as usize;
        v[10] = fmt_set_line_spacing as usize;
        v[11] = fmt_get_text_alignment as usize;
        v[12] = fmt_get_paragraph_alignment as usize;
        v[13] = fmt_get_word_wrapping as usize;
        v[14] = fmt_get_reading_direction as usize;
        v[15] = fmt_get_flow_direction as usize;
        v[16] = fmt_get_tab_stop as usize;
        v[17] = fmt_get_trimming as usize;
        v[18] = fmt_get_line_spacing as usize;
        v[19] = fmt_get_font_collection as usize;
        v[20] = fmt_get_font_family_name_length as usize;
        v[21] = fmt_get_font_family_name as usize;
        v[22] = fmt_get_font_weight as usize;
        v[23] = fmt_get_font_style as usize;
        v[24] = fmt_get_font_stretch as usize;
        v[25] = fmt_get_font_size as usize;
        v[26] = fmt_get_locale_name_length as usize;
        v[27] = fmt_get_locale_name as usize;
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_text_layout() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // first 28 slots identical to IDWriteTextFormat
        let base = unsafe { core::slice::from_raw_parts(vt_text_format(), 28) }.to_vec();
        let mut v = base;
        // 28 SetMaxWidth, 29 SetMaxHeight, 30 SetFontCollection, 31 SetFontFamilyName,
        // 32 SetFontWeight, 33 SetFontStyle, 34 SetFontStretch, 35 SetFontSize,
        // 36 SetUnderline, 37 SetStrikethrough, 38 SetDrawingEffect, 39 SetInlineObject,
        // 40 SetTypography, 41 SetLocaleName, 42 GetMaxWidth, 43 GetMaxHeight,
        // 44..57 getters, 58 Draw, 59 GetLineMetrics, 60 GetMetrics, 61 GetOverhangMetrics,
        // 62 GetClusterMetrics, 63 DetermineMinWidth, 64 HitTestPoint, 65 HitTestTextPosition,
        // 66 HitTestTextRange
        v.push(lay_set_max_width as usize);
        v.push(lay_set_max_height as usize);
        v.push(lay_noop_ptr as usize);
        v.push(lay_noop_ptr as usize);
        v.push(lay_noop_i32 as usize);
        v.push(lay_noop_i32 as usize);
        v.push(lay_noop_i32 as usize);
        v.push(lay_noop_f32 as usize);
        v.push(lay_set_underline as usize);
        v.push(lay_set_strikethrough as usize);
        v.push(lay_noop_ptr as usize);
        v.push(lay_noop_2ptr as usize);
        v.push(lay_noop_ptr as usize);
        v.push(lay_noop_ptr as usize);
        v.push(lay_get_max_width as usize);
        v.push(lay_get_max_height as usize);
        // getters 44..57
        v.push(fmt_get_font_collection as usize);
        v.push(fmt_get_font_family_name_length as usize);
        v.push(fmt_get_font_family_name as usize);
        v.push(fmt_get_font_weight as usize);
        v.push(fmt_get_font_style as usize);
        v.push(fmt_get_font_stretch as usize);
        v.push(fmt_get_font_size as usize);
        v.push(lay_get_flag as usize);   // GetUnderline
        v.push(lay_get_flag as usize);   // GetStrikethrough
        v.push(lay_get_none as usize);   // GetDrawingEffect
        v.push(lay_get_none as usize);   // GetInlineObject
        v.push(lay_get_none as usize);   // GetTypography
        v.push(fmt_get_locale_name_length as usize);
        v.push(fmt_get_locale_name as usize);
        v.push(lay_draw as usize);       // Draw
        v.push(lay_get_line_metrics as usize);
        v.push(lay_get_metrics as usize);
        v.push(lay_get_overhang_metrics as usize);
        v.push(lay_get_cluster_metrics as usize);   // 62 GetClusterMetrics
        v.push(lay_determine_min_width as usize);
        v.push(lay_hit_test_point as usize);
        v.push(lay_hit_test_text_position as usize);
        v.push(lay_hit_test_text_range as usize);
        // IDWriteTextLayout1 extras: 67 SetPairKerning, 68 GetPairKerning,
        // 69 SetCharacterSpacing, 70 GetCharacterSpacing
        v.push(lay_set_pair_kerning as usize);
        v.push(lay_get_pair_kerning as usize);
        v.push(lay_set_character_spacing as usize);
        v.push(lay_get_character_spacing as usize);
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn lay_set_pair_kerning(this: *mut DwObj, _start: u32, _len: u32, enabled: i32) -> i32 {
    if let Some(f) = obj_fmt(this) { f.pair_kerning = enabled != 0; } 0
}
extern "win64" fn lay_get_pair_kerning(this: *mut DwObj, _pos: u32, out: *mut i32) -> i32 {
    if !out.is_null() { unsafe { *out = obj_fmt(this).map(|f| f.pair_kerning as i32).unwrap_or(0); } } 0
}
/// SetCharacterSpacing(start, len, leadingSpacing, trailingSpacing, minimumAdvanceWidth):
/// the extra per-character advance is (leading + trailing) in DIPs, applied to
/// every glyph in DrawGlyphRun and to layout metrics.
extern "win64" fn lay_set_character_spacing(this: *mut DwObj, _start: u32, _len: u32, lead: f32, trail: f32, _min_adv: f32) -> i32 {
    if let Some(f) = obj_fmt(this) { f.char_spacing = lead + trail; } 0
}
extern "win64" fn lay_get_character_spacing(this: *mut DwObj, _pos: u32, lead: *mut f32, trail: *mut f32, _min_adv: *mut f32) -> i32 {
    let cs = obj_fmt(this).map(|f| f.char_spacing).unwrap_or(0.0);
    if !lead.is_null() { unsafe { *lead = cs / 2.0; } }
    if !trail.is_null() { unsafe { *trail = cs / 2.0; } }
    0
}
extern "win64" fn lay_get_flag(_this: *mut DwObj) -> i32 { 0 }
extern "win64" fn lay_set_underline(this: *mut DwObj, _start: u32, _len: u32, enabled: i32) -> i32 {
    if let Some(f) = obj_fmt(this) { f.underline = enabled != 0; } 0
}
extern "win64" fn lay_set_strikethrough(this: *mut DwObj, _start: u32, _len: u32, enabled: i32) -> i32 {
    if let Some(f) = obj_fmt(this) { f.strikethrough = enabled != 0; } 0
}
extern "win64" fn lay_get_none(_this: *mut DwObj, out: *mut *mut c_void) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } 0 }
/// IDWriteTextLayout::Draw(ctx, renderer, originX, originY): lays out the
/// text and calls renderer->DrawGlyphRun for each line (plus pixel-snapping
/// helpers when the renderer provides them).  Glyph indices are the Unicode
/// code points of each character (our software renderer consumes them that
/// way); advances come from the TrueType metrics.
extern "win64" fn lay_draw(this: *mut DwObj, ctx: *mut c_void, renderer: *mut c_void, ox: f32, oy: f32) -> i32 {
    let Some(f) = obj_fmt(this) else { return e_invalidarg(); };
    if renderer.is_null() { return e_invalidarg(); }
    let px = px_size(f);
    let r = layout_text(f, if f.max_width > 0.0 { f.max_width } else { 0.0 });
    let vt = unsafe { *(renderer as *const *const usize) };
    if vt.is_null() { return e_invalidarg(); }
    // GetPixelsPerDip(ctx, renderer, float *ppd) at slot 5; GetCurrentTransform
    // at slot 4 (D2D1_MATRIX_3X2_F*).  Both optional; failures are ignored.
    let mut ppd: f32 = 1.0;
    let get_ppd: extern "win64" fn(*mut c_void, *mut c_void, *mut f32) -> i32 = unsafe { core::mem::transmute(*(vt.add(5))) };
    let _ = get_ppd(ctx, renderer, &mut ppd);
    if ppd <= 0.0 { ppd = 1.0; }
    let mut xf = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let get_xf: extern "win64" fn(*mut c_void, *mut c_void, *mut f32) -> i32 = unsafe { core::mem::transmute(*(vt.add(4))) };
    let _ = get_xf(ctx, renderer, xf.as_mut_ptr());
    let draw_glyph_run: extern "win64" fn(*mut c_void, *mut c_void, f32, f32, u32, *const u8, *const u8, *mut c_void) -> i32 =
        unsafe { core::mem::transmute(*(vt.add(6))) };
    let mut line_y = oy;
    let lh = r.line_height;
    for line in &r.lines {
        let lw_px = crate::font::measure(line, px).0;
        let xoff = match f.text_align {
            1 => if f.max_width > 0.0 { (f.max_width - lw_px as f32).max(0.0) } else { 0.0 },
            2 => if f.max_width > 0.0 { ((f.max_width - lw_px as f32) / 2.0).max(0.0) } else { 0.0 },
            _ => 0.0,
        };
        let chars: Vec<char> = line.chars().collect();
        let n = chars.len();
        let mut indices: Vec<u16> = Vec::with_capacity(n);
        let mut advances: Vec<f32> = Vec::with_capacity(n);
        for &c in &chars {
            indices.push(c as u32 as u16);
            advances.push(crate::font::advance(c as u32, px) as f32 + f.char_spacing.max(-(crate::font::advance(c as u32, px) as f32 - 0.5)));
        }
        let mut offsets = vec![0u8; n * 8]; // DWRITE_GLYPH_OFFSET { advanceOffset, ascenderOffset }
        // DWRITE_GLYPH_RUN (48 bytes): fontFace@0, fontEmSize@8, glyphCount@12,
        // glyphIndices@16, glyphAdvances@24, glyphOffsets@32, isSideways@40,
        // bidiLevel@44.
        let mut run = [0u8; 48];
        unsafe {
            *(run.as_mut_ptr().add(8) as *mut f32) = px as f32;
            *(run.as_mut_ptr().add(12) as *mut u32) = n as u32;
            *(run.as_mut_ptr().add(16) as *mut *const u16) = indices.as_ptr();
            *(run.as_mut_ptr().add(24) as *mut *const f32) = advances.as_ptr();
            *(run.as_mut_ptr().add(32) as *mut *const u8) = offsets.as_ptr();
            *(run.as_mut_ptr().add(40) as *mut i32) = 0;
            *(run.as_mut_ptr().add(44) as *mut u32) = 0;
        }
        // DWRITE_GLYPH_RUN_DESCRIPTION (40 bytes): localeName@0, string@8,
        // stringLength@16, clusterMap@24, textPosition@32.
        let wtext: Vec<u16> = line.encode_utf16().collect();
        let mut desc = [0u8; 40];
        unsafe {
            *(desc.as_mut_ptr().add(8) as *mut *const u16) = wtext.as_ptr();
            *(desc.as_mut_ptr().add(16) as *mut u32) = wtext.len() as u32;
        }
        let hr = draw_glyph_run(ctx, renderer, ox + xoff, line_y, 0, run.as_ptr(), desc.as_ptr(), core::ptr::null_mut());
        if hr < 0 { return hr; }
        // Optional underline / strikethrough callbacks (IDWriteTextRenderer slots
        // 7 and 8).  We call them with the run's width when the layout has the
        // corresponding flag/range set (SetUnderline/SetStrikethrough are
        // currently whole-layout flags in our format state).
        let total_w: f32 = advances.iter().sum();
        for (slot, flag) in [(7usize, f.underline), (8usize, f.strikethrough)] {
            if flag {
                let cb: extern "win64" fn(*mut c_void, *mut c_void, f32, f32, *const u8, *mut c_void) -> i32 = unsafe { core::mem::transmute(*(vt.add(slot))) };
                let mut u = [0u8; 32]; // DWRITE_UNDERLINE/DWRITE_STRIKETHROUGH (32 bytes on x64)
                unsafe {
                    *(u.as_mut_ptr() as *mut f32) = total_w;
                    *(u.as_mut_ptr().add(4) as *mut f32) = 1.0;
                    *(u.as_mut_ptr().add(8) as *mut f32) = 2.0;
                }
                let r2 = cb(ctx, renderer, ox + xoff, line_y, u.as_ptr(), core::ptr::null_mut());
                if r2 < 0 { return r2; }
            }
        }
        line_y += lh;
    }
    0
}
extern "win64" fn lay_hit_test_point(_this: *mut DwObj, _x: f32, _y: f32, _trailing: *mut i32, _hit: *mut u8) -> i32 { 0 }
extern "win64" fn lay_hit_test_text_range(_this: *mut DwObj, _pos: u32, _len: u32, _ox: f32, _oy: f32, _out: *mut u8, _count: u32, _actual: *mut u32) -> i32 { if !_actual.is_null() { unsafe { *_actual = 0; } } 0 }

extern "win64" fn vt_strings() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDWriteLocalizedStrings (7 slots): IUnknown + GetCount,
        // FindLocaleName, GetLocaleNameLength, GetLocaleName, GetStringLength,
        // GetString.
        let v: Vec<usize> = vec![
            common_qi as usize, common_add_ref as usize, common_release as usize,
            strings_get_count as usize, strings_find_locale_name as usize,
            strings_get_locale_name_length as usize, strings_get_locale_name as usize,
            strings_get_string_length as usize, strings_get_string as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn strings_get_locale_name_length(this: *mut DwObj, index: u32, len: *mut u32) -> i32 {
    if len.is_null() { return e_invalidarg(); }
    let (k, p) = if this.is_null() { (0, core::ptr::null_mut()) } else { unsafe { ((*this).kind, (*this).payload) } };
    let n = if k == K_DW_STRINGS && !p.is_null() {
        unsafe { &*(p as *const DwStrings) }.items.get(index as usize).map(|(l, _)| l.encode_utf16().count() as u32).unwrap_or(0)
    } else { 0 };
    unsafe { *len = n; }
    0
}
extern "win64" fn strings_get_locale_name(this: *mut DwObj, index: u32, buf: *mut u16, size: u32) -> i32 {
    if buf.is_null() || size == 0 { return e_invalidarg(); }
    let (k, p) = if this.is_null() { (0, core::ptr::null_mut()) } else { unsafe { ((*this).kind, (*this).payload) } };
    let s = if k == K_DW_STRINGS && !p.is_null() {
        unsafe { &*(p as *const DwStrings) }.items.get(index as usize).map(|(l, _)| l.clone()).unwrap_or_default()
    } else { String::new() };
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(size as usize - 1);
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n); *buf.add(n) = 0; }
    0
}
// ---- IDWriteFontFace (software metrics over the TrueType engine) ----------------
extern "win64" fn face_get_type(_this: *mut DwObj) -> u32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_get_type"); } 0 /* DWRITE_FONT_FACE_TYPE_TRUETYPE */ }
/// GetFiles(ppFontFile[], numberOfFiles): WPF's GlyphTypeface..ctor calls
/// GetFileZero() which requires a non-null IDWriteFontFile*.  Return a shared
/// software font file object.
extern "win64" fn face_get_files(this: *mut DwObj, number_of_files: *mut u32, fontfiles: *mut *mut DwObj) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_get_files this={:p} count={:p} files={:p}", this, number_of_files, fontfiles); }
    // GetFiles(UINT32 *number_of_files, IDWriteFontFile **fontfiles): WPF's
    // GlyphTypeface..ctor calls GetFileZero() which requires a non-null
    // IDWriteFontFile*.  Fill files[0] with a software font file object when
    // the caller supplies room (number_of_files is in/out: capacity on entry,
    // count on exit).
    let cap = if number_of_files.is_null() { 0 } else { unsafe { *number_of_files } };
    if !fontfiles.is_null() && cap > 0 {
        let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
        let ff = new_obj(vt_fontfile(), K_DW_FONTFILE, fac, Box::into_raw(Box::new(DwFontFile { path: "DejaVuSans".into() })) as *mut u8);
        unsafe { *fontfiles = ff; }
    }
    if !number_of_files.is_null() { unsafe { *number_of_files = 1; } }
    0
}
extern "win64" fn face_get_index(_this: *mut DwObj) -> u32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_get_index"); } 0 }
extern "win64" fn face_get_simulations(_this: *mut DwObj) -> u32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_get_simulations"); } 0 }
extern "win64" fn face_is_symbol(_this: *mut DwObj) -> i32 { 0 }
extern "win64" fn face_get_metrics(_this: *mut DwObj, out: *mut u8) {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_get_metrics"); }
    // DWRITE_FONT_METRICS (20 bytes): designUnitsPerEm@0, ascent@2, descent@4, lineGap@6,
    // capHeight@8, xHeight@10, underlinePosition@12, underlineThickness@14,
    // strikethroughPosition@16, strikethroughThickness@18.
    if out.is_null() { return; }
    unsafe { core::ptr::write_bytes(out, 0, 20);
        *(out as *mut u16) = 2048; *(out.add(2) as *mut u16) = 1901; *(out.add(4) as *mut u16) = 483;
        *(out.add(6) as *mut u16) = 0; *(out.add(8) as *mut u16) = 1493; *(out.add(10) as *mut u16) = 1118;
        *(out.add(12) as *mut i16) = -175; *(out.add(14) as *mut u16) = 90;
        *(out.add(16) as *mut i16) = 500; *(out.add(18) as *mut u16) = 100; }
}
extern "win64" fn face_get_glyph_count(_this: *mut DwObj) -> u16 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_get_glyph_count"); } 4000 }
/// GetDesignGlyphMetrics(glyphIndices, count, DWRITE_GLYPH_METRICS*, isSideways):
/// DWRITE_GLYPH_METRICS is 14 x int32/u16 fields = 28 bytes:
/// advanceWidth, leftSideBearing, rightSideBearing, topSideBearing,
/// bottomSideBearing, verticalAdvance, verticalOriginY, etc (all UINT32/INT32).
extern "win64" fn face_get_design_glyph_metrics(this: *mut DwObj, glyphs: *const u16, count: u32, out: *mut u8, _sideways: i32) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { let g0 = if glyphs.is_null() { 0 } else { unsafe { *glyphs } }; eprintln!("[dwrite] face_get_design_glyph_metrics count={} g0={} sideways={}", count, g0, _sideways); }
    if glyphs.is_null() || out.is_null() { return e_invalidarg(); }
    let em = 2048u32 as f32;
    for i in 0..count as usize {
        let gid = unsafe { *glyphs.add(i) } as u32;
        let ch = char::from_u32(gid).unwrap_or(' ');
        let adv = crate::font::advance(ch as u32, 100) as u32; // at 100px
        let aw = (adv as f32 / 100.0 * em) as u32;
        let p = unsafe { out.add(i * 28) };
        // DWRITE_GLYPH_METRICS: leftSideBearing, advanceWidth, rightSideBearing,
        // topSideBearing, advanceHeight, bottomSideBearing, verticalOriginY.
        unsafe {
            let vals: [i32; 7] = [0, aw as i32, 0, (1493.0f32 / 2048.0 * em) as i32, 0, -(483.0f32 / 2048.0 * em) as i32, 0];
            for (k, v) in vals.iter().enumerate() { *(p.add(k * 4) as *mut i32) = *v; }
        }
    }
    0
}
extern "win64" fn face_get_glyph_indices(this: *mut DwObj, codepoints: *const u32, count: u32, out: *mut u16) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { let c0 = if codepoints.is_null() { 0 } else { unsafe { *codepoints } }; eprintln!("[dwrite] face_get_glyph_indices count={} c0={:#x}", count, c0); }
    if codepoints.is_null() || out.is_null() { return e_invalidarg(); }
    for i in 0..count as usize {
        let cp = unsafe { *codepoints.add(i) };
        // Glyph id: our renderer consumes Unicode code points directly (the
        // TrueType engine maps code point -> glyph internally); return the
        // code point as the glyph index for consistency with DrawGlyphRun.
        // WPF's FontFaceLayoutInfo indexes per-glyph bitmaps of GlyphCount
        // (4000) entries with these values (ComputeTypographyAvailabilities),
        // so map anything >= GlyphCount to the .notdef glyph 0.
        unsafe { *out.add(i) = if cp < 4000 { cp as u16 } else { 0 }; }
    }
    0
}
extern "win64" fn face_try_get_font_table(_this: *mut DwObj, tag: u32, data: *mut *const c_void, size: *mut u32, ctx: *mut *mut c_void, exists: *mut i32) -> i32 {
    // OpenType table tags are stored big-endian in the tag argument: WPF
    // passes 'GSUB' as 0x47535542 ("GSUB" byte order in the high bits) while
    // our previous trace printed the swapped bytes.  Provide minimal valid
    // GSUB/GPOS headers (v1.0, empty Script/Feature/Lookup lists) so WPF's
    // OpenTypeLayout parser finds no complex languages instead of hitting a
    // null-table fail-fast.
    let tb = tag.to_be_bytes();
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_try_get_font_table tag={:?}", String::from_utf8_lossy(&tb)); }
    // Tag is passed as a little-endian u32: 'GSUB' = 0x42555347, 'GPOS' = 0x534F5047.
    if tag == 0x4255_5347 || tag == 0x534F_5047 {
        // GSUB/GPOS header (v1.0): version 0x00010000, ScriptList=10,
        // FeatureList=12, LookupList=14; each list has count 0.
        static TABLE: [u8; 16] = [0x00,0x01,0x00,0x00, 0x00,0x0a, 0x00,0x0c, 0x00,0x0e, 0x00,0x00, 0x00,0x00, 0x00,0x00];
        if !data.is_null() { unsafe { *data = TABLE.as_ptr() as *const c_void; } }
        if !size.is_null() { unsafe { *size = TABLE.len() as u32; } }
        if !ctx.is_null() { unsafe { *ctx = core::ptr::null_mut(); } }
        if !exists.is_null() { unsafe { *exists = 1; } }
        return 0;
    }
    if !data.is_null() { unsafe { *data = core::ptr::null(); } }
    if !size.is_null() { unsafe { *size = 0; } }
    if !ctx.is_null() { unsafe { *ctx = core::ptr::null_mut(); } }
    if !exists.is_null() { unsafe { *exists = 0; } }
    0
}
extern "win64" fn face_release_font_table(_this: *mut DwObj, _ctx: *mut c_void) {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] face_release_font_table"); }}
extern "win64" fn face_get_glyph_run_outline(_this: *mut DwObj, _em: f32, _g: *const u16, _adv: *const f32, _off: *const u8, _n: u32, _s: i32, _rtl: i32, _sink: *mut c_void) -> i32 { 0 }
/// GetGdiCompatibleMetrics(emSize, pixelsPerDip, matrix*, DWRITE_FONT_METRICS*):
/// same metrics as GetMetrics (emSize scaling ignored by the software renderer).
extern "win64" fn face_get_gdi_metrics(this: *mut DwObj, _em: f32, _ppd: f32, _m: *const c_void, out: *mut u8) -> i32 {
    face_get_metrics(this, out); 0
}
/// GetGdiCompatibleGlyphMetrics(emSize, pixelsPerDip, matrix*, useGdiNat,
/// glyphIndices, glyphCount, metrics, isSideways)
extern "win64" fn face_get_gdi_glyph_metrics(this: *mut DwObj, _em: f32, _ppd: f32, _m: *const c_void, _gdi: i32, glyphs: *const u16, count: u32, out: *mut u8, sideways: i32) -> i32 {
    face_get_design_glyph_metrics(this, glyphs, count, out, sideways)
}
extern "win64" fn face_get_recommended_mode(_this: *mut DwObj, _em: f32, _ppd: f32, _mode: u32) -> i32 { 0 }
extern "win64" fn vt_face() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDWriteFontFace: 0-2 IUnknown, 3 GetType, 4 GetFiles, 5 GetIndex,
        // 6 GetSimulations, 7 IsSymbolFont, 8 GetMetrics, 9 GetGlyphCount,
        // 10 GetDesignGlyphMetrics, 11 GetGlyphIndices, 12 TryGetFontTable,
        // 13 ReleaseFontTable, 14 GetGlyphRunOutline, 15 GetRecommendedRenderingMode,
        // 16 GetGdiCompatibleMetrics ...
        let v: Vec<usize> = vec![
            common_qi as usize, common_add_ref as usize, common_release as usize,
            face_get_type as usize, face_get_files as usize, face_get_index as usize,
            face_get_simulations as usize, face_is_symbol as usize, face_get_metrics as usize,
            face_get_glyph_count as usize, face_get_design_glyph_metrics as usize,
            face_get_glyph_indices as usize, face_try_get_font_table as usize,
            face_release_font_table as usize, face_get_glyph_run_outline as usize,
            face_get_recommended_mode as usize,
            face_get_gdi_metrics as usize,
            face_get_gdi_glyph_metrics as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn fac_create_font_face_slot9(this: *mut DwObj, _t: u32, _files: *mut c_void, _n: u32, _idx: u32, _sim: u32, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    unsafe { *out = new_obj(vt_face(), K_DW_FACEFACE, fac, Box::into_raw(Box::new(DwFace { family: FONT_FAMILIES[0].into(), weight: 400 })) as *mut u8); }
    0
}
extern "win64" fn fac_create_font_face(_this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if _this.is_null() { core::ptr::null() } else { unsafe { (*_this).factory } };
    unsafe { *out = new_obj(vt_face(), K_DW_FACEFACE, fac, Box::into_raw(Box::new(DwFace { family: FONT_FAMILIES[0].into(), weight: 400 })) as *mut u8); }
    0
}
extern "win64" fn font_create_face_real(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() { eprintln!("[dwrite] font_create_face_real this={:p} out={:p}", this, out); }
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let (fam, w) = if this.is_null() { (FONT_FAMILIES[0].to_string(), 400) } else {
        let (k, p) = unsafe { ((*this).kind, (*this).payload) };
        if k == K_DW_FONT && !p.is_null() { let f = unsafe { &*(p as *const DwFont) }; (f.family.clone(), f.weight) } else { (FONT_FAMILIES[0].to_string(), 400) }
    };
    unsafe { *out = new_obj(vt_face(), K_DW_FACEFACE, fac, Box::into_raw(Box::new(DwFace { family: fam, weight: w })) as *mut u8); }
    0
}
// ---- IDWriteFontFallback (3 MapCharacters) ---------------------------------------
/// MapCharacters(source, position, length, baseFamilyName, collection, weight,
/// style, stretch, mappedLength*, mappedFont*, scale*): our software fallback
/// keeps the base family (DejaVu covers Latin/Greek/Cyrillic; CJK maps to the
/// Noto CJK fallback) and returns the consumed length.
extern "win64" fn fallback_map_characters(_this: *mut DwObj, _src: *mut c_void, _pos: u32, length: u32, base_family: *const u16, _coll: *mut DwObj, _w: u32, _s: u32, _st: u32, mapped_length: *mut u32, mapped_font: *mut *mut DwObj, scale: *mut f32) -> i32 {
    if !mapped_length.is_null() { unsafe { *mapped_length = length; } }
    if !scale.is_null() { unsafe { *scale = 1.0; } }
    if !mapped_font.is_null() {
        let fam = if !base_family.is_null() { u16s(base_family, -1) } else if !_this.is_null() { fam_name_of(_this) } else { String::new() };
        let fam = if fam.is_empty() { FONT_FAMILIES[0].to_string() } else { fam };
        unsafe { *mapped_font = make_font(core::ptr::null(), &fam, _w.max(400)); }
    }
    0
}
extern "win64" fn vt_fallback() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![common_qi as usize, common_add_ref as usize, common_release as usize, fallback_map_characters as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn fac_get_system_font_fallback(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    unsafe { *out = new_obj(vt_fallback(), K_DW_FALLBACK, fac, Box::into_raw(Box::new(DwFallback { family: FONT_FAMILIES[0].into() })) as *mut u8); }
    0
}

extern "win64" fn vt_collection() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            common_qi as usize, common_add_ref as usize, common_release as usize,
            coll_get_font_family_count as usize, coll_get_font_family as usize,
            coll_find_family_name as usize, coll_get_font_from_font_face as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_family() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![
            common_qi as usize, common_add_ref as usize, common_release as usize,
            fam_get_font_collection as usize, fam_get_font_count as usize,
            fam_get_font as usize, fam_get_family_names as usize,
            fam_get_first_matching_font as usize, fam_get_matching_fonts as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_font() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        // IDWriteFont (14 slots): QI AddRef Release GetFontFamily GetWeight
        // GetStretch GetStyle IsSymbolFont GetFaceNames GetInformationalStrings
        // GetSimulations GetMetrics HasCharacter CreateFontFace
        let v: Vec<usize> = vec![
            common_qi as usize, common_add_ref as usize, common_release as usize,
            font_get_family as usize, font_get_weight as usize, font_get_stretch as usize,
            font_get_style as usize, font_is_symbol_font as usize, font_get_face_names as usize,
            font_get_informational_strings as usize, font_get_simulations as usize,
            font_get_metrics as usize, font_has_character as usize, font_create_face_real as usize,
        ];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn font_get_family(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let name = fam_name_of(this);
    unsafe { *out = make_family(fac, if name.is_empty() { FONT_FAMILIES[0] } else { &name }); }
    0
}
extern "win64" fn font_is_symbol_font(_this: *mut DwObj) -> i32 { 0 }
extern "win64" fn font_get_face_names(this: *mut DwObj, out: *mut *mut DwObj) -> i32 {
    if out.is_null() { return e_invalidarg(); }
    let fac = if this.is_null() { core::ptr::null() } else { unsafe { (*this).factory } };
    let name = fam_name_of(this);
    let fam = if name.is_empty() { FONT_FAMILIES[0].to_string() } else { name };
    let w = if this.is_null() { 400 } else {
        let (k, p) = unsafe { ((*this).kind, (*this).payload) };
        if k == K_DW_FONT && !p.is_null() { unsafe { &*(p as *const DwFont) }.weight } else { 400 }
    };
    let face = if w >= 700 { format!("{} Bold", fam) } else { format!("{} Regular", fam) };
    unsafe { *out = make_strings(fac, vec![("en-us".into(), face)]); }
    0
}
extern "win64" fn font_get_informational_strings(_this: *mut DwObj, _id: u32, out: *mut *mut DwObj, exists: *mut i32) -> i32 { if !out.is_null() { unsafe { *out = core::ptr::null_mut(); } } if !exists.is_null() { unsafe { *exists = 0; } } e_notimpl() }
extern "win64" fn font_get_metrics(_this: *mut DwObj, out: *mut u8) -> i32 {
    // DWRITE_FONT_METRICS is exactly 20 bytes.  WPF stores it in a stack slot
    // adjacent to its stack cookie: writing 80 bytes here corrupted the cookie
    // and caused a fail-fast (0x80131506) in the caller's epilogue.
    if !out.is_null() { unsafe { core::ptr::write_bytes(out, 0, 20);
        *(out as *mut u16) = 2048; *(out.add(2) as *mut u16) = 1901; *(out.add(4) as *mut u16) = 483;
        *(out.add(6) as *mut i16) = 0; *(out.add(8) as *mut u16) = 1493; *(out.add(10) as *mut u16) = 1118;
        *(out.add(12) as *mut i16) = -175; *(out.add(14) as *mut u16) = 90;
        *(out.add(16) as *mut i16) = 500; *(out.add(18) as *mut u16) = 100; } }
    0
}
extern "win64" fn font_get_simulations(_this: *mut DwObj) -> u32 { 0 /* DWRITE_FONT_SIMULATIONS_NONE (by value) */ }
extern "win64" fn font_get_weight(_this: *mut DwObj) -> u32 { 400 }
extern "win64" fn font_get_style(_this: *mut DwObj) -> u32 { 0 }
extern "win64" fn font_get_stretch(_this: *mut DwObj) -> u32 { 5 }

extern "win64" fn font_has_character(_this: *mut DwObj, _ch: u32, exists: *mut i32) -> i32 { if !exists.is_null() { unsafe { *exists = 1; } } 0 }
extern "win64" fn vt_typography() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![common_qi as usize, common_add_ref as usize, common_release as usize,
            typo_noop1 as usize, typo_noop2 as usize, typo_get_count as usize, typo_get_feature as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_gdiinterop() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![common_qi as usize, common_add_ref as usize, common_release as usize,
            gdi_create_font_from_logfont as usize, gdi_create_font_face as usize, gdi_convert_font_to_logfont as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}
extern "win64" fn vt_rendering() -> *const usize {
    static VT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *VT.get_or_init(|| {
        let v: Vec<usize> = vec![common_qi as usize, common_add_ref as usize, common_release as usize];
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    }) as *const usize
}

// ---- DWriteCreateFactory ---------------------------------------------------------------

pub(crate) extern "win64" fn dwrite_create_factory(_ft: u32, riid: *const u8, factory: *mut *mut u8) -> i32 {
    if std::env::var_os("WINDULATOR_TRACE_DWRITE").is_some() {
        let g = if riid.is_null() { [0u8; 16] } else { unsafe { *(riid as *const [u8; 16]) } };
        eprintln!("[dwrite] DWriteCreateFactory ft={} riid={:02x?}", _ft, g);
    }
    if factory.is_null() { return e_invalidarg(); }
    if !riid.is_null() && !is_dwrite_factory_iid(riid) && !guid_eq(riid, IID_IUNKNOWN) {
        unsafe { *factory = core::ptr::null_mut(); }
        return e_nointerface();
    }
    let o = new_obj(vt_factory(), K_DW_FACTORY, core::ptr::null(), core::ptr::null_mut());
    unsafe { (*o).factory = o as *const u8; *factory = o as *mut u8; }
    0
}

pub(crate) fn dll_exports() -> Vec<(&'static str, usize)> {
    vec![("DWriteCreateFactory", dwrite_create_factory as usize)]
}

/// Bridge used by d2d.rs: text format object created by this module -> its state.
pub(crate) extern "win64" fn fmt_state(o: *mut DwObj) -> Option<&'static mut DwTextFormat> { obj_fmt(o) }
pub(crate) extern "win64" fn layout_of(f: &DwTextFormat, maxw: f32) -> DwLayoutResult { layout_text(f, maxw) }
pub(crate) extern "win64" fn text_px_size(f: &DwTextFormat) -> i32 { px_size(f) }


/// GetClusterMetrics(metrics, maxClusterCount, actualClusterCount) -> DWRITE_CLUSTER_METRICS[count]
/// DWRITE_CLUSTER_METRICS = { FLOAT width; UINT16 length; UINT16 flags; } = 8 bytes.
extern "win64" fn lay_get_cluster_metrics(this: *mut DwObj, out: *mut u8, max_count: u32, actual: *mut u32) -> i32 {
    let Some(f) = obj_fmt(this) else { return e_invalidarg(); };
    let px = px_size(f);
    let text: Vec<char> = f.text.chars().collect();
    let n = (text.len() as u32).min(max_count);
    if !out.is_null() {
        let mut x = 0i32;
        let mut pos = 0usize;
        for i in 0..n as usize {
            let ch = text.get(i).copied().unwrap_or(' ');
            let adv = crate::font::advance(ch as u32, px);
            let w = if ch == '\n' { 0.0 } else { adv as f32 };
            let p = unsafe { out.add(i * 8) };
            unsafe {
                *(p as *mut f32) = w;
                *(p.add(4) as *mut u16) = 1;
                *(p.add(6) as *mut u16) = 0;
            }
            x += adv;
            pos += ch.len_utf8();
            let _ = (x, pos);
        }
    }
    if !actual.is_null() { unsafe { *actual = text.len() as u32; } }
    0
}
