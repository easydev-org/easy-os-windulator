/* P5.4b COM LocalServer32 probe: register the server exe under
 * HKCR\CLSID\{...}\LocalServer32, CoCreateInstance -> runtime starts
 * windulator-rt <exe>, the server serves the pipe, and the returned proxy's
 * GetValue() is 0x1234. */
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
static const GUID CLSID_LsDemo = {0x9a8b7c6d,0x1111,0x2222,{0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa}};
static const GUID IID_ILsDemo = {0xa1b2c3d4,0x5555,0x6666,{0x77,0x77,0x88,0x88,0x99,0x99,0xaa,0xaa}};
typedef struct { void *vt; } Obj;
int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) return 2;
    wchar_t path[512]; MultiByteToWideChar(CP_ACP, 0, argv[1], -1, path, 512);
    HKEY hk = NULL;
    RegCreateKeyExW(HKEY_CLASSES_ROOT, L"CLSID\\{9a8b7c6d-1111-2222-3344-5566778899aa}\\LocalServer32", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &hk, NULL);
    if (hk) { RegSetValueExW(hk, NULL, 0, REG_SZ, (const BYTE*)path, (DWORD)((wcslen(path) + 1) * 2)); RegCloseKey(hk); }
    CoInitialize(NULL);
    Obj *o = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_LsDemo, NULL, CLSCTX_LOCAL_SERVER, &IID_ILsDemo, (void**)&o);
    int v = -1;
    if (SUCCEEDED(hr) && o) { int (*getval)(Obj*) = (int(*)(Obj*))((void**)o->vt)[3]; v = getval(o); }
    printf("localserver hr=%08lx value=%d\n", (unsigned long)hr, v);
    return 0;
}
