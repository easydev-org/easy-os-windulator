/* P4.9 DirectComposition effect-group composition: an EffectGroup carrying
   both opacity (0.5) and a drop shadow (blur 4, black, offset 4,4) attached
   via SetEffect.  Content green 8x8 at (10,10): inside becomes 50% green over
   white (127,255,127); the offset shadow area is darkened; far is white. */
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
typedef struct { void *qi,*ar,*rel,*setop,*sett3d,*setsh; } EffVt;
typedef struct { EffVt *vt; } Eff;
typedef struct { void *qi,*ar,*rel,*sblur,*scolor,*sox,*soy; } ShVt;
typedef struct { ShVt *vt; } Sh;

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
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"DcompEcT";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"DcompEcT", L"dcompec", WS_OVERLAPPEDWINDOW, 100, 100, 200, 160, NULL, NULL, wc.hInstance, NULL);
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
    Eff *ef = NULL;
    HRESULT he = ((HRESULT(*)(CompDev*, Eff**))cd->vt->ceg)(cd, &ef);
    printf("create-effect hr=%08lx ok=%d\n", (unsigned long)he, ef != NULL);
    if (!ef) return 1;
    HRESULT ho = ((HRESULT(*)(Eff*, float))ef->vt->setop)(ef, 0.5f);
    Sh *sh = NULL;
    HRESULT hs = ((HRESULT(*)(CompDev*, Sh**))cd->vt->csh)(cd, &sh);
    printf("create-shadow hr=%08lx ok=%d\n", (unsigned long)hs, sh != NULL);
    if (!sh) return 1;
    ((HRESULT(*)(Sh*, float))sh->vt->sblur)(sh, 4.0f);
    float black[4] = {0.0f, 0.0f, 0.0f, 1.0f};
    ((HRESULT(*)(Sh*, void*))sh->vt->scolor)(sh, black);
    ((HRESULT(*)(Sh*, float))sh->vt->sox)(sh, 4.0f);
    ((HRESULT(*)(Sh*, float))sh->vt->soy)(sh, 4.0f);
    /* compose shadow into the effect group, then attach the group to the visual */
    HRESULT hc = ((HRESULT(*)(Eff*, void*))ef->vt->setsh)(ef, sh);
    printf("set-opacity=%08lx compose-shadow=%08lx\n", (unsigned long)ho, (unsigned long)hc);
    HRESULT hse = ((HRESULT(*)(CompVis*, void*))child->vt->se)(child, ef);
    printf("set-effect hr=%08lx\n", (unsigned long)hse);
    ((HRESULT(*)(CompVis*, CompVis*, int, CompVis*))root->vt->add)(root, child, 0, NULL);
    ((HRESULT(*)(CompTarget*, CompVis*))target->vt->set_root)(target, root);
    ((HRESULT(*)(CompDev*))cd->vt->commit)(cd);
    HDC wdc = GetDC(hw);
    DWORD pin = GetPixel(wdc, 12, 12), psh = GetPixel(wdc, 20, 20), pfar = GetPixel(wdc, 40, 40);
    printf("pixel inside=%06lx shadow=%06lx far=%06lx\n", pin, psh, pfar);
    int ok = (pin == 0x80ff80 && psh != 0xffffff && pfar == 0xffffff);
    printf("dcomp-effect-compose-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
