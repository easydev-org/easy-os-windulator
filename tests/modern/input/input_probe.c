/* P3.6 input/IME/hotkey probe: TrackMouseEvent -> WM_MOUSELEAVE (mousemove
 * out), WM_SETCURSOR + SetCursor/GetCursor, RegisterHotKey/UnregisterHotKey +
 * WM_HOTKEY (Ctrl+Shift+H), SetForegroundWindow/GetForegroundWindow +
 * WM_ACTIVATE/WM_ACTIVATEAPP, scripted IME composition (ime: text ->
 * WM_IME_STARTCOMPOSITION/WM_IME_COMPOSITION/WM_IME_ENDCOMPOSITION +
 * ImmGetCompositionStringW), Alt+F4 -> WM_SYSCOMMAND SC_CLOSE,
 * GetKeyboardLayout/MapVirtualKeyW/VkKeyScanW. */
#include <windows.h>
#include <imm.h>
#include <stdio.h>
#include <string.h>

static int ev[32]; static int nev = 0;
static void rec(int code) { if (nev < 32) ev[nev++] = code; }
static int seen(int code) { for (int i = 0; i < nev; i++) if (ev[i] == code) return 1; return 0; }
static int ime_start = 0, ime_comp = 0, ime_end = 0;
static wchar_t ime_str[64];
static int setcursor_calls = 0;
static int glide_id = 0;
static wchar_t last_title[64];
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_MOUSELEAVE) { rec(1); return 0; }
    if (m == WM_MOUSEMOVE) { return 0; }
    if (m == WM_SETCURSOR) { setcursor_calls++; SetCursor((HCURSOR)0x1234); return 1; }
    if (m == WM_HOTKEY) { glide_id = (int)w; rec(2); return 0; }
    if (m == WM_ACTIVATE) { rec(3); return 0; }
    if (m == WM_ACTIVATEAPP) { rec(4); return 0; }
    if (m == WM_IME_STARTCOMPOSITION) { ime_start++; return 0; }
    if (m == WM_IME_COMPOSITION) {
        ime_comp++;
        HIMC himc = ImmGetContext(h);
        int n = ImmGetCompositionStringW(himc, GCS_COMPSTR, NULL, 0);
        if (n > 0) {
            if (n > (int)sizeof ime_str - 1) n = (int)sizeof ime_str - 1;
            ImmGetCompositionStringW(himc, GCS_COMPSTR, (char*)ime_str, (DWORD)n);
            ime_str[n / 2] = 0;
        }
        ImmReleaseContext(h, himc);
        return 0;
    }
    if (m == WM_IME_ENDCOMPOSITION) { ime_end++; return 0; }
    if (m == WM_SYSCOMMAND) { if ((w & 0xfff0) == SC_CLOSE) { rec(5); GetWindowTextW(h, last_title, 64); DestroyWindow(h); PostQuitMessage(0); } return 0; }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, w, l);
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"InputW";
    RegisterClassExW(&wc);
    HWND w = CreateWindowExW(0, L"InputW", L"Input", WS_OVERLAPPEDWINDOW, 100, 100, 320, 200, NULL, NULL, hi, NULL);
    ShowWindow(w, SW_SHOW);
    TRACKMOUSEEVENT tme; memset(&tme, 0, sizeof tme); tme.cbSize = sizeof tme; tme.dwFlags = TME_LEAVE; tme.hwndTrack = w; tme.dwHoverTime = HOVER_DEFAULT;
    BOOL tr = TrackMouseEvent(&tme);
    BOOL hk = RegisterHotKey(w, 77, MOD_CONTROL | MOD_SHIFT, 'H');
    BOOL fg = SetForegroundWindow(w);
    printf("setup track=%d hotkey=%d fg=%d fg_get=%d\n", tr, hk, fg, GetForegroundWindow() == w);
    HKL kl = GetKeyboardLayout(0);
    UINT sc = MapVirtualKeyW('A', 0);
    SHORT vk = VkKeyScanW('A');
    printf("kbd layout=%08lx scan=%u vk=%04x\n", (unsigned long)(uintptr_t)kl, sc, (unsigned short)vk);
    /* message loop driven by script: mousemove over window, mousemove out,
     * ctrl+shift down, H, keys up, ime composition, fg change, alt+f4 */
    MSG msg; int quit = 0;
    while (!quit && GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg); DispatchMessageW(&msg);
    }
    printf("events leave=%d hotkey=%d(%d) activate=%d app=%d close=%d setcursor=%d\n",
           seen(1), seen(2), glide_id, seen(3), seen(4), seen(5), setcursor_calls);
    printf("ime start=%d comp=%d end=%d str=%ls\n", ime_start, ime_comp, ime_end, ime_str);
    HCURSOR c = GetCursor();
    printf("cursor=%llx unreg=%d\n", (unsigned long long)(uintptr_t)c, UnregisterHotKey(w, 77));
    return 0;
}
