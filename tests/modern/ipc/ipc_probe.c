/* P4.3 IPC probe: named pipe server (CreateNamedPipeW + ConnectNamedPipe +
 * ReadFile/WriteFile echo) and client (WaitNamedPipeW + CreateFileW(
 * \\.\pipe\p4ipc) + WriteFile/ReadFile); UuidCreate/UuidToStringW/
 * UuidFromStringW round-trip + UuidEqual/UuidIsNil; registry-driven COM
 * activation: CLSID from reg InprocServer32 -> CoCreateInstance loads the DLL
 * (DllGetClassObject) and CreateInstance returns an object whose method
 * returns 0x1234. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <objbase.h>
#include <rpc.h>
#include "ipc_probe.h"

#define PIPE L"\\\\.\\pipe\\p4ipc"

static HANDLE g_srv = NULL;
static int srv_ok = 0;
static DWORD WINAPI server_thread(LPVOID p) {
    (void)p;
    g_srv = CreateNamedPipeW(PIPE, PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                             1, 256, 256, 0, NULL);
    if (g_srv == INVALID_HANDLE_VALUE || g_srv == NULL) return 1;
    if (!ConnectNamedPipe(g_srv, NULL)) return 2;
    char buf[64]; memset(buf, 0, sizeof buf); DWORD n = 0;
    if (!ReadFile(g_srv, buf, 63, &n, NULL)) return 3;
    char out[80]; int len = snprintf(out, sizeof out, "echo:%s", buf);
    DWORD w = 0; WriteFile(g_srv, out, (DWORD)len, &w, NULL);
    srv_ok = (n == 5 && strcmp(buf, "hello") == 0);
    return 0;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitialize(NULL);
    /* --- named pipe: server on a thread, client on the main thread --- */
    HANDLE th = CreateThread(NULL, 0, server_thread, NULL, 0, NULL);
    int waited = WaitNamedPipeW(PIPE, 5000);
    HANDLE cli = CreateFileW(PIPE, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    DWORD wr = 0;
    if (cli != INVALID_HANDLE_VALUE && cli != NULL) WriteFile(cli, "hello", 5, &wr, NULL);
    char rb[80]; memset(rb, 0, sizeof rb); DWORD rd = 0;
    if (cli != INVALID_HANDLE_VALUE && cli != NULL) ReadFile(cli, rb, 79, &rd, NULL);
    if (cli != INVALID_HANDLE_VALUE && cli != NULL) CloseHandle(cli);
    WaitForSingleObject(th, 3000); CloseHandle(th);
    printf("pipe wait=%d client=%d wrote=%lu read=%lu reply=%s server_ok=%d\n", waited, cli != INVALID_HANDLE_VALUE && cli != NULL, (unsigned long)wr, (unsigned long)rd, rb, srv_ok);
    /* --- UUID round-trip --- */
    UUID u1, u2; memset(&u1, 0, sizeof u1); memset(&u2, 0, sizeof u2);
    RPC_STATUS s1 = UuidCreate(&u1);
    RPC_WSTR ws = NULL; RPC_STATUS s2 = UuidToStringW(&u1, &ws);
    RPC_STATUS s3 = UuidFromStringW(ws, &u2);
    int eq = UuidEqual(&u1, &u2, NULL);
    int nil1 = UuidIsNil(&u1, NULL), nil2 = UuidIsNil(&u2, NULL);
    wchar_t copy[64] = L""; if (ws) wcscpy(copy, (const wchar_t*)ws);
    if (ws) RpcStringFreeW(&ws);
    printf("uuid create=%ld tostr=%ld fromstr=%ld equal=%d nil=%d/%d len=%d\n", (long)s1, (long)s2, (long)s3, eq, nil1, nil2, (int)wcslen(copy));
    /* --- registry-driven COM activation --- */
    HRESULT hr = CoCreateInstance(&CLSID_FromReg, NULL, CLSCTX_INPROC_SERVER, &IID_IRegDemo, (void**)&demo);
    int val = -1;
    if (SUCCEEDED(hr) && demo) val = demo->lpVtbl->getval(demo);
    printf("comreg create=%08lx value=%d\n", (unsigned long)hr, val);
    return 0;
}
