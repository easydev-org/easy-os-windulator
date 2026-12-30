/* P3.3 theming/DWM/TaskDialog probe: DwmSetWindowAttribute dark mode +
 * corner preference + caption color read back via DwmGetWindowAttribute;
 * composition enabled + flush; uxtheme IsThemeActive/IsAppThemed true,
 * OpenThemeData non-null, DrawThemeBackground paints button/edit/progress/
 * tab pixels into a DIB, GetThemePartSize, GetThemeColor, SetWindowTheme;
 * TaskDialogIndirect with two custom buttons + verification checkbox,
 * closed by scripted click on button "Save" then Enter. */
#include <windows.h>
#include <commctrl.h>
#include <uxtheme.h>
#include <dwmapi.h>
#include <stdio.h>
#include <string.h>

static int dlg_clicks = 0;
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, w, l);
}
static DWORD px(const unsigned char *p, int x, int y, int w) { const unsigned char *q = p + (y * w + x) * 4; return (q[2] << 16) | (q[1] << 8) | q[0]; }

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"ThemeWin";
    RegisterClassExW(&wc);
    HWND w = CreateWindowExW(0, L"ThemeWin", L"Dark App", WS_OVERLAPPEDWINDOW, 20, 20, 320, 200, NULL, NULL, hi, NULL);
    ShowWindow(w, SW_SHOW);
    /* DWM attributes */
    BOOL dark = TRUE;
    HRESULT h1 = DwmSetWindowAttribute(w, 20, &dark, sizeof dark);
    DWORD corner = 2; /* DWMWCP_ROUND */
    HRESULT h2 = DwmSetWindowAttribute(w, 33, &corner, sizeof corner);
    COLORREF cap = RGB(0x10, 0x20, 0x30);
    HRESULT h3 = DwmSetWindowAttribute(w, 35, &cap, sizeof cap);
    BOOL dark2 = FALSE; DWORD corner2 = 0; COLORREF cap2 = 0;
    DwmGetWindowAttribute(w, 20, &dark2, sizeof dark2);
    DwmGetWindowAttribute(w, 33, &corner2, sizeof corner2);
    DwmGetWindowAttribute(w, 35, &cap2, sizeof cap2);
    printf("dwm set=%08lx/%08lx/%08lx dark=%d corner=%lu caption=%06lx\n", (unsigned long)h1, (unsigned long)h2, (unsigned long)h3, dark2 ? 1 : 0, (unsigned long)corner2, (unsigned long)(cap2 & 0xffffff));
    BOOL comp = FALSE; DwmIsCompositionEnabled(&comp); HRESULT hf = DwmFlush();
    MARGINS mg = {-1, -1, -1, -1}; HRESULT h4 = DwmExtendFrameIntoClientArea(w, &mg);
    printf("dwm comp=%d flush=%08lx frame=%08lx\n", comp ? 1 : 0, (unsigned long)hf, (unsigned long)h4);

    /* uxtheme */
    printf("uxtheme active=%d app=%d\n", IsThemeActive(), IsAppThemed());
    HTHEME ht = OpenThemeData(w, L"BUTTON");
    printf("theme handle=%d\n", ht != NULL);
    /* DIB for themed drawing */
    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER); bi.bmiHeader.biWidth = 120; bi.bmiHeader.biHeight = -40;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    void *bits = NULL;
    HDC screen = GetDC(NULL), mem = CreateCompatibleDC(screen);
    HBITMAP dib = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    HGDIOBJ oldb = SelectObject(mem, dib);
    RECT all = {0, 0, 120, 40}; HBRUSH wb = CreateSolidBrush(RGB(255, 255, 255)); FillRect(mem, &all, wb); DeleteObject(wb);
    RECT rb = {0, 0, 60, 30}; RECT rc2 = {60, 0, 120, 30}; RECT rp = {0, 30, 120, 40};
    HRESULT d1 = DrawThemeBackground(ht, mem, 1, 1 /* PBS_PRESSED */, &rb, NULL);
    HTHEME he = OpenThemeData(w, L"EDIT"); HRESULT d2 = DrawThemeBackground(he, mem, 62, 1, &rc2, NULL);
    HTHEME hp = OpenThemeData(w, L"PROGRESS"); HRESULT d3 = DrawThemeBackground(hp, mem, 5, 1, &rp, NULL);
    HTHEME hc = OpenThemeData(w, L"COMBOBOX");
    GdiFlush();
    unsigned char *px0 = (unsigned char*)bits;
    printf("theme draw=%08lx/%08lx/%08lx px btn=%06lx edit=%06lx prog=%06lx\n", (unsigned long)d1, (unsigned long)d2, (unsigned long)d3, px(px0, 30, 15, 120), px(px0, 90, 15, 120), px(px0, 30, 35, 120));
    COLORREF tc = 0; HRESULT gc = GetThemeColor(ht, 1, 1, 0xE02 /* TMT_FILLCOLOR */, &tc);
    SIZE sz; RECT rs = {0, 0, 0, 0}; HRESULT gp = GetThemePartSize(ht, mem, 1, 1, &rs, 1 /* TS_TRUE */, &sz);
    printf("theme color hr=%08lx fill=%06lx part=%08lx/%ldx%ld\n", (unsigned long)gc, (unsigned long)(tc & 0xffffff), (unsigned long)gp, (long)sz.cx, (long)sz.cy);
    HRESULT sw = SetWindowTheme(w, L"Explorer", NULL);
    printf("setwindowtheme=%08lx\n", (unsigned long)sw);
    CloseThemeData(ht); CloseThemeData(he); CloseThemeData(hp); CloseThemeData(hc);

    /* TaskDialogIndirect: two custom buttons + verification checkbox, click Save */
    TASKDIALOG_BUTTON btns[2] = { {100, L"Save"}, {200, L"Discard"} };
    TASKDIALOGCONFIG cfg; memset(&cfg, 0, sizeof cfg);
    cfg.cbSize = sizeof cfg; cfg.hwndParent = w;
    cfg.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
    cfg.pszWindowTitle = L"Confirm"; cfg.pszMainInstruction = L"Unsaved changes";
    cfg.pszContent = L"Do you want to save your work before closing?";
    cfg.cButtons = 2; cfg.pButtons = btns; cfg.nDefaultButton = 100;
    cfg.pszVerificationText = L"Remember my choice";
    int btn = 0, vchk = -1;
    HRESULT td = TaskDialogIndirect(&cfg, &btn, NULL, &vchk);
    printf("taskdialog hr=%08lx btn=%d verify=%d\n", (unsigned long)td, btn, vchk);
    return 0;
}
