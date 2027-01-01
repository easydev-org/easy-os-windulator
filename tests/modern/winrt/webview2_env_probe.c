/* P7.2 WebView2 environment probe: uses the genuine nuget
   WebView2Loader.dll plus an Edge FixedVersionRuntime directory supplied via
   WebView2_RUNTIME (Windows path, e.g. C:\work-wv2\Microsoft.WebView2.FixedVersionRuntime.159.0.4402.78.x64
   mounted under WINDULATOR_ROOT).  CoInitializeEx(STA) ->
   CreateCoreWebView2EnvironmentWithOptions -> pump messages -> the handler
   must be invoked with hr=S_OK and a non-NULL ICoreWebView2Environment. */
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
typedef HRESULT (WINAPI *PFN_CreateEnv)(LPCWSTR, LPCWSTR, void*, void*);
static HRESULT __stdcall qi(void *t, const GUID *r, void **o){ *o=t; return 0; }
static ULONG __stdcall addref(void *t){ return 1; }
static ULONG __stdcall rel(void *t){ return 1; }
static HRESULT __stdcall invoke(void *t, HRESULT hr, void *env){
    printf("handler invoked hr=%08lx env=%p\n",(unsigned long)hr,env);
    if (env) {
        static const GUID IID_env = {0x9E8F0CF8,0xE670,0x4B5E,{0xB2,0xBC,0x73,0xE0,0x61,0xE3,0x18,0x4C}};
        void *e2=NULL; HRESULT q=((HRESULT(WINAPI*)(void*,const GUID*,void**))(*(void***)env)[0])(env,&IID_env,&e2);
        printf("qi-env hr=%08lx ok=%d\n",(unsigned long)q,e2!=NULL);
    }
    return 0; }
static void *vt[4] = {(void*)qi,(void*)addref,(void*)rel,(void*)invoke};
typedef struct { void **lpVtbl; } H;
int main(void){
    setvbuf(stdout,NULL,_IONBF,0);
    HRESULT ci=CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    printf("coinit hr=%08lx\n",(unsigned long)ci);
    HMODULE h=LoadLibraryA("WebView2Loader.dll");
    printf("loader=%d\n",h!=0);
    if(!h) return 1;
    PFN_CreateEnv create=(PFN_CreateEnv)GetProcAddress(h,"CreateCoreWebView2EnvironmentWithOptions");
    printf("create=%d\n",create!=0);
    if(!create) return 1;
    H handler={vt};
    wchar_t exe[MAX_PATH] = {0};
    GetEnvironmentVariableW(L"WEBVIEW2_RUNTIME", exe, MAX_PATH);
    HRESULT hr=create(L"C:\\work-wv2\\udf", exe[0] ? exe : NULL, NULL, &handler);
    printf("create-env hr=%08lx\n",(unsigned long)hr);
    MSG msg; for (int i=0;i<50;i++){ while(PeekMessageW(&msg,NULL,0,0,PM_REMOVE)){TranslateMessage(&msg);DispatchMessageW(&msg);} Sleep(20);} 
    printf("done\n");
    return 0;
}
