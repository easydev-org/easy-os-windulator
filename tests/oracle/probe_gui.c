/* GUI oracle probe: window tree in parent-client coordinates + control
   states + GDI memory-DC pixel samples.  Compared with the Win11 golden
   (tests/oracle/golden/win11_gui.txt) using normalized values. */
#include <windows.h>
#include <commctrl.h>
#include <stdio.h>
#include <string.h>

static HWND w, ed, btn, cb, lv;
static int order = 0;
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM wp, LPARAM l) {
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, wp, l);
}
typedef BOOL (CALLBACK *PFN)(HWND, LPARAM);
static BOOL CALLBACK dump_cb(HWND h, LPARAM lp) {
    wchar_t cls[64] = L"", title[64] = L"";
    GetClassNameW(h, cls, 64); GetWindowTextW(h, title, 64);
    for (wchar_t *p = cls; *p; p++) if (*p >= 'A' && *p <= 'Z') *p = (wchar_t)(*p - 'A' + 'a');
    RECT r; GetWindowRect(h, &r);
    HWND par = GetParent(h);
    POINT org = {0, 0};
    if (par) ClientToScreen(par, &org);
    LONG_PTR style = GetWindowLongPtrW(h, GWL_STYLE);
    printf("child[%d] cls=%ls title=%ls id=%d rel=%d,%d visible=%d\n",
           order++, cls, title, GetDlgCtrlID(h), r.left - org.x, r.top - org.y, (style & WS_VISIBLE) ? 1 : 0);
    return TRUE;
}
static void dump_px(unsigned char *px, int stride, const char *name, int x, int y) {
    unsigned char *p = px + y * stride + x * 4;
    printf("gdi %s=%02x%02x%02x\n", name, p[2], p[1], p[0]);
}
int main(void) {
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"GuiOracle";
    RegisterClassExW(&wc);
    w = CreateWindowExW(0, L"GuiOracle", L"Oracle", WS_OVERLAPPEDWINDOW, 10, 10, 300, 200, NULL, NULL, hi, NULL);
    ed = CreateWindowExW(0, L"EDIT", L"hello", WS_CHILD | WS_VISIBLE, 10, 10, 100, 20, w, (HMENU)1, hi, NULL);
    btn = CreateWindowExW(0, L"BUTTON", L"OK", WS_CHILD | WS_VISIBLE | BS_DEFPUSHBUTTON, 10, 40, 60, 24, w, (HMENU)2, hi, NULL);
    cb = CreateWindowExW(0, L"COMBOBOX", L"", WS_CHILD | WS_VISIBLE | CBS_DROPDOWNLIST, 10, 70, 100, 80, w, (HMENU)3, hi, NULL);
    SendMessageW(cb, CB_ADDSTRING, 0, (LPARAM)L"one");
    SendMessageW(cb, CB_ADDSTRING, 0, (LPARAM)L"two");
    SendMessageW(cb, CB_ADDSTRING, 0, (LPARAM)L"three");
    SendMessageW(cb, CB_SETCURSEL, 1, 0);
    lv = CreateWindowExW(0, L"SysListView32", L"", WS_CHILD | WS_VISIBLE | LVS_REPORT, 130, 10, 150, 120, w, (HMENU)4, hi, NULL);
    printf("parent ok=%d edit=%d button=%d combo=%d list=%d\n", w != NULL, ed != NULL, btn != NULL, cb != NULL, lv != NULL);
    /* Dump the four explicit children only: the list view's internal header
       (SysHeader32) is a Windows implementation detail, not part of the
       contract being compared. */
    HWND kids[4] = {ed, btn, cb, lv};
    for (int i = 0; i < 4; i++) dump_cb(kids[i], 0);
    wchar_t buf[64]; memset(buf, 0, sizeof buf); GetWindowTextW(ed, buf, 64);
    printf("state edit=%ls combo_sel=%d combo_count=%d\n", buf, (int)SendMessageW(cb, CB_GETCURSEL, 0, 0), (int)SendMessageW(cb, CB_GETCOUNT, 0, 0));

    BITMAPINFO bi; memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bi.bmiHeader.biWidth = 64; bi.bmiHeader.biHeight = -32;
    bi.bmiHeader.biPlanes = 1; bi.bmiHeader.biBitCount = 32; bi.bmiHeader.biCompression = BI_RGB;
    void *bits = NULL;
    HDC mem = CreateCompatibleDC(NULL);
    HBITMAP dib = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    HGDIOBJ oldb = SelectObject(mem, dib);
    RECT all = {0, 0, 64, 32};
    HBRUSH white = CreateSolidBrush(RGB(255, 255, 255));
    FillRect(mem, &all, white);
    RECT r1 = {0, 0, 16, 16};
    HBRUSH red = CreateSolidBrush(RGB(255, 0, 0)); FillRect(mem, &r1, red);
    RECT r2 = {16, 0, 32, 16};
    HBRUSH blue = CreateSolidBrush(RGB(0, 0, 255)); FillRect(mem, &r2, blue);
    RECT r3 = {0, 16, 64, 32};
    HBRUSH grn = CreateSolidBrush(RGB(0, 128, 0)); FillRect(mem, &r3, grn);
    SetBkMode(mem, TRANSPARENT); SetTextColor(mem, RGB(0, 0, 0));
    HGDIOBJ oldf = SelectObject(mem, GetStockObject(DEFAULT_GUI_FONT));
    TextOutW(mem, 2, 18, L"Hi", 2);
    GdiFlush();
    unsigned char *px = (unsigned char*)bits;
    int stride = 64 * 4;
    dump_px(px, stride, "red", 4, 4);
    dump_px(px, stride, "blue", 20, 4);
    dump_px(px, stride, "green", 40, 24);
    int dark = 0, nonwhite = 0;
    for (int y = 18; y < 32; y++) for (int x = 2; x < 30; x++) {
        unsigned char *p = px + y * stride + x * 4;
        if (p[2] < 80 && p[1] < 80 && p[0] < 80) dark++;
        if (!(p[2] == 255 && p[1] == 255 && p[0] == 255)) nonwhite++;
    }
    printf("gdi text dark=%d nonwhite=%d\n", dark, nonwhite);
    /* Unicode text: wide chars + a non-ASCII Latin char (e-acute) in a DIB,
       checked for non-white pixels only (shape depends on the font). */
    RECT r4 = {32, 16, 64, 32};
    FillRect(mem, &r4, white);
    GdiFlush();
    TextOutW(mem, 33, 18, L"\u00e9\u4e2d", 2);
    GdiFlush();
    int uni = 0;
    for (int y = 16; y < 32; y++) for (int x = 32; x < 64; x++) {
        unsigned char *p = px + y * stride + x * 4;
        if (!(p[2] == 255 && p[1] == 255 && p[0] == 255)) uni++;
    }
    printf("gdi unicode nonwhite=%d\n", uni);
    SelectObject(mem, oldf); SelectObject(mem, oldb);
    DeleteObject(dib); DeleteObject(white); DeleteObject(red); DeleteObject(blue); DeleteObject(grn); DeleteDC(mem);
    return 0;
}
