/* P4 layered windows probe: WS_EX_LAYERED + SetLayeredWindowAttributes(LWA_ALPHA)
   and UpdateLayeredWindow with a premultiplied 32bpp BGRA DIB.  The composed
   framebuffer PPM is inspected by run.sh: a 50% red layered window over a white
   background yields (255,127,127)-ish; a 50%-alpha blue UpdateLayeredWindow
   pixel over the red gives (127,0,127)-ish. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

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
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"LayeredT";
    RegisterClassExW(&wc);
    /* Backdrop: a normal white window at (0,0) 200x160. */
    HWND bg = CreateWindowExW(0, L"LayeredT", L"bg", WS_POPUP | WS_VISIBLE, 0, 0, 200, 160, NULL, NULL, wc.hInstance, NULL);
    HDC bgdc = GetDC(bg);
    HBRUSH wb = CreateSolidBrush(RGB(255,255,255));
    RECT rc = {0,0,200,160}; FillRect(bgdc, &rc, wb);
    ReleaseDC(bg, bgdc);

    /* Layered window 1: WS_EX_LAYERED, 40x40 at (10,10), LWA_ALPHA=128, red. */
    HWND lw = CreateWindowExW(WS_EX_LAYERED, L"LayeredT", L"lay", WS_POPUP | WS_VISIBLE, 10, 10, 40, 40, NULL, NULL, wc.hInstance, NULL);
    HDC ldc = GetDC(lw);
    HBRUSH rb = CreateSolidBrush(RGB(255,0,0));
    RECT lr = {0,0,40,40}; FillRect(ldc, &lr, rb);
    ReleaseDC(lw, ldc);
    BOOL s1 = SetLayeredWindowAttributes(lw, 0, 128, LWA_ALPHA);
    COLORREF ck = 0; BYTE alpha = 0; DWORD flags = 0;
    BOOL g1 = GetLayeredWindowAttributes(lw, &ck, &alpha, &flags);
    printf("set-lwa=%d get-lwa=%d alpha=%u flags=%lu\n", s1 != 0, g1 != 0, (unsigned)alpha, (unsigned long)flags);

    /* Layered window 2: UpdateLayeredWindow with a 20x20 premultiplied DIB at
       (60,10): blue with alpha 128 (premultiplied -> b=128,g=0,r=0,a=128). */
    HWND uw = CreateWindowExW(WS_EX_LAYERED, L"LayeredT", L"ulw", WS_POPUP | WS_VISIBLE, 60, 10, 20, 20, NULL, NULL, wc.hInstance, NULL);
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER); bi.bmiHeader.biWidth = 20; bi.bmiHeader.biHeight = -20;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    void *bits = NULL;
    HDC mem = CreateCompatibleDC(NULL);
    HBITMAP dib = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    SelectObject(mem, dib);
    unsigned char *p = (unsigned char*)bits;
    for (int i = 0; i < 20 * 20; i++) { p[i*4+0] = 128; p[i*4+1] = 0; p[i*4+2] = 0; p[i*4+3] = 128; }
    POINT dst = {60, 10}, src = {0, 0}; SIZE sz = {20, 20};
    BLENDFUNCTION bf = { AC_SRC_OVER, 0, 255, AC_SRC_ALPHA };
    BOOL u1 = UpdateLayeredWindow(uw, NULL, &dst, &sz, mem, &src, 0, &bf, ULW_ALPHA);
    printf("update-layered=%d\n", u1 != 0);

    /* Pump the message loop briefly so composite() runs (timer -> quit). */
    MSG msg;
    for (int i = 0; i < 6; i++) { PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE); Sleep(5); }
    printf("layered-done\n");
    return 0;
}
