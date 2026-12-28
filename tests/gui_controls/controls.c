#include <windows.h>
#include <commctrl.h>
#include <stdio.h>
#include <string.h>
int main(){
    HINSTANCE hi = GetModuleHandleW(NULL);
    HWND w = CreateWindowExW(0, L"STATIC", L"main", WS_OVERLAPPEDWINDOW|WS_VISIBLE, 10,10,600,400, NULL,NULL,hi,NULL);
    HWND lv = CreateWindowExW(0, WC_LISTVIEWW, L"lv", WS_CHILD|WS_VISIBLE|LVS_REPORT, 0,0,300,200, w, (HMENU)101, hi, NULL);
    HWND tv = CreateWindowExW(0, WC_TREEVIEWW, L"tv", WS_CHILD|WS_VISIBLE, 310,0,200,200, w, (HMENU)102, hi, NULL);
    HWND tb = CreateWindowExW(0, TOOLBARCLASSNAMEW, L"tb", WS_CHILD|WS_VISIBLE, 0,210,400,30, w, (HMENU)103, hi, NULL);
    HWND sb = CreateWindowExW(0, STATUSCLASSNAMEW, L"sb", WS_CHILD|WS_VISIBLE, 0,370,600,24, w, (HMENU)104, hi, NULL);
    HWND pb = CreateWindowExW(0, PROGRESS_CLASSW, L"pb", WS_CHILD|WS_VISIBLE, 420,210,150,20, w, (HMENU)105, hi, NULL);
    HWND tc = CreateWindowExW(0, WC_TABCONTROLW, L"tc", WS_CHILD|WS_VISIBLE, 420,240,150,100, w, (HMENU)106, hi, NULL);
    HWND btn = CreateWindowExW(0, L"BUTTON", L"OK", WS_CHILD|WS_VISIBLE|BS_AUTOCHECKBOX, 420,350,80,24, w, (HMENU)107, hi, NULL);
    printf("wins=%d\n", w&&lv&&tv&&tb&&sb&&pb&&tc&&btn);
    LVITEMW it; memset(&it,0,sizeof it); it.mask=LVIF_TEXT|LVIF_IMAGE; it.pszText=(LPWSTR)L"first"; it.iImage=0;
    int i1 = (int)SendMessageW(lv, LVM_INSERTITEMW, 0, (LPARAM)&it);
    printf("lv_insert=%d count=%d\n", i1, (int)SendMessageW(lv, LVM_GETITEMCOUNT, 0, 0));
    wchar_t t[64]={0}; it.pszText=t; it.cchTextMax=64;
    SendMessageW(lv, LVM_GETITEMTEXTW, 0, (LPARAM)&it);
    printf("lv_text=%ls\n", t);
    SendMessageW(lv, LVM_SETITEMSTATE, 0, (LPARAM)&(LVITEMW){.state=LVIS_SELECTED,.stateMask=LVIS_SELECTED});
    printf("lv_sel=%d first=%d\n", (int)SendMessageW(lv, LVM_GETSELECTEDCOUNT,0,0), (int)SendMessageW(lv, LVM_GETNEXTITEM,-1,LVNI_SELECTED));
    TVITEMW tvit; memset(&tvit,0,sizeof tvit); tvit.mask=TVIF_TEXT; tvit.pszText=(LPWSTR)L"root";
    HTREEITEM root = (HTREEITEM)SendMessageW(tv, TVM_INSERTITEMW, 0, (LPARAM)&tvit);
    tvit.hItem = root; tvit.pszText=t; tvit.cchTextMax=64;
    SendMessageW(tv, TVM_GETITEMW, 0, (LPARAM)&tvit);
    printf("tv_root=%d text=%ls count=%d\n", root!=NULL, t, (int)SendMessageW(tv, TVM_GETCOUNT,0,0));
    TBBUTTON b[2]; memset(b,0,sizeof b); b[1].idCommand=200; b[1].fsState=TBSTATE_ENABLED;
    int nb = (int)SendMessageW(tb, TB_ADDBUTTONSW, 1, (LPARAM)&b[1]);
    SendMessageW(tb, TB_SETSTATE, 200, TBSTATE_CHECKED|TBSTATE_ENABLED);
    printf("tb_add=%d state=%d\n", nb, (int)SendMessageW(tb, TB_GETSTATE, 200, 0));
    SendMessageW(sb, SB_SETTEXTW, 0, (LPARAM)L"status text");
    wchar_t sbt[64]={0};
    // read back via status bar window text
    SendMessageW(sb, WM_GETTEXT, 64, (LPARAM)sbt);
    printf("sb_text=%ls\n", sbt);
    SendMessageW(pb, PBM_SETRANGE, 0, MAKELPARAM(0,100));
    SendMessageW(pb, PBM_SETPOS, 42, 0);
    printf("pb_pos=%d\n", (int)SendMessageW(pb, PBM_GETPOS, 0, 0));
    TCITEMW ti; memset(&ti,0,sizeof ti); ti.mask=TCIF_TEXT; ti.pszText=(LPWSTR)L"Tab1";
    int nt = (int)SendMessageW(tc, TCM_INSERTITEMW, 0, (LPARAM)&ti);
    SendMessageW(tc, TCM_SETCURSEL, 0, 0);
    printf("tab_count=%d sel=%d\n", (int)SendMessageW(tc, TCM_GETITEMCOUNT,0,0), (int)SendMessageW(tc, TCM_GETCURSEL,0,0));
    // render so children composite into frame
    InvalidateRect(w, NULL, TRUE);
    UpdateWindow(w);
    // Keyboard/mouse message routing into focused controls.
    SetFocus(tc);
    PostMessageW(tc, WM_KEYDOWN, VK_RIGHT, 0);
    PostMessageW(tc, WM_KEYDOWN, VK_RIGHT, 0);
    MSG msg; int got = 0;
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageW(&msg); got++; }
    printf("input msgs=%d tab_sel_after=%d\n", got, (int)SendMessageW(tc, TCM_GETCURSEL, 0, 0));
    // mouse click at lv row 0 -> selection
    SendMessageW(lv, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(20, 30));
    SendMessageW(lv, WM_LBUTTONUP, 0, MAKELPARAM(20, 30));
    printf("mouse lv_sel=%d\n", (int)SendMessageW(lv, LVM_GETSELECTEDCOUNT, 0, 0));
    // checkbox button click toggles check state
    SendMessageW(btn, BM_CLICK, 0, 0);
    printf("btn_checked=%d\n", (int)SendMessageW(btn, BM_GETCHECK, 0, 0));
    return 0;
}
