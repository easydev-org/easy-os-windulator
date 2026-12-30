/* P2b DirectWrite probe (plain C): DWriteCreateFactory -> IDWriteFactory ->
   GetSystemFontCollection / CreateTextFormat / CreateTextLayout; text format
   getters/setters; layout GetMetrics / GetLineMetrics / HitTestTextPosition;
   then D2D1 DrawText with the IDWriteTextFormat (24px, bold, centered,
   wrapping) and pixel readback. */
#include <stdio.h>
#include <string.h>
#include <windows.h>

typedef struct { UINT32 format; UINT32 alphaMode; } PixelFmt;
typedef struct { UINT32 type; PixelFmt pf; float dpiX, dpiY; UINT32 usage; UINT32 minLevel; } Rtp;

/* generic member casts: every vtable slot is a pointer to a function taking
   `this` first; the probe passes the concrete signature explicitly. */
typedef void (*ANYFN)(void);
#define FN(v, m, t) ((t)(v)->m)

/* IDWriteFactory slots (24) */
typedef struct {
    void *qi, *addref, *release;
    void *get_system_font_collection, *create_custom_font_collection, *reg_coll_loader, *unreg_coll_loader;
    void *create_font_file_ref, *create_custom_font_file_ref, *create_font_face;
    void *create_rendering_params, *create_monitor_rendering_params, *create_custom_rendering_params;
    void *reg_font_file_loader, *unreg_font_file_loader;
    void *create_text_format, *create_typography, *get_gdi_interop;
    void *create_text_layout, *create_gdi_compatible_text_layout, *create_ellipsis_trimming_sign;
    void *create_text_analyzer, *create_number_substitution, *create_glyph_run_analysis;
} DwFactoryVt;
/* IDWriteTextFormat slots (28): IUnknown + 25 methods */
typedef struct {
    void *qi, *addref, *release;
    void *set_text_alignment, *set_paragraph_alignment, *set_word_wrapping, *set_reading_direction;
    void *set_flow_direction, *set_incremental_tab_stop, *set_trimming, *set_line_spacing;
    void *get_text_alignment, *get_paragraph_alignment, *get_word_wrapping, *get_reading_direction;
    void *get_flow_direction, *get_incremental_tab_stop, *get_trimming, *get_line_spacing;
    void *get_font_collection, *get_font_family_name_length, *get_font_family_name;
    void *get_font_weight, *get_font_style, *get_font_stretch, *get_font_size;
    void *get_locale_name_length, *get_locale_name;
} DwFormatVt;
/* IDWriteTextLayout slots (67): IUnknown + 64 methods */
typedef struct {
    void *qi, *addref, *release;
    void *set_text_alignment, *set_paragraph_alignment, *set_word_wrapping, *set_reading_direction;
    void *set_flow_direction, *set_incremental_tab_stop, *set_trimming, *set_line_spacing;
    void *get_text_alignment, *get_paragraph_alignment, *get_word_wrapping, *get_reading_direction;
    void *get_flow_direction, *get_incremental_tab_stop, *get_trimming, *get_line_spacing;
    void *get_font_collection, *get_font_family_name_length, *get_font_family_name;
    void *get_font_weight, *get_font_style, *get_font_stretch, *get_font_size;
    void *get_locale_name_length, *get_locale_name;
    void *set_max_width, *set_max_height, *set_font_collection, *set_font_family_name;
    void *set_font_weight, *set_font_style, *set_font_stretch, *set_font_size;
    void *set_underline, *set_strikethrough, *set_drawing_effect, *set_inline_object;
    void *set_typography, *set_locale_name, *get_max_width, *get_max_height;
    void *get_font_collection2, *get_font_family_name_length2, *get_font_family_name2;
    void *get_font_weight2, *get_font_style2, *get_font_stretch2, *get_font_size2;
    void *get_underline, *get_strikethrough, *get_drawing_effect, *get_inline_object;
    void *get_typography, *get_locale_name_length2, *get_locale_name2;
    void *draw, *get_line_metrics, *get_metrics, *get_overhang_metrics;
    void *get_cluster_metrics, *determine_min_width, *hit_test_point, *hit_test_text_position;
    void *hit_test_text_range;
} DwLayoutVt;

