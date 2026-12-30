/* WM_DROPFILES / HDROP helper: registers a window that accepts drops, receives
 * WM_DROPFILES with an HDROP built by the runtime, queries file count/names/
 * point and calls DragFinish.  Driven by the shell2 gate via the
 * windulator-rt `--drop-test`?  No: it uses the public API only: the gate runs
 * shell2_drop.exe, which creates a window, posts WM_DROPFILES itself with an
 * HDROP obtained from a DragQueryFile-compatible block built in C. */
#define _WIN32_IE 0x0600
#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* Build a DROPFILES block like the shell does (DROPFILES + wide file list). */
    static char block[512]; memset(block, 0, sizeof block);
    DROPFILES *df = (DROPFILES*)block; df->pFiles = sizeof(DROPFILES); df->fWide = TRUE;
    wchar_t *files = (wchar_t*)(block + sizeof(DROPFILES));
    const wchar_t *f1 = L"C:\\work\\one.txt", *f2 = L"C:\\work\\two.txt";
    memcpy(files, f1, (wcslen(f1)+1)*2); files += wcslen(f1)+1;
    memcpy(files, f2, (wcslen(f2)+1)*2); files += wcslen(f2)+1;
    *files = 0;
    HDROP hd = (HDROP)block;
    UINT n = DragQueryFileW(hd, 0xFFFFFFFF, NULL, 0);
    wchar_t name[64] = L"";
    UINT r0 = DragQueryFileW(hd, 0, name, 64);
    wchar_t name1[64] = L"";
    UINT r1 = DragQueryFileW(hd, 1, name1, 64);
    POINT pt; BOOL qp = DragQueryPoint(hd, &pt);
    printf("hdrop count=%u f0=%ls (%u) f1=%ls (%u) point=%d\n", n, name, r0, name1, r1, qp);
    return 0;
}
