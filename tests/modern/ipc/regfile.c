/* Registry setup for the ipc gate: creates HKCR\CLSID\{7d2b1e4a-...}\InprocServer32
 * with the default value = the path passed as argv[1]. */
#include <windows.h>
#include <stdio.h>
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    wchar_t path[512]; MultiByteToWideChar(CP_ACP, 0, argv[1], -1, path, 512);
    HKEY hk = NULL;
    LONG r = RegCreateKeyExW(HKEY_CLASSES_ROOT, L"CLSID\\{7d2b1e4a-5c3d-4f2a-9e8b-112233445566}\\InprocServer32", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &hk, NULL);
    LONG s = hk ? RegSetValueExW(hk, NULL, 0, REG_SZ, (const BYTE*)path, (DWORD)((wcslen(path) + 1) * 2)) : -1;
    if (hk) RegCloseKey(hk);
    printf("reg create=%ld set=%ld\n", (long)r, (long)s);
    return 0;
}
