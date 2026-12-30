/* P3.11 modern fs/console probe: MoveFileExW, CopyFile2 + progress callback,
   GetTempFileNameW, GetLongPathNameW, GetFileInformationByHandleEx
   (FILE_STANDARD_INFO), GetFinalPathNameByHandleW, ReadDirectoryChangesW,
   and console VT processing (SGR colors, cursor position, screen buffer). */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int cb_calls = 0;
static DWORD WINAPI copy_progress(ULONG64 total, ULONG64 transferred, ULONG64 stream_size,
                                  ULONG64 stream_transferred, ULONG64 source, ULONG64 dest,
                                  ULONG64 stream_number, void *info, void *ctx) {
    (void)transferred; (void)stream_size; (void)stream_transferred; (void)source; (void)dest;
    (void)stream_number; (void)info; (void)ctx; (void)total;
    cb_calls++;
    return 1; /* COPYFILE2_PROGRESS_CONTINUE */
}
static void write_text(const char *path, const char *text) {
    FILE *f = fopen(path, "wb"); if (f) { fwrite(text, 1, strlen(text), f); fclose(f); }
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* paths under the virtual C:\ root: C:\tmp\p3fs */
    CreateDirectoryW(L"C:\\home\\easy-os-windulator\\tmp", NULL);
    CreateDirectoryW(L"C:\\home\\easy-os-windulator\\tmp\\p3fs", NULL);
    FILE *f = fopen("C:\\home\\easy-os-windulator\\tmp\\p3fs\\src.txt", "wb");
    if (f) { fwrite("hello-fs", 1, 8, f); fclose(f); }
    /* MoveFileExW: rename src -> moved */
    BOOL mv = MoveFileExW(L"C:\\home\\easy-os-windulator\\tmp\\p3fs\\src.txt", L"C:\\home\\easy-os-windulator\\tmp\\p3fs\\moved.txt", MOVEFILE_REPLACE_EXISTING);
    /* CopyFile2 with progress callback: moved -> copy */
    COPYFILE2_EXTENDED_PARAMETERS p; memset(&p, 0, sizeof p);
    p.dwSize = sizeof p; p.pfCancel = NULL; p.pProgressRoutine = copy_progress; p.pvCallbackContext = NULL;
    HRESULT hc = CopyFile2(L"C:\\home\\easy-os-windulator\\tmp\\p3fs\\moved.txt", L"C:\\home\\easy-os-windulator\\tmp\\p3fs\\copy.txt", &p);
    printf("move=%d copy2=%08lx cb=%d\n", mv, (unsigned long)hc, cb_calls);
    /* GetTempFileNameW creates a unique file */
    wchar_t tmpname[MAX_PATH]; memset(tmpname, 0, sizeof tmpname);
    UINT tn = GetTempFileNameW(L"C:\\home\\easy-os-windulator\\tmp\\p3fs", L"pf", 7, tmpname);
    printf("tempfile=%d exists=%d\n", tn == 7 && wcsstr(tmpname, L"pf0007.tmp") != NULL, GetFileAttributesW(tmpname) != INVALID_FILE_ATTRIBUTES);
    /* long path name */
    wchar_t lname[MAX_PATH]; memset(lname, 0, sizeof lname);
    DWORD ln = GetLongPathNameW(L"C:\\home\\easy-os-windulator\\tmp\\p3fs\\copy.txt", lname, MAX_PATH);
    printf("longpath=%lu match=%d\n", (unsigned long)ln, wcscmp(lname, L"C:\\home\\easy-os-windulator\\tmp\\p3fs\\copy.txt") == 0);
    /* file info by handle: size 8 + final path */
    HANDLE h = CreateFileW(L"C:\\home\\easy-os-windulator\\tmp\\p3fs\\copy.txt", GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    FILE_STANDARD_INFO si; memset(&si, 0, sizeof si);
    BOOL gi = h != INVALID_HANDLE_VALUE ? GetFileInformationByHandleEx(h, FileStandardInfo, &si, sizeof si) : FALSE;
    wchar_t fpath[MAX_PATH]; memset(fpath, 0, sizeof fpath);
    DWORD fn = h != INVALID_HANDLE_VALUE ? GetFinalPathNameByHandleW(h, fpath, MAX_PATH, 0) : 0;
    printf("stdinfo=%d size=%llu final=%lu\n", gi, (unsigned long long)si.EndOfFile.QuadPart, (unsigned long)fn);
    if (h != INVALID_HANDLE_VALUE) CloseHandle(h);
    /* ReadDirectoryChangesW on C:\tmp\p3fs: first call snapshots, then create a
       new file and read the change (FILE_ACTION_ADDED, name newfile.txt). */
    HANDLE dh = CreateFileW(L"C:\\home\\easy-os-windulator\\tmp\\p3fs", FILE_LIST_DIRECTORY, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                            NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    unsigned char buf[1024]; DWORD ret = 0;
    BOOL r0 = dh != INVALID_HANDLE_VALUE ? ReadDirectoryChangesW(dh, buf, sizeof buf, FALSE, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE, &ret, NULL, NULL) : FALSE;
    write_text("C:\\home\\easy-os-windulator\\tmp\\p3fs\\newfile.txt", "new");
    DWORD ret2 = 0;
    BOOL r1 = dh != INVALID_HANDLE_VALUE ? ReadDirectoryChangesW(dh, buf, sizeof buf, FALSE, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE, &ret2, NULL, NULL) : FALSE;
    wchar_t nname[128]; memset(nname, 0, sizeof nname);
    DWORD action = 0;
    if (r1 && ret2 >= 12) {
        action = *(DWORD*)(buf + 4);
        DWORD nl = *(DWORD*)(buf + 8);
        memcpy(nname, buf + 12, nl < 256 ? nl : 256);
    }
    printf("rdc init=%d changed=%d action=%lu name=%ls\n", r0, r1, (unsigned long)action, nname);
    if (dh != INVALID_HANDLE_VALUE) CloseHandle(dh);

    /* console: enable VT processing, print colored/cursor-positioned text */
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    DWORD mode = 0;
    GetConsoleMode(out, &mode);
    SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
    DWORD w = 0;
    const wchar_t *sgr = L"\x1b[31;44m";
    WriteConsoleW(out, sgr, (DWORD)wcslen(sgr), &w, NULL);
    WriteConsoleW(out, L"R", 1, &w, NULL);
    const wchar_t *rst = L"\x1b[0m";
    WriteConsoleW(out, rst, (DWORD)wcslen(rst), &w, NULL);
    const wchar_t *cup = L"\x1b[5;10H";
    WriteConsoleW(out, cup, (DWORD)wcslen(cup), &w, NULL);
    WriteConsoleW(out, L"X", 1, &w, NULL);
    CONSOLE_SCREEN_BUFFER_INFO csi; memset(&csi, 0, sizeof csi);
    GetConsoleScreenBufferInfo(out, &csi);
    COORD c0 = {0, 0}; wchar_t ch0 = 0; DWORD r = 0;
    ReadConsoleOutputCharacterW(out, &ch0, 1, c0, &r);
    COORD c1 = {9, 4}; wchar_t ch1 = 0; DWORD r1b = 0;
    ReadConsoleOutputCharacterW(out, &ch1, 1, c1, &r1b);
    WORD a0 = 0; DWORD ra = 0; ReadConsoleOutputAttribute(out, &a0, 1, c0, &ra);
    printf("console cursor=%d,%d cell0=%lc attr0=%04x cell94=%lc\n", csi.dwCursorPosition.X, csi.dwCursorPosition.Y, ch0, a0, ch1);
    return 0;
}
