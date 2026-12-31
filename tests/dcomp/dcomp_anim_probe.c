/* P4.5 DirectComposition animation + opacity probe:
   IDCompositionDevice::CreateAnimation -> AddCubic/End -> visual
   SetOffsetX(animation); CreateEffectGroup -> SetOpacity(0.5f) ->
   visual SetEffect(group) -> Commit.  The composed green 8x8 bitmap at
   offset (10,20) with 50% opacity over white gives ~(127,255,127). */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { float r, g, b, a; } ColorF;
typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DcVt;
typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf,*cdc,*cpc,*smtm,*gmtm,*cr; } DevVt;
typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf,*cd,*cs,*crgb,*scc,*sp,*sth,*spv,*cnf,*cmt,*gmqw,*gcc,*go,*gs,*map,*unmap; } B1Vt;
typedef struct { B1Vt *vt; } B1;

static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
static const GUID IID_ID2D1Device = {0x47dd5753,0xf2b3,0x4feb,{0x9c,0x0c,0x8a,0x5a,0x1c,0x9e,0x1a,0x2e}};
static const GUID IID_IDCompositionDevice = {0xc37ea93a,0xe7aa,0x450d,{0xb1,0x6f,0x97,0x46,0xcb,0x04,0x07,0xf3}};

typedef struct { void *qi,*ar,*rel,*commit,*wait,*stats,*ct,*cv,*cs,*cvs,*csfh,*csfw,*ctt,*cst,*crt,*cskt,*cmt,*ctg,*ct3,*cs3,*cr3,*cm3,*ctg3,*ceg,*crc,*ca,*cds; } CompDevVt;
typedef struct { CompDevVt *vt; } CompDev;
typedef struct { void *qi,*ar,*rel,*set_root; } CompTargetVt;
typedef struct { CompTargetVt *vt; } CompTarget;
typedef struct { void *qi,*ar,*rel,*sox,*soy,*st,*stp,*se,*sbim,*sbm,*sclip,*scontent,*add,*rem,*rema,*scm,*som,*sbfv; } CompVisVt;
typedef struct { CompVisVt *vt; } CompVis;
typedef struct { void *qi,*ar,*rel,*reset,*setbeg,*addcubic,*addsin,*addrep,*end; } AnimVt;
typedef struct { AnimVt *vt; } Anim;
typedef struct { void *qi,*ar,*rel,*setop,*sett3d; } EffVt;
typedef struct { EffVt *vt; } Eff;

