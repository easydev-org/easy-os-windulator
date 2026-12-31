/* P4: real D2D1-on-D3D11 interop: D3D11CreateDevice -> CreateTexture2D
   (R8G8B8A8_UNORM, BIND_RENDER_TARGET) -> D2D1CreateFactory(Factory1) ->
   CreateDevice -> CreateDeviceContext -> CreateBitmapFromDxgiSurface(surface)
   -> SetTarget(bmp) / BeginDraw / Clear(white) / FillRectangle(red 4x4) /
   EndDraw -> read the D3D11 texture back via staging CopyResource + Map and
   verify the D2D output landed in the D3D11 surface. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { float r, g, b, a; } ColorF;
static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};

/* D3D11 minimal ABI (plain C) */
typedef struct { UINT Width, Height, MipLevels, ArraySize, Format, SampleCount, SampleQuality, Usage, BindFlags, CPUAccessFlags, MiscFlags; } TexDesc;
typedef struct { void *pData; UINT RowPitch; UINT DepthPitch; } Mapped;
typedef HRESULT (WINAPI *PFN_CREATE)(void*, UINT, HMODULE, UINT, const void*, UINT, UINT, void**, UINT*, void**);

typedef struct { void *qi,*ar,*rel,*gdf; void *m[100]; } DcVt;
typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DevVt;
typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf; void *m[40]; } B1Vt;
typedef struct { B1Vt *vt; } B1;

/* ID3D11Texture2D vtable: IUnknown(0-2), ID3D11DeviceChild(GetDevice=3, GetPrivateData=4,
   SetPrivateData=5, SetPrivateDataInterface=6, SetPrivateDataInterface); ID3D11Resource
   (GetType=7, SetEvictionPriority=8, GetEvictionPriority=9, GetDesc=10). */
typedef struct { void *qi,*ar,*rel,*gd,*gp,*sp,*spi,*gt,*sev,*gev,*gdesc; } TexVt;
typedef struct { TexVt *vt; } Tex;
/* ID3D11Device: CreateTexture2D at slot 5 (after 3 IUnknown + CreateBuffer=3, CreateTexture1D=4) */
typedef struct { void *qi,*ar,*rel,*cb,*ct1d,*ct2d,*ct3d,*csrv,*crtv; } D3dDevVt;
typedef struct { D3dDevVt *vt; } D3dDev;
/* ID3D11DeviceContext: CopyResource=47, Map=14, Unmap=15 (IUnknown 0-2,
   VSSetConstantBuffers=3..., ...). We just locate Map/Unmap via known indices:
   ID3D11DeviceContext: 0-2 IUnknown, 3-13 VS/PS/GS/HS/DS/CS SetConstantBuffers,
   14 Map, 15 Unmap, 16 GetResource? no: 14 Map, 15 Unmap, 16 GetResource?  Actually
   standard order: 14 Map, 15 Unmap, 16 GetResource? Let's use 14/15 and 47/48. */
typedef struct { void *qi,*ar,*rel; void *m[80]; } CtxVt;
typedef struct { CtxVt *vt; } Ctx;

