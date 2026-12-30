/* P3.1 depth probe: WIC bitmap clipper (Crop), flip/rotator (ROTATE90,
 * FLIPHORIZONTAL), color context (from memory -> GetType/GetProfileBytes/
 * GetExifColorSpace), metadata query reader (GetContainerFormat, GetLocation,
 * GetMetadataByName /ihdr/width + /ihdr/height on a PNG frame). */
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
typedef struct { void *qi,*ar,*rel,*gsize,*gpf,*gres,*cpal,*cpix,*init; } ClipVt;
typedef struct { ClipVt *vt; } Clip;
typedef struct { void *qi,*ar,*rel,*gcf,*gl,*gmn,*ge; } MrVt;
typedef struct { MrVt *vt; } Mr;
typedef struct { void *qi,*ar,*rel,*ifn,*ifm,*ifx,*gt,*gpb,*ge; } CcVt;
typedef struct { CcVt *vt; } Cc;

typedef struct { int X, Y, Width, Height; } WICRect;
enum { WICBitmapTransformRotate90 = 1 };
static const GUID CLSID_WICImagingFactory = {0xcacaf262,0x9370,0x4615,{0xa1,0x3b,0x9f,0x55,0x39,0xda,0x4c,0x0a}};
static const GUID IID_IWICImagingFactory = {0xec5ec8a9,0xc395,0x4314,{0x9c,0x77,0x54,0xd7,0xa9,0x35,0xff,0x70}};
static const GUID IID_IWICBitmapClipper = {0xe4fbcf03,0x223d,0x4e81,{0x93,0x33,0xd6,0x35,0x55,0x6d,0xd1,0xb5}};
static const GUID IID_IWICBitmapFlipRotator = {0x5009834f,0x2d6a,0x41ce,{0x9e,0x1b,0x17,0xc5,0xaf,0xf7,0xa7,0x82}};
static const GUID IID_IWICColorContext = {0x3c613a02,0x34b2,0x44ea,{0x9a,0x7c,0x45,0xae,0xa9,0xc6,0xfd,0x6d}};
static const GUID IID_IWICMetadataQueryReader = {0x30989668,0xe1c9,0x4597,{0xb3,0x95,0x45,0x8e,0xed,0xb8,0x08,0xdf}};

