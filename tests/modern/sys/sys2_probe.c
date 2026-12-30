/* P3.12 depth probe: STARTUPINFOEXW attribute list
 * (InitializeProcThreadAttributeList size query + init, UpdateProcThreadAttribute
 * with PROC_THREAD_ATTRIBUTE_HANDLE_LIST, DeleteProcThreadAttributeList) and
 * CreateProcessW(EXTENDED_STARTUPINFO_PRESENT) with the list; AddDllDirectory
 * + LoadLibraryExW(LOAD_LIBRARY_SEARCH_USER_DIRS) loading a test DLL from the
 * directory and GetProcAddress on it. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* --- attribute list --- */
    SIZE_T size = 0;
    InitializeProcThreadAttributeList(NULL, 2, 0, &size);
    char *buf = (char*)malloc(size);
    BOOL init = InitializeProcThreadAttributeList((LPPROC_THREAD_ATTRIBUTE_LIST)buf, 2, 0, &size);
    HANDLE hpipe_r = NULL, hpipe_w = NULL;
    SECURITY_ATTRIBUTES sa = { sizeof(sa), NULL, TRUE };
    CreatePipe(&hpipe_r, &hpipe_w, &sa, 0);
    HANDLE hlist[1] = { hpipe_w };
    BOOL upd = UpdateProcThreadAttribute((LPPROC_THREAD_ATTRIBUTE_LIST)buf, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, hlist, sizeof(hlist), NULL, NULL);
    printf("procattr size_ok=%d init=%d update=%d\n", size > 0, init, upd);
    STARTUPINFOEXW si; memset(&si, 0, sizeof si);
    si.StartupInfo.cb = sizeof(si);
    si.lpAttributeList = (LPPROC_THREAD_ATTRIBUTE_LIST)buf;
    PROCESS_INFORMATION pi; memset(&pi, 0, sizeof pi);
    wchar_t cmd[512] = L"";
    if (argc > 1) MultiByteToWideChar(CP_ACP, 0, argv[1], -1, cmd, 512);
    BOOL cp = cmd[0] ? CreateProcessW(NULL, cmd, NULL, NULL, TRUE, EXTENDED_STARTUPINFO_PRESENT, NULL, NULL, &si.StartupInfo, &pi) : FALSE;
    DWORD ec = 0;
    if (cp) { WaitForSingleObject(pi.hProcess, 5000); GetExitCodeProcess(pi.hProcess, &ec); CloseHandle(pi.hProcess); CloseHandle(pi.hThread); }
    DeleteProcThreadAttributeList((LPPROC_THREAD_ATTRIBUTE_LIST)buf);
    free(buf);
    printf("procattr child created=%d exit=%lu\n", cp, (unsigned long)ec);
    /* --- AddDllDirectory + LoadLibraryExW(LOAD_LIBRARY_SEARCH_USER_DIRS) --- */
    wchar_t dllpath[MAX_PATH]; GetTempPathW(MAX_PATH, dllpath);
    wcscat(dllpath, L"p3dlls");
    CreateDirectoryW(dllpath, NULL);
    DLL_DIRECTORY_COOKIE ck = AddDllDirectory(dllpath);
    HMODULE m = LoadLibraryExW(L"p3test.dll", NULL, LOAD_LIBRARY_SEARCH_USER_DIRS);
    FARPROC fn = m ? GetProcAddress(m, "p3_add") : NULL;
    int sum = -1;
    if (fn) { typedef int (WINAPI *F)(int, int); sum = ((F)fn)(20, 22); }
    BOOL rem = RemoveDllDirectory(ck);
    printf("dll dir cookie=%d load=%d add=%d remove=%d\n", ck != NULL, m != NULL, sum, rem);
    return 0;
}
