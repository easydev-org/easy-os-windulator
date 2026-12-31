/* P5.17 Composition island end-to-end: Window -> island -> DComp device +
   target (hwnd) + root visual; a D2D device context renders a 64x48 bitmap
   (white bg + blue 20x10 rect at (10,10)); root visual SetContent(bmp),
   target SetRoot(root), device Commit -> the window DC shows the composed
   bitmap (blue inside the rect, white outside). */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoActivateInstance)(void *cls, void **out);
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoActivateInstance g_act; static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
typedef struct { float r, g, b, a; } ColorF;
typedef struct { void *qi,*ar,*rel,*gf; void *m[100]; } DcVt;
typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DevVt;
typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf; void *m[40]; } B1Vt;
typedef struct { B1Vt *vt; } B1;
static DWORD px_at(HDC dc, HBITMAP bm, int x, int y, int w, int h) {
    (void)dc;
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER); bi.bmiHeader.biWidth = w; bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    unsigned char *buf = (unsigned char*)malloc(w * h * 4);
    HDC rd = CreateCompatibleDC(NULL); HGDIOBJ o = SelectObject(rd, bm);
    GetDIBits(rd, bm, 0, h, buf, &bi, DIB_RGB_COLORS);
    SelectObject(rd, o); DeleteDC(rd);
    int i = (y * w + x) * 4;
    DWORD r = ((DWORD)buf[i + 2] << 16) | ((DWORD)buf[i + 1] << 8) | buf[i];
    free(buf); return r;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll"), d2d = LoadLibraryA("d2d1.dll");
    g_act = (PFN_RoActivateInstance)GetProcAddress(cb, "RoActivateInstance");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }
    void *win = NULL; HRESULT hr = g_act(S(L"Microsoft.UI.Xaml.Window"), &win);
    if (!win) { printf("window failed\n"); return 1; }
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"IslandPresent";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"IslandPresent", L"island", WS_OVERLAPPEDWINDOW, 60, 60, 200, 160, NULL, NULL, wc.hInstance, NULL);
    ShowWindow(hw, SW_SHOW);
    void **wv = *(void***)win;
    ((int(WINAPI*)(void*, unsigned long long))wv[29])(win, (unsigned long long)(ULONG_PTR)hw);
    void *isl = NULL; hr = ((HRESULT(WINAPI*)(void*, void**))wv[26])(win, &isl);
    void **iv = *(void***)isl;
    void *dev = NULL, *root = NULL;
    ((HRESULT(WINAPI*)(void*, void**))iv[3])(isl, &dev);
    ((HRESULT(WINAPI*)(void*, void**))iv[4])(isl, &root);
    if (!dev || !root) { printf("island failed\n"); return 1; }
    /* D2D bitmap 64x48: white bg, blue 20x10 rect at (10,10) */
    typedef HRESULT (WINAPI *PCreateFactory)(UINT, const GUID*, const void*, void**);
    PCreateFactory pF = (PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory");
    void *fac = NULL; pF(1, &IID_ID2D1Factory1, NULL, &fac);
    void *d2dev = NULL; ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &d2dev);
    Dc *dc = NULL; ((HRESULT(*)(Dev*, UINT, Dc**))(*(void***)d2dev)[4])((Dev*)d2dev, 0, &dc);
    B1 *bmp = NULL;
    ((HRESULT(*)(Dc*, UINT, UINT, const void*, UINT, const void*, B1**))(*(void***)dc)[57])(dc, 64, 48, NULL, 0, NULL, &bmp);
    ((void(*)(Dc*))(*(void***)dc)[48])(dc);
    ((void(*)(Dc*, void*))(*(void***)dc)[78])(dc, bmp);
    ColorF white = {1, 1, 1, 1}, blue = {0, 0, 1, 1};
    ((void(*)(Dc*, const ColorF*))(*(void***)dc)[47])(dc, &white);
    void *brush = NULL; ((HRESULT(*)(Dc*, const ColorF*, const void*, void**))(*(void***)dc)[8])(dc, &blue, NULL, &brush);
    float rc[4] = {10, 10, 30, 20};
    ((void(*)(Dc*, const void*, void*))(*(void***)dc)[17])(dc, rc, brush);
    ((HRESULT(*)(Dc*, unsigned long long*, unsigned long long*))(*(void***)dc)[49])(dc, NULL, NULL);
    /* island root visual SetContent(bmp) (slot 11), device target+root+commit */
    hr = ((HRESULT(*)(void*, void*))(*(void***)root)[11])(root, bmp);
    void *tgt = NULL; ((HRESULT(*)(void*, unsigned long long, int, void**))(*(void***)dev)[6])(dev, (unsigned long long)(ULONG_PTR)hw, 0, &tgt);
    HRESULT hr6 = tgt ? ((HRESULT(*)(void*, void*))(*(void***)tgt)[3])(tgt, root) : E_FAIL;
    HRESULT hr7 = ((HRESULT(*)(void*))(*(void***)dev)[3])(dev);
    printf("island present hr=%08lx target=%d set-root=%08lx commit=%08lx\n", (unsigned long)hr, tgt != NULL, (unsigned long)hr6, (unsigned long)hr7);
    HDC wdc = GetDC(hw);
    RECT cr; GetClientRect(hw, &cr); int cw = cr.right - cr.left, ch = cr.bottom - cr.top;
    HDC mem = CreateCompatibleDC(wdc); HBITMAP bm = CreateCompatibleBitmap(wdc, cw, ch);
    SelectObject(mem, bm); BitBlt(mem, 0, 0, cw, ch, wdc, 0, 0, SRCCOPY);
    DWORD p_in = px_at(mem, bm, 12, 12, cw, ch), p_out = px_at(mem, bm, 50, 40, cw, ch);
    printf("client=%dx%d pixel in=%06lx out=%06lx\n", cw, ch, p_in, p_out);
    int ok = (p_in == 0x0000ff && p_out == 0xffffff);
    printf("island-present-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
