/* P1 oracle probe 3: Win32 semantics learned while bringing up Notepad4.
   Deterministic key=value lines that must match between windulator and
   Windows 11: GetSysColor table, system metrics (stable subset), GDI text
   metrics, private-profile INI APIs, per-window extra bytes (cbWndExtra),
   ShowWindow/SetWindowPos WM_SIZE contract, path helpers, MulDiv, locale. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>
#include <shlwapi.h>

static int g_wm_size_count = 0;
static int g_wm_size_w = -1, g_wm_size_l = -1, g_wm_size_wparam = -1;

static LRESULT CALLBACK WndProc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_SIZE) {
        g_wm_size_count++;
        g_wm_size_w = (int)LOWORD(l);
        g_wm_size_l = (int)HIWORD(l);
        g_wm_size_wparam = (int)w;
    }
    return DefWindowProcW(h, m, w, l);
}

static void t_syscolor(void) {
    /* COLOR_* values are theme dependent on Windows 11 (dark/light/accent), so
       only the stable invariants are recorded: COLOR_WINDOW (5) must be white
       and COLOR_WINDOWTEXT (8) black in the default light theme, and every
       classic index 0..19 must return an RGB value with the high byte zero. */
    int win = GetSysColor(5), txt = GetSysColor(8), all32 = 1;
    for (int i = 0; i < 20; i++) if (GetSysColor(i) & 0xFF000000) all32 = 0;
    printf("syscolor.window=%06lX text=%06lX all32=%d\n",
           (unsigned long)(win & 0xffffff), (unsigned long)(txt & 0xffffff), all32);
}

