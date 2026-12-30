/* P3.1 imaging probe: WIC (windowscodecs) decode PNG/BMP, CopyPixels, scaler,
   format converter, PNG encode round-trip; GDI+ (gdiplus.dll) startup, bitmap
   from file, draw image/rect/text into an image graphics, save, pixel checks. */
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>
#include "test_img.h"

typedef struct { void *qi,*ar,*rel,*fn1,*fn2,*fn3,*fn4,*fn5,*fn6,*fn7,*fn8,*fn9,*fn10,*fn11,*fn12,*fn13,*fn14,*fn15,*fn16,*fn17,*fn18,*fn19,*fn20,*fn21,*fn22,*fn23,*fn24,*fn25,*fn26,*fn27,*fn28; } FacVt;
typedef struct { FacVt *vt; } Fac;
typedef struct { void *qi,*ar,*rel,*read,*write,*seek,*setsize,*copytothis,*commit,*revert,*lr,*ur,*stat,*clone,*init_istream,*init_file,*init_mem,*init_isr; } StreamVt;
typedef struct { StreamVt *vt; } Stream;
typedef struct { void *qi,*ar,*rel,*qc,*init,*gcf,*gdi,*cp,*gmqr,*gp,*gcc,*gt,*gfc,*gf; } DecVt;
typedef struct { DecVt *vt; } Dec;
typedef struct { void *qi,*ar,*rel,*gsize,*gpf,*gres,*cpal,*cpix,*gmqr,*gcc,*gt; } FrameVt;
typedef struct { FrameVt *vt; } Frame;
typedef struct { void *qi,*ar,*rel,*gsize,*gpf,*gres,*cpal,*cpix,*lock,*spal,*sres; } BmpVt;
typedef struct { BmpVt *vt; } Bmp;
typedef struct { void *qi,*ar,*rel,*gsize,*gpf,*gres,*cpal,*cpix,*c2,*c3; } ConvVt;
typedef struct { ConvVt *vt; } Conv;
typedef struct { void *qi,*ar,*rel,*gsize,*gpf,*gres,*cpal,*cpix,*s2,*s3,*s4; } ScaleVt;
typedef struct { ScaleVt *vt; } Scaler;
typedef struct { void *qi,*ar,*rel,*init,*gcf,*gei,*scc,*spal,*sth,*sprev,*cnf,*commit,*gmqw; } EncVt;
typedef struct { EncVt *vt; } Enc;
typedef struct { void *qi,*ar,*rel,*init,*ssize,*sres,*spf,*scc,*spal,*sth,*wp,*ws,*commit,*gmqw; } FEncVt;
typedef struct { FEncVt *vt; } FEnc;

static const GUID CLSID_WICImagingFactory = {0xcacaf262,0x9370,0x4615,{0xa1,0x3b,0x9f,0x55,0x39,0xda,0x4c,0x0a}};
static const GUID IID_IWICImagingFactory = {0xec5ec8a9,0xc395,0x4314,{0x9c,0x77,0x54,0xd7,0xa9,0x35,0xff,0x70}};
static const GUID GUID_32BGRA = {0x6fddc324,0x4e03,0x4bfe,{0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x0f}};
static const GUID GUID_24BGR = {0x6fddc324,0x4e03,0x4bfe,{0xb1,0x85,0x3d,0x77,0x76,0x8d,0xc9,0x0c}};
static const GUID GUID_CF_PNG = {0x1b7cfaf4,0x713f,0x473c,{0xbb,0xcd,0x61,0x37,0x42,0x5f,0xae,0xaf}};

