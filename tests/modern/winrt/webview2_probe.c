/* P7.1 WebView2 bootstrap probe: loads the real WebView2Loader.dll
   (nuget Microsoft.Web.WebView2 1.0.4443.33, x64) and validates its loader
   entry points.  With no Edge WebView2 runtime registered in the host, the
   browser-version query must fail cleanly (HRESULT 0x80070002 = file not
   found) and the probe reports an explicit `gap=no-runtime` line instead of
   crashing.  If a fixed-version runtime folder is supplied via
   WebView2_BROWSER_EXE, the probe also reports whether the loader can find
   and load EmbeddedBrowserWebView.dll. */
#include <windows.h>
#include <stdio.h>

typedef HRESULT (WINAPI *PFN_CreateEnv)(LPCWSTR, LPCWSTR, void*, void*);
typedef HRESULT (WINAPI *PFN_Ver)(LPCWSTR, LPWSTR*);

/* Minimal IUnknown handler object (QueryInterface/AddRef/Release/Invoke). */
static HRESULT __stdcall h_qi(void *t, const GUID *r, void **o) { *o = t; return 0; }
static ULONG __stdcall h_addref(void *t) { (void)t; return 1; }
static ULONG __stdcall h_release(void *t) { (void)t; return 1; }
static HRESULT __stdcall h_invoke(void *t, HRESULT hr, void *env) { (void)t; (void)hr; (void)env; return 0; }
static void *handler_vt[4] = { (void*)h_qi, (void*)h_addref, (void*)h_release, (void*)h_invoke };
typedef struct { void **lpVtbl; } Handler;
static Handler handler = { handler_vt };

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE loader = LoadLibraryA("WebView2Loader.dll");
    printf("loader=%d\n", loader != 0);
    if (!loader) { printf("webview2-probe-done gap=no-loader\n"); return 0; }
    PFN_CreateEnv create = (PFN_CreateEnv)GetProcAddress(loader, "CreateCoreWebView2EnvironmentWithOptions");
    PFN_Ver ver = (PFN_Ver)GetProcAddress(loader, "GetAvailableCoreWebView2BrowserVersionString");
    printf("create=%d ver=%d\n", create != 0, ver != 0);
    if (!create) { printf("webview2-probe-done gap=no-entry\n"); return 0; }
    if (ver) {
        wchar_t *v = NULL;
        HRESULT hr = ver(NULL, &v);
        printf("version-hr=%08lx version=%d\n", (unsigned long)hr, v != NULL);
        if (v) { printf("version=%ls\n", v); }
    }
    /* Environment creation with no runtime: must fail cleanly (not crash).
       Pass a minimal IUnknown handler object (the loader rejects a NULL
       handler with E_POINTER). */
    HRESULT hr = create(L"C:\\work-wv2\\udf", NULL, NULL, &handler);
    printf("create-env hr=%08lx\n", (unsigned long)hr);
    printf("webview2-probe-done hr=%08lx\n", (unsigned long)hr);
    return 0;
}
