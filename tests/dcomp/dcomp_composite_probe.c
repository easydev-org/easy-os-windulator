/* P4.10 DirectComposition composite mode: a visual with
   SetCompositeMode(1 = DESTINATION_INVERT) inverts the destination where its
   content has alpha.  White window background (255) with an opaque black
   bitmap becomes 0 (black) in the covered area; outside stays white.
   (The software D2D bitmap path is opaque: bitmap alpha is 255.) */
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
typedef struct { void *qi,*ar,*rel,*commit,*wait,*stats,*ct,*cv,*cs,*cvs,*csfh,*csfw,*ctt,*cst,*crt,*cskt,*cmt,*ctg,*ct3,*cs3,*cr3,*cm3,*ctg3,*ceg,*crc,*ca,*cds,*csh; } CompDevVt;
typedef struct { CompDevVt *vt; } CompDev;
typedef struct { void *qi,*ar,*rel,*set_root; } CompTargetVt;
typedef struct { CompTargetVt *vt; } CompTarget;
typedef struct { void *qi,*ar,*rel,*sox,*soy,*st,*stp,*se,*sbim,*sbm,*sclip,*scontent,*add,*rem,*rema,*scm,*som,*sbfv; } CompVisVt;
typedef struct { CompVisVt *vt; } CompVis;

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
    for (int i = 0; i < 64; i++) { src[i*4+0]=0; src[i*4+1]=0; src[i*4+2]=0; src[i*4+3]=255; } /* opaque black */
    B1 *bmp = NULL;
    ((HRESULT(*)(Dc*, UINT32, UINT32, const void*, UINT32, const void*, B1**))(*(void***)dc)[57])(dc, 8, 8, src, 32, NULL, &bmp);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"DcompCmT";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"DcompCmT", L"dcompcm", WS_OVERLAPPEDWINDOW, 100, 100, 200, 160, NULL, NULL, wc.hInstance, NULL);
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
    ((HRESULT(*)(CompVis*, float))child->vt->sox)(child, 10.0f);
    ((HRESULT(*)(CompVis*, float))child->vt->soy)(child, 10.0f);
    HRESULT hm = ((HRESULT(*)(CompVis*, int))child->vt->scm)(child, 1);
    printf("set-composite-mode hr=%08lx\n", (unsigned long)hm);
    ((HRESULT(*)(CompVis*, CompVis*, int, CompVis*))root->vt->add)(root, child, 0, NULL);
    ((HRESULT(*)(CompTarget*, CompVis*))target->vt->set_root)(target, root);
    ((HRESULT(*)(CompDev*))cd->vt->commit)(cd);
    HDC wdc = GetDC(hw);
    DWORD pin = GetPixel(wdc, 12, 12), pfar = GetPixel(wdc, 40, 40);
    printf("pixel in=%06lx far=%06lx\n", pin, pfar);
    int ok = (pin == 0x000000 && pfar == 0xffffff);
    printf("dcomp-composite-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
