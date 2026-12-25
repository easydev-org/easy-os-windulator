/* Win32 user32/gdi32/comctl32/comdlg32/shell32/shlwapi/comdlg/ole32/version surface */
#include <windows.h>
#include <commctrl.h>
#include <commdlg.h>
#include <shellapi.h>
#include <shlwapi.h>
#include <shlobj.h>
#include <ole2.h>

LRESULT CALLBACK WndProc(HWND h, UINT m, WPARAM w, LPARAM l) { (void)h; (void)m; (void)w; (void)l; return DefWindowProcW(h, m, w, l); }

int main(void) {
    WNDCLASSEXW wc = { sizeof wc };
    wc.lpfnWndProc = WndProc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"W";
    RegisterClassExW(&wc);
    RegisterClassW(&(WNDCLASSW){0});
    HWND h = CreateWindowExW(0, L"W", L"T", WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, NULL, NULL, wc.hInstance, NULL);
    CreateWindowExA(0, "W", "T", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    ShowWindow(h, SW_SHOW);
    UpdateWindow(h);
    MSG msg;
    while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageW(&msg); }
    GetMessageW(&msg, NULL, 0, 0);
    PostMessageW(h, WM_CLOSE, 0, 0);
    PostQuitMessage(0);
    SendMessageW(h, WM_SIZE, 0, 0);
    SendMessageA(h, WM_SIZE, 0, 0);
    SetWindowTextW(h, L"x");
    GetWindowTextW(h, NULL, 0);
    SetWindowPos(h, NULL, 0, 0, 10, 10, SWP_NOZORDER);
    MoveWindow(h, 0, 0, 10, 10, TRUE);
    GetClientRect(h, &(RECT){0});
    GetWindowRect(h, &(RECT){0});
    DestroyWindow(h);
    DefWindowProcW(h, WM_NULL, 0, 0);
    DefWindowProcA(h, WM_NULL, 0, 0);
    MessageBoxW(h, L"x", L"y", MB_OK);
    MessageBoxA(h, "x", "y", MB_OK);
    GetDesktopWindow();
    GetForegroundWindow();
    SetTimer(h, 1, 100, NULL);
    KillTimer(h, 1);
    LoadIconW(NULL, IDI_APPLICATION);
    LoadCursorW(NULL, IDC_ARROW);
    RegisterWindowMessageW(L"x");
    DialogBoxParamW(wc.hInstance, NULL, h, NULL, 0);
    EndDialog(h, 0);
    SetFocus(h);
    GetFocus();
    SetCapture(h);
    ReleaseCapture();
    OpenClipboard(h);
    EmptyClipboard();
    CloseClipboard();
    GetSystemMetrics(SM_CXSCREEN);
    SystemParametersInfoW(SPI_GETWORKAREA, 0, NULL, 0);
    SetWindowsHookExW(WH_KEYBOARD_LL, NULL, NULL, 0);
    UnhookWindowsHookEx(NULL);
    CreateMenu();
    CreatePopupMenu();
    AppendMenuW(NULL, MF_STRING, 1, L"x");
    DestroyMenu(NULL);
    PostMessageA(h, 0, 0, 0);
    TranslateAcceleratorW(h, NULL, &msg);
    GetDlgItem(h, 1);
    SetDlgItemTextW(h, 1, L"x");
    GetDlgItemTextW(h, 1, NULL, 0);
    IsWindowVisible(h);
    EnableWindow(h, TRUE);
    InvalidateRect(h, NULL, TRUE);
    BeginPaint(h, &(PAINTSTRUCT){0});
    EndPaint(h, &(PAINTSTRUCT){0});

    HDC dc = GetDC(h);
    HDC mdc = CreateCompatibleDC(dc);
    SelectObject(mdc, CreateSolidBrush(RGB(1,2,3)));
    SelectObject(mdc, CreatePen(PS_SOLID, 1, RGB(1,2,3)));
    SelectObject(mdc, CreateFontW(12, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE, DEFAULT_CHARSET, 0, 0, 0, 0, L"x"));
    Rectangle(mdc, 0, 0, 10, 10);
    TextOutW(mdc, 0, 0, L"x", 1);
    DrawTextW(mdc, L"x", 1, &(RECT){0}, DT_LEFT);
    BitBlt(dc, 0, 0, 10, 10, mdc, 0, 0, SRCCOPY);
    CreateBitmap(1, 1, 1, 32, NULL);
    CreateDIBSection(dc, NULL, DIB_RGB_COLORS, NULL, NULL, 0);
    GetTextExtentPoint32W(dc, L"x", 1, &(SIZE){0});
    DeleteDC(mdc);
    ReleaseDC(h, dc);
    DeleteObject(NULL);

    InitCommonControlsEx(&(INITCOMMONCONTROLSEX){ sizeof(INITCOMMONCONTROLSEX), ICC_WIN95_CLASSES });
    OPENFILENAMEW ofn = { sizeof ofn };
    GetOpenFileNameW(&ofn);
    GetSaveFileNameW(&ofn);
    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    CoUninitialize();
    CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, NULL);
    SHGetKnownFolderPath(&FOLDERID_Desktop, 0, NULL, NULL);
    SHGetFolderPathW(NULL, CSIDL_PROFILE, NULL, 0, NULL);
    PathCombineW(NULL, L"a", L"b");
    PathFileExistsW(L"x");
    PathRemoveFileSpecW(NULL);
    CharLowerW(NULL);
    ShellExecuteExW(&(SHELLEXECUTEINFOW){ sizeof(SHELLEXECUTEINFOW) });
    HKEY k;
    RegOpenKeyExW(HKEY_CURRENT_USER, L"x", 0, KEY_READ, &k);
    RegQueryValueExW(k, L"x", NULL, NULL, NULL, NULL);
    RegSetValueExW(k, L"x", 0, REG_SZ, NULL, 0);
    RegCloseKey(k);
    DWORD v = 0;
    GetFileVersionInfoSizeW(L"x", &v);
    GetVersionExW(&(OSVERSIONINFOW){ sizeof(OSVERSIONINFOW) });
    return 0;
}
