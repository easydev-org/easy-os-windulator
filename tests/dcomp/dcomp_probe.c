/* P4.3 DirectComposition probe: DCompositionCreateDevice -> IDCompositionDevice
   -> CreateTargetForHwnd / CreateVisual / SetContent(ID2D1Bitmap1) / SetOffsetX/Y
   / AddVisual(child) / SetRoot / Commit; checks the window DC (via D2D1
   GetDIBits of a memory DC or by reading the composited framebuffer PPM) shows
   the composed bitmap at the offset. */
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

static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
static const GUID IID_ID2D1Device = {0x47dd5753,0xf2b3,0x4feb,{0x9c,0x0c,0x8a,0x5a,0x1c,0x9e,0x1a,0x2e}};
static const GUID IID_IDCompositionDevice = {0xc37ea93a,0xe7aa,0x450d,{0xb1,0x6f,0x97,0x46,0xcb,0x04,0x07,0xf3}};
static const GUID IID_IDCompositionTarget = {0xeacdd04c,0x117e,0x4e17,{0x88,0xf4,0xd1,0xb1,0x2b,0x0e,0x3d,0x89}};
static const GUID IID_IDCompositionVisual = {0x4d93059d,0x097b,0x4651,{0x9a,0x60,0xf0,0xf2,0x51,0x16,0xe2,0xf3}};

/* IDCompositionDevice vtable: IUnknown(0-2), Commit(3), WaitForCommitCompletion(4),
   GetFrameStatistics(5), CreateTargetForHwnd(6), CreateVisual(7), CreateSurface(8)... */
typedef struct { void *qi,*ar,*rel,*commit,*wait,*stats,*create_target,*create_visual,*create_surface; } CompDevVt;
typedef struct { CompDevVt *vt; } CompDev;
typedef struct { void *qi,*ar,*rel,*set_root; } CompTargetVt;
typedef struct { CompTargetVt *vt; } CompTarget;
typedef struct { void *qi,*ar,*rel,*set_offset_x,*set_offset_y,*set_transform,*set_transform_parent,*set_effect,*set_interp,*set_border,*set_clip,*set_content,*add_visual,*remove_visual,*remove_all,*set_composite; } CompVisVt;
typedef struct { CompVisVt *vt; } CompVis;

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
    HMODULE dcomp = LoadLibraryA("dcomp.dll");
    HMODULE d2d = LoadLibraryA("d2d1.dll");
    printf("dcomp.dll=%d d2d1.dll=%d\n", dcomp != 0, d2d != 0);
    if (!dcomp || !d2d) return 1;
    typedef HRESULT (WINAPI *PCreateFactory)(UINT32, const GUID*, const void*, void**);
    typedef HRESULT (WINAPI *PCreateCompDev)(void*, const GUID*, void**);
    PCreateFactory pF = (PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory");
    PCreateCompDev pCD = (PCreateCompDev)GetProcAddress(dcomp, "DCompositionCreateDevice");
    printf("proc=%d/%d\n", pF != 0, pCD != 0);
    void *fac = NULL; HRESULT hr = pF(1, &IID_ID2D1Factory1, NULL, &fac);
    if (!fac) { printf("factory fail %08lx\n", (unsigned long)hr); return 1; }
    void *dev = NULL; hr = ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    Dc *dc = NULL; hr = ((HRESULT(*)(Dev*, UINT32, Dc**))(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    printf("d2d dev=%d dc=%d\n", dev != 0, dc != 0);
    if (!dc) return 1;
    /* 8x8 bitmap filled green (0,255,0,255) */
    unsigned char src[8 * 8 * 4];
    for (int i = 0; i < 64; i++) { src[i*4+0]=0; src[i*4+1]=0xff; src[i*4+2]=0; src[i*4+3]=0xff; }
    B1 *bmp = NULL;
    hr = ((HRESULT(*)(Dc*, UINT32, UINT32, const void*, UINT32, const void*, B1**))(*(void***)dc)[57])(dc, 8, 8, src, 32, NULL, &bmp);
    printf("bitmap1=%d hr=%08lx\n", bmp != 0, (unsigned long)hr);

    /* window */
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"DcompT";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"DcompT", L"dcomp", WS_OVERLAPPEDWINDOW, 100, 100, 200, 160, NULL, NULL, wc.hInstance, NULL);
    ShowWindow(hw, SW_SHOW);
    printf("hwnd=%d\n", hw != 0);

    void *cdev = NULL;
    hr = pCD(NULL, &IID_IDCompositionDevice, &cdev);
    printf("create-device hr=%08lx ok=%d\n", (unsigned long)hr, cdev != 0);
    if (!cdev) return 1;
    CompTarget *target = NULL;
    hr = ((HRESULT(*)(CompDev*, HWND, int, CompTarget**))(*(void***)cdev)[6])((CompDev*)cdev, hw, 0, &target);
    printf("create-target hr=%08lx ok=%d\n", (unsigned long)hr, target != 0);
    CompVis *root = NULL, *child = NULL;
    hr = ((HRESULT(*)(CompDev*, CompVis**))(*(void***)cdev)[7])((CompDev*)cdev, &root);
    HRESULT hr2 = ((HRESULT(*)(CompDev*, CompVis**))(*(void***)cdev)[7])((CompDev*)cdev, &child);
    printf("create-visual hr=%08lx/%08lx ok=%d/%d\n", (unsigned long)hr, (unsigned long)hr2, root != 0, child != 0);
    if (!target || !root || !child) return 1;
    hr = ((HRESULT(*)(CompVis*, void*))child->vt->set_content)(child, bmp);
    printf("set-content hr=%08lx\n", (unsigned long)hr);
    ((HRESULT(*)(CompVis*, float))child->vt->set_offset_x)(child, 10.0f);
    ((HRESULT(*)(CompVis*, float))child->vt->set_offset_y)(child, 20.0f);
    hr = ((HRESULT(*)(CompVis*, CompVis*, int, CompVis*))root->vt->add_visual)(root, child, 0, NULL);
    printf("add-visual hr=%08lx\n", (unsigned long)hr);
    hr = ((HRESULT(*)(CompTarget*, CompVis*))target->vt->set_root)(target, root);
    printf("set-root hr=%08lx\n", (unsigned long)hr);
    hr = ((HRESULT(*)(CompDev*))((CompDev*)cdev)->vt->commit)((CompDev*)cdev);
    printf("commit hr=%08lx\n", (unsigned long)hr);

    /* Read the window DC pixel via GetDC + BitBlt to memory DC + GetDIBits */
    HDC wdc = GetDC(hw);
    HDC mem = CreateCompatibleDC(wdc);
    HBITMAP bm = CreateCompatibleBitmap(wdc, 200, 160);
    SelectObject(mem, bm);
    BitBlt(mem, 0, 0, 200, 160, wdc, 0, 0, SRCCOPY);
    DWORD c_in = px_at(mem, bm, 12, 22, 200, 160);
    DWORD c_out = px_at(mem, bm, 40, 40, 200, 160);
    printf("pixel in=%06lx out=%06lx\n", c_in, c_out);
    int ok = (c_in == 0x00ff00);
    printf("dcomp-probe-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
