/* P3 multithreaded stress probe: 8 guest threads concurrently use the APIs
   whose global state is shared (sync objects, FindFirstFile, rand/errno,
   GetProcAddress/auto-stub allocator, heap, INI files).  Each worker checks
   its own results; the main thread checks the atomic counter. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <errno.h>

#define NTHREADS 8
#define LOOPS 200
static LONG g_counter = 0;
static LONG g_tls_fail = 0, g_find_fail = 0, g_api_fail = 0;

static DWORD WINAPI worker(LPVOID arg) {
    int id = (int)(intptr_t)arg;
    char ini[128];
    snprintf(ini, sizeof ini, "stress_%d.ini", id);
    DeleteFileA(ini);
    WritePrivateProfileStringA("S", "K", "V", ini);
    for (int i = 0; i < LOOPS; i++) {
        /* sync objects */
        HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
        if (!ev) { InterlockedIncrement(&g_api_fail); break; }
        SetEvent(ev);
        if (WaitForSingleObject(ev, 1000) != WAIT_OBJECT_0) InterlockedIncrement(&g_api_fail);
        CloseHandle(ev);

        /* find handles (kernel32 FIND_STATE) */
        WIN32_FIND_DATAW fd;
        HANDLE fh = FindFirstFileW(L"stress_*.ini", &fd);
        if (fh == INVALID_HANDLE_VALUE) InterlockedIncrement(&g_find_fail);
        else { while (FindNextFileW(fh, &fd)) {} FindClose(fh); }

        /* rand (atomic PRNG state) */
        unsigned r = (unsigned)rand();
        if (r > 0x7fff) InterlockedIncrement(&g_api_fail);
        srand(id * 7919u + (unsigned)i);

        /* errno must be per-thread: set our own value, yield, read it back */
        int want = 100 + id;
        errno = want;
        Sleep(0);
        if (errno != want) InterlockedIncrement(&g_tls_fail);

        /* GetProcAddress on a DLL with generated autostub thunks (allocator) */
        HMODULE mp = LoadLibraryA("msvcp140.dll");
        if (!mp) { InterlockedIncrement(&g_api_fail); }
        else {
            FARPROC p = GetProcAddress(mp, "_Lock_shared_ptr_spin_lock");
            if (!p) InterlockedIncrement(&g_api_fail);
            HMODULE k = GetModuleHandleA("kernel32.dll");
            if (!k) InterlockedIncrement(&g_api_fail);
        }

        /* heap churn */
        char *p = (char *)HeapAlloc(GetProcessHeap(), 0, 256);
        if (!p) InterlockedIncrement(&g_api_fail);
        else { p[0] = (char)id; p[255] = (char)i; HeapFree(GetProcessHeap(), 0, p); }

        /* INI write/read (per-thread file, misses on purpose: hot path) */
        char buf[64] = {0};
        WritePrivateProfileStringA("S", "K", "V", ini);
        GetPrivateProfileStringA("S", "K", "d", buf, sizeof buf, ini);

        SetLastError((DWORD)(id * 1000 + i));
        if (GetLastError() != (DWORD)(id * 1000 + i)) InterlockedIncrement(&g_tls_fail);

        InterlockedIncrement(&g_counter);
    }
    DeleteFileA(ini);
    return 0;
}

int main(void) {
    HANDLE th[NTHREADS];
    for (int i = 0; i < NTHREADS; i++) th[i] = CreateThread(NULL, 0, worker, (LPVOID)(intptr_t)i, 0, NULL);
    int ok = 0;
    for (int i = 0; i < NTHREADS; i++) {
        if (WaitForSingleObject(th[i], 30000) == WAIT_OBJECT_0) ok++;
        CloseHandle(th[i]);
    }
    printf("stress threads=%d ok=%d counters=%ld tls=%d find=%d api=%d\n",
           NTHREADS, ok, (long)g_counter, g_tls_fail == 0 ? 1 : 0,
           g_find_fail == 0 ? 1 : 0, g_api_fail == 0 ? 1 : 0);
    return 0;
}
