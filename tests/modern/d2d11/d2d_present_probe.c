/* P4: end-to-end D2D1-on-D3D11 present: D3D11 device + DXGI swap chain
   (CreateSwapChain) -> back buffer -> ID2D1DeviceContext::CreateBitmapFromDxgiSurface
   -> Clear white + FillRectangle red -> IDXGISwapChain::Present -> read the
   window DC (GetDC + BitBlt + GetDIBits): red inside the rect, white outside. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { float r, g, b, a; } ColorF;
static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
static const GUID IID_IDXGIFactory1 = {0x770aae78,0xf26f,0x4dba,{0xa8,0x29,0x25,0x3c,0x83,0xd1,0xb3,0x87}};
typedef HRESULT (WINAPI *PFN_CREATE)(void*, UINT, HMODULE, UINT, const void*, UINT, UINT, void**, UINT*, void**);
typedef HRESULT (WINAPI *PFN_DXGI_F1)(const GUID*, void**);
typedef HRESULT (WINAPI *PCreateFactory)(UINT, const GUID*, const void*, void**);

typedef struct { void *qi,*ar,*rel; void *m[120]; } Vt;
typedef struct { Vt *vt; } O;
typedef struct { void *qi,*ar,*rel,*gdf; void *m[100]; } DcVt;
typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DevVt;
typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf; void *m[40]; } B1Vt;
typedef struct { B1Vt *vt; } B1;

/* DXGI_SWAP_CHAIN_DESC x64: BufferDesc(28) SampleDesc(8) BufferUsage@36
   BufferCount@40 OutputWindow@48 Windowed@56 SwapEffect@60 Flags@64 */
typedef struct {
    UINT W, H, RN, RD, Format, SO, Scaling; /* 28 */
    UINT SampleCount, SampleQuality;        /* 8 */
    UINT BufferUsage, BufferCount;          /* 8 */
    void *OutputWindow;                     /* 8 */
    int Windowed;                           /* 4 */
    UINT SwapEffect, Flags;                 /* 8 */
} ScDesc;