static void t_metrics(void) {
    printf("metrics.screen=%d,%d\n", GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    printf("metrics.icon=%d,%d\n", GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON));
    printf("metrics.smicon=%d,%d\n", GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
    printf("metrics.swap=%d\n", GetSystemMetrics(SM_SWAPBUTTON));
    printf("metrics.wheel=%d\n", GetSystemMetrics(SM_MOUSEWHEELPRESENT));
}

static void t_gdi(void) {
    HDC dc = GetDC(NULL);
    printf("gdi.dc=%d\n", dc != NULL);
    if (!dc) return;
    int saved = SaveDC(dc);
    /* TA_* default is 0 (TA_LEFT|TA_TOP|TA_NOUPDATECP); SetTextAlign returns
       the previous value. */
    UINT prev = SetTextAlign(dc, TA_BASELINE | TA_LEFT);
    UINT back = SetTextAlign(dc, 0);
    printf("gdi.textalign.prev=%u back=%u\n", (unsigned)prev, (unsigned)back);
    RestoreDC(dc, saved);
    ReleaseDC(NULL, dc);
}

static void t_private_profile(void) {
    char dir[MAX_PATH] = {0};
    GetTempPathA(sizeof dir, dir);
    char ini[MAX_PATH];
    snprintf(ini, sizeof ini, "%s\\wind_oracle3.ini", dir);
    DeleteFileA(ini);
    WritePrivateProfileStringA("Sec", "Alpha", "one", ini);
    WritePrivateProfileStringA("Sec", "Beta", "two", ini);
    WritePrivateProfileStringA("Other", "Gamma", "three", ini);
    char buf[256] = {0};
    DWORD n = GetPrivateProfileStringA("Sec", "Alpha", "def", buf, sizeof buf, ini);
    printf("profile.string=%s n=%lu\n", buf, (unsigned long)n);
    n = GetPrivateProfileStringA("Sec", "Missing", "def", buf, sizeof buf, ini);
    printf("profile.default=%s n=%lu\n", buf, (unsigned long)n);
    char sec[256] = {0};
    DWORD sn = GetPrivateProfileSectionA("Sec", sec, sizeof sec, ini);
    printf("profile.section.len=%lu has_alpha=%d has_beta=%d\n", (unsigned long)sn,
           strstr(sec, "Alpha=one") != NULL, strstr(sec, "Beta=two") != NULL);
    int iv = GetPrivateProfileIntA("Sec", "Alpha", 0, ini);
    printf("profile.int_nonnum=%d\n", iv);
    WritePrivateProfileStringA("Sec", "Num", "42", ini);
    printf("profile.int=%d\n", GetPrivateProfileIntA("Sec", "Num", -1, ini));
    printf("profile.int_default=%d\n", GetPrivateProfileIntA("Sec", "NoNum", 7, ini));
    DeleteFileA(ini);
    /* private-profile wide variant */
    wchar_t wini[MAX_PATH];
    MultiByteToWideChar(CP_ACP, 0, ini, -1, wini, MAX_PATH);
    /* write the INI with the wide variant */
    WritePrivateProfileStringW(L"W", L"K", L"v w", wini);
    wchar_t wbuf[64] = {0};
    GetPrivateProfileStringW(L"W", L"K", L"def", wbuf, 64, wini);
    printf("profile.wide=%ls\n", wbuf);
    DeleteFileW(wini);
}

static void t_cbwndextra(void) {
    WNDCLASSEXW wc;
    memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc;
    wc.lpfnWndProc = WndProc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"WindOracleExtra";
    wc.cbWndExtra = 16;
    ATOM a = RegisterClassExW(&wc);
    printf("extra.reg=%d\n", a != 0);
    HWND h = CreateWindowExW(0, L"WindOracleExtra", L"x", WS_OVERLAPPEDWINDOW,
                             0, 0, 200, 120, NULL, NULL, wc.hInstance, NULL);
    printf("extra.hwnd=%d\n", h != NULL);
    if (!h) return;
    LONG_PTR o0 = SetWindowLongPtrW(h, 0, 0x1234);
    LONG_PTR g0 = GetWindowLongPtrW(h, 0);
    LONG_PTR o8 = SetWindowLongPtrW(h, 8, 0x5678);
    LONG_PTR g8 = GetWindowLongPtrW(h, 8);
    printf("extra.off0=%lld,%lld off8=%lld,%lld\n", (long long)o0, (long long)g0, (long long)o8, (long long)g8);
    /* GWLP_USERDATA at -21 and GWLP_ID at -8 still work */
    SetWindowLongPtrW(h, GWLP_USERDATA, 0xabcd);
    LONG_PTR gu = GetWindowLongPtrW(h, GWLP_USERDATA);
    printf("extra.userdata=%llx\n", (unsigned long long)gu);
    g_wm_size_count = 0;
    ShowWindow(h, SW_SHOW);
    printf("extra.show_size count=%d wparam=%d client_pos=%d\n", g_wm_size_count, g_wm_size_wparam, (g_wm_size_w > 0 && g_wm_size_l > 0) ? 1 : 0);
    RECT rc;
    GetWindowRect(h, &rc);
    printf("extra.rect=%ld,%ld,%ld,%ld\n", (long)(rc.right - rc.left), (long)(rc.bottom - rc.top), (long)rc.left, (long)rc.top);
    DestroyWindow(h);
    UnregisterClassW(L"WindOracleExtra", wc.hInstance);
}

static void t_paths(void) {
    wchar_t buf[256];
    printf("path.unc1=%d unc2=%d unc3=%d\n",
           PathIsUNCW(L"\\\\server\\share"), PathIsUNCW(L"C:\\dir"), PathIsUNCW(L"\\\\?\\C:\\x"));
    printf("path.root1=%d root2=%d root3=%d root4=%d\n",
           PathIsRootW(L"C:\\"), PathIsRootW(L"C:\\dir"), PathIsRootW(L"\\"), PathIsRootW(L""));
    printf("path.drive=%d %d %d\n",
           PathGetDriveNumberW(L"C:\\dir"), PathGetDriveNumberW(L"z:\\x"), PathGetDriveNumberW(L"dir"));
    wchar_t self[512] = {0}, selflong[512] = {0};
    DWORD sl = GetModuleFileNameW(NULL, self, 512);
    DWORD ln = sl ? GetLongPathNameW(self, selflong, 512) : 0;
    printf("path.long.self=%d len=%lu\n", ln > 0 && _wcsicmp(self, selflong) == 0 ? 1 : 0, (unsigned long)ln);
    /* GetLongPathNameW on a non-existent path returns the input length. */
    wchar_t missing[64] = L"C:\\NoSuchDir_xyz";
    wchar_t outp[64] = {0};
    DWORD lm = GetLongPathNameW(missing, outp, 64);
    printf("path.long.missing=%lu same=%d\n", (unsigned long)lm, lm > 0 && _wcsicmp(outp, missing) == 0 ? 1 : 0);
}

static void t_misc(void) {
    printf("muldiv=%d %d %d\n", MulDiv(10, 20, 3), MulDiv(-10, 20, 3), MulDiv(10, 20, 0));
    wchar_t loc[64] = {0};
    int ln = GetSystemDefaultLocaleName(loc, 64);
    printf("locale.default.len=%d nonempty=%d\n", ln, ln > 0 ? 1 : 0);
    wchar_t sz[64] = {0};
    StrFormatByteSizeW(1500, sz, 64);
    printf("strformat.1500=%ls\n", sz);
    wchar_t sz2[64] = {0};
    StrFormatByteSizeW(1500000, sz2, 64);
    printf("strformat.1500000=%ls\n", sz2);
    wchar_t sz3[64] = {0};
    StrFormatByteSizeW(900, sz3, 64);
    printf("strformat.900=%ls\n", sz3);
}

int main(void) {
    t_syscolor();
    t_metrics();
    t_gdi();
    t_private_profile();
    t_cbwndextra();
    t_paths();
    t_misc();
    return 0;
}
