/* P3.2 Direct2D 1.1 probe: ID2D1Factory1::CreateDevice ->
   ID2D1Device::CreateDeviceContext -> ID2D1Bitmap1 target (Map/Unmap),
   Clear/FillRectangle, DrawImage with ID2D1Effect chains:
   ColorMatrix (swap R/B), Blur, Opacity, Crop, Scale, Composite. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { float r, g, b, a; } ColorF;
typedef struct { float m11, m12, m21, m22, dx, dy; } Mat3x2;
typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DcVt;
typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf,*cdc,*cpc,*smtm,*gmtm,*cr; } DevVt;
typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf,*cd,*cs,*crgb,*scc,*sp,*sth,*spv,*cnf,*cmt,*gmqw,*gcc,*go,*gs,*map,*unmap; } B1Vt;
typedef struct { B1Vt *vt; } B1;
typedef struct { void *qi,*ar,*rel,*gpc,*gpn,*gpnl,*gt,*gpi,*svbn,*sv,*gvbn,*gv,*gvs,*gsp,*si,*sic,*gi,*gic,*go; } EffVt;
typedef struct { EffVt *vt; } Eff;

static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
static const GUID IID_ID2D1Device = {0x47dd5753,0xf2b3,0x4feb,{0x9c,0x0c,0x8a,0x5a,0x1c,0x9e,0x1a,0x2e}};
static const GUID IID_ID2D1DeviceContext = {0xe8f7fe7a,0x191c,0x466d,{0xad,0x44,0x3f,0x19,0xf4,0x3c,0x1a,0x36}};
static const GUID CLSID_Blur = {0x921f03d6,0x641c,0x47df,{0x85,0x2d,0xb4,0xbb,0x61,0x53,0xae,0x11}};
static const GUID CLSID_ColorMatrix = {0x921f03d6,0x641c,0x47df,{0x85,0x2d,0xb4,0xbb,0x61,0x53,0xae,0x11}};
static const GUID CLSID_Opacity = {0x811f5c00,0x0000,0x0000,{0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00}};
static const GUID CLSID_Crop = {0xe23f7110,0x0e9a,0x4324,{0xaf,0x47,0x6a,0x2c,0x0c,0x46,0xf3,0x5b}};
static const GUID CLSID_Scale = {0x9daf9369,0x3846,0x4d0e,{0xa4,0x4e,0x0c,0x60,0x79,0x34,0xa5,0xd7}};
static const GUID CLSID_ColorMatrixReal = {0x921f03d6,0x641c,0x47df,{0x85,0x2d,0xb4,0xbb,0x61,0x53,0xae,0x11}};

static unsigned px_at(B1 *b, unsigned *bits, int x, int y, int pitch) {
    (void)b;
    return bits[y * (pitch / 4) + x] & 0xffffff;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE d2 = LoadLibraryA("d2d1.dll");
    typedef HRESULT (WINAPI *PCreateFactory)(UINT32, const IID*, const void*, void**);
    typedef HRESULT (WINAPI *PCreateFactory1)(UINT32, const IID*, const void*, void**);
    PCreateFactory pF = (PCreateFactory)GetProcAddress(d2, "D2D1CreateFactory");
    PCreateFactory1 pF1 = (PCreateFactory1)GetProcAddress(d2, "D2D1CreateFactory");
    void *fac = NULL;
    /* D2D1CreateFactory with Factory1 IID returns the factory object; use its
       vtable slot 17 (CreateDevice). */
    HRESULT hr = pF1(1, &IID_ID2D1Factory1, NULL, &fac);
    printf("factory1 hr=%08lx ok=%d\n", (unsigned long)hr, fac != NULL);
    if (!fac) return 1;
    /* factory1 slot 17 = CreateDevice(dxgiDevice, out) */
    void *dev = NULL;
    typedef HRESULT (*PCreateDevice)(void*, void*, void**);
    PCreateDevice pCD = (PCreateDevice)(*(void***)fac)[17];
    hr = pCD(fac, NULL, &dev);
    printf("create-device hr=%08lx ok=%d\n", (unsigned long)hr, dev != NULL);
    if (!dev) return 1;
    /* device slot 4 = CreateDeviceContext(options, out) */
    Dc *dc = NULL;
    typedef HRESULT (*PCreateDC)(Dev*, UINT32, Dc**);
    hr = ((PCreateDC)(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    printf("create-dc hr=%08lx ok=%d\n", (unsigned long)hr, dc != NULL);
    if (!dc) return 1;

    /* DC slot 57 = CreateBitmap1(size, src, pitch, props, out) */
    B1 *bmp = NULL;
    typedef HRESULT (*PCreateBitmap1)(Dc*, UINT32, UINT32, const void*, UINT32, const void*, B1**);
    hr = ((PCreateBitmap1)(*(void***)dc)[57])(dc, 8, 8, NULL, 0, NULL, &bmp);
    printf("create-bitmap1 hr=%08lx ok=%d\n", (unsigned long)hr, bmp != NULL);
    if (!bmp) return 1;
    float bs[2] = {0, 0};
    typedef void (*PGetSizeF)(B1*, float*);
    ((PGetSizeF)(*(void***)bmp)[4])(bmp, bs);
    unsigned opt = 0; typedef unsigned (*PGetOpt)(B1*); opt = ((PGetOpt)(*(void***)bmp)[15])(bmp);
    printf("bitmap1 size=%gx%g options=%u\n", bs[0], bs[1], opt);

    /* DC slot 78 = SetTarget(bmp); BeginDraw(48); Clear(47) white; FillRectangle(17) red */
    typedef void (*PSetTarget)(Dc*, void*);
    ((PSetTarget)(*(void***)dc)[78])(dc, bmp);
    void *cur = NULL; typedef void (*PGetTarget)(Dc*, void**);
    ((PGetTarget)(*(void***)dc)[79])(dc, &cur);
    printf("target-set=%d\n", cur == bmp);
    typedef void (*PBegin)(Dc*); ((PBegin)(*(void***)dc)[48])(dc);
    typedef void (*PClear)(Dc*, const ColorF*);
    ColorF white = {1, 1, 1, 1}; ((PClear)(*(void***)dc)[47])(dc, &white);
    void *brush = NULL;
    typedef HRESULT (*PCreateBrush)(Dc*, const ColorF*, const void*, void**);
    ColorF red = {1, 0, 0, 1};
    ((PCreateBrush)(*(void***)dc)[8])(dc, &red, NULL, &brush);
    typedef void (*PFillRect)(Dc*, const void*, void*);
    float rc[4] = {0, 0, 4, 4};
    ((PFillRect)(*(void***)dc)[17])(dc, rc, brush);
    typedef HRESULT (*PEnd)(Dc*, unsigned long long*, unsigned long long*);
    ((PEnd)(*(void***)dc)[49])(dc, NULL, NULL);
    /* Map the bitmap (slot 17) and read pixels */
    struct { unsigned *bits; unsigned pitch; } mapped = {0, 0};
    typedef HRESULT (*PMap)(B1*, UINT32, void*);
    hr = ((PMap)(*(void***)bmp)[17])(bmp, 0, &mapped);
    printf("map hr=%08lx pitch=%u px00=%06x px55=%06x\n", (unsigned long)hr, mapped.pitch, px_at(bmp, mapped.bits, 1, 1, mapped.pitch), px_at(bmp, mapped.bits, 6, 6, mapped.pitch));
    typedef HRESULT (*PUnmap)(B1*); ((PUnmap)(*(void***)bmp)[18])(bmp);

    /* --- Effects: source bitmap 8x8 quadrants (TL red, TR green, BL blue, BR white) --- */
    unsigned char src[8 * 8 * 4];
    for (int y = 0; y < 8; y++) for (int x = 0; x < 8; x++) {
        unsigned char *p = src + (y * 8 + x) * 4;
        if (x < 4 && y < 4) { p[0]=0; p[1]=0; p[2]=255; p[3]=255; }
        else if (x >= 4 && y < 4) { p[0]=0; p[1]=255; p[2]=0; p[3]=255; }
        else if (x < 4 && y >= 4) { p[0]=255; p[1]=0; p[2]=0; p[3]=255; }
        else { p[0]=255; p[1]=255; p[2]=255; p[3]=255; }
    }
    B1 *srcb = NULL;
    ((PCreateBitmap1)(*(void***)dc)[57])(dc, 8, 8, src, 32, NULL, &srcb);
    /* effect creation: DC slot 63 = CreateEffect(clsid, out) */
    typedef HRESULT (*PCreateEffect)(Dc*, const GUID*, Eff**);
    Eff *eff = NULL;
    hr = ((PCreateEffect)(*(void***)dc)[63])(dc, &CLSID_ColorMatrix, &eff);
    printf("create-effect hr=%08lx ok=%d props=%u\n", (unsigned long)hr, eff != NULL, eff ? ((unsigned (*)(Eff*))(*(void***)eff)[3])(eff) : 0);
    if (eff) {
        /* set ColorMatrix property by name: swap R and B (row r: (0,0,1,0,0), row b: (1,0,0,0,0)) */
        float mat[20] = {0,0,1,0,0,  0,1,0,0,0,  1,0,0,0,0,  0,0,0,1,0};
        const wchar_t *nm = L"ColorMatrix";
        typedef HRESULT (*PSetByName)(Eff*, const wchar_t*, UINT32, const void*, UINT32);
        HRESULT hs = ((PSetByName)(*(void***)eff)[8])(eff, nm, 7 /*FLOAT[20]*/, mat, sizeof mat);
        /* SetInput(14)(index=0, image=srcb, invalidate=1) */
        typedef void (*PSetInput)(Eff*, UINT32, void*, int);
        ((PSetInput)(*(void***)eff)[14])(eff, 0, srcb, 1);
        unsigned ic = 0; typedef unsigned (*PGetIC)(Eff*); ic = ((PGetIC)(*(void***)eff)[17])(eff);
        printf("effect-set value=%08lx inputs=%u\n", (unsigned long)hs, ic);
        /* new target bitmap and DrawImage (DC slot 87) */
        B1 *out = NULL;
        ((PCreateBitmap1)(*(void***)dc)[57])(dc, 8, 8, NULL, 0, NULL, &out);
        ((PSetTarget)(*(void***)dc)[78])(dc, out);
        ((PBegin)(*(void***)dc)[48])(dc);
        ColorF black = {0, 0, 0, 1}; ((PClear)(*(void***)dc)[47])(dc, &black);
        typedef void (*PDrawImage)(Dc*, void*, const void*, const void*, UINT32, UINT32);
        ((PDrawImage)(*(void***)dc)[87])(dc, eff, NULL, NULL, 0, 0);
        ((PEnd)(*(void***)dc)[49])(dc, NULL, NULL);
        struct { unsigned *bits; unsigned pitch; } om = {0, 0};
        ((PMap)(*(void***)out)[17])(out, 0, &om);
        printf("colormatrix swap px=%06x/%06x/%06x/%06x\n", px_at(out, om.bits, 1, 1, om.pitch), px_at(out, om.bits, 6, 1, om.pitch), px_at(out, om.bits, 1, 6, om.pitch), px_at(out, om.bits, 6, 6, om.pitch));
        ((PUnmap)(*(void***)out)[18])(out);
    }
    return 0;
}