static int px_bgra(const unsigned char *p, int x, int y, int w) { const unsigned char *q = p + (y * w + x) * 4; return (q[2] << 16) | (q[1] << 8) | q[0]; }

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitialize(NULL);
    Fac *fac = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void**)&fac);
    printf("wic factory hr=%08lx ok=%d\n", (unsigned long)hr, fac != NULL);
    if (!fac) return 1;
    /* ---- decode PNG from memory stream ---- */
    Stream *st = NULL;
    ((HRESULT(*)(Fac*, Stream**))fac->vt->fn12)(fac, &st);
    HRESULT hi = ((HRESULT(*)(Stream*, void*, UINT32))st->vt->init_mem)(st, (void*)TEST_PNG, sizeof TEST_PNG);
    Dec *dec = NULL;
    HRESULT hd = ((HRESULT(*)(Fac*, Stream*, void*, UINT32, Dec**))fac->vt->fn2)(fac, st, NULL, 0, &dec);
    UINT32 nframes = dec ? ((UINT32(*)(Dec*))dec->vt->gfc)(dec) : 0;
    Frame *fr = NULL;
    HRESULT hf = dec ? ((HRESULT(*)(Dec*, UINT32, Frame**))dec->vt->gf)(dec, 0, &fr) : E_FAIL;
    UINT32 w = 0, h = 0;
    if (fr) ((HRESULT(*)(Frame*, UINT32*, UINT32*))fr->vt->gsize)(fr, &w, &h);
    unsigned char pix[8 * 8 * 4]; memset(pix, 0, sizeof pix);
    HRESULT hc = fr ? ((HRESULT(*)(Frame*, void*, UINT32, UINT32, unsigned char*))fr->vt->cpix)(fr, NULL, 8 * 4, sizeof pix, pix) : E_FAIL;
    printf("wic decode init=%08lx hr=%08lx frames=%u frame=%08lx size=%ux%u copy=%08lx\n", (unsigned long)hi, (unsigned long)hd, nframes, (unsigned long)hf, w, h, (unsigned long)hc);
    printf("wic px TL=%06x TR=%06x BL=%06x BR=%06x\n", px_bgra(pix, 1, 1, 8), px_bgra(pix, 6, 1, 8), px_bgra(pix, 1, 6, 8), px_bgra(pix, 6, 6, 8));

    /* ---- decode BMP from memory ---- */
    Stream *sb = NULL; ((HRESULT(*)(Fac*, Stream**))fac->vt->fn12)(fac, &sb);
    ((HRESULT(*)(Stream*, void*, UINT32))sb->vt->init_mem)(sb, (void*)TEST_BMP, sizeof TEST_BMP);
    Dec *db = NULL; HRESULT hbd = ((HRESULT(*)(Fac*, Stream*, void*, UINT32, Dec**))fac->vt->fn2)(fac, sb, NULL, 0, &db);
    Frame *fb = NULL; if (db) ((HRESULT(*)(Dec*, UINT32, Frame**))db->vt->gf)(db, 0, &fb);
    unsigned char bpix[8 * 8 * 4]; memset(bpix, 0, sizeof bpix);
    if (fb) ((HRESULT(*)(Frame*, void*, UINT32, UINT32, unsigned char*))fb->vt->cpix)(fb, NULL, 32, sizeof bpix, bpix);
    printf("wic bmp hr=%08lx px=%06x/%06x/%06x/%06x\n", (unsigned long)hbd, px_bgra(bpix, 1, 1, 8), px_bgra(bpix, 6, 1, 8), px_bgra(bpix, 1, 6, 8), px_bgra(bpix, 6, 6, 8));

    /* ---- format converter 32BGRA -> 24BGR: R,G,B byte order check ---- */
    Conv *cv = NULL; HRESULT hcv = ((HRESULT(*)(Fac*, Conv**))fac->vt->fn8)(fac, &cv);
    printf("wic conv obj hr=%08lx ok=%d\n", (unsigned long)hcv, cv != NULL);
    HRESULT hci = ((HRESULT(*)(Conv*, Frame*, const GUID*, UINT32, void*, double, UINT32))cv->vt->c2)(cv, fr, &GUID_24BGR, 0, NULL, 0.0, 0);
    int rc1[4] = {0, 0, 4, 1};
    unsigned char bgr[4 * 3]; memset(bgr, 0, sizeof bgr);
    HRESULT hcp = ((HRESULT(*)(Conv*, void*, UINT32, UINT32, unsigned char*))cv->vt->cpix)(cv, rc1, 12, sizeof bgr, bgr);
    printf("wic convert hr=%08lx copy=%08lx bgr=%02x%02x%02x\n", (unsigned long)hci, (unsigned long)hcp, bgr[0], bgr[1], bgr[2]);

    /* ---- scaler 8x8 -> 16x16 bilinear ---- */
    Scaler *sc = NULL; ((HRESULT(*)(Fac*, Scaler**))fac->vt->fn9)(fac, &sc);
    HRESULT hsi = ((HRESULT(*)(Scaler*, Frame*, UINT32, UINT32, UINT32))sc->vt->s2)(sc, fr, 16, 16, 1);
    unsigned char sp[16 * 16 * 4]; memset(sp, 0, sizeof sp);
    HRESULT hscp = ((HRESULT(*)(Scaler*, void*, UINT32, UINT32, unsigned char*))sc->vt->cpix)(sc, NULL, 64, sizeof sp, sp);
    printf("wic scale hr=%08lx copy=%08lx center=%06x\n", (unsigned long)hsi, (unsigned long)hscp, px_bgra(sp, 8, 8, 16));

    /* ---- PNG encode round-trip ---- */
    Fac *fac2 = NULL;
    CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void**)&fac2);
    Stream *es = NULL; ((HRESULT(*)(Fac*, Stream**))fac2->vt->fn12)(fac2, &es);
    wchar_t pathbuf[64]; wcscpy(pathbuf, L"C:\\home\\easy-os-windulator\\tmp\\p3img\\roundtrip.png");
    ((HRESULT(*)(Stream*, const wchar_t*, UINT32))es->vt->init_file)(es, pathbuf, 0x40000000);
    Enc *enc = NULL; HRESULT hei = ((HRESULT(*)(Fac*, const GUID*, Enc**))fac2->vt->fn6)(fac2, &GUID_CF_PNG, &enc);
    HRESULT he1 = ((HRESULT(*)(Enc*, Stream*, UINT32))enc->vt->init)(enc, es, 0);
    FEnc *fe = NULL; ((HRESULT(*)(Enc*, FEnc**, void**))enc->vt->cnf)(enc, &fe, NULL);
    ((HRESULT(*)(FEnc*, void*))fe->vt->init)(fe, NULL);
    ((HRESULT(*)(FEnc*, UINT32, UINT32))fe->vt->ssize)(fe, 8, 8);
    ((HRESULT(*)(FEnc*, const GUID*))fe->vt->spf)(fe, &GUID_32BGRA);
    HRESULT hwp = ((HRESULT(*)(FEnc*, UINT32, UINT32, const unsigned char*))fe->vt->wp)(fe, 64, 32, pix);
    HRESULT hcm = ((HRESULT(*)(FEnc*))fe->vt->commit)(fe);
    HRESULT hec = ((HRESULT(*)(Enc*))enc->vt->commit)(enc);
    /* re-open the written file via a stream and decode */
    Stream *rs = NULL; ((HRESULT(*)(Fac*, Stream**))fac2->vt->fn12)(fac2, &rs);
    ((HRESULT(*)(Stream*, const wchar_t*, UINT32))rs->vt->init_file)(rs, pathbuf, 0x80000000);
    Dec *rd = NULL; HRESULT hrd = ((HRESULT(*)(Fac*, Stream*, void*, UINT32, Dec**))fac2->vt->fn2)(fac2, rs, NULL, 0, &rd);
    Frame *rf = NULL; if (rd) ((HRESULT(*)(Dec*, UINT32, Frame**))rd->vt->gf)(rd, 0, &rf);
    unsigned char rp[8 * 8 * 4]; memset(rp, 0, sizeof rp);
    if (rf) ((HRESULT(*)(Frame*, void*, UINT32, UINT32, unsigned char*))rf->vt->cpix)(rf, NULL, 32, sizeof rp, rp);
    printf("wic encode hr=%08lx/%08lx init=%08lx write=%08lx commit=%08lx/%08lx reopen=%08lx px=%06x/%06x/%06x/%06x\n",
           (unsigned long)hei, (unsigned long)he1, (unsigned long)hwp, (unsigned long)hwp, (unsigned long)hcm, (unsigned long)hec, (unsigned long)hrd,
           px_bgra(rp, 1, 1, 8), px_bgra(rp, 6, 1, 8), px_bgra(rp, 1, 6, 8), px_bgra(rp, 6, 6, 8));

    /* ---- JPEG encode + decode round-trip (8x8 quadrants) ---- */
    {
        static const GUID GUID_CF_JPEG = {0x19e4a5aa,0x5662,0x4fc5,{0xa0,0xc0,0x17,0x58,0x02,0x8e,0x10,0x57}};
        Stream *js = NULL; ((HRESULT(*)(Fac*, Stream**))fac2->vt->fn12)(fac2, &js);
        wchar_t jpath[64]; wcscpy(jpath, L"C:\\home\\easy-os-windulator\\tmp\\p3img\\rt.jpg");
        ((HRESULT(*)(Stream*, const wchar_t*, UINT32))js->vt->init_file)(js, jpath, 0x40000000);
        Enc *je = NULL; HRESULT jhe = ((HRESULT(*)(Fac*, const GUID*, Enc**))fac2->vt->fn6)(fac2, &GUID_CF_JPEG, &je);
        ((HRESULT(*)(Enc*, Stream*, UINT32))je->vt->init)(je, js, 0);
        FEnc *jf = NULL; ((HRESULT(*)(Enc*, FEnc**, void**))je->vt->cnf)(je, &jf, NULL);
        ((HRESULT(*)(FEnc*, void*))jf->vt->init)(jf, NULL);
        ((HRESULT(*)(FEnc*, UINT32, UINT32))jf->vt->ssize)(jf, 8, 8);
        ((HRESULT(*)(FEnc*, const GUID*))jf->vt->spf)(jf, &GUID_32BGRA);
        ((HRESULT(*)(FEnc*, UINT32, UINT32, const unsigned char*))jf->vt->wp)(jf, 64, 32, pix);
        HRESULT jh1 = ((HRESULT(*)(FEnc*))jf->vt->commit)(jf);
        HRESULT jh2 = ((HRESULT(*)(Enc*))je->vt->commit)(je);
        Stream *jr = NULL; ((HRESULT(*)(Fac*, Stream**))fac2->vt->fn12)(fac2, &jr);
        ((HRESULT(*)(Stream*, const wchar_t*, UINT32))jr->vt->init_file)(jr, jpath, 0x80000000);
        Dec *jd = NULL; HRESULT jhr = ((HRESULT(*)(Fac*, Stream*, void*, UINT32, Dec**))fac2->vt->fn2)(fac2, jr, NULL, 0, &jd);
        Frame *jfr = NULL; if (jd) ((HRESULT(*)(Dec*, UINT32, Frame**))jd->vt->gf)(jd, 0, &jfr);
        unsigned char jp[8 * 8 * 4]; memset(jp, 0, sizeof jp);
        if (jfr) ((HRESULT(*)(Frame*, void*, UINT32, UINT32, unsigned char*))jfr->vt->cpix)(jfr, NULL, 32, sizeof jp, jp);
        int r1 = (jp[1*32+1*4+2]), g1 = (jp[1*32+1*4+1]), b1 = (jp[1*32+1*4+0]);
        int r2 = (jp[6*32+6*4+2]), g2 = (jp[6*32+6*4+1]), b2 = (jp[6*32+6*4+0]);
        printf("wic jpeg enc=%08lx/%08lx decode=%08lx TL=%d/%d/%d BR=%d/%d/%d\n", (unsigned long)jh1, (unsigned long)jh2, (unsigned long)jhr, r1, g1, b1, r2, g2, b2);
    }
    /* ---- GDI+ ---- */
    HMODULE gp = LoadLibraryA("gdiplus.dll");
    typedef int (WINAPI *PStart)(void*, unsigned long long*, void*);
    typedef int (WINAPI *PCreateFromFile)(const wchar_t*, void**);
    typedef int (WINAPI *PGetGraphics)(void*, void**);
    typedef int (WINAPI *PFill)(void*, void*, float, float, float, float);
    typedef int (WINAPI *PSolid)(unsigned long, void**);
    typedef int (WINAPI *PGetPixel)(void*, int, int, unsigned long*);
    typedef int (WINAPI *PGetWH)(void*, unsigned*);
    typedef int (WINAPI *PSave)(void*, const wchar_t*, const void*, const void*);
    typedef int (WINAPI *PDrawImageRectI)(void*, void*, int, int, int, int);
    typedef int (WINAPI *PDrawString)(void*, const wchar_t*, int, void*, const float*, void*, void*);
    typedef int (WINAPI *PCreateFont)(void*, float, int, int, void**);
    typedef int (WINAPI *PCreateFamily)(const wchar_t*, void*, void**);
    PStart pStart = (PStart)GetProcAddress(gp, "GdiplusStartup");
    PCreateFromFile pFromFile = (PCreateFromFile)GetProcAddress(gp, "GdipCreateBitmapFromFile");
    PGetGraphics pGetG = (PGetGraphics)GetProcAddress(gp, "GdipGetImageGraphicsContext");
    PFill pFill = (PFill)GetProcAddress(gp, "GdipFillRectangle");
    PSolid pSolid = (PSolid)GetProcAddress(gp, "GdipCreateSolidFill");
    PGetPixel pGetPx = (PGetPixel)GetProcAddress(gp, "GdipBitmapGetPixel");
    PGetWH pGetW = (PGetWH)GetProcAddress(gp, "GdipGetImageWidth");
    PGetWH pGetH = (PGetWH)GetProcAddress(gp, "GdipGetImageHeight");
    PSave pSave = (PSave)GetProcAddress(gp, "GdipSaveImageToFile");
    PDrawImageRectI pDrawImg = (PDrawImageRectI)GetProcAddress(gp, "GdipDrawImageRectI");
    PDrawString pDrawStr = (PDrawString)GetProcAddress(gp, "GdipDrawString");
    PCreateFont pCreateFont = (PCreateFont)GetProcAddress(gp, "GdipCreateFont");
    PCreateFamily pCreateFamily = (PCreateFamily)GetProcAddress(gp, "GdipCreateFontFamilyFromName");
    unsigned long long token = 0;
    unsigned char gsin[24]; memset(gsin, 0, sizeof gsin); *(unsigned*)gsin = 1;
    int gs = pStart ? pStart(gsin, &token, NULL) : -1;
    printf("gdiplus startup=%d ok=%d\n", gs, token != 0);
    void *bmp = NULL;
    wchar_t inpath[64]; wcscpy(inpath, L"C:\\home\\easy-os-windulator\\tmp\\p3img\\roundtrip.png");
    int gf = pFromFile(inpath, &bmp);
    unsigned bw = 0, bh = 0;
    if (bmp) { pGetW(bmp, &bw); pGetH(bmp, &bh); }
    printf("gdiplus load=%d size=%ux%u\n", gf, bw, bh);
    /* draw into the loaded image: fill a green 4x4 at (0,0), draw the image at (2,2) */
    void *gr = NULL; pGetG(bmp, &gr);
    void *green = NULL; pSolid(0xFF00FF00UL, &green);
    pFill(gr, green, 0, 0, 4, 4);
    unsigned long c1 = 0, c2 = 0, c3 = 0;
    pGetPx(bmp, 1, 1, &c1); pGetPx(bmp, 6, 6, &c3);
    /* image loaded from PNG: TL red (FF0000), BR white */
    printf("gdiplus px before=%06lx c1=%06lx c2=%06lx\n", (unsigned long)(c1 & 0xffffff), (unsigned long)(c1 & 0xffffff), (unsigned long)(c3 & 0xffffff));
    /* draw text into a new 120x32 bitmap and save it */
    void *txt = NULL;
    typedef int (WINAPI *PFromScan0)(int,int,int,int,unsigned char*, void**);
    PFromScan0 pScan = (PFromScan0)GetProcAddress(gp, "GdipCreateBitmapFromScan0");
    pScan(120, 32, 0, 0x000E200A, NULL, &txt);
    void *tg = NULL; pGetG(txt, &tg);
    typedef int (WINAPI *PClear)(void*, unsigned long);
    PClear pClear = (PClear)GetProcAddress(gp, "GdipGraphicsClear");
    pClear(tg, 0xFFFFFFFFUL);
    void *black = NULL; pSolid(0xFF000000UL, &black);
    void *fam = NULL, *font = NULL;
    pCreateFamily(L"DejaVu Sans", NULL, &fam);
    pCreateFont(fam, 16.0f, 0, 2, &font);
    float rc[4] = {2.0f, 4.0f, 116.0f, 28.0f};
    int ds = pDrawStr(tg, L"Hi!", 3, font, rc, NULL, black);
    unsigned long bgc = 1; pGetPx(txt, 118, 30, &bgc);
    int dark = 0;
    for (int y = 0; y < 32; y++) for (int x = 0; x < 120; x++) { unsigned long c = 0; pGetPx(txt, x, y, &c); if ((c & 0xffffff) == 0) dark++; }
    printf("gdiplus text draw=%d dark=%d bg=%08lx\n", ds, dark, bgc);
    wchar_t outpath[64]; wcscpy(outpath, L"C:\\home\\easy-os-windulator\\tmp\\p3img\\gdiplus_out.png");
    int sv = pSave(txt, outpath, NULL, NULL);
    printf("gdiplus save=%d\n", sv);
    return 0;
}
