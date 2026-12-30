/* P0 interaction-layer probe: menus (TrackPopupMenu -> WM_COMMAND), keyboard
   (TranslateMessage WM_CHAR, GetKeyState, accelerators), edit control typing +
   clipboard (WM_COPY/WM_PASTE + CF_TEXT/CF_UNICODETEXT/EnumClipboardFormats),
   MessageBoxW (real window, Enter = IDOK), GetOpenFileNameW (real browser:
   click a file, OK). Main runs the modal steps back to back; the final
   message loop drives the edit control with scripted keys + accelerator. */
#include <windows.h>
#include <commdlg.h>
#include <stdio.h>
#include <string.h>

static int menu_cmd = 0;
static int accel_cmd = 0;
static wchar_t edit_text[128];
static HWND w, ed;
static int dumped = 0;
static int got_change = 0;

static LRESULT CALLBACK WndProc(HWND h, UINT m, WPARAM wp, LPARAM l) {
    if (m == WM_COMMAND) {
        if (HIWORD(wp) == 0 && (LOWORD(wp) == 101 || LOWORD(wp) == 102 || LOWORD(wp) == 103)) {
            menu_cmd = (int)LOWORD(wp);
            return 0;
        }
        if (LOWORD(wp) == 1 && HIWORD(wp) == 0x0100) { got_change++; return 0; }
        if (LOWORD(wp) == 901) { accel_cmd = 901; return 0; }
    }
    if (m == WM_CLOSE) { DestroyWindow(h); return 0; }
    return DefWindowProcW(h, m, wp, l);
}

int main(void) {
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WndProc; wc.hInstance = hi; wc.lpszClassName = L"InteractT";
    RegisterClassExW(&wc);
    w = CreateWindowExW(0, L"InteractT", L"interaction probe", WS_OVERLAPPEDWINDOW, 40, 40, 600, 420, NULL, NULL, hi, NULL);
    ed = CreateWindowExW(0, L"EDIT", L"", WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL, 20, 320, 300, 24, w, (HMENU)1, hi, NULL);
    ShowWindow(w, SW_SHOW);

    /* 1. popup menu: click the 2nd row (Beta, id 102) */
    HMENU p = CreatePopupMenu();
    AppendMenuW(p, MF_STRING, 101, L"Alpha");
    AppendMenuW(p, MF_STRING, 102, L"Beta");
    AppendMenuW(p, MF_SEPARATOR, 0, NULL);
    AppendMenuW(p, MF_STRING, 103, L"Gamma");
    int r = (int)TrackPopupMenu(p, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, 20, 20, 0, w, NULL);
    printf("menu_ret=%d\n", r);
    /* Non-RETURNCMD form: click row 1 (Alpha, 101) -> the popup posts
       WM_COMMAND to the owner; it is delivered by the main message loop below
       (pumping here would consume the scripted input meant for the later
       dialogs). */
    TrackPopupMenu(p, TPM_LEFTALIGN | TPM_TOPALIGN, 20, 20, 0, w, NULL);
    DestroyMenu(p);

    /* 2. MessageBoxW: Enter = IDOK */
    r = MessageBoxW(w, L"Delete this?\nSecond line", L"Confirm", MB_OKCANCEL);
    printf("msgbox_ret=%d\n", r);

    /* 3. GetOpenFileNameW: click the 2nd file row (beta.txt) then OK */
    wchar_t file[260] = L"";
    OPENFILENAMEW o; memset(&o, 0, sizeof o);
    o.lStructSize = sizeof o; o.hwndOwner = w;
    o.lpstrFile = file; o.nMaxFile = 260;
    o.lpstrInitialDir = L"C:\\Users\\user\\Documents";
    o.Flags = OFN_FILEMUSTEXIST;
    BOOL ofr = GetOpenFileNameW(&o);
    printf("ofn_ret=%d file_ok=%d file=[%ls]\n", ofr, wcscmp(file, L"C:\\Users\\user\\Documents\\beta.txt") == 0 ? 1 : 0, file);

    /* 4. edit typing + clipboard + accelerator: the remaining script is
       consumed inside the message loop; after the known sentinel keyup:16
       (shift) we dump the edit text, run the clipboard round trip, paste,
       and close. */
    SetFocus(ed);
    ACCEL acc[1]; memset(acc, 0, sizeof acc);
    acc[0].fVirt = FCONTROL; acc[0].key = 'A'; acc[0].cmd = 901;
    HACCEL hacc = CreateAcceleratorTableW(acc, 1);
    MSG msg;
    int dumped = 0;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        if (hacc && TranslateAcceleratorW(w, hacc, &msg)) continue;
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
        if (!dumped && msg.message == WM_KEYUP && msg.wParam == 16) {
            dumped = 1;
            GetWindowTextW(ed, edit_text, 128);
            printf("edit=[%ls] changes=%d\n", edit_text, got_change);
            wchar_t wbuf[64] = L"clip-data";
            HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, sizeof wbuf);
            memcpy(GlobalLock(g), wbuf, sizeof wbuf); GlobalUnlock(g);
            char abuf[64] = "clip-data";
            HGLOBAL ga = GlobalAlloc(GMEM_MOVEABLE, sizeof abuf);
            memcpy(GlobalLock(ga), abuf, sizeof abuf); GlobalUnlock(ga);
            EmptyClipboard();
            /* Windows stores only the formats the app places on the clipboard;
               set both CF_UNICODETEXT and CF_TEXT explicitly (as real apps do). */
            SetClipboardData(CF_UNICODETEXT, g);
            SetClipboardData(CF_TEXT, ga);
            UINT fmt = 0; int n = 0;
            while ((fmt = EnumClipboardFormats(fmt)) != 0) n++;
            char* ansi = (char*)GlobalLock(GetClipboardData(CF_TEXT));
            printf("clip fmts=%d ansi=%s avail=%d\n", n, ansi ? ansi : "(null)",
                   IsClipboardFormatAvailable(CF_UNICODETEXT) + IsClipboardFormatAvailable(CF_TEXT));
            PostMessageW(ed, WM_PASTE, 0, 0);
        } else if (dumped == 1 && msg.message == WM_COMMAND) {
            /* wait for the paste EN_CHANGE */
        }
        if (dumped == 1 && msg.message == WM_KEYUP && msg.wParam == 0x7b /* F12: sentinel */) {
            GetWindowTextW(ed, edit_text, 128);
            printf("final=[%ls] menu_cmd=%d accel=%d keystate_a=%d\n", edit_text, menu_cmd, accel_cmd, (GetKeyState('A') & 0x8000) ? 1 : 0);
            DestroyWindow(w);
            break;
        }
    }
    return 0;
}
