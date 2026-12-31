/* P4.11 DWM thumbnail: DwmRegisterThumbnail(dest, src) +
   DwmUpdateThumbnailProperties(DWM_TNP_VISIBLE|DWM_TNP_RECTDESTINATION|
   DWM_TNP_OPACITY) draws the source window's pixels into the destination
   window's rect at 50% opacity; verified from the framebuffer PPM. */
#include <windows.h>
#include <dwmapi.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"DwmThT";
    RegisterClassExW(&wc);
    HWND src = CreateWindowExW(0, L"DwmThT", L"src", WS_POPUP | WS_VISIBLE, 0, 0, 100, 100, NULL, NULL, wc.hInstance, NULL);
    HWND dst = CreateWindowExW(0, L"DwmThT", L"dst", WS_POPUP | WS_VISIBLE, 0, 0, 200, 100, NULL, NULL, wc.hInstance, NULL);
    /* src: red 100x100 */
    HBRUSH rb = CreateSolidBrush(RGB(255,0,0));
    RECT sr = {0,0,100,100}; HDC sdc = GetDC(src); FillRect(sdc, &sr, rb); ReleaseDC(src, sdc);
    /* dst: white 200x100 */
    HBRUSH wb = CreateSolidBrush(RGB(255,255,255));
    RECT dr = {0,0,200,100}; HDC ddc = GetDC(dst); FillRect(ddc, &dr, wb); ReleaseDC(dst, ddc);
    HTHUMBNAIL th = NULL;
    HRESULT hr = DwmRegisterThumbnail(dst, src, &th);
    printf("register hr=%08lx ok=%d\n", (unsigned long)hr, th != NULL);
    if (!th) return 1;
    DWM_THUMBNAIL_PROPERTIES tp; memset(&tp, 0, sizeof tp);
    tp.dwFlags = DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY;
    tp.fVisible = TRUE;
    tp.rcDestination.left = 100; tp.rcDestination.top = 0; tp.rcDestination.right = 200; tp.rcDestination.bottom = 100;
    tp.opacity = 128;
    HRESULT hu = DwmUpdateThumbnailProperties(th, &tp);
    printf("update hr=%08lx\n", (unsigned long)hu);
    MSG msg;
    for (int i = 0; i < 6; i++) { PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE); Sleep(5); }
    printf("dwm-thumb-done\n");
    return 0;
}
