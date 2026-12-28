/* P2 oracle probe 2: registry, synchronization primitives, threads, path
   normalization, file search, atom/string helpers, error/format APIs. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static DWORD WINAPI worker(LPVOID p) {
    HANDLE ev = (HANDLE)p;
    Sleep(10);
    SetEvent(ev);
    return 7;
}

static void t_registry(void) {
    HKEY k = NULL;
    LONG r = RegCreateKeyExA(HKEY_CURRENT_USER, "Software\\WindOracle", 0, NULL,
        REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, NULL, &k, NULL);
    printf("reg.create=%ld\n", (long)r);
    const char *v = "oracle-value";
    r = RegSetValueExA(k, "Val", 0, REG_SZ, (const BYTE *)v, (DWORD)strlen(v) + 1);
    printf("reg.set=%ld\n", (long)r);
    char buf[64] = {0}; DWORD sz = sizeof buf, ty = 0;
    r = RegQueryValueExA(k, "Val", NULL, &ty, (LPBYTE)buf, &sz);
    printf("reg.query=%ld type=%lu val=%s size=%lu\n", (long)r, (unsigned long)ty, buf, (unsigned long)sz);
    r = RegQueryValueExA(k, "Missing", NULL, &ty, (LPBYTE)buf, &sz);
    printf("reg.missing=%ld\n", (long)r);
    RegCloseKey(k);
    RegDeleteKeyA(HKEY_CURRENT_USER, "Software\\WindOracle");
    HKEY k2 = NULL;
    r = RegOpenKeyExA(HKEY_CURRENT_USER, "Software\\WindOracle", 0, KEY_READ, &k2);
    printf("reg.reopen_after_delete=%ld\n", (long)r);
}

static void t_sync(void) {
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE th = CreateThread(NULL, 0, worker, ev, 0, NULL);
    DWORD w = WaitForSingleObject(ev, 2000);
    printf("sync.event=%lu\n", (unsigned long)w);
    DWORD w2 = WaitForSingleObject(th, 2000);
    DWORD code = 0; GetExitCodeThread(th, &code);
    printf("sync.thread=%lu exit=%lu\n", (unsigned long)w2, (unsigned long)code);
    CloseHandle(th);
    HANDLE sem = CreateSemaphoreA(NULL, 2, 5, NULL);
    LONG prev = 0; ReleaseSemaphore(sem, 1, &prev);
    printf("sync.sem_prev=%ld\n", (long)prev);
    DWORD w3 = WaitForSingleObject(sem, 0);
    printf("sync.sem_wait=%lu\n", (unsigned long)w3);
    CloseHandle(sem);
    HANDLE m = CreateMutexA(NULL, TRUE, NULL);
    printf("sync.mutex_owner=%d\n", WaitForSingleObject(m, 0) == WAIT_OBJECT_0);
    ReleaseMutex(m);
    CloseHandle(m);
    CloseHandle(ev);
}

static void t_find(void) {
    char tmp[MAX_PATH] = {0};
    GetTempPathA(sizeof tmp, tmp);
    char dir[MAX_PATH]; snprintf(dir, sizeof dir, "%s\\wind_oracle_find", tmp);
    CreateDirectoryA(dir, NULL);
    char p1[MAX_PATH], p2[MAX_PATH];
    snprintf(p1, sizeof p1, "%s\\one.txt", dir);
    snprintf(p2, sizeof p2, "%s\\two.log", dir);
    HANDLE f = CreateFileA(p1, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL); CloseHandle(f);
    f = CreateFileA(p2, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL); CloseHandle(f);
    char spec[MAX_PATH]; snprintf(spec, sizeof spec, "%s\\*.txt", dir);
    WIN32_FIND_DATAA fd; memset(&fd, 0, sizeof fd);
    HANDLE h = FindFirstFileA(spec, &fd);
    printf("find.ok=%d name=%s\n", h != INVALID_HANDLE_VALUE, h != INVALID_HANDLE_VALUE ? fd.cFileName : "");
    if (h != INVALID_HANDLE_VALUE) { printf("find.next=%d\n", FindNextFileA(h, &fd)); FindClose(h); }
    DeleteFileA(p1); DeleteFileA(p2); RemoveDirectoryA(dir);
}

static void t_misc(void) {
    char p[MAX_PATH] = {0};
    DWORD n = GetTempFileNameA(".", "wo", 0, p);
    printf("tmpname.ok=%lu nonzero=%d\n", (unsigned long)n, p[0] != 0);
    if (n) DeleteFileA(p);
    char path[MAX_PATH] = {0};
    DWORD l = GetTempPathA(sizeof path, path);
    printf("temppath.len_gt0=%d sep=%d\n", l > 0, strchr(path, '\\') != NULL || strchr(path, '/') != NULL);
    ATOM a = GlobalAddAtomA("WindOracleAtom");
    char abuf[64] = {0}; UINT an = GlobalGetAtomNameA(a, abuf, sizeof abuf);
    printf("atom.name=%s len=%u\n", abuf, an);
    GlobalDeleteAtom(a);
    printf("atom.after=%u\n", (unsigned)GlobalFindAtomA("WindOracleAtom"));
    char err[128] = {0};
    SetLastError(2);
    FormatMessageA(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, NULL, 2, 0, err, sizeof err, NULL);
    printf("fmt.msg_nonempty=%d\n", err[0] != 0);
    char cmp[16];
    strcpy(cmp, "abc"); int ci = lstrcmpiA(cmp, "ABC");
    WCHAR wup[16]; MultiByteToWideChar(CP_UTF8, 0, "MiXeD", -1, wup, 16); CharUpperW(wup);
    char up[16]; WideCharToMultiByte(CP_UTF8, 0, wup, -1, up, sizeof up, NULL, NULL);
    printf("str.cmpi=%d upper=%s\n", ci, up);
}

int main(void) {
    t_registry(); t_sync(); t_find(); t_misc();
    return 0;
}
