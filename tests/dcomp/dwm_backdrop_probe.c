/* P4.8 DWM backdrop: DWMWA_SYSTEMBACKDROP_TYPE = 2 (Mica) tints the window's
   white client background to 0xF3F3F3; DwmEnableBlurBehindWindow tints to
   0xE0E0E0; a normal window stays white.  Verified from the framebuffer PPM. */
#include <windows.h>
#include <dwmapi.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = DefWindowProcW; wc.hInstance = GetModuleHandleW(NULL); wc.lpszClassName = L"DwmBdT";
    RegisterClassExW(&wc);
    HWND normal = CreateWindowExW(0, L"DwmBdT", L"normal", WS_POPUP | WS_VISIBLE, 0, 0, 100, 100, NULL, NULL, wc.hInstance, NULL);
    HWND mica = CreateWindowExW(0, L"DwmBdT", L"mica", WS_POPUP | WS_VISIBLE, 120, 0, 100, 100, NULL, NULL, wc.hInstance, NULL);
    HWND blur = CreateWindowExW(0, L"DwmBdT", L"blur", WS_POPUP | WS_VISIBLE, 240, 0, 100, 100, NULL, NULL, wc.hInstance, NULL);
    HBRUSH wb = CreateSolidBrush(RGB(255,255,255));
    RECT rc = {0,0,100,100};
    HDC dn = GetDC(normal); FillRect(dn, &rc, wb); ReleaseDC(normal, dn);
    HDC dm = GetDC(mica); FillRect(dm, &rc, wb); ReleaseDC(mica, dm);
    HDC db = GetDC(blur); FillRect(db, &rc, wb); ReleaseDC(blur, db);
    int micaType = 2;
    HRESULT h1 = DwmSetWindowAttribute(mica, 38 /* DWMWA_SYSTEMBACKDROP_TYPE */, &micaType, sizeof micaType);
    DWM_BLURBEHIND bb; memset(&bb, 0, sizeof bb);
    bb.dwFlags = DWM_BB_ENABLE; bb.fEnable = TRUE;
    HRESULT h2 = DwmEnableBlurBehindWindow(blur, &bb);
    int blurAttr = 0; DwmGetWindowAttribute(blur, 38, &blurAttr, sizeof blurAttr);
    int micaAttr = 0; DwmGetWindowAttribute(mica, 38, &micaAttr, sizeof micaAttr);
    printf("set-mica hr=%08lx set-blur hr=%08lx mica_type=%d blur_type=%d\n", (unsigned long)h1, (unsigned long)h2, micaAttr, blurAttr);
    MSG msg;
    for (int i = 0; i < 6; i++) { PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE); Sleep(5); }
    printf("dwm-backdrop-done\n");
    return 0;
}
