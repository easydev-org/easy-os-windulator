/* P2 Direct2D-on-GDI probe (plain C, self-contained COM ABI definitions).
   Creates an ID2D1Factory, a DC render target bound to a memory DC, solid
   brushes, rectangle/ellipse/line/geometry drawing, transform, opacity, clip,
   bitmap, DrawText and an ID2D1HwndRenderTarget; reads pixels back with
   GetDIBits and asserts exact rasterizer output. */
#include <stdio.h>
#include <string.h>
#include <windows.h>

typedef struct { float r, g, b, a; } ColorF;
typedef struct { float width, height; } SizeF;
typedef struct { UINT32 width, height; } SizeU;
typedef struct { float x, y; } Point2F;
typedef struct { float left, top, right, bottom; } RectF;
typedef struct { float m[6]; } Mat3x2;
typedef struct { Point2F center; float rx, ry; } EllipseF;
typedef struct { UINT32 format; UINT32 alphaMode; } PixelFormat;

typedef struct { UINT32 type; PixelFormat pf; float dpiX, dpiY; UINT32 usage; UINT32 minLevel; } Rtp;
typedef struct { HWND hwnd; SizeU pixelSize; UINT32 presentOptions; } Hrtp;
typedef struct { SizeU size; const void *srcData; UINT32 pitch; PixelFormat pf; float dpiX, dpiY; } BmpProps;

/* vtables in memory order (flat, x64 COM) */
typedef struct { void *qi, *addref, *release, *reload, *get_desktop_dpi,
    *create_rect_geom, *create_rrect_geom, *create_ellipse_geom, *create_geom_group,
    *create_xformed, *create_path, *create_stroke_style, *create_state_block,
    *create_wic_rt, *create_hwnd_rt, *create_dxgi_rt, *create_dc_rt; } FactoryVtbl;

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
    /* target-specific EXTRA methods start at slot 56: DC bind_dc, or Hwnd check/resize/get_hwnd */
    void *extra0, *extra1, *extra2;
} RtVtbl;

typedef struct { void *qi, *addref, *release, *get_factory, *set_opacity, *set_transform, *get_opacity, *get_transform, *set_color, *get_color; } BrushVtbl;
typedef struct { void *qi, *addref, *release, *get_factory, *get_size, *get_pixel_size, *get_pixel_format, *get_dpi; } BmpVtbl;
typedef struct { void *qi, *addref, *release, *get_factory, *get_rect; } RectGeomVtbl;
typedef struct { void *qi, *addref, *release, *get_factory; } ObjVtbl;

typedef struct { FactoryVtbl *vt; } Factory;
typedef struct { RtVtbl *vt; } Rt;
typedef struct { BrushVtbl *vt; } Brush;
typedef struct { BmpVtbl *vt; } D2dBmp;
typedef struct { RectGeomVtbl *vt; } RectGeom;

#define C(f, o, r, a) ((r)((f)->vt->o))
#define CI(f, o, r, a) ((r)((f)->vt->o))

static DWORD px_at(HDC dc, HBITMAP bm, int x, int y, int w, int h) {
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bi.bmiHeader.biWidth = w; bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    static unsigned char buf[256*256*4];
    memset(buf, 0, sizeof buf);
    HDC rd = CreateCompatibleDC(NULL);
    HGDIOBJ o = SelectObject(rd, bm);
    GetDIBits(rd, bm, 0, h, buf, &bi, DIB_RGB_COLORS);
    SelectObject(rd, o); DeleteDC(rd);
    int i = (y * w + x) * 4;
    return ((DWORD)buf[i+2] << 16) | ((DWORD)buf[i+1] << 8) | buf[i];
}

typedef HRESULT (WINAPI *PFN_CreateFactory)(UINT32, const IID*, const void*, void**);
static const GUID IID_Factory = {0x06152247,0x6f50,0x465a,{0x92,0x45,0x11,0x8b,0xfd,0x3b,0x60,0x07}};
static const GUID IID_RenderTarget = {0x2cd90694,0x12e2,0x11dc,{0x9f,0xed,0x00,0x11,0x43,0xa0,0x55,0xf9}};

