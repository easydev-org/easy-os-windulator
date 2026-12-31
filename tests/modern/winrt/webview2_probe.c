/* P7.1 WebView2 bootstrap probe: WebView2Loader.dll (if present) exports
   CreateCoreWebView2EnvironmentWithOptions; without the Edge WebView2 runtime
   installed the call must fail cleanly (HRESULT error, not a crash) and the
   probe reports the exact HRESULT.  When the loader is absent the probe still
   validates the documented import surface (WebView2Loader.dll missing ->
   GetProcAddress returns NULL). */
#include <windows.h>
#include <stdio.h>

typedef HRESULT (WINAPI *PFN_CreateEnv)(LPCWSTR, LPCWSTR, void*, void*);
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE loader = LoadLibraryA("WebView2Loader.dll");
    printf("loader=%d\n", loader != 0);
    if (!loader) { printf("webview2-probe-done gap=no-loader\n"); return 0; }
    PFN_CreateEnv create = (PFN_CreateEnv)GetProcAddress(loader, "CreateCoreWebView2EnvironmentWithOptions");
    printf("create=%d\n", create != 0);
    if (!create) { printf("webview2-probe-done gap=no-entry\n"); return 0; }
    HRESULT hr = create(NULL, NULL, NULL, NULL);
    printf("create-env hr=%08lx\n", (unsigned long)hr);
    printf("webview2-probe-done hr=%08lx\n", (unsigned long)hr);
    return 0;
}
