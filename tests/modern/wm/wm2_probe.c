/* P4.0b window-manager probe: drag borders + caption move (scripted click /
 * mousemove / mouseup), WM_NCHITTEST default (caption/border/client), WM_SIZE
 * after a drag, and the modal input queue: a modal dialog intercepts keyboard
 * (key: events go to the dialog/its focused child) and clicks outside it are
 * discarded while the owner is disabled. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int size_msgs = 0;
static int owner_clicked = 0, owner_keyed = 0;
static int dlg_keyed = 0;
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_SIZE) { size_msgs++; return 0; }
    if (m == WM_LBUTTONDOWN) { owner_clicked++; return 0; }
    if (m == WM_KEYDOWN) { owner_keyed++; return 0; }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, w, l);
}
static LRESULT CALLBACK DP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_KEYDOWN) { dlg_keyed++; if (w == VK_RETURN) { EndDialog(h, 1); return 1; } return 0; }
    if (m == WM_INITDIALOG) { SetFocus(h); return 1; }
    if (m == WM_COMMAND) { EndDialog(h, 2); return 1; }
    return 0;
}
static LRESULT CALLBACK EP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_KEYDOWN) { dlg_keyed++; if (w == VK_ESCAPE) { EndDialog(h, 2); return 1; } return 0; }
    if (m == WM_INITDIALOG) { SetFocus(h); return 1; }
    return 0;
}
/* Classic DLGTEMPLATE (dialog + one edit control id 101) built at runtime so
 * the byte layout is exact: style/exStyle/cdit/xywh/menu/class/title then the
 * item (style/exStyle/xywh/id/class/title/extra). */
static unsigned char g_tpl[256];
static unsigned char *put16(unsigned char *p, unsigned v) { p[0] = v & 0xff; p[1] = (v >> 8) & 0xff; return p + 2; }
static unsigned char *put32(unsigned char *p, unsigned v) { p[0] = v & 0xff; p[1] = (v >> 8) & 0xff; p[2] = (v >> 16) & 0xff; p[3] = (v >> 24) & 0xff; return p + 4; }
static const void *make_template(void) {
    unsigned char *p = g_tpl;
    p = put32(p, 0x80C80080u);          /* style: DS_MODALFRAME|WS_POPUP|WS_CAPTION|WS_SYSMENU */
    p = put32(p, 0);                    /* exStyle */
    p = put16(p, 1);                    /* cdit */
    p = put16(p, 10); p = put16(p, 10); /* x, y */
    p = put16(p, 140); p = put16(p, 70);/* cx, cy */
    p = put16(p, 0);                    /* menu: none */
    p = put16(p, 0);                    /* class: default */
    p = put16(p, 0);                    /* title: empty */
    /* item: edit control */
    p = put32(p, 0x50800080u);          /* WS_CHILD|WS_VISIBLE|WS_BORDER|ES_AUTOHSCROLL */
    p = put32(p, 0);
    p = put16(p, 10); p = put16(p, 10); /* x, y */
    p = put16(p, 100); p = put16(p, 14);/* cx, cy */
    p = put16(p, 101);                  /* id */
    p = put16(p, 'E'); p = put16(p, 'D'); p = put16(p, 'I'); p = put16(p, 'T'); p = put16(p, 0);
    p = put16(p, 0);                    /* title: empty */
    p = put16(p, 0);                    /* extra count */
    return g_tpl;
}
static int pump_n(int k) { MSG msg; int n = 0; for (int i = 0; i < k; i++) { if (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageW(&msg); n++; } } return n; }
static int pump_all(void) { MSG msg; int n = 0; while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageW(&msg); n++; if (n > 200) break; } return n; }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    const char *phase = getenv("WM2_PHASE"); if (!phase) phase = "drag";
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"Wm2Main";
    RegisterClassExW(&wc);
    HWND w = CreateWindowExW(0, L"Wm2Main", L"drag", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, NULL, hi, NULL);
    ShowWindow(w, SW_SHOW);
    /* --- WM_NCHITTEST default --- */
    RECT rc; GetWindowRect(w, &rc);
    LRESULT htCap = SendMessageW(w, WM_NCHITTEST, 0, MAKELPARAM(rc.left + 100, rc.top + 8));
    LRESULT htRight = SendMessageW(w, WM_NCHITTEST, 0, MAKELPARAM(rc.right - 2, rc.top + 80));
    LRESULT htBottom = SendMessageW(w, WM_NCHITTEST, 0, MAKELPARAM(rc.left + 80, rc.bottom - 2));
    LRESULT htCorner = SendMessageW(w, WM_NCHITTEST, 0, MAKELPARAM(rc.right - 2, rc.bottom - 2));
    LRESULT htClient = SendMessageW(w, WM_NCHITTEST, 0, MAKELPARAM(rc.left + 150, rc.top + 100));
    printf("nchittest cap=%ld right=%ld bottom=%ld corner=%ld client=%ld\n",
           (long)htCap, (long)htRight, (long)htBottom, (long)htCorner, (long)htClient);
    MSG msg;
    if (strcmp(phase, "drag") == 0) {
        /* --- caption drag-move: click in the caption band, move +40/+30, release --- */
        int before = size_msgs;
        pump_n(5);
        GetWindowRect(w, &rc);
        printf("drag move=%ld,%ld size=%ldx%ld size_msgs=%d\n",
               (long)rc.left, (long)rc.top, (long)(rc.right - rc.left), (long)(rc.bottom - rc.top), size_msgs - before);
        int moved = size_msgs - before;
        /* --- bottom-right corner resize: click at corner, move +30/+20, release --- */
        before = size_msgs;
        pump_n(5);
        GetWindowRect(w, &rc);
        printf("drag corner=%ldx%ld size_msgs=%d\n", (long)(rc.right - rc.left), (long)(rc.bottom - rc.top), size_msgs - before);
        /* --- right-edge resize: click on right border, move +20 --- */
        pump_n(5);
        GetWindowRect(w, &rc);
        printf("drag right=%ldx%ld\n", (long)(rc.right - rc.left), (long)(rc.bottom - rc.top));
        pump_all();
        return 0;
    }
    /* --- modal input queue: owner disabled; modal dialog intercepts keys;
           clicks outside the dialog are discarded.  The script is only
           consumed inside the dialog's modal loop (nothing is pumped before). --- */
    owner_clicked = owner_keyed = dlg_keyed = 0;
    INT_PTR r = DialogBoxIndirectParamW(hi, (const DLGTEMPLATE*)make_template(), w, DP, 0);
    printf("modal ret=%ld owner_clicked=%d owner_keyed=%d dlg_keyed=%d owner_enabled=%d\n",
           (long)r, owner_clicked, owner_keyed, dlg_keyed, IsWindowEnabled(w) != 0);
    /* --- after the dialog: input reaches the owner again --- */
    for (int i = 0; i < 20; i++) pump_all();
    printf("after owner_clicked=%d owner_keyed=%d\n", owner_clicked, owner_keyed);
    return 0;
}
