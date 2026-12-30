/* P1 interaction-depth probe: scrollbars (Set/GetScrollInfo/Pos/Range +
   WM_VSCROLL on mouse wheel), combobox (CB_ADDSTRING/GETCOUNT/GETCURSEL/
   SETCURSEL/GETLBTEXT/SHOWDROPDOWN + click selection), treeview keyboard
   selection, capture (SetCapture/ReleaseCapture + WM_CAPTURECHANGED + mouse
   routing), focus notifications (WM_SETFOCUS/WM_KILLFOCUS), clipboard owner
   (OpenClipboard/GetClipboardOwner/EmptyClipboard/WM_DESTROYCLIPBOARD) and
   imm32 (ImmGetContext/ImmSetCompositionWindow/ImmGetCompositionStringW). */
#include <windows.h>
#include <commctrl.h>
#include <stdio.h>
#include <string.h>

static HWND w, cb, tv, ed;
static int events[16]; static int nev = 0;
static void ev(int code) { if (nev < 16) events[nev++] = code; }
static int has_ev(int code) { for (int i = 0; i < nev; i++) if (events[i] == code) return 1; return 0; }

typedef struct { void *qi,*ar,*rel,*is_dis,*get_xf,*get_ppd,*draw_glyph,*draw_ul,*draw_st,*draw_in; } Xvt;
static int cap_changed = 0;
static int destroy_clip = 0;
static int focus_got = 0, focus_lost = 0;
static int vscroll_msg = 0, vscroll_pos = -1;

static LRESULT CALLBACK WndProc(HWND h, UINT m, WPARAM wp, LPARAM l) {
    if (m == WM_CAPTURECHANGED) { cap_changed++; return 0; }
    if (m == WM_DESTROYCLIPBOARD) { destroy_clip++; return 0; }
    if (m == WM_SETFOCUS) { focus_got++; return 0; }
    if (m == WM_KILLFOCUS) { focus_lost++; return 0; }
    if (m == WM_VSCROLL) { vscroll_msg++; vscroll_pos = HIWORD(wp); return 0; }
    if (m == WM_MOUSEWHEEL) { ev(0x200 + GET_WHEEL_DELTA_WPARAM(wp) / 120); return 0; }
    if (m == WM_COMMAND) {
        if (HIWORD(wp) == 1 /* CBN_SELCHANGE */) ev(1);
        return 0;
    }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, wp, l);
}

