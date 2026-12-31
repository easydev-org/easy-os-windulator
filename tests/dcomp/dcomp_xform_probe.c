/* P4.6 DirectComposition transforms + rectangle clip:
   CreateTranslateTransform(offset 10,10) + CreateScaleTransform(2x) ->
   CreateTransformGroup -> visual SetTransform(group) + CreateRectangleClip
   (left/top/right/bottom) -> visual SetClip(clip).  An 8x8 green bitmap at
   visual offset (0,0) becomes 16x16 at (10,10) with the right half clipped
   away: inside (12,12) green, right of x=18 white, below y=26 white. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DcVt;
typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf,*cdc,*cpc,*smtm,*gmtm,*cr; } DevVt;
typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf,*cd,*cs,*crgb,*scc,*sp,*sth,*spv,*cnf,*cmt,*gmqw,*gcc,*go,*gs,*map,*unmap; } B1Vt;
typedef struct { B1Vt *vt; } B1;

static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
static const GUID IID_IDCompositionDevice = {0xc37ea93a,0xe7aa,0x450d,{0xb1,0x6f,0x97,0x46,0xcb,0x04,0x07,0xf3}};

typedef struct { void *qi,*ar,*rel,*commit,*wait,*stats,*ct,*cv,*cs,*cvs,*csfh,*csfw,*ctt,*cst,*crt,*cskt,*cmt,*ctg,*ct3,*cs3,*cr3,*cm3,*ctg3,*ceg,*crc,*ca,*cds; } CompDevVt;
typedef struct { CompDevVt *vt; } CompDev;
typedef struct { void *qi,*ar,*rel,*set_root; } CompTargetVt;
typedef struct { CompTargetVt *vt; } CompTarget;
typedef struct { void *qi,*ar,*rel,*sox,*soy,*st,*stp,*se,*sbim,*sbm,*sclip,*scontent,*add,*rem,*rema,*scm,*som,*sbfv; } CompVisVt;
typedef struct { CompVisVt *vt; } CompVis;
typedef struct { void *qi,*ar,*rel,*sox,*soy; } TrVt;
typedef struct { TrVt *vt; } Tr;
typedef struct { void *qi,*ar,*rel,*sx,*sy,*cx,*cy; } ScVt;
typedef struct { ScVt *vt; } Sc;
typedef struct { void *qi,*ar,*rel,*sl,*st,*sr,*sb; } RcVt;
typedef struct { RcVt *vt; } Rc;

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE dcomp = LoadLibraryA("dcomp.dll"), d2d = LoadLibraryA("d2d1.dll");
    if (!dcomp || !d2d) { printf("load fail\n"); return 1; }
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
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"DcompXfT";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"DcompXfT", L"dcompxf", WS_OVERLAPPEDWINDOW, 100, 100, 200, 160, NULL, NULL, wc.hInstance, NULL);
    ShowWindow(hw, SW_SHOW);
    RECT rc = {0,0,200,160};
    HBRUSH wb = CreateSolidBrush(RGB(255,255,255));
    HDC hwdc = GetDC(hw); FillRect(hwdc, &rc, wb); ReleaseDC(hw, hwdc);

    void *cdev = NULL;
    ((PCreateCompDev)GetProcAddress(dcomp, "DCompositionCreateDevice"))(NULL, &IID_IDCompositionDevice, &cdev);
    CompDev *cd = (CompDev*)cdev;
    CompTarget *target = NULL;
    ((HRESULT(*)(CompDev*, HWND, int, CompTarget**))cd->vt->ct)(cd, hw, 0, &target);
    CompVis *root = NULL, *child = NULL;
    ((HRESULT(*)(CompDev*, CompVis**))cd->vt->cv)(cd, &root);
    ((HRESULT(*)(CompDev*, CompVis**))cd->vt->cv)(cd, &child);
    ((HRESULT(*)(CompVis*, void*))child->vt->scontent)(child, bmp);
    /* translate (10,10) */
    Tr *tr = NULL; HRESULT h1 = ((HRESULT(*)(CompDev*, Tr**))cd->vt->ctt)(cd, &tr);
    printf("translate hr=%08lx ok=%d\n", (unsigned long)h1, tr != NULL);
    ((HRESULT(*)(Tr*, float))tr->vt->sox)(tr, 10.0f);
    ((HRESULT(*)(Tr*, float))tr->vt->soy)(tr, 10.0f);
    /* scale 2x */
    Sc *sc = NULL; HRESULT h2 = ((HRESULT(*)(CompDev*, Sc**))cd->vt->cst)(cd, &sc);
    printf("scale hr=%08lx ok=%d\n", (unsigned long)h2, sc != NULL);
    ((HRESULT(*)(Sc*, float))sc->vt->sx)(sc, 2.0f);
    ((HRESULT(*)(Sc*, float))sc->vt->sy)(sc, 2.0f);
    /* group [translate, scale] -> translate then scale: p' = scale*(p + t) */
    void *arr[2] = { tr, sc };
    void *grp = NULL; HRESULT h3 = ((HRESULT(*)(CompDev*, void**, UINT32, void**))cd->vt->ctg)(cd, arr, 2, &grp);
    printf("group hr=%08lx ok=%d\n", (unsigned long)h3, grp != NULL);
    HRESULT h4 = ((HRESULT(*)(CompVis*, void*))child->vt->st)(child, grp);
    printf("set-transform hr=%08lx\n", (unsigned long)h4);
    /* rectangle clip (0,0,20,20) in the visual's local space (before transform?):
       after transform p' = 2*(p+10): clip local x<20 -> screen x<60 */
    Rc *cl = NULL; HRESULT h5 = ((HRESULT(*)(CompDev*, Rc**))cd->vt->crc)(cd, &cl);
    printf("clip hr=%08lx ok=%d\n", (unsigned long)h5, cl != NULL);
    ((HRESULT(*)(Rc*, float))cl->vt->sl)(cl, 0.0f);
    ((HRESULT(*)(Rc*, float))cl->vt->st)(cl, 0.0f);
    ((HRESULT(*)(Rc*, float))cl->vt->sr)(cl, 5.0f);   /* only x<5 local => screen x<30 */
    ((HRESULT(*)(Rc*, float))cl->vt->sb)(cl, 8.0f);
    HRESULT h6 = ((HRESULT(*)(CompVis*, void*))child->vt->sclip)(child, cl);
    printf("set-clip hr=%08lx\n", (unsigned long)h6);
    ((HRESULT(*)(CompVis*, CompVis*, int, CompVis*))root->vt->add)(root, child, 0, NULL);
    ((HRESULT(*)(CompTarget*, CompVis*))target->vt->set_root)(target, root);
    ((HRESULT(*)(CompDev*))cd->vt->commit)(cd);
    HDC wdc = GetDC(hw);
    /* 8x8 bitmap scaled 2x -> 16x16 at (20,20) (2*(0+10)); clip local x<5 -> x<30 */
    /* transform: p' = 2*p + (10,10) -> bitmap covers x,y in [10,26]; clip local x<5 -> x<20 */
    DWORD in = GetPixel(wdc, 12, 12), clipped = GetPixel(wdc, 22, 22), below = GetPixel(wdc, 12, 30);
    printf("pixel in=%06lx clipped=%06lx below=%06lx\n", in, clipped, below);
    int ok = (in == 0x00ff00 && clipped == 0xffffff && below == 0xffffff);
    printf("dcomp-xform-probe-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