typedef struct { void *qi, *addref, *release, *get_family_count, *get_font_family, *find_family_name, *get_font_from_font_face; } DwCollVt;
typedef struct { DwFactoryVt *vt; } DFac;
typedef struct { DwFormatVt *vt; } DFormat;
typedef struct { DwLayoutVt *vt; } DLayout;
typedef struct { DwCollVt *vt; } DColl;

/* ID2D1Factory slots 18 */
typedef struct {
    void *qi, *addref, *release, *reload, *get_desktop_dpi;
    void *create_rect_geom, *create_rrect_geom, *create_ellipse_geom, *create_geom_group;
    void *create_xformed, *create_path, *create_stroke_style, *create_state_block;
    void *create_wic_rt, *create_hwnd_rt, *create_dxgi_rt, *create_dc_rt;
} D2FacVt;
/* ID2D1RenderTarget: 56 base slots then bind_dc */
typedef struct {
    void *qi, *addref, *release, *get_factory;
    void *create_bitmap, *create_bitmap_wic, *create_shared_bitmap, *create_bitmap_brush;
    void *create_solid_brush, *create_gradient_stops, *create_linear_gradient, *create_radial_gradient;
    void *create_compat_rt, *create_layer, *create_mesh;
    void *draw_line, *draw_rectangle, *fill_rectangle, *draw_rounded_rect, *fill_rounded_rect;
    void *draw_ellipse, *fill_ellipse, *draw_geometry, *fill_geometry, *fill_mesh, *fill_opacity_mask;
    void *draw_bitmap, *draw_text, *draw_text_layout, *draw_glyph_run;
    void *set_transform, *get_transform, *set_aa, *get_aa, *set_text_aa, *get_text_aa;
    void *set_text_params, *get_text_params, *set_tags, *get_tags, *push_layer, *pop_layer, *flush;
    void *save_state, *restore_state, *push_clip, *pop_clip, *clear, *begin_draw, *end_draw;
    void *get_pixel_format, *set_dpi, *get_dpi, *get_size, *get_pixel_size, *get_max_bitmap, *is_supported;
    void *extra0, *extra1, *extra2;
} D2RtVt;
typedef struct { D2FacVt *vt; } D2Fac;
typedef struct { D2RtVt *vt; } D2Rt;

typedef HRESULT (WINAPI *PFN_DW)(UINT32, const IID*, void**);
typedef HRESULT (WINAPI *PFN_D2)(UINT32, const IID*, const void*, void**);
static const GUID IID_DW_FACTORY = {0xb859ee5a,0xd838,0x4b5b,{0xa2,0xe8,0x1a,0xdc,0x7d,0x93,0xdb,0x48}};
static const GUID IID_D2D_FACTORY = {0x06152247,0x6f50,0x465a,{0x92,0x45,0x11,0x8b,0xfd,0x3b,0x60,0x07}};
static const GUID IID_DW_FACTORY1 = {0x30572f99,0xdac6,0x41db,{0xa1,0x6e,0x04,0x86,0x30,0x7e,0x60,0x6a}};
static const GUID IID_DW_FACTORY2 = {0x0439fc60,0xca44,0x4994,{0x8d,0xee,0x3a,0x9a,0xf7,0xb7,0x32,0xec}};
static const GUID IID_DW_FACTORY3 = {0x9a1b41c3,0xd3bb,0x466a,{0x87,0xfc,0xfe,0x67,0x55,0x6a,0x3b,0x65}};

#define W(s) s, (UINT32)wcslen(s)