int main(void) {
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WndProc; wc.hInstance = hi; wc.lpszClassName = L"Interact2";
    RegisterClassExW(&wc);
    w = CreateWindowExW(0, L"Interact2", L"p1 probe", WS_OVERLAPPEDWINDOW, 40, 40, 600, 420, NULL, NULL, hi, NULL);
    cb = CreateWindowExW(0, L"COMBOBOX", L"", WS_CHILD | WS_VISIBLE | CBS_DROPDOWNLIST, 20, 20, 160, 120, w, (HMENU)2, hi, NULL);
    tv = CreateWindowExW(0, L"SysTreeView32", L"", WS_CHILD | WS_VISIBLE, 20, 160, 220, 160, w, (HMENU)3, hi, NULL);
    ed = CreateWindowExW(0, L"EDIT", L"", WS_CHILD | WS_VISIBLE, 260, 20, 200, 24, w, (HMENU)4, hi, NULL);
    ShowWindow(w, SW_SHOW);

    /* --- scrollbars --- */
    SCROLLINFO si; memset(&si, 0, sizeof si);
    si.cbSize = sizeof si; si.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
    si.nMin = 0; si.nMax = 99; si.nPage = 10; si.nPos = 25;
    SetScrollInfo(w, SB_VERT, &si, TRUE);
    SCROLLINFO gi; memset(&gi, 0, sizeof gi); gi.cbSize = sizeof gi; gi.fMask = SIF_ALL;
    GetScrollInfo(w, SB_VERT, &gi);
    printf("scroll range=%d..%d page=%u pos=%d getpos=%d\n", gi.nMin, gi.nMax, gi.nPage, gi.nPos, GetScrollPos(w, SB_VERT));
    SetScrollInfo(w, SB_VERT, &si, TRUE);
    int np = SetScrollPos(w, SB_VERT, 80, TRUE);
    printf("scroll setpos=%d now=%d\n", np, GetScrollPos(w, SB_VERT));
    int rmin = -1, rmax = -1; GetScrollRange(w, SB_VERT, &rmin, &rmax);
    printf("scroll range2=%d..%d\n", rmin, rmax);
    ShowScrollBar(w, SB_VERT, FALSE); ShowScrollBar(w, SB_VERT, TRUE);

    /* --- combobox --- */

    SendMessageW(cb, CB_ADDSTRING, 0, (LPARAM)L"alpha");
    SendMessageW(cb, CB_ADDSTRING, 0, (LPARAM)L"beta");
    SendMessageW(cb, CB_ADDSTRING, 0, (LPARAM)L"gamma");
    int cnt = (int)SendMessageW(cb, CB_GETCOUNT, 0, 0);
    int sel = (int)SendMessageW(cb, CB_SETCURSEL, 1, 0);
    int cur = (int)SendMessageW(cb, CB_GETCURSEL, 0, 0);
    wchar_t lb[64]; memset(lb, 0, sizeof lb);
    int lbn = (int)SendMessageW(cb, CB_GETLBTEXT, 1, (LPARAM)lb);
    int lb_len = (int)SendMessageW(cb, CB_GETLBTEXTLEN, 2, 0);
    int fnd = (int)SendMessageW(cb, CB_FINDSTRING, (WPARAM)-1, (LPARAM)L"gam");
    SendMessageW(cb, CB_SHOWDROPDOWN, TRUE, 0);
    printf("combo count=%d set=%d cur=%d text=%ls len=%d find=%d\n", cnt, sel, cur, lb, lb_len, fnd);

    /* --- treeview --- */
    wchar_t t1[] = L"root", t2[] = L"child";
    TVINSERTSTRUCTW tis; memset(&tis, 0, sizeof tis);
    tis.hParent = TVI_ROOT; tis.item.pszText = t1; tis.item.mask = TVIF_TEXT;
    HTREEITEM h1 = (HTREEITEM)SendMessageW(tv, TVM_INSERTITEMW, 0, (LPARAM)&tis);
    tis.hParent = h1; tis.item.pszText = t2;
    HTREEITEM h2 = (HTREEITEM)SendMessageW(tv, TVM_INSERTITEMW, 0, (LPARAM)&tis);
    SendMessageW(tv, TVM_SELECTITEM, TVGN_CARET, (LPARAM)h1);
    printf("tree h1=%d h2=%d count=%d\n", h1 != NULL, h2 != NULL, (int)SendMessageW(tv, TVM_GETCOUNT, 0, 0));

    /* --- capture + focus + clipboard owner + imm32 --- */
    SetFocus(w);
    printf("focus_w=%d\n", GetFocus() == w);
    SetFocus(ed);
    printf("focus_get=%d active=%d\n", GetFocus() == ed, GetActiveWindow() == w);
    SetActiveWindow(w);
    printf("active2=%d\n", GetActiveWindow() == w);
    SetCapture(w);
    printf("capture=%d\n", GetCapture() == w);
    ReleaseCapture();
    printf("capture_released=%d\n", GetCapture() == NULL);
    OpenClipboard(w);
    HWND owner = GetClipboardOwner();
    EmptyClipboard();
    SetClipboardData(CF_UNICODETEXT, GlobalAlloc(GMEM_MOVEABLE, 64));
    CloseClipboard();
    printf("clip owner=%d\n", owner == w);
    HIMC himc = ImmGetContext(ed);
    COMPOSITIONFORM cf; memset(&cf, 0, sizeof cf); cf.dwStyle = CFS_POINT; cf.ptCurrentPos.x = 5; cf.ptCurrentPos.y = 7;
    int imm_ok = (int)ImmSetCompositionWindow(himc, &cf);
    ImmReleaseContext(ed, himc);
    char comp[16]; int compn = (int)ImmGetCompositionStringW(himc, GCS_COMPSTR, comp, sizeof comp);
    printf("imm ctx=%d set=%d comp=%d\n", himc != NULL, imm_ok, compn);

    /* --- message loop: wheel + capture click + tree key + combo click --- */
    MSG msg; int done = 0;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
        if (msg.message == WM_MOUSEWHEEL && !done) {
            done = 1;
            /* re-focus the tree, press Down, click the combobox and its list */
            SetFocus(tv);
            PostMessageW(tv, WM_KEYDOWN, VK_DOWN, 0);
            /* capture: click routed to captured edit even outside it */
            SetCapture(w);
            printf("capture_before_click=%d\n", GetCapture() == w);
        }
        if (done == 1 && msg.message == WM_KEYDOWN && msg.hwnd == tv && msg.wParam == VK_DOWN) {
            done = 2;
            printf("tree_sel_changed=%d\n", 1);
        }
    }
    printf("wheel=%d capchanged=%d destroyclip=%d focus_got=%d focus_lost=%d vscroll=%d/%d\n",
           has_ev(0x200 + 1) || has_ev(0x200 - 1), cap_changed, destroy_clip, focus_got, focus_lost, vscroll_msg, vscroll_pos);
    return 0;
}