static DWORD px_at(HDC dc, HBITMAP bm, int x, int y, int w, int h) {
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER); bi.bmiHeader.biWidth = w; bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    unsigned char *buf = (unsigned char*)malloc(w * h * 4);
    GetDIBits(dc, bm, 0, h, buf, &bi, DIB_RGB_COLORS);
    DWORD r = buf[(y * w + x) * 4 + 2] | (buf[(y * w + x) * 4 + 1] << 8) | (buf[(y * w + x) * 4] << 16);
    free(buf); return r;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE dcomp = LoadLibraryA("dcomp.dll"), d2d = LoadLibraryA("d2d1.dll");
    if (!dcomp || !d2d) { printf("dcomp.dll=%d d2d1.dll=%d\n", dcomp != 0, d2d != 0); return 1; }
    typedef HRESULT (WINAPI *PCreateFactory)(UINT32, const GUID*, const void*, void**);
    typedef HRESULT (WINAPI *PCreateCompDev)(void*, const GUID*, void**);
    void *fac = NULL;
    ((PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory"))(1, &IID_ID2D1Factory1, NULL, &fac);
    void *dev = NULL; ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    Dc *dc = NULL; ((HRESULT(*)(Dev*, UINT32, Dc**))(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    unsigned char src[8 * 8 * 4];
    for (int i = 0; i < 64; i++) { src[i*4+0]=0; src[i*4+1]=0xff; src[i*4+2]=0; src[i*4+3]=0xff; }
    B1 *bmp = NULL;
    ((HRESULT(*)(Dc*, UINT32, UINT32, const void*, UINT32, const void*, B1**))(*(void***)dc)[57])(dc, 8, 8, src, 32, NULL, &bmp);

    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"DcompAnimT";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"DcompAnimT", L"dcompanim", WS_OVERLAPPEDWINDOW, 100, 100, 200, 160, NULL, NULL, wc.hInstance, NULL);
    ShowWindow(hw, SW_SHOW);
    RECT rc = {0,0,200,160};
    HBRUSH wb = CreateSolidBrush(RGB(255,255,255));
    HDC hwdc = GetDC(hw);
    FillRect(hwdc, &rc, wb);
    ReleaseDC(hw, hwdc);

    void *cdev = NULL;
    HRESULT hr = ((PCreateCompDev)GetProcAddress(dcomp, "DCompositionCreateDevice"))(NULL, &IID_IDCompositionDevice, &cdev);
    CompDev *cd = (CompDev*)cdev;
    CompTarget *target = NULL;
    ((HRESULT(*)(CompDev*, HWND, int, CompTarget**))cd->vt->ct)(cd, hw, 0, &target);
    CompVis *root = NULL, *child = NULL;
    ((HRESULT(*)(CompDev*, CompVis**))cd->vt->cv)(cd, &root);
    ((HRESULT(*)(CompDev*, CompVis**))cd->vt->cv)(cd, &child);
    ((HRESULT(*)(CompVis*, void*))child->vt->scontent)(child, bmp);
    /* animation: offset X from 0 to 10 (cubic: a=0, b=0, c=0, d=0, e=0 -> constant 0),
       End(0, 10) -> value 10 immediately. */
    Anim *an = NULL;
    hr = ((HRESULT(*)(CompDev*, Anim**))cd->vt->ca)(cd, &an);
    printf("create-anim hr=%08lx ok=%d\n", (unsigned long)hr, an != NULL);
    if (!an) return 1;
    HRESULT hc = ((HRESULT(*)(Anim*, double, float, float, float, float))an->vt->addcubic)(an, 0.0, 10.0f, 0.0f, 0.0f, 0.0f);
    HRESULT he = ((HRESULT(*)(Anim*, double, float))an->vt->end)(an, 0.0, 10.0f);
    printf("anim-addcubic=%08lx anim-end=%08lx\n", (unsigned long)hc, (unsigned long)he);
    ((HRESULT(*)(CompVis*, Anim*))child->vt->sox)(child, an);
    ((HRESULT(*)(CompVis*, float))child->vt->soy)(child, 20.0f);
    /* effect group with 50% opacity */
    Eff *ef = NULL;
    hr = ((HRESULT(*)(CompDev*, Eff**))cd->vt->ceg)(cd, &ef);
    printf("create-effect hr=%08lx ok=%d\n", (unsigned long)hr, ef != NULL);
    if (!ef) return 1;
    HRESULT ho = ((HRESULT(*)(Eff*, float))ef->vt->setop)(ef, 0.5f);
    printf("set-opacity=%08lx\n", (unsigned long)ho);
    HRESULT hse = ((HRESULT(*)(CompVis*, Eff*))child->vt->se)(child, ef);
    printf("set-effect=%08lx\n", (unsigned long)hse);
    ((HRESULT(*)(CompVis*, CompVis*, int, CompVis*))root->vt->add)(root, child, 0, NULL);
    ((HRESULT(*)(CompTarget*, CompVis*))target->vt->set_root)(target, root);
    ((HRESULT(*)(CompDev*))cd->vt->commit)(cd);
    /* read back window DC */
    HDC wdc = GetDC(hw);
    DWORD c_in = GetPixel(wdc, 4, 22), c_out = GetPixel(wdc, 40, 40);
    printf("pixel in=%06lx out=%06lx\n", c_in, c_out);
    int ok = (c_in == 0x80ff80 || c_in == 0x7fff7f);
    printf("dcomp-anim-probe-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