static unsigned pix_at(unsigned char *base, UINT pitch, int x, int y) {
    unsigned char *p = base + y * pitch + x * 4;
    return ((unsigned)p[0] << 16) | ((unsigned)p[1] << 8) | p[2];
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE d3d = LoadLibraryA("d3d11.dll");
    HMODULE d2d = LoadLibraryA("d2d1.dll");
    PFN_CREATE create = d3d ? (PFN_CREATE)GetProcAddress(d3d, "D3D11CreateDevice") : NULL;
    typedef HRESULT (WINAPI *PCreateFactory)(UINT, const GUID*, const void*, void**);
    PCreateFactory pF = d2d ? (PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory") : NULL;
    printf("d3d=%d d2d=%d create=%d fac=%d\n", d3d != 0, d2d != 0, create != 0, pF != 0);
    if (!create || !pF) return 1;
    void *d3dev = NULL, *d3ctx = NULL; UINT fl = 0;
    HRESULT hr = create(NULL, 1 /* HARDWARE */, NULL, 0, NULL, 0, 7, &d3dev, &fl, &d3ctx);
    printf("d3d device hr=%08lx dev=%d ctx=%d fl=%x\n", (unsigned long)hr, d3dev != 0, d3ctx != 0, fl);
    if (!d3dev || !d3ctx) return 1;
    /* 8x8 RGBA8 render-target texture */
    TexDesc td; memset(&td, 0, sizeof td);
    td.Width = 8; td.Height = 8; td.MipLevels = 1; td.ArraySize = 1; td.Format = 28 /* R8G8B8A8_UNORM */;
    td.SampleCount = 1; td.Usage = 0 /* DEFAULT */; td.BindFlags = 0x20 /* RENDER_TARGET */;
    Tex *tex = NULL;
    hr = ((HRESULT(*)(D3dDev*, TexDesc*, const void*, Tex**))(*(void***)d3dev)[5])((D3dDev*)d3dev, &td, NULL, &tex);
    printf("texture hr=%08lx ok=%d\n", (unsigned long)hr, tex != 0);
    if (!tex) return 1;

    /* D2D factory1 -> device -> device context */
    void *fac = NULL; hr = pF(1, &IID_ID2D1Factory1, NULL, &fac);
    void *dev = NULL; hr = ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    Dc *dc = NULL; hr = ((HRESULT(*)(Dev*, UINT, Dc**))(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    printf("d2d fac=%d dev=%d dc=%d\n", fac != 0, dev != 0, dc != 0);
    if (!dc) return 1;
    /* DC slot 62 = CreateBitmapFromDxgiSurface(surface, props, out) */
    B1 *bmp = NULL;
    hr = ((HRESULT(*)(Dc*, void*, const void*, B1**))(*(void***)dc)[62])(dc, tex, NULL, &bmp);
    printf("bitmap-from-dxgi hr=%08lx ok=%d\n", (unsigned long)hr, bmp != 0);
    if (!bmp) return 1;
    float bs[2] = {0, 0}; ((void(*)(B1*, float*))(*(void***)bmp)[4])(bmp, bs);
    printf("bitmap size=%gx%g\n", bs[0], bs[1]);

    /* render into the DXGI-backed bitmap: Clear white, fill red 4x4 at (0,0) */
    ((void(*)(Dc*))(*(void***)dc)[48])(dc); /* BeginDraw */
    ((void(*)(Dc*, void*))(*(void***)dc)[78])(dc, bmp); /* SetTarget */
    ColorF white = {1, 1, 1, 1}, red = {1, 0, 0, 1};
    ((void(*)(Dc*, const ColorF*))(*(void***)dc)[47])(dc, &white);
    void *brush = NULL;
    ((HRESULT(*)(Dc*, const ColorF*, const void*, void**))(*(void***)dc)[8])(dc, &red, NULL, &brush);
    float rc[4] = {0, 0, 4, 4};
    ((void(*)(Dc*, const void*, void*))(*(void***)dc)[17])(dc, rc, brush);
    ((HRESULT(*)(Dc*, unsigned long long*, unsigned long long*))(*(void***)dc)[49])(dc, NULL, NULL); /* EndDraw */

    /* readback via staging texture + CopyResource + Map */
    TexDesc st = td; st.BindFlags = 0; st.Usage = 3 /* STAGING */; st.CPUAccessFlags = 0x20000 /* READ */;
    Tex *stage = NULL;
    hr = ((HRESULT(*)(D3dDev*, TexDesc*, const void*, Tex**))(*(void***)d3dev)[5])((D3dDev*)d3dev, &st, NULL, &stage);
    /* ID3D11DeviceContext slot 47 = CopyResource, 14 = Map, 15 = Unmap */
    ((void(*)(Ctx*, void*, void*))(*(void***)d3ctx)[47])((Ctx*)d3ctx, stage, tex);
    Mapped m; memset(&m, 0, sizeof m);
    hr = ((HRESULT(*)(Ctx*, void*, UINT, UINT, UINT, Mapped*))(*(void***)d3ctx)[14])((Ctx*)d3ctx, stage, 0, 3 /* READ */, 0, &m);
    printf("map hr=%08lx data=%d pitch=%u\n", (unsigned long)hr, m.pData != 0, m.RowPitch);
    if (!m.pData) return 1;
    unsigned char *base = (unsigned char*)(ULONG_PTR)m.pData;
    unsigned in = pix_at(base, m.RowPitch, 1, 1);
    unsigned out = pix_at(base, m.RowPitch, 6, 6);
    ((void(*)(Ctx*, void*, UINT))(*(void***)d3ctx)[15])((Ctx*)d3ctx, stage, 0);
    printf("pixel in=%06x out=%06x\n", in, out);
    int ok = (in == 0xff0000 && out == 0xffffff);
    printf("d2d-on-d3d11-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