static unsigned char g_px[256 * 256 * 4];
static void grab(HBITMAP bm, int w, int h) {
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bi.bmiHeader.biWidth = w; bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    memset(g_px, 0, sizeof g_px);
    HDC rd = CreateCompatibleDC(NULL);
    HGDIOBJ o = SelectObject(rd, bm);
    GetDIBits(rd, bm, 0, h, g_px, &bi, DIB_RGB_COLORS);
    SelectObject(rd, o); DeleteDC(rd);
}
static DWORD px_at(int x, int y, int w) {
    int i = (y * w + x) * 4;
    return ((DWORD)g_px[i+2] << 16) | ((DWORD)g_px[i+1] << 8) | g_px[i];
}

static int g_runs = 0, g_count = 0, g_ok = 0;
static HRESULT WINAPI r_is_disabled(void *c, void *r, BOOL *d) { (void)c; (void)r; *d = TRUE; return 0; }
static HRESULT WINAPI r_get_xform(void *c, void *r, void *m) { (void)c; (void)r; float *f = (float*)m; f[0]=1; f[1]=0; f[2]=0; f[3]=1; f[4]=0; f[5]=0; return 0; }
static HRESULT WINAPI r_get_ppd(void *c, void *r, float *p) { (void)c; (void)r; *p = 1.0f; return 0; }
static HRESULT WINAPI r_draw_glyph_run(void *c, void *rnd, float ox, float oy, UINT32 mode, const void *run, const void *desc, void *eff) {
    (void)c; (void)rnd; (void)ox; (void)oy; (void)mode; (void)desc; (void)eff;
    g_runs++;
    const unsigned char *r = (const unsigned char*)run;
    g_count += *(const UINT32*)(r + 12);
    const UINT16 *gi = *(const UINT16**)(r + 16);
    if (gi && gi[0] == 'H') g_ok = 1;
    return 0;
}
static HRESULT WINAPI r_draw_underline(void *c, void *r, float bx, float by, const void *u, const void *e) { (void)c; (void)r;(void)bx;(void)by;(void)u;(void)e; return 0; }
static HRESULT WINAPI r_draw_strike(void *c, void *r, float bx, float by, const void *u, const void *e) { (void)c; (void)r;(void)bx;(void)by;(void)u;(void)e; return 0; }
static HRESULT WINAPI r_draw_inline(void *c, void *rnd, float bx, float by, void *o, BOOL s, BOOL r, void *e) { (void)c; (void)rnd;(void)bx;(void)by;(void)o;(void)s;(void)r;(void)e; return 0; }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE dw = LoadLibraryA("dwrite.dll");
    PFN_DW pDW = dw ? (PFN_DW)GetProcAddress(dw, "DWriteCreateFactory") : NULL;
    printf("dwrite.dll=%d proc=%d\n", dw != NULL, pDW != NULL);
    if (!pDW) return 1;
    DFac *fac = NULL;
    HRESULT hr = pDW(0, &IID_DW_FACTORY, (void**)&fac);
    printf("dwfactory hr=%08lx ok=%d\n", (unsigned long)hr, fac != NULL);
    if (!fac) return 1;
    /* bad IID -> E_NOINTERFACE */
    void *bad = (void*)0x1234;
    hr = pDW(0, &IID_D2D_FACTORY, &bad);
    printf("bad-iid=%08lx untouched=%d\n", (unsigned long)hr, bad == (void*)0x1234 ? 1 : 0);
    /* IDWriteFactory1/2/3 (DWrite 1/2/3) must create and QI back */
    DFac *f1 = NULL, *f2 = NULL, *f3 = NULL;
    HRESULT hr1 = pDW(0, &IID_DW_FACTORY1, (void**)&f1);
    HRESULT hr2 = pDW(0, &IID_DW_FACTORY2, (void**)&f2);
    HRESULT hr3 = pDW(0, &IID_DW_FACTORY3, (void**)&f3);
    void *q1 = NULL, *q2 = NULL, *q3 = NULL;
    if (f1) ((HRESULT(*)(DFac*,const GUID*,void**))f1->vt->qi)(f1, &IID_DW_FACTORY1, &q1);
    if (f2) ((HRESULT(*)(DFac*,const GUID*,void**))f2->vt->qi)(f2, &IID_DW_FACTORY2, &q2);
    if (f3) ((HRESULT(*)(DFac*,const GUID*,void**))f3->vt->qi)(f3, &IID_DW_FACTORY3, &q3);
    printf("factory1=%08lx/%d qi=%d factory2=%08lx/%d qi=%d factory3=%08lx/%d qi=%d\n",
           (unsigned long)hr1, f1 != NULL, q1 != NULL,
           (unsigned long)hr2, f2 != NULL, q2 != NULL,
           (unsigned long)hr3, f3 != NULL, q3 != NULL);

    DColl *coll = NULL;
    hr = ((HRESULT(*)(DFac*,void**,int))fac->vt->get_system_font_collection)(fac, &coll, 0);
    UINT32 nfam = coll ? ((UINT32(*)(DColl*))coll->vt->get_family_count)(coll) : 0;
    printf("collection hr=%08lx families=%u\n", (unsigned long)hr, nfam);

    /* P0-4: font collection / family / localized strings */
    {
        typedef struct { void *qi,*ar,*rel,*get_count,*find_locale,*get_loc_len,*get_loc,*get_str_len,*get_str; } StrVt;
        typedef struct { void *qi,*ar,*rel,*get_coll,*get_count,*get_font,*get_names,*get_first,*get_matching; } FamVt;
        typedef struct { StrVt *vt; } Str;
        typedef struct { FamVt *vt; } Fam;
        Fam *fam = NULL;
        HRESULT hf = coll ? ((HRESULT(*)(DColl*,UINT32,Fam**))coll->vt->get_font_family)(coll, 0, &fam) : E_FAIL;
        Str *names = NULL;
        HRESULT hn = fam ? ((HRESULT(*)(Fam*,Str**))fam->vt->get_names)(fam, &names) : E_FAIL;
        wchar_t fname[64]; memset(fname, 0, sizeof fname);
        if (names) ((HRESULT(*)(Str*,UINT32,wchar_t*,UINT32))names->vt->get_str)(names, 0, fname, 64);
        UINT32 fcount = names ? ((UINT32(*)(Str*))names->vt->get_count)(names) : 0;
        UINT32 idx = 99; BOOL ex = 0;
        ((HRESULT(*)(DColl*,const wchar_t*,UINT32*,BOOL*))coll->vt->find_family_name)(coll, L"DejaVu Sans", &idx, &ex);
        UINT32 idx2 = 0; BOOL ex2 = 1;
        ((HRESULT(*)(DColl*,const wchar_t*,UINT32*,BOOL*))coll->vt->find_family_name)(coll, L"No Such Font", &idx2, &ex2);
        printf("fonts families=%u family_ok=%d strings=%u name=%ls find=%d/%u missing=%d\n",
               nfam, fam != NULL, fcount, fname, ex, idx, ex2);
    }
    DFormat *fmt = NULL;
    hr = ((HRESULT(*)(DFac*,const wchar_t*,void*,UINT32,UINT32,UINT32,float,const wchar_t*,DFormat**))fac->vt->create_text_format)(fac, L"DejaVu Sans", NULL, 700, 0, 5, 24.0f, L"en-us", &fmt);
    printf("format hr=%08lx ok=%d\n", (unsigned long)hr, fmt != NULL);
    if (!fmt) return 1;
    float fsz = ((float(*)(DFormat*))fmt->vt->get_font_size)(fmt);
    UINT32 fw = ((UINT32(*)(DFormat*))fmt->vt->get_font_weight)(fmt);
    wchar_t fam[64] = {0};
    ((HRESULT(*)(DFormat*,wchar_t*,UINT32))fmt->vt->get_font_family_name)(fmt, fam, 64);
    printf("fmt size=%.0f weight=%u family=%ls\n", fsz, fw, fam);

    /* wrapping + alignment get/set */
    hr = ((HRESULT(*)(DFormat*,UINT32))fmt->vt->set_word_wrapping)(fmt, 0);
    ((HRESULT(*)(DFormat*,UINT32))fmt->vt->set_text_alignment)(fmt, 2);
    ((HRESULT(*)(DFormat*,UINT32))fmt->vt->set_paragraph_alignment)(fmt, 0);
    printf("fmt wrap=%u align=%u hr=%08lx\n", ((UINT32(*)(DFormat*))fmt->vt->get_word_wrapping)(fmt), ((UINT32(*)(DFormat*))fmt->vt->get_text_alignment)(fmt), (unsigned long)hr);

    const wchar_t *txt = L"Hello DirectWrite world, this is a wrapped paragraph for layout metrics.";
    DLayout *lay = NULL;
    hr = ((HRESULT(*)(DFac*,const wchar_t*,UINT32,DFormat*,float,float,DLayout**))fac->vt->create_text_layout)(fac, W(txt), fmt, 150.0f, 300.0f, &lay);
    printf("layout hr=%08lx ok=%d\n", (unsigned long)hr, lay != NULL);
    if (!lay) return 1;
    unsigned char metrics[72]; memset(metrics, 0, sizeof metrics);
    hr = ((HRESULT(*)(DLayout*,void*))lay->vt->get_metrics)(lay, metrics);
    float mw = *(float*)(metrics + 8), mh = *(float*)(metrics + 16);
    UINT32 nlines = *(UINT32*)(metrics + 32);
    printf("metrics hr=%08lx width=%.0f height=%.0f lines=%u\n", (unsigned long)hr, mw, mh, nlines);

    unsigned char lm[40 * 8]; memset(lm, 0, sizeof lm); UINT32 actual = 0;
    hr = ((HRESULT(*)(DLayout*,void*,UINT32,UINT32*))lay->vt->get_line_metrics)(lay, lm, 8, &actual);
    printf("linemetrics hr=%08lx actual=%u l0=%u h0=%.0f\n", (unsigned long)hr, actual, *(UINT32*)lm, *(float*)(lm + 12));

    unsigned char caret[16], hit[48]; memset(caret, 0, sizeof caret); memset(hit, 0, sizeof hit);
    hr = ((HRESULT(*)(DLayout*,UINT32,int,void*,void*))lay->vt->hit_test_text_position)(lay, 5, 0, caret, hit);
    printf("hit hr=%08lx x=%.0f y=%.0f h=%.0f\n", (unsigned long)hr, *(float*)(hit + 8), *(float*)(hit + 12), *(float*)(hit + 20));

    /* D2D: DC render target, clear white, DrawText with the DWrite format, centered */
    HMODULE d2 = LoadLibraryA("d2d1.dll");
    PFN_D2 pD2 = d2 ? (PFN_D2)GetProcAddress(d2, "D2D1CreateFactory") : NULL;
    D2Fac *d2fac = NULL;
    pD2(0, &IID_D2D_FACTORY, NULL, (void**)&d2fac);
    HDC screen = GetDC(NULL), mem = CreateCompatibleDC(screen);
    HBITMAP bm = CreateCompatibleBitmap(screen, 200, 80); HGDIOBJ old = SelectObject(mem, bm);
    D2Rt *rt = NULL;
    Rtp rtp; memset(&rtp, 0, sizeof rtp); rtp.pf.format = 87; rtp.pf.alphaMode = 1; rtp.dpiX = 96; rtp.dpiY = 96;
    hr = ((HRESULT(*)(D2Fac*,Rtp*,D2Rt**))d2fac->vt->create_dc_rt)(d2fac, &rtp, &rt);
    RECT sub = {0, 0, 200, 80};
    hr = ((HRESULT(*)(D2Rt*,HDC,RECT*))rt->vt->extra0)(rt, mem, &sub);
    printf("d2d rt hr=%08lx bind=%08lx\n", (unsigned long)hr, (unsigned long)hr);
    struct { float r, g, b, a; } white = {1, 1, 1, 1}, black = {0, 0, 0, 1};
    void *wbrush = NULL, *bbrush = NULL;
    ((HRESULT(*)(D2Rt*,void*,void*,void**))rt->vt->create_solid_brush)(rt, &white, NULL, &wbrush);
    ((HRESULT(*)(D2Rt*,void*,void*,void**))rt->vt->create_solid_brush)(rt, &black, NULL, &bbrush);

    /* small format: 24px bold, NO_WRAP, left aligned, 1 line -> DrawText */
    ((HRESULT(*)(DFormat*,UINT32))fmt->vt->set_word_wrapping)(fmt, 1);
    ((HRESULT(*)(DFormat*,UINT32))fmt->vt->set_text_alignment)(fmt, 0);
    ((void(*)(D2Rt*))rt->vt->begin_draw)(rt);
    ((void(*)(D2Rt*,void*))rt->vt->clear)(rt, &white);
    struct { float l, t, r, b; } rc = {0, 0, 200, 40};
    ((void(*)(D2Rt*,const wchar_t*,UINT32,DFormat*,void*,void*,UINT32,UINT32))rt->vt->draw_text)(rt, L"Hi DWrite", 9, fmt, &rc, bbrush, 0, 0);
    ((HRESULT(*)(D2Rt*,void*,void*))rt->vt->end_draw)(rt, NULL, NULL);
    int left_px = 0, right_px = 0;
    
    grab(bm, 200, 80);
    for (int y = 0; y < 40; y++) for (int x = 0; x < 200; x++) {
        DWORD c = px_at(x, y, 200);
        if (c != 0xffffff) { if (x < 100) left_px++; else right_px++; }
    }
    printf("left-align px_left=%d px_right=%d\n", left_px, right_px);

    /* centered alignment */
    ((HRESULT(*)(DFormat*,UINT32))fmt->vt->set_text_alignment)(fmt, 2);
    ((void(*)(D2Rt*))rt->vt->begin_draw)(rt);
    ((void(*)(D2Rt*,void*))rt->vt->clear)(rt, &white);
    ((void(*)(D2Rt*,const wchar_t*,UINT32,DFormat*,void*,void*,UINT32,UINT32))rt->vt->draw_text)(rt, L"Hi DWrite", 9, fmt, &rc, bbrush, 0, 0);
    ((HRESULT(*)(D2Rt*,void*,void*))rt->vt->end_draw)(rt, NULL, NULL);
    left_px = 0; right_px = 0;
    grab(bm, 200, 80);
    for (int y = 0; y < 40; y++) for (int x = 0; x < 200; x++) {
        DWORD c = px_at(x, y, 200);
        if (c != 0xffffff) { if (x < 100) left_px++; else right_px++; }
    }
    printf("center-align px_left=%d px_right=%d\n", left_px, right_px);

    /* wrapping: a long string in a 150-wide rect wraps to >1 line */
    ((HRESULT(*)(DFormat*,UINT32))fmt->vt->set_word_wrapping)(fmt, 0);
    const wchar_t *longtxt = L"one two three four five six seven eight nine ten eleven";
    ((void(*)(D2Rt*))rt->vt->begin_draw)(rt);
    ((void(*)(D2Rt*,void*))rt->vt->clear)(rt, &white);
    struct { float l, t, r, b; } rc2 = {0, 0, 150, 80};
    ((void(*)(D2Rt*,const wchar_t*,UINT32,DFormat*,void*,void*,UINT32,UINT32))rt->vt->draw_text)(rt, longtxt, (UINT32)wcslen(longtxt), fmt, &rc2, bbrush, 0, 0);
    ((HRESULT(*)(D2Rt*,void*,void*))rt->vt->end_draw)(rt, NULL, NULL);
    int rows[80]; memset(rows, 0, sizeof rows);
    grab(bm, 200, 80);
    for (int y = 0; y < 80; y++) for (int x = 0; x < 150; x++) if (px_at(x, y, 200) != 0xffffff) rows[y]++;
    int bands = 0; for (int y = 0; y < 80; y++) if (rows[y] > 0 && (y == 0 || rows[y-1] == 0)) bands++;
    printf("wrap bands=%d\n", bands);

    /* P0-3: IDWriteTextLayout::Draw -> IDWriteTextRenderer::DrawGlyphRun, and
       ID2D1RenderTarget::DrawGlyphRun drawing pixels. */
    DLayout *lay2 = NULL;
    ((HRESULT(*)(DFac*,const wchar_t*,UINT32,DFormat*,float,float,DLayout**))fac->vt->create_text_layout)(fac, L"Hi", 2, fmt, 200.0f, 40.0f, &lay2);
    struct { void *qi,*ar,*rel,*is_disabled,*get_xform,*get_ppd,*draw_glyph_run,*draw_underline,*draw_strike,*draw_inline; } rvt;
    memset(&rvt, 0, sizeof rvt);
    rvt.is_disabled = (void*)r_is_disabled;
    rvt.get_xform = (void*)r_get_xform;
    rvt.get_ppd = (void*)r_get_ppd;
    rvt.draw_glyph_run = (void*)r_draw_glyph_run;
    rvt.draw_underline = (void*)r_draw_underline;
    rvt.draw_strike = (void*)r_draw_strike;
    rvt.draw_inline = (void*)r_draw_inline;
    struct { void *vt; } rnd = { &rvt };
    printf("layout2 ok=%d\n", lay2 != NULL);
    if (lay2) {
        HRESULT hd = ((HRESULT(*)(DLayout*,void*,void*,float,float))lay2->vt->draw)(lay2, NULL, &rnd, 0.0f, 0.0f);
        printf("layout-draw hr=%08lx runs=%d glyphs=%d ok=%d\n", (unsigned long)hd, g_runs, g_count, g_ok);
    }
    /* Direct DrawGlyphRun on the D2D DC render target: 2 glyphs ("A","B") */
    {
        UINT16 gi[2] = { 'A', 'B' };
        float adv[2] = { 16.0f, 16.0f };
        unsigned char offs[16]; memset(offs, 0, sizeof offs);
        unsigned char run[48]; memset(run, 0, sizeof run);
        *(float*)(run + 8) = 24.0f;
        *(UINT32*)(run + 12) = 2;
        *(const UINT16**)(run + 16) = gi;
        *(const float**)(run + 24) = adv;
        *(const void**)(run + 32) = offs;
        ((void(*)(D2Rt*))rt->vt->begin_draw)(rt);
        ((void(*)(D2Rt*,void*))rt->vt->clear)(rt, &white);
        UINT64 origin = ((UINT64)0x41000000u << 32) | 0x41000000u; /* (8.0, 8.0) */
        ((void(*)(D2Rt*,UINT64,void*,void*,UINT32))rt->vt->draw_glyph_run)(rt, origin, run, bbrush, 0);
        ((HRESULT(*)(D2Rt*,void*,void*))rt->vt->end_draw)(rt, NULL, NULL);
        int gpx = 0;
        grab(bm, 200, 80);
        for (int y = 0; y < 40; y++) for (int x = 0; x < 80; x++) if (px_at(x, y, 200) != 0xffffff) gpx++;
        printf("drawglyphrun px=%d\n", gpx);
    }

    SelectObject(mem, old); DeleteObject(bm); DeleteDC(mem); ReleaseDC(NULL, screen);
    return 0;
}
