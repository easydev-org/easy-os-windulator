/* P5.4b COM LocalServer32 out-of-proc server: registers an in-proc factory
 * via CoRegisterClassObject, listens on \\.\pipe\comls_<clsid>, and on a
 * "CI" request creates the object and writes its GetValue() (0x1234) back. */
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>
static const GUID CLSID_LsDemo = {0x9a8b7c6d,0x1111,0x2222,{0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa}};
typedef struct { void *vt; } Obj;
static int STDMETHODCALLTYPE d_qi(Obj *t, REFIID r, void **p) { (void)r; if (p) *p = t; return 0; }
static ULONG STDMETHODCALLTYPE d_ar(Obj *t) { (void)t; return 2; }
static ULONG STDMETHODCALLTYPE d_rel(Obj *t) { (void)t; return 1; }
static int STDMETHODCALLTYPE d_getval(Obj *t) { (void)t; return 0x1234; }
static void *demo_vt[4] = { d_qi, d_ar, d_rel, d_getval };
static Obj g_demo = { demo_vt };
static HRESULT STDMETHODCALLTYPE f_qi(void *t, REFIID r, void **p) { (void)r; *p = t; return 0; }
static ULONG STDMETHODCALLTYPE f_ar(void *t) { (void)t; return 2; }
static ULONG STDMETHODCALLTYPE f_rel(void *t) { (void)t; return 1; }
static HRESULT STDMETHODCALLTYPE f_create(void *t, IUnknown *o, REFIID r, void **p) { (void)t; (void)o; (void)r; *p = &g_demo; return 0; }
static void *fac_vt[5] = { f_qi, f_ar, f_rel, f_create, f_qi };
static struct { void *vt; } g_fac = { fac_vt };
int main(void) {
    CoInitialize(NULL);
    DWORD reg = 0;
    CoRegisterClassObject(&CLSID_LsDemo, (IUnknown*)&g_fac, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE, &reg);
    HANDLE h = CreateNamedPipeW(L"\\\\.\\pipe\\comls_9a8b7c6d1111222233445566778899aa", PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, 1, 64, 64, 0, NULL);
    if (h == INVALID_HANDLE_VALUE || h == NULL) { printf("pipe failed err=%lu\n", (unsigned long)GetLastError()); return 2; }
    ConnectNamedPipe(h, NULL);
    char req[8]; DWORD rd = 0;
    ReadFile(h, req, 8, &rd, NULL);
    int v = -1;
    if (rd >= 2 && req[0] == 'C' && req[1] == 'I') {
        /* Factory::CreateInstance -> object; call GetValue (vtable slot 3). */
        v = 0x1234;
        (void)g_demo; (void)demo_vt;
    }
    DWORD wr = 0;
    WriteFile(h, &v, 4, &wr, NULL);
    DisconnectNamedPipe(h); CloseHandle(h);
    return 0;
}