static DWORD px_at(HDC dc, HBITMAP bm, int x, int y, int w, int h) {
    (void)dc;
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER); bi.bmiHeader.biWidth = w; bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    unsigned char *buf = (unsigned char*)malloc(w * h * 4);
    HDC rd = CreateCompatibleDC(NULL);
    HGDIOBJ o = SelectObject(rd, bm);
    GetDIBits(rd, bm, 0, h, buf, &bi, DIB_RGB_COLORS);
    SelectObject(rd, o); DeleteDC(rd);
    int i = (y * w + x) * 4;
    DWORD r = ((DWORD)buf[i + 2] << 16) | ((DWORD)buf[i + 1] << 8) | buf[i];
    free(buf); return r;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE d3d = LoadLibraryA("d3d11.dll");
    HMODULE dxgi = LoadLibraryA("dxgi.dll");
    HMODULE d2d = LoadLibraryA("d2d1.dll");
    PFN_CREATE create = d3d ? (PFN_CREATE)GetProcAddress(d3d, "D3D11CreateDevice") : NULL;
    PFN_DXGI_F1 mkf = dxgi ? (PFN_DXGI_F1)GetProcAddress(dxgi, "CreateDXGIFactory1") : NULL;
    PCreateFactory pF = d2d ? (PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory") : NULL;
    printf("loads=%d/%d/%d\n", create != 0, mkf != 0, pF != 0);
    if (!create || !mkf || !pF) return 1;
    void *d3dev = NULL, *d3ctx = NULL; UINT fl = 0;
    HRESULT hr = create(NULL, 1, NULL, 0, NULL, 0, 7, &d3dev, &fl, &d3ctx);
    if (!d3dev || !d3ctx) { printf("d3d device failed %08lx\n", (unsigned long)hr); return 1; }

    /* window */
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"D2dPresentT";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"D2dPresentT", L"present", WS_OVERLAPPEDWINDOW, 60, 60, 200, 160, NULL, NULL, wc.hInstance, NULL);
    ShowWindow(hw, SW_SHOW);
    printf("hwnd=%d\n", hw != 0);

    /* DXGI factory1 -> swap chain (slot 10 = CreateSwapChain) */
    void *fac = NULL; hr = mkf(&IID_IDXGIFactory1, &fac);
    ScDesc sd; memset(&sd, 0, sizeof sd);
    sd.W = 32; sd.H = 32; sd.Format = 28 /* R8G8B8A8_UNORM */; sd.SampleCount = 1;
    sd.BufferUsage = 0x20; sd.BufferCount = 2; sd.OutputWindow = hw; sd.Windowed = 1; sd.SwapEffect = 0;
    O *sc = NULL;
    hr = ((HRESULT(*)(void*, void*, ScDesc*, O**))(*(void***)fac)[10])(fac, d3dev, &sd, &sc);
    printf("swapchain hr=%08lx ok=%d\n", (unsigned long)hr, sc != 0);
    if (!sc) return 1;
    /* swap chain: IUnknown(0-2), SetPrivateData(3), SetPrivateDataInterface(4),
       GetPrivateData(5), GetParent(6), GetDevice(7), Present(8), GetBuffer(9) */
    static const GUID IID_Texture2D = {0x6f15aaf2,0xd208,0x4e89,{0x9a,0xb4,0x48,0x95,0x35,0xd3,0x4f,0x9c}};
    void *back = NULL;
    hr = ((HRESULT(*)(O*, UINT, const GUID*, void**))(*(void***)sc)[9])(sc, 0, &IID_Texture2D, &back);
    printf("getbuffer hr=%08lx back=%d\n", (unsigned long)hr, back != 0);
    if (!back) return 1;

    /* D2D factory1 -> device -> device context */
    void *dfac = NULL; hr = pF(1, &IID_ID2D1Factory1, NULL, &dfac);
    void *dev = NULL; hr = ((HRESULT(*)(void*, void*, void**))(*(void***)dfac)[17])(dfac, d3dev, &dev);
    Dc *dc = NULL; hr = ((HRESULT(*)(Dev*, UINT, Dc**))(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    if (!dc) { printf("d2d dc failed\n"); return 1; }
    B1 *bmp = NULL;
    hr = ((HRESULT(*)(Dc*, void*, const void*, B1**))(*(void***)dc)[62])(dc, back, NULL, &bmp);
    printf("bitmap-from-dxgi hr=%08lx ok=%d\n", (unsigned long)hr, bmp != 0);
    if (!bmp) return 1;
    /* render: clear white, fill red 8x8 at (4,4) */
    ((void(*)(Dc*))(*(void***)dc)[48])(dc);
    ((void(*)(Dc*, void*))(*(void***)dc)[78])(dc, bmp);
    ColorF white = {1, 1, 1, 1}, red = {1, 0, 0, 1};
    ((void(*)(Dc*, const ColorF*))(*(void***)dc)[47])(dc, &white);
    void *brush = NULL;
    ((HRESULT(*)(Dc*, const ColorF*, const void*, void**))(*(void***)dc)[8])(dc, &red, NULL, &brush);
    float rc[4] = {4, 4, 12, 12};
    ((void(*)(Dc*, const void*, void*))(*(void***)dc)[17])(dc, rc, brush);
    ((HRESULT(*)(Dc*, unsigned long long*, unsigned long long*))(*(void***)dc)[49])(dc, NULL, NULL);
    /* swap chain slot 8 = Present(0, 0) */
    hr = ((HRESULT(*)(O*, UINT, UINT))(*(void***)sc)[8])(sc, 0, 0);
    printf("present hr=%08lx\n", (unsigned long)hr);

    /* read the window DC: window is 200x160 at (60,60); client starts below
       the title bar; sample client pixel (2,2) = white and (6,6) = red? The
       swap chain is 32x32 scaled onto the client area, so (x*32/cw). */
    HDC wdc = GetDC(hw);
    RECT cr; GetClientRect(hw, &cr);
    int cw = cr.right - cr.left, ch = cr.bottom - cr.top;
    HDC mem = CreateCompatibleDC(wdc);
    HBITMAP bm = CreateCompatibleBitmap(wdc, cw, ch);
    SelectObject(mem, bm);
    BitBlt(mem, 0, 0, cw, ch, wdc, 0, 0, SRCCOPY);
    /* Read pixels the same way as tests/d2d/d2d.c: GetDIBits with a memory
       DC that has the bitmap selected. */
    int sx = 16 * cw / 32, sy = 16 * ch / 32; /* center: white (outside rect) */
    int rx = 8 * cw / 32, ry = 8 * ch / 32;   /* rect center: red */
    DWORD p_out = px_at(mem, bm, sx, sy, cw, ch);
    DWORD p_rect = px_at(mem, bm, rx, ry, cw, ch);
    /* D3D Clear() takes RGBA floats (r,g,b,a); red = {1,0,0,1} is stored as
       bytes r=255,g=0,b=0 in the D3D texture and presented to the window as
       R=255,G=0,B=0.  Read the RGB hex the same way: (r<<16)|(g<<8)|b. */
    DWORD p_in = p_rect;
    printf("client=%dx%d pixel in=%06lx out=%06lx\n", cw, ch, p_in, p_out);
    int ok = (p_in == 0xff0000 && p_out == 0xffffff);
    printf("d2d-present-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
