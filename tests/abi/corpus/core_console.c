/* Modern console app surface: kernel32/ucrt process, console, file, env. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    (void)argc; (void)argv;
    HANDLE hout = GetStdHandle(STD_OUTPUT_HANDLE);
    DWORD written = 0;
    const char *msg = "x\n";
    WriteFile(hout, msg, 2, &written, NULL);
    WriteConsoleA(hout, msg, 2, &written, NULL);
    WriteConsoleW(hout, L"x", 1, &written, NULL);
    SetConsoleMode(hout, 0);
    DWORD mode = 0;
    GetConsoleMode(hout, &mode);
    SetStdHandle(STD_OUTPUT_HANDLE, hout);
    GetFileType(hout);
    SetConsoleCtrlHandler(NULL, TRUE);
    DWORD pid = GetCurrentProcessId();
    DWORD tid = GetCurrentThreadId();
    HANDLE hp = GetCurrentProcess();
    HANDLE ht = GetCurrentThread();
    (void)pid; (void)tid; (void)hp; (void)ht;
    DWORD le = GetLastError();
    SetLastError(le);

    /* environment / command line */
    char buf[256];
    DWORD n = GetEnvironmentVariableA("PATH", buf, sizeof buf);
    GetEnvironmentVariableW(L"PATH", (LPWSTR)buf, 128);
    SetEnvironmentVariableA("A", "B");
    SetEnvironmentVariableW(L"A", L"B");
    LPSTR cla = GetCommandLineA();
    LPWSTR clw = GetCommandLineW();
    (void)cla; (void)clw;
    GetModuleFileNameA(NULL, buf, sizeof buf);
    GetModuleFileNameW(NULL, (LPWSTR)buf, 128);
    HMODULE hm = GetModuleHandleA(NULL);
    GetModuleHandleW(NULL);
    GetProcAddress(hm, "x");
    LoadLibraryA("x.dll");
    LoadLibraryW(L"x.dll");
    FreeLibrary(hm);
    GetStartupInfoA((LPSTARTUPINFOA)buf);
    GetStartupInfoW((LPSTARTUPINFOW)buf);
    GetCurrentDirectoryA(sizeof buf, buf);
    GetCurrentDirectoryW(128, (LPWSTR)buf);
    SetCurrentDirectoryA(buf);
    SetCurrentDirectoryW((LPCWSTR)buf);
    GetFullPathNameA("a", sizeof buf, buf, NULL);
    GetFullPathNameW(L"a", 128, (LPWSTR)buf, NULL);
    GetTempPathA(sizeof buf, buf);
    GetTempPathW(128, (LPWSTR)buf);

    /* files */
    HANDLE f = CreateFileA("f.txt", GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    CreateFileW(L"f.txt", GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    ReadFile(f, buf, sizeof buf, &written, NULL);
    WriteFile(f, buf, written, &written, NULL);
    LARGE_INTEGER li = {0};
    SetFilePointerEx(f, li, NULL, FILE_BEGIN);
    SetFilePointer(f, 0, NULL, FILE_BEGIN);
    GetFileSizeEx(f, &li);
    GetFileSize(f, NULL);
    GetFileTime(f, NULL, NULL, NULL);
    SetFileTime(f, NULL, NULL, NULL);
    GetFileAttributesA("f.txt");
    GetFileAttributesW(L"f.txt");
    GetFileAttributesExA("f.txt", GetFileExInfoStandard, buf);
    GetFileAttributesExW(L"f.txt", GetFileExInfoStandard, buf);
    CloseHandle(f);
    DeleteFileA("f.txt");
    DeleteFileW(L"f.txt");
    MoveFileA("a", "b");
    MoveFileW(L"a", L"b");
    MoveFileExA("a", "b", MOVEFILE_REPLACE_EXISTING);
    CreateDirectoryA("d", NULL);
    CreateDirectoryW(L"d", NULL);
    RemoveDirectoryA("d");
    FindFirstFileA("*", (LPWIN32_FIND_DATAA)buf);
    FindFirstFileW(L"*", (LPWIN32_FIND_DATAW)buf);
    FindNextFileA(NULL, (LPWIN32_FIND_DATAA)buf);
    FindClose(NULL);
    GetFileInformationByHandleEx(f, FileBasicInfo, buf, sizeof buf);
    FlushFileBuffers(f);
    SetEndOfFile(f);
    LockFileEx(f, 0, 0, 1, 0, NULL);
    UnlockFileEx(f, 0, 1, 0, NULL);

    /* memory */
    void *m = VirtualAlloc(NULL, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    DWORD oldp = 0;
    VirtualProtect(m, 4096, PAGE_READONLY, &oldp);
    MEMORY_BASIC_INFORMATION mbi;
    VirtualQuery(m, &mbi, sizeof mbi);
    VirtualFree(m, 0, MEM_RELEASE);
    HeapAlloc(GetProcessHeap(), 0, 16);
    HeapReAlloc(GetProcessHeap(), 0, m, 32);
    HeapFree(GetProcessHeap(), 0, m);
    HeapSize(GetProcessHeap(), 0, m);
    GlobalAlloc(GMEM_FIXED, 16);
    GlobalFree(m);
    LocalAlloc(LMEM_FIXED, 16);
    LocalFree(m);
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    GetNativeSystemInfo(&si);
    GetSystemTime(&(SYSTEMTIME){0});
    GetLocalTime(&(SYSTEMTIME){0});
    GetSystemTimeAsFileTime((LPFILETIME)buf);
    QueryPerformanceCounter(&li);
    QueryPerformanceFrequency(&li);
    GetTickCount();
    GetTickCount64();
    Sleep(1);
    SleepEx(1, FALSE);

    /* sync */
    InitializeCriticalSection((LPCRITICAL_SECTION)buf);
    InitializeCriticalSectionEx((LPCRITICAL_SECTION)buf, 0, 0);
    EnterCriticalSection((LPCRITICAL_SECTION)buf);
    TryEnterCriticalSection((LPCRITICAL_SECTION)buf);
    LeaveCriticalSection((LPCRITICAL_SECTION)buf);
    DeleteCriticalSection((LPCRITICAL_SECTION)buf);
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
    CreateEventW(NULL, FALSE, FALSE, NULL);
    SetEvent(ev);
    ResetEvent(ev);
    CreateMutexA(NULL, FALSE, NULL);
    ReleaseMutex(ev);
    HANDLE sem = CreateSemaphoreA(NULL, 0, 1, NULL);
    ReleaseSemaphore(sem, 1, NULL);
    WaitForSingleObject(ev, 1);
    WaitForSingleObjectEx(ev, 1, FALSE);
    WaitForMultipleObjects(1, &ev, FALSE, 1);
    SRWLOCK srw = SRWLOCK_INIT;
    AcquireSRWLockExclusive(&srw);
    ReleaseSRWLockExclusive(&srw);
    AcquireSRWLockShared(&srw);
    ReleaseSRWLockShared(&srw);
    CONDITION_VARIABLE cv = CONDITION_VARIABLE_INIT;
    InitializeConditionVariable(&cv);
    WakeConditionVariable(&cv);
    WakeAllConditionVariable(&cv);
    INIT_ONCE once = INIT_ONCE_STATIC_INIT;
    InitOnceBeginInitialize(&once, 0, &mode, NULL);
    InitOnceComplete(&once, 0, NULL);
    TlsAlloc();
    TlsGetValue(0);
    TlsSetValue(0, NULL);
    TlsFree(0);
    DuplicateHandle(hp, ev, hp, &ev, 0, FALSE, DUPLICATE_SAME_ACCESS);
    (void)sem;

    /* process/thread */
    CreateThread(NULL, 0, NULL, NULL, 0, NULL);
    ExitThread(0);
    GetExitCodeThread(ht, &written);
    GetExitCodeProcess(hp, &written);
    TerminateThread(ht, 0);
    SetThreadPriority(ht, 0);
    GetThreadPriority(ht);
    ResumeThread(ht);
    SuspendThread(ht);
    SwitchToThread();
    CreateProcessA(NULL, NULL, NULL, NULL, FALSE, 0, NULL, NULL, NULL, NULL);
    CreateProcessW(NULL, NULL, NULL, NULL, FALSE, 0, NULL, NULL, NULL, NULL);
    GetCurrentProcessorNumber();
    FlushInstructionCache(hp, NULL, 0);

    return 0;
}
