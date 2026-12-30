/* P3.6 depth probe: PostThreadMessageW -> GetMessage (hwnd 0, msg 0x0400,
 * wParam/lParam preserved; posting to a bogus tid fails with 1444);
 * WM_UNICHAR via scripted `unichar:0x00e9` (é) delivered to the focused
 * window; Alt+<mnemonic> on a menu item "&File"/"E&xit" -> WM_COMMAND(id);
 * ReadConsoleInputW/PeekConsoleInputW/GetNumberOfConsoleInputEvents over
 * scripted `conkey:0x41:0x61` records (key down/up pairs, vk/char fields). */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int unichar_val = -1, cmd_id = -1, menu_seen = 0;
static int thread_msg = 0; static WPARAM tm_w = 0; static LPARAM tm_l = 0;
static LRESULT CALLBACK WP(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_UNICHAR) { unichar_val = (int)w; return 1; }
    if (m == WM_COMMAND) { menu_seen++; cmd_id = (int)LOWORD(w); return 0; }
    if (m == WM_SYSKEYDOWN || m == WM_SYSKEYUP || m == WM_SYSCHAR) return 0;
    if (m == WM_CLOSE) { DestroyWindow(h); PostQuitMessage(0); return 0; }
    if (m == 0x0400) { thread_msg++; tm_w = w; tm_l = l; return 0; }
    return DefWindowProcW(h, m, w, l);
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HINSTANCE hi = GetModuleHandleW(NULL);
    WNDCLASSEXW wc; memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc; wc.lpfnWndProc = WP; wc.hInstance = hi; wc.lpszClassName = L"In2";
    RegisterClassExW(&wc);
    HWND w = CreateWindowExW(0, L"In2", L"In2", WS_OVERLAPPEDWINDOW, 50, 50, 320, 200, NULL, NULL, hi, NULL);
    ShowWindow(w, SW_SHOW);
    SetForegroundWindow(w);
    HMENU m = CreateMenu();
    AppendMenuW(m, MF_STRING, 101, L"&File");
    AppendMenuW(m, MF_STRING, 102, L"E&xit");
    SetMenu(w, m);
    /* PostThreadMessageW to self */
    DWORD tid = GetCurrentThreadId();
    BOOL ptm = PostThreadMessageW(tid, 0x0400, 0x1234, 0x5678);
    BOOL bad = PostThreadMessageW(tid + 99999, 0x0400, 0, 0);
    DWORD bad_err = GetLastError();
    printf("postthread ok=%d bad=%d err=%lu\n", ptm, bad, (unsigned long)bad_err);
    MSG msg; int loop = 0;
    for (;;) {
        BOOL r = GetMessageW(&msg, NULL, 0, 0);
        if (r <= 0) break;
        if (msg.message == 0x0400) { thread_msg++; tm_w = msg.wParam; tm_l = msg.lParam; }
        TranslateMessage(&msg); DispatchMessageW(&msg);
        if (++loop > 200) break;
    }
    printf("threadmsg seen=%d w=%llx l=%llx\n", thread_msg, (unsigned long long)tm_w, (unsigned long long)tm_l);
    printf("unichar=%04x menu_cmds=%d cmd=%d\n", unichar_val, menu_seen, cmd_id);
    /* Console input records */
    DWORD n = 0, rd = 0;
    GetNumberOfConsoleInputEvents(GetStdHandle(STD_INPUT_HANDLE), &n);
    INPUT_RECORD recs[4]; memset(recs, 0, sizeof recs);
    PeekConsoleInputW(GetStdHandle(STD_INPUT_HANDLE), recs, 4, &rd);
    DWORD pk = rd;
    ReadConsoleInputW(GetStdHandle(STD_INPUT_HANDLE), recs, 4, &rd);
    DWORD n2 = 0; GetNumberOfConsoleInputEvents(GetStdHandle(STD_INPUT_HANDLE), &n2);
    KEY_EVENT_RECORD k0 = recs[0].Event.KeyEvent, k1 = recs[1].Event.KeyEvent;
    printf("coninput pending=%lu peek=%lu read=%lu left=%lu ev=%u vk=%u ch=%c down=%d/%d\n",
           (unsigned long)n, (unsigned long)pk, (unsigned long)rd, (unsigned long)n2,
           (unsigned)recs[0].EventType, (unsigned)k0.wVirtualKeyCode, (char)k0.uChar.UnicodeChar,
           (int)k0.bKeyDown, (int)k1.bKeyDown);
    return 0;
}
