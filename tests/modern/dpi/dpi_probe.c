/* P3.5 DPI + multi-monitor probe: process DPI from WINDULATOR_DPI, monitor
 * layout from WINDULATOR_MONITORS (primary 1024x768@96, second 1024x0..@144),
 * SetProcessDpiAwarenessContext / GetDpiForWindow / GetDpiForMonitor /
 * EnumDisplayMonitors / GetMonitorInfoW / MonitorFromWindow /
 * GetSystemMetrics(SM_CMONITORS) / SPI_GETWORKAREA /
 * AdjustWindowRectExForDpi / WM_DPICHANGED after SetWindowPos onto monitor 2. */
#include <windows.h>
#include <shellscalingapi.h>
#include <stdio.h>
#include <string.h>

static int mon_count = 0;
static RECT mon_rects[4];
static BOOL CALLBACK mon_cb(HMONITOR h, HDC dc, LPRECT rc, LPARAM lp) {
    (void)h; (void)dc; (void)lp;
    if (mon_count < 4) mon_rects[mon_count++] = *rc;
    return TRUE;
}
static int dpi_changed = 0; static int new_dpi_x = 0;
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_DPICHANGED) { dpi_changed++; new_dpi_x = LOWORD(w); (void)l; PostQuitMessage(0); return 0; }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, w, l);
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"DpiWin";
    RegisterClassExW(&wc);
    printf("dpi sys=%u\n", GetDpiForSystem());
    void *oldctx = SetProcessDpiAwarenessContext((HANDLE)-4 /* PER_MONITOR_AWARE_V2 */);
    printf("dpi context old_unaware=%d awareness=%d dpi=%u\n", (long long)oldctx == -1, GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()), GetDpiFromDpiAwarenessContext(GetThreadDpiAwarenessContext()));
    EnumDisplayMonitors(NULL, NULL, mon_cb, 0);
    printf("monitors=%d m0=%ld,%ld,%ld,%ld m1=%ld,%ld,%ld,%ld\n", mon_count,
           (long)mon_rects[0].left, (long)mon_rects[0].top, (long)mon_rects[0].right, (long)mon_rects[0].bottom,
           (long)mon_rects[1].left, (long)mon_rects[1].top, (long)mon_rects[1].right, (long)mon_rects[1].bottom);
    MONITORINFO mi; memset(&mi, 0, sizeof mi); mi.cbSize = sizeof mi;
    GetMonitorInfoW(MonitorFromWindow(NULL, MONITOR_DEFAULTTOPRIMARY), &mi);
    MONITORINFO mi2; memset(&mi2, 0, sizeof mi2); mi2.cbSize = sizeof mi2;
    HMONITOR m2 = MonitorFromPoint((POINT){1500, 200}, MONITOR_DEFAULTTONEAREST);
    GetMonitorInfoW(m2, &mi2);
    printf("point1500 monitor=%ld,%ld,%ld,%ld primary=%d\n", (long)mi2.rcMonitor.left, (long)mi2.rcMonitor.top, (long)mi2.rcMonitor.right, (long)mi2.rcMonitor.bottom, (mi.dwFlags & MONITORINFOF_PRIMARY) != 0);
    UINT dx = 0, dy = 0;
    GetDpiForMonitor(MonitorFromWindow(NULL, MONITOR_DEFAULTTOPRIMARY), MDT_EFFECTIVE_DPI, &dx, &dy);
    UINT dx2 = 0, dy2 = 0;
    GetDpiForMonitor(m2, MDT_EFFECTIVE_DPI, &dx2, &dy2);
    printf("dpi m0=%ux%u m1=%ux%u\n", dx, dy, dx2, dy2);
    /* MonitorFromWindow(NULl) should be primary: use MonitorFromPoint for second */
    printf("screens=%d work=%ld,%ld,%ld,%ld\n", GetSystemMetrics(SM_CMONITORS), (long)mi.rcWork.left, (long)mi.rcWork.top, (long)mi.rcWork.right, (long)mi.rcWork.bottom);
    RECT ar = {0, 0, 100, 40};
    AdjustWindowRectExForDpi(&ar, WS_OVERLAPPEDWINDOW, FALSE, 0, 144);
    printf("adjust@144=%ld,%ld,%ld,%ld\n", (long)ar.left, (long)ar.top, (long)ar.right, (long)ar.bottom);
    HWND w = CreateWindowExW(0, L"DpiWin", L"DPI", WS_OVERLAPPEDWINDOW, 10, 10, 300, 200, NULL, NULL, hi, NULL);
    printf("window dpi=%u\n", GetDpiForWindow(w));
    /* Move to the second monitor (x=1100) -> WM_DPICHANGED when the message loop runs */
    int sp = SetWindowPos(w, NULL, 1100, 50, 300, 200, SWP_NOZORDER);
    printf("setwindowpos=%d\n", sp);
    printf("after move dpi=%u\n", GetDpiForWindow(w));
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) { TranslateMessage(&msg); DispatchMessageW(&msg); }
    printf("dpichanged=%d newdpi=%d after=%u\n", dpi_changed, new_dpi_x, GetDpiForWindow(w));
    return 0;
}