#define FCALL(field, ...) (((HRESULT(*)(__VA_ARGS__))field))
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitialize(NULL);
    Fac *fac = NULL;
    CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void**)&fac);
    Stream *st = NULL; FCALL(fac->vt->fn12, Fac*, Stream**)(fac, &st);
    FCALL(st->vt->init_mem, Stream*, void*, UINT)(st, (void*)TEST_PNG, (UINT)sizeof(TEST_PNG));
    Dec *dec = NULL; FCALL(fac->vt->fn2, Fac*, Stream*, void*, UINT32, Dec**)(fac, st, NULL, 0, &dec);
    Frame *fr = NULL; FCALL(dec->vt->gf, Dec*, UINT, Frame**)(dec, 0, &fr);
    /* metadata query reader */
    Mr *mr = NULL; HRESULT hm = FCALL(fr->vt->gmqr, Frame*, Mr**)(fr, &mr);
    GUID cf; memset(&cf, 0, sizeof cf);
    HRESULT hcf = mr ? FCALL(mr->vt->gcf, Mr*, GUID*)(mr, &cf) : E_FAIL;
    wchar_t loc[64] = L""; UINT llen = 0;
    HRESULT hloc = mr ? FCALL(mr->vt->gl, Mr*, UINT, wchar_t*, UINT*)(mr, 64, loc, &llen) : E_FAIL;
    PROPVARIANT pv; memset(&pv, 0, sizeof pv);
    HRESULT hw = mr ? FCALL(mr->vt->gmn, Mr*, const wchar_t*, PROPVARIANT*)(mr, L"/ihdr/width", &pv) : E_FAIL;
    UINT mw = pv.vt == VT_UI4 ? pv.ulVal : 0;
    memset(&pv, 0, sizeof pv);
    HRESULT hh = mr ? FCALL(mr->vt->gmn, Mr*, const wchar_t*, PROPVARIANT*)(mr, L"/ihdr/height", &pv) : E_FAIL;
    UINT mh = pv.vt == VT_UI4 ? pv.ulVal : 0;
    HRESULT hbad = mr ? FCALL(mr->vt->gmn, Mr*, const wchar_t*, PROPVARIANT*)(mr, L"/nope/nope", &pv) : E_FAIL;
    printf("wic meta hr=%08lx cf_ok=%d loc=%ls width=%u/%08lx height=%u/%08lx bad=%08lx\n",
           (unsigned long)hm, hcf == 0 && cf.Data1 == 0x1b7c7af4, loc, mw, (unsigned long)hw, mh, (unsigned long)hh, (unsigned long)hbad);
    /* clipper: crop the bottom-right 4x4 of the 8x8 test image (blue/white) */
    Clip *cl = NULL; HRESULT hc0 = FCALL(fac->vt->fn10, Fac*, Clip**)(fac, &cl);
    RECT rc = {4, 4, 8, 8};
    HRESULT hci = cl ? FCALL(cl->vt->init, Clip*, Frame*, const WICRect*)(cl, fr, (const WICRect*)&rc) : E_FAIL;
    UINT cw = 0, ch = 0; if (cl) FCALL(cl->vt->gsize, Clip*, UINT*, UINT*)(cl, &cw, &ch);
    unsigned char px[64]; memset(px, 0, sizeof px);
    HRESULT hcp = cl ? FCALL(cl->vt->cpix, Clip*, const WICRect*, UINT, UINT, BYTE*)(cl, NULL, 16, sizeof px, px) : E_FAIL;
    printf("wic clipper create=%08lx init=%08lx size=%ux%u copy=%08lx TL=%02x%02x%02x\n",
           (unsigned long)hc0, (unsigned long)hci, cw, ch, (unsigned long)hcp, px[2], px[1], px[0]);
    /* bottom-right quadrant of the test PNG is white; top-left of crop must be white and (0,1) too */
    /* flip rotator: rotate 90 degrees (clockwise) -> 8x8, original TL(red) goes to TR */
    typedef struct { void *qi,*ar,*rel,*gsize,*gpf,*gres,*cpal,*cpix,*init; } FlipVt;
    struct Flip { FlipVt *vt; } *fl = NULL;
    HRESULT hf0 = FCALL(fac->vt->fn11, Fac*, void**)(fac, (void**)&fl);
    HRESULT hfi = fl ? FCALL(fl->vt->init, void*, Frame*, UINT)(fl, fr, WICBitmapTransformRotate90) : E_FAIL;
    unsigned char fp[256]; memset(fp, 0, sizeof fp);
    HRESULT hfc = fl ? FCALL(fl->vt->cpix, void*, const WICRect*, UINT, UINT, BYTE*)(fl, NULL, 32, sizeof fp, fp) : E_FAIL;
    /* after 90cw: old (0,0)=red -> new (7,0); old (0,7)=blue -> new (0,0); old (7,0)=green -> new (7,7) */
    int tr = fp[(0*8+7)*4+2] == 0xff && fp[(0*8+7)*4+1] == 0 && fp[(0*8+7)*4] == 0;
    int tl = fp[(0*8+0)*4] == 0xff && fp[(0*8+0)*4+2] == 0;
    int br = fp[(7*8+7)*4+1] == 0xff && fp[(7*8+7)*4+2] == 0;
    printf("wic fliprot create=%08lx init=%08lx copy=%08lx tr_red=%d tl_blue=%d br_green=%d\n", (unsigned long)hf0, (unsigned long)hfi, (unsigned long)hfc, tr, tl, br);
    /* color context */
    Cc *cc = NULL; HRESULT hcc = FCALL(fac->vt->fn13, Fac*, Cc**)(fac, &cc);
    unsigned char prof[32]; for (int i = 0; i < 32; i++) prof[i] = (unsigned char)(i * 5 + 3);
    HRESULT hci2 = cc ? FCALL(cc->vt->ifm, Cc*, const BYTE*, UINT)(cc, prof, 32) : E_FAIL;
    UINT ctype = 0; FCALL(cc->vt->gt, Cc*, UINT*)(cc, &ctype);
    UINT plen = 0; unsigned char pout[64]; memset(pout, 0, sizeof pout);
    HRESULT hpb = FCALL(cc->vt->gpb, Cc*, UINT, BYTE*, UINT*)(cc, 64, pout, &plen);
    HRESULT hex = FCALL(cc->vt->ifx, Cc*, UINT)(cc, 1 /* sRGB */);
    UINT exv = 0; FCALL(cc->vt->ge, Cc*, UINT*)(cc, &exv);
    printf("wic colorctx create=%08lx mem=%08lx type=%u prof=%lu match=%d exif=%lu value=%u\n",
           (unsigned long)hcc, (unsigned long)hci2, ctype, (unsigned long)plen, plen == 32 && memcmp(pout, prof, 32) == 0, (unsigned long)hex, exv);
    return 0;
}