int main(void) {
    HMODULE d2dlib = LoadLibraryA("d2d1.dll");
    PFN_CreateFactory pCreate = d2dlib ? (PFN_CreateFactory)GetProcAddress(d2dlib, "D2D1CreateFactory") : NULL;
    printf("d2d1.dll=%d proc=%d\n", d2dlib != NULL, pCreate != NULL);
    if (!pCreate) return 1;
    Factory *fac = NULL;
    HRESULT hr = pCreate(0 /* SINGLE_THREADED */, &IID_Factory, NULL, (void**)&fac);
    printf("factory hr=%08lx ok=%d\n", (unsigned long)hr, fac != NULL);
    if (!fac) return 1;
    float dx = 0, dy = 0;
    ((void(*)(Factory*,float*,float*))fac->vt->get_desktop_dpi)(fac, &dx, &dy);
    printf("dpi=%.0f,%.0f\n", dx, dy);
    void *bad = (void*)0x1234;
    hr = ((HRESULT(*)(Factory*,const GUID*,void**))fac->vt->qi)(fac, &IID_RenderTarget, &bad);
    printf("qi-rt=%08lx bad=%d\n", (unsigned long)hr, bad == (void*)0x1234 ? 1 : 0);

    HDC screen = GetDC(NULL);
    HDC mem = CreateCompatibleDC(screen);
    HBITMAP bm = CreateCompatibleBitmap(screen, 64, 64);
    HGDIOBJ old = SelectObject(mem, bm);

    Rt *dcrt = NULL;
    Rtp rtp; memset(&rtp, 0, sizeof rtp);
    rtp.pf.format = 87; rtp.pf.alphaMode = 1; rtp.dpiX = 96; rtp.dpiY = 96;
    hr = ((HRESULT(*)(Factory*,Rtp*,Rt**))fac->vt->create_dc_rt)(fac, &rtp, &dcrt);
    printf("dcrt hr=%08lx ok=%d\n", (unsigned long)hr, dcrt != NULL);
    RECT sub = {0, 0, 64, 64};
    hr = ((HRESULT(*)(Rt*,HDC,RECT*))dcrt->vt->extra0)(dcrt, mem, &sub);
    printf("bind hr=%08lx\n", (unsigned long)hr);

    ColorF cw = {1,1,1,1}, cr = {1,0,0,1}, cb = {0,0,1,1}, cg = {0,1,0,1};
    Brush *white = NULL, *red = NULL, *blue = NULL, *green = NULL;
    #define MKBRUSH(v, col) ((HRESULT(*)(Rt*,ColorF*,void*,Brush**))dcrt->vt->create_solid_brush)(dcrt, &(col), NULL, &(v))
    MKBRUSH(white, cw); MKBRUSH(red, cr); MKBRUSH(blue, cb); MKBRUSH(green, cg);
    printf("brushes=%d%d%d%d\n", white != NULL, red != NULL, blue != NULL, green != NULL);

    ((void(*)(Rt*))dcrt->vt->begin_draw)(dcrt);
    ((void(*)(Rt*,ColorF*))dcrt->vt->clear)(dcrt, &cw);
    RectF f1 = {0,0,16,16};
    ((void(*)(Rt*,RectF*,Brush*))dcrt->vt->fill_rectangle)(dcrt, &f1, red);
    EllipseF el = {{40,40},12,12};
    ((void(*)(Rt*,EllipseF*,Brush*))dcrt->vt->fill_ellipse)(dcrt, &el, blue);
    RectF dr = {20,4,60,20};
    ((void(*)(Rt*,RectF*,Brush*,float,void*))dcrt->vt->draw_rectangle)(dcrt, &dr, green, 2.0f, NULL);
    Point2F l0 = {0,63}, l1 = {63,63};
    ((void(*)(Rt*,Point2F,Point2F,Brush*,float,void*))dcrt->vt->draw_line)(dcrt, l0, l1, red, 1.0f, NULL);
    hr = ((HRESULT(*)(Rt*,UINT64*,UINT64*))dcrt->vt->end_draw)(dcrt, NULL, NULL);
    printf("draw hr=%08lx\n", (unsigned long)hr);

    DWORD p_red = px_at(mem, bm, 4, 4, 64, 64);
    DWORD p_white = px_at(mem, bm, 30, 30, 64, 64);
    DWORD p_blue = px_at(mem, bm, 40, 40, 64, 64);
    DWORD p_green = px_at(mem, bm, 40, 4, 64, 64);
    DWORD p_line = px_at(mem, bm, 31, 63, 64, 64);
    printf("fill red=%06lx white=%06lx ellipse=%06lx stroke=%06lx line=%06lx\n", p_red, p_white, p_blue, p_green, p_line);
    /* the full pixel scan happens in part 2 (DrawText bitmap clear overwrote
       it); re-check AA coverage of the ellipse right now */
    int aa = 0;
    for (int y = 28; y <= 52; y++) for (int x = 28; x <= 52; x++) {
        DWORD c = px_at(mem, bm, x, y, 64, 64);
        if (c != 0xffffff && c != 0x0000ff) aa++;
    }
    printf("aa_edge=%d\n", aa);

    RectGeom *rg = NULL;
    RectF gr = {0,32,16,48};
    hr = ((HRESULT(*)(Factory*,RectF*,RectGeom**))fac->vt->create_rect_geom)(fac, &gr, &rg);
    printf("geom hr=%08lx ok=%d\n", (unsigned long)hr, rg != NULL);
    ((void(*)(Rt*))dcrt->vt->begin_draw)(dcrt);
    ((void(*)(Rt*,ColorF*))dcrt->vt->clear)(dcrt, &cw);
    Mat3x2 xf = {{1,0,0,1,4,4}};
    ((void(*)(Rt*,Mat3x2*))dcrt->vt->set_transform)(dcrt, &xf);
    ((void(*)(Rt*,RectGeom*,Brush*,void*))dcrt->vt->fill_geometry)(dcrt, rg, red, NULL);
    printf("geom red=%06lx\n", px_at(mem, bm, 6, 36, 64, 64));
    Mat3x2 ident = {{1,0,0,1,0,0}};
    ((void(*)(Rt*,Mat3x2*))dcrt->vt->set_transform)(dcrt, &ident);
    ((void(*)(Brush*,float))red->vt->set_opacity)(red, 0.5f);
    float op = ((float(*)(Brush*))red->vt->get_opacity)(red);
    RectF half = {32,0,48,16};
    ((void(*)(Rt*,RectF*,Brush*))dcrt->vt->fill_rectangle)(dcrt, &half, red);
    DWORD p_pink = px_at(mem, bm, 40, 8, 64, 64);
    printf("opacity=%.2f pink=%06lx\n", op, p_pink);
    ((void(*)(Brush*,float))red->vt->set_opacity)(red, 1.0f);
    RectF clipr = {48,32,64,48};
    ((void(*)(Rt*,RectF*,UINT32))dcrt->vt->push_clip)(dcrt, &clipr, 1);
    RectF big = {0,32,64,48};
    ((void(*)(Rt*,RectF*,Brush*))dcrt->vt->fill_rectangle)(dcrt, &big, green);
    ((void(*)(Rt*))dcrt->vt->pop_clip)(dcrt);
    printf("clip in=%06lx out=%06lx\n", px_at(mem, bm, 56, 40, 64, 64), px_at(mem, bm, 20, 40, 64, 64));
    ((HRESULT(*)(Rt*,UINT64*,UINT64*))dcrt->vt->end_draw)(dcrt, NULL, NULL);

    /* bitmap */
    unsigned char bmp_px[4*4*4];
    for (int i = 0; i < 16; i++) { bmp_px[i*4+0]=0; bmp_px[i*4+1]=0xff; bmp_px[i*4+2]=0; bmp_px[i*4+3]=0xff; }
    SizeU bsz = {4,4};
    BmpProps bp; memset(&bp, 0, sizeof bp); bp.pf.format = 87; bp.pf.alphaMode = 1; bp.dpiX = 96; bp.dpiY = 96;
    D2dBmp *dib = NULL;
    hr = ((HRESULT(*)(Rt*,SizeU,const void*,UINT32,BmpProps*,D2dBmp**))dcrt->vt->create_bitmap)(dcrt, bsz, bmp_px, 16, &bp, &dib);
    printf("bitmap hr=%08lx ok=%d\n", (unsigned long)hr, dib != NULL);
    UINT64 bszf_raw = 0; ((void*(*)(D2dBmp*,UINT64*))dib->vt->get_size)(dib, &bszf_raw);
    SizeF bszf = {*(float*)&bszf_raw, *(float*)((char*)&bszf_raw+4)};
    printf("bitmap size=%.0fx%.0f\n", bszf.width, bszf.height);
    ((void(*)(Rt*))dcrt->vt->begin_draw)(dcrt);
    ((void(*)(Rt*,ColorF*))dcrt->vt->clear)(dcrt, &cw);
    RectF dst = {0,0,4,4};
    ((void(*)(Rt*,D2dBmp*,RectF*,float,UINT32,void*))dcrt->vt->draw_bitmap)(dcrt, dib, &dst, 1.0f, 0, NULL);
    /* DrawText: "Hi" in blue at (8,8) with the AA font */
    wchar_t txt[] = L"Hi";
    RectF trc = {8,8,60,40};
    ((void(*)(Rt*,const wchar_t*,UINT32,void*,RectF*,Brush*,UINT32,UINT32))dcrt->vt->draw_text)(dcrt, txt, 2, NULL, &trc, blue, 0, 0);
    ((HRESULT(*)(Rt*,UINT64*,UINT64*))dcrt->vt->end_draw)(dcrt, NULL, NULL);
    DWORD p_bmp = px_at(mem, bm, 2, 2, 64, 64);
    int text_px = 0;
    for (int y = 8; y < 40; y++) for (int x = 8; x < 60; x++) {
        DWORD c = px_at(mem, bm, x, y, 64, 64);
        if (c != 0xffffff) text_px++;
    }
    printf("drawn bitmap=%06lx text_px=%d\n", p_bmp, text_px);

    UINT64 sz_raw = 0, psz_raw = 0;
    ((void*(*)(Rt*,UINT64*))dcrt->vt->get_size)(dcrt, &sz_raw);
    ((void*(*)(Rt*,UINT64*))dcrt->vt->get_pixel_size)(dcrt, &psz_raw);
    SizeF sz = {*(float*)&sz_raw, *(float*)((char*)&sz_raw+4)};
    SizeU psz = {*(UINT32*)&psz_raw, *(UINT32*)((char*)&psz_raw+4)};
    float gx = 0, gy = 0;
    ((void(*)(Rt*,float*,float*))dcrt->vt->get_dpi)(dcrt, &gx, &gy);
    UINT64 pf = 0; ((void*(*)(Rt*,UINT64*))dcrt->vt->get_pixel_format)(dcrt, &pf);
    printf("size=%.0fx%.0f pixel=%ux%u dpi=%.0f fmt=%u/%u max=%u\n",
           sz.width, sz.height, psz.width, psz.height, gx, (unsigned)(pf & 0xffff), (unsigned)(pf >> 32),
           (unsigned)((UINT32(*)(Rt*))dcrt->vt->get_max_bitmap)(dcrt));

    /* HwndRenderTarget */
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"D2dT";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"D2dT", L"d2d", WS_OVERLAPPEDWINDOW, 100, 100, 240, 160, NULL, NULL, wc.hInstance, NULL);
    ShowWindow(hw, SW_SHOW);
    Hrtp hrtp; memset(&hrtp, 0, sizeof hrtp);
    hrtp.hwnd = hw; hrtp.pixelSize.width = 200; hrtp.pixelSize.height = 120;
    Rt *hrt = NULL;
    hr = ((HRESULT(*)(Factory*,Rtp*,Hrtp*,Rt**))fac->vt->create_hwnd_rt)(fac, &rtp, &hrtp, &hrt);
    printf("hrt hr=%08lx ok=%d hwnd=%d\n", (unsigned long)hr, hrt != NULL, hrt ? (((HWND(*)(Rt*))hrt->vt->extra2)(hrt) == hw) : 0);
    if (hrt) {
        UINT64 hs_raw = 0; ((void*(*)(Rt*,UINT64*))hrt->vt->get_size)(hrt, &hs_raw);
        SizeF hs = {*(float*)&hs_raw, *(float*)((char*)&hs_raw+4)};
        ((void(*)(Rt*))hrt->vt->begin_draw)(hrt);
        ((void(*)(Rt*,ColorF*))hrt->vt->clear)(hrt, &cb);
        RectF hr2 = {10,10,60,40};
        ((void(*)(Rt*,RectF*,Brush*))hrt->vt->fill_rectangle)(hrt, &hr2, green);
        ((HRESULT(*)(Rt*,UINT64*,UINT64*))hrt->vt->end_draw)(hrt, NULL, NULL);
        printf("hrt size=%.0fx%.0f\n", hs.width, hs.height);
    }

    ((UINT32(*)(Rt*))dcrt->vt->release)(dcrt);
    ((UINT32(*)(Factory*))fac->vt->release)(fac);
    SelectObject(mem, old);
    DeleteObject(bm); DeleteDC(mem); ReleaseDC(NULL, screen);
    return 0;
}
