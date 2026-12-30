/* P4.0 window-manager probe: GWL index round-trips (STYLE/EXSTYLE/WNDPROC/
 * ID/USERDATA), z-order via SetWindowPos (TOP/BOTTOM/TOPMOST/NOTOPMOST/after)
 * and ShowWindow (first show raises), GetTopWindow/GetWindow(GW_HWNDNEXT/
 * GW_HWNDPREV/GW_CHILD/GW_OWNER)/GetAncestor/IsChild, FindWindowW, EnableWindow,
 * SetActiveWindow WM_ACTIVATE + GetForegroundWindow, and WS_CLIPCHILDREN
 * compositing (frame pixels checked from the PPM written by the gate). */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int act_msgs = 0;
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_ACTIVATE) { act_msgs++; return 0; }
    if (m == WM_PAINT) {
        PAINTSTRUCT ps; HDC dc = BeginPaint(h, &ps);
        RECT rc; GetClientRect(h, &rc);
        HBRUSH b = CreateSolidBrush(RGB(255, 0, 0));
        FillRect(dc, &rc, b);
        DeleteObject(b);
        EndPaint(h, &ps);
        return 0;
    }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, w, l);
}
static LRESULT CALLBACK CP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_PAINT) {
        PAINTSTRUCT ps; HDC dc = BeginPaint(h, &ps);
        RECT rc; GetClientRect(h, &rc);
        HBRUSH b = CreateSolidBrush(RGB(0, 0, 255));
        FillRect(dc, &rc, b);
        DeleteObject(b);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"WmMain";
    RegisterClassExW(&wc);
    WNDCLASSEXW cc; memset(&cc, 0, sizeof cc);
    cc.cbSize = sizeof cc; cc.lpfnWndProc = CP; cc.hInstance = hi; cc.lpszClassName = L"WmChild";
    RegisterClassExW(&cc);
    /* --- GWL index round-trips --- */
    HWND w = CreateWindowExW(WS_EX_TOOLWINDOW, L"WmMain", L"WmProbe", WS_OVERLAPPEDWINDOW, 20, 20, 300, 200, NULL, NULL, hi, NULL);
    LONG_PTR st = GetWindowLongPtrW(w, GWL_STYLE);
    LONG_PTR ex = GetWindowLongPtrW(w, GWL_EXSTYLE);
    LONG_PTR oldproc = SetWindowLongPtrW(w, GWLP_WNDPROC, (LONG_PTR)WP);
    SetWindowLongPtrW(w, GWL_ID, 0x77);
    LONG_PTR idnew = GetWindowLongPtrW(w, GWL_ID);
    SetWindowLongPtrW(w, GWLP_USERDATA, 0xabcd);
    LONG_PTR ud = GetWindowLongPtrW(w, GWLP_USERDATA);
    LONG_PTR oldstyle = SetWindowLongPtrW(w, GWL_STYLE, st | WS_CLIPCHILDREN);
    LONG_PTR newstyle = GetWindowLongPtrW(w, GWL_STYLE);
    printf("gwl style_ok=%d exstyle_tool=%d proc_ok=%d id=%ld ud=%lx style_set=%d clip=%d\n",
           (st & WS_OVERLAPPEDWINDOW) == WS_OVERLAPPEDWINDOW, (ex & WS_EX_TOOLWINDOW) != 0, oldproc == (LONG_PTR)WP,
           (long)idnew, (unsigned long)ud, oldstyle == st, (newstyle & WS_CLIPCHILDREN) != 0);
    /* --- children + navigation --- */
    HWND c1 = CreateWindowExW(0, L"WmChild", L"c1", WS_CHILD | WS_VISIBLE, 10, 10, 60, 40, w, NULL, hi, NULL);
    HWND c2 = CreateWindowExW(0, L"WmChild", L"c2", WS_CHILD | WS_VISIBLE, 10, 10, 60, 40, w, NULL, hi, NULL);
    HWND c3 = CreateWindowExW(0, L"WmChild", L"c3", WS_CHILD | WS_VISIBLE, 90, 10, 60, 40, w, NULL, hi, NULL);
    printf("child top=%d next=%d prev=%d anc_root=%d ischild=%d/%d\n",
           GetTopWindow(w) == c1, GetWindow(c1, GW_HWNDNEXT) == c2, GetWindow(c2, GW_HWNDPREV) == c1,
           GetAncestor(c3, GA_ROOT) == w, IsChild(w, c3) != 0, IsChild(w, w) != 0);
    /* --- z-order (our model: z-order list runs bottom -> top; GW_HWNDNEXT walks
           toward the top, GW_HWNDPREV toward the bottom) --- */
    HWND a = CreateWindowExW(0, L"WmMain", L"A", WS_OVERLAPPEDWINDOW, 40, 40, 200, 150, NULL, NULL, hi, NULL);
    HWND b = CreateWindowExW(0, L"WmMain", L"B", WS_OVERLAPPEDWINDOW, 60, 60, 200, 150, NULL, NULL, hi, NULL);
    HWND c = CreateWindowExW(0, L"WmMain", L"C", WS_OVERLAPPEDWINDOW, 80, 80, 200, 150, NULL, NULL, hi, NULL);
    SetWindowPos(a, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    SetWindowPos(c, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    SetWindowPos(b, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    /* expected bottom->top: w, c, b, a(topmost) */
    int a_topmost = (GetWindowLongPtrW(a, GWL_EXSTYLE) & WS_EX_TOPMOST) != 0;
    int b_above_c = GetWindow(b, GW_HWNDPREV) == c;
    int c_above_w = GetWindow(c, GW_HWNDPREV) == w;
    int top_first = GetTopWindow(NULL) == w;
    SetWindowPos(b, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    int b_bottom = GetWindow(b, GW_HWNDNEXT) == w;
    printf("zorder top_first=%d a_topmost=%d b_above_c=%d c_above_w=%d b_bottom=%d\n",
           top_first, a_topmost, b_above_c, c_above_w, b_bottom);
    SetWindowPos(a, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    printf("zorder notopmost=%d\n", (GetWindowLongPtrW(a, GWL_EXSTYLE) & WS_EX_TOPMOST) == 0);
    SetWindowPos(a, b, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    printf("zorder after=%d\n", GetWindow(a, GW_HWNDPREV) == b);
    /* --- FindWindowW --- */
    printf("find=%d/%d/%d\n", FindWindowW(L"WmMain", L"WmProbe") == w, FindWindowW(NULL, L"WmProbe") == w, FindWindowW(L"WmMain", L"Nope") == NULL);
    /* --- EnableWindow --- */
    BOOL was = EnableWindow(a, FALSE);
    int en1 = IsWindowEnabled(a);
    EnableWindow(a, TRUE);
    printf("enable was=%d disabled=%d enabled=%d\n", was != 0, en1 == 0, IsWindowEnabled(a) != 0);
    /* --- activation --- */
    SetActiveWindow(w);
    int before = act_msgs;
    MSG msg; int n = 0;
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE) && n < 50) { TranslateMessage(&msg); DispatchMessageW(&msg); n++; }
    printf("activate msgs=%d active_ok=%d fg=%d\n", act_msgs - before >= 1, GetActiveWindow() == w, GetForegroundWindow() != NULL);
    /* --- WS_CLIPCHILDREN compositing: w paints red over its whole client area;
           c2 (blue) sits over c1; the composited frame must show blue inside
           the child rect and red elsewhere in w's client area. --- */
    SetWindowPos(w, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    ShowWindow(w, SW_SHOW);
    InvalidateRect(w, NULL, TRUE);
    InvalidateRect(c1, NULL, TRUE); InvalidateRect(c2, NULL, TRUE); InvalidateRect(c3, NULL, TRUE);
    for (int i = 0; i < 20; i++) { PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE); TranslateMessage(&msg); DispatchMessageW(&msg); }
    UpdateWindow(w);
    printf("painted=1\n");
    return 0;
}
