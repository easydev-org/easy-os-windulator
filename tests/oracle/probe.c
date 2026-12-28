/* P2 behavior oracle probe: deterministic Win32 API behavior that must match
   between windulator and a Windows-compatible reference (Wine).  Output lines
   are key=value so the gate can diff the normalized streams. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

static void t_file(const char *base) {
    char p[512]; snprintf(p, sizeof p, "%s\\oracle_io.txt", base);
    HANDLE h = CreateFileA(p, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    printf("file.open=%d\n", h != INVALID_HANDLE_VALUE);
    DWORD w = 0;
    WriteFile(h, "abc123", 6, &w, NULL);
    printf("file.write=%lu\n", (unsigned long)w);
    LARGE_INTEGER z; z.QuadPart = 0;
    SetFilePointerEx(h, z, NULL, FILE_BEGIN);
    char buf[16]; memset(buf, 0, sizeof buf); DWORD r = 0;
    ReadFile(h, buf, 6, &r, NULL);
    printf("file.read=%s\n", buf);
    LARGE_INTEGER sz; GetFileSizeEx(h, &sz);
    printf("file.size=%lld\n", (long long)sz.QuadPart);
    CloseHandle(h);
    DWORD attr = GetFileAttributesA(p);
    printf("file.attrs=%lu\n", (unsigned long)(attr & 0xFFFFFFFF));
    DeleteFileA(p);
    printf("file.exists_after_delete=%d\n", GetFileAttributesA(p) != INVALID_FILE_ATTRIBUTES);
}

static void t_path(void) {
    char buf[512] = {0};
    DWORD n = GetFullPathNameA("foo\\..\\bar\\baz.txt", sizeof buf, buf, NULL);
    for (char *p = buf; *p; p++) if (*p == '\\') *p = '/';
    printf("path.full=%s len=%lu\n", buf, (unsigned long)n);
    char cwd[512] = {0};
    GetCurrentDirectoryA(sizeof cwd, cwd);
    printf("path.cwd_nonempty=%d\n", cwd[0] != 0);
}

static void t_locale(void) {
    char buf[64] = {0};
    GetLocaleInfoA(0x0409, LOCALE_SISO639LANGNAME, buf, sizeof buf);
    printf("locale.lang=%s\n", buf);
    GetLocaleInfoA(0x0409, LOCALE_SABBREVDAYNAME1, buf, sizeof buf);
    printf("locale.monday=%s\n", buf);
    SYSTEMTIME st; memset(&st, 0, sizeof st);
    FILETIME ft; ft.dwLowDateTime = 116444736ULL * 10000000ULL; ft.dwHighDateTime = 0;
    FileTimeToSystemTime(&ft, &st);
    printf("time.epoch=%04u-%02u-%02u %02u:%02u:%02u\n", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond);
    char df[128] = {0};
    GetDateFormatA(0x0409, 0, &st, "yyyy-MM-dd", df, sizeof df);
    printf("time.date=%s\n", df);
}

static void t_env(void) {
    SetEnvironmentVariableA("WIND_ORACLE_VAR", "hello-oracle");
    char buf[64] = {0};
    DWORD n = GetEnvironmentVariableA("WIND_ORACLE_VAR", buf, sizeof buf);
    printf("env.value=%s len=%lu\n", buf, (unsigned long)n);
    printf("env.missing=%lu\n", (unsigned long)GetEnvironmentVariableA("WIND_ORACLE_MISSING", buf, sizeof buf));
}

static void t_sync(void) {
    HANDLE e = CreateEventA(NULL, FALSE, FALSE, NULL);
    printf("sync.init=%d\n", WaitForSingleObject(e, 0) == WAIT_TIMEOUT);
    SetEvent(e);
    printf("sync.set=%d\n", WaitForSingleObject(e, 100) == WAIT_OBJECT_0);
    printf("sync.autoreset=%d\n", WaitForSingleObject(e, 0) == WAIT_TIMEOUT);
    CloseHandle(e);
    CRITICAL_SECTION cs; InitializeCriticalSection(&cs);
    EnterCriticalSection(&cs); BOOL owned = TryEnterCriticalSection(&cs);
    LeaveCriticalSection(&cs); LeaveCriticalSection(&cs);
    printf("sync.cs_try=%d\n", owned != 0);
    DeleteCriticalSection(&cs);
}

static void t_string(void) {
    wchar_t w[64];
    int n = MultiByteToWideChar(CP_UTF8, 0, "caf\xc3\xa9", -1, w, 64);
    printf("str.a2w_len=%d first=%04x last=%04x\n", n, (unsigned)w[0], (unsigned)w[2]);
    char b[64];
    int m = WideCharToMultiByte(CP_UTF8, 0, w, -1, b, sizeof b, NULL, NULL);
    printf("str.w2a=%s len=%d\n", b, m);
    char u[64] = "MiXeD"; CharUpperA(u);
    printf("str.upper=%s\n", u);
    printf("str.cmp=%d\n", lstrcmpiA("abc", "ABC"));
}

static void t_console(void) {
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    DWORD mode = 0; BOOL ok = GetConsoleMode(out, &mode);
    printf("console.mode_ok=%d\n", ok != 0);
    DWORD written = 0;
    BOOL w = WriteFile(out, "console.writefile\n", 18, &written, NULL);
    printf("console.write=%d n=%lu\n", w != 0, (unsigned long)written);
}

int main(int argc, char **argv) {
    char dir[MAX_PATH] = {0};
    GetTempPathA(sizeof dir, dir);
    size_t l = strlen(dir);
    while (l > 0 && (dir[l-1] == '\\' || dir[l-1] == '/')) dir[--l] = 0;
    printf("argv.argc=%d\n", argc);
    printf("argv.arg1=%s\n", argc > 1 ? argv[1] : "");
    t_path();
    t_file(dir);
    t_locale();
    t_env();
    t_sync();
    t_string();
    t_console();
    return 0;
}
