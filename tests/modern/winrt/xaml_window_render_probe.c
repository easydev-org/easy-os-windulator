/* P5.19 XAML end-to-end: XamlReader.Load a StackPanel (Button "OK") +
   Measure/Arrange + XamlRender::RenderWindow(root, window) which renders to a
   D2D bitmap and composes to the window HWND via the Composition island
   (island_present: SetContent, target SetRoot, Commit).  Read the window DC:
   button fill 0xE0E0E0 visible inside the window. */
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
static DWORD px_at(HDC dc, HBITMAP bm, int x, int y, int w, int h) {
    (void)dc; BITMAPINFO bi; memset(&bi, 0, sizeof bi);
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
    HMODULE cb = LoadLibraryA("combase.dll");
    g_act = (PFN_RoActivateInstance)GetProcAddress(cb, "RoActivateInstance");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"XamlWinRender";
    RegisterClassExW(&wc);
    HWND hw = CreateWindowExW(0, L"XamlWinRender", L"xaml", WS_OVERLAPPEDWINDOW, 60, 60, 220, 160, NULL, NULL, wc.hInstance, NULL);
    ShowWindow(hw, SW_SHOW);
    void *win = NULL; HRESULT hr = g_act(S(L"Microsoft.UI.Xaml.Window"), &win);
    if (!win) { printf("window failed\n"); return 1; }
    ((int(WINAPI*)(void*, unsigned long long))(*(void***)win)[29])(win, (unsigned long long)(ULONG_PTR)hw);
    void *reader = NULL, *render = NULL;
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlRender"), IID_ANY, &render);
    if (!reader || !render) { printf("markup classes missing\n"); return 1; }
    const wchar_t *xaml = L"<StackPanel><Button Content=\"OK\"/></StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    if (!root) { printf("load failed\n"); return 1; }
    /* RenderWindow = slot 7 */
    hr = ((HRESULT(WINAPI*)(void*, void*, void*))(*(void***)render)[7])(render, root, win);
    printf("render-window hr=%08lx\n", (unsigned long)hr);
    HDC wdc = GetDC(hw); RECT cr; GetClientRect(hw, &cr); int cw = cr.right - cr.left, ch = cr.bottom - cr.top;
    HDC mem = CreateCompatibleDC(wdc); HBITMAP bm = CreateCompatibleBitmap(wdc, cw, ch);
    SelectObject(mem, bm); BitBlt(mem, 0, 0, cw, ch, wdc, 0, 0, SRCCOPY);
    /* the xaml bitmap is 30x24 (button) scaled onto the 220x160 client: sample
       the button interior at 8*220/30=58, 8*160/24=53 and the corner white */
    /* the xaml bitmap is 30x24 (button) scaled onto the 220x160 client:
       the button interior is light gray 0xe0e0e0, the rest white. */
    DWORD p_btn = px_at(mem, bm, 10, 10, cw, ch);
    DWORD p_bg = px_at(mem, bm, cw - 4, ch - 4, cw, ch);
    printf("client=%dx%d btn=%06lx bg=%06lx\n", cw, ch, p_btn, p_bg);
    int ok = (hr == 0 && p_btn == 0xe0e0e0 && p_bg == 0xffffff);
    printf("xaml-window-render-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
