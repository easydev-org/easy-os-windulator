/* P7.3 WebView2 controller probe: creates a real Edge WebView2 environment
   (fixed version runtime via WEBVIEW2_RUNTIME), adds Ref on the environment,
   queries get_BrowserVersionString, then calls CreateCoreWebView2Controller
   with a real HWND and pumps messages for the controller completion handler. */
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
typedef HRESULT (WINAPI *PFN_CreateEnv)(LPCWSTR, LPCWSTR, void*, void*);
static void *g_env = NULL;
static HRESULT __stdcall qi(void *t, const GUID *r, void **o){ *o=t; return 0; }
static ULONG __stdcall addref(void *t){ return 1; }
static ULONG __stdcall rel(void *t){ return 1; }
static HRESULT __stdcall invoke(void *t, HRESULT hr, void *env){
    printf("handler hr=%08lx env=%p tid=%lu\n",(unsigned long)hr,env,GetCurrentThreadId());
    if (env) { typedef unsigned long (WINAPI *PAddRef)(void*); ((PAddRef)(*(void***)env)[1])(env); }
    g_env=env; return 0; }
static void *g_ctl = 0; static HRESULT g_ctlhr = 0;
static HRESULT __stdcall invoke_ctl(void *t, HRESULT hr, void *ctl){ printf("ctl-handler hr=%08lx ctl=%p\n",(unsigned long)hr,ctl); g_ctlhr=hr; g_ctl=ctl; return 0; }
static void *vt[4] = {(void*)qi,(void*)addref,(void*)rel,(void*)invoke};
static void *vtc[4] = {(void*)qi,(void*)addref,(void*)rel,(void*)invoke_ctl};
typedef struct { void **lpVtbl; } H;
int main(void){
    setvbuf(stdout,NULL,_IONBF,0);
    CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    HMODULE h=LoadLibraryA("WebView2Loader.dll");
    PFN_CreateEnv create=(PFN_CreateEnv)GetProcAddress(h,"CreateCoreWebView2EnvironmentWithOptions");
    H handler={vt};
    HRESULT hr=create(L"C:\\work-wv2\\udf", L"C:\\work-wv2\\Microsoft.WebView2.FixedVersionRuntime.159.0.4402.78.x64", NULL, &handler);
    printf("create-env hr=%08lx\n",(unsigned long)hr);
    MSG msg; for (int i=0;i<100 && !g_env;i++){ while(PeekMessageW(&msg,NULL,0,0,PM_REMOVE)){TranslateMessage(&msg);DispatchMessageW(&msg);} Sleep(20);} 
    if (!g_env) { printf("no env\n"); return 0; }
    printf("main tid=%lu; env=%p vtable=%p slots:", GetCurrentThreadId(), g_env, *(void***)g_env);
    for (int i=0;i<7;i++) printf(" %p", (*(void***)g_env)[i]);
    printf("\n");
    wchar_t *ver=NULL;
    typedef HRESULT (WINAPI *PGV)(void*, wchar_t**);
    HRESULT hr2=((PGV)(*(void***)g_env)[5])(g_env,&ver);
    printf("get-version hr=%08lx\n",(unsigned long)hr2);
    if (ver) { printf("version=%ls\n", ver); CoTaskMemFree(ver); }
    /* CreateCoreWebView2Controller with a real HWND */
    WNDCLASSEXW wc; memset(&wc,0,sizeof wc); wc.cbSize=sizeof wc; wc.lpfnWndProc=DefWindowProcW; wc.hInstance=GetModuleHandleW(NULL); wc.lpszClassName=L"Wv2Ctl";
    RegisterClassExW(&wc);
    HWND hw=CreateWindowExW(0,L"Wv2Ctl",L"ctl",WS_OVERLAPPEDWINDOW,10,10,400,300,NULL,NULL,wc.hInstance,NULL);
    ShowWindow(hw,SW_SHOW);
    H ch={vtc};
    typedef HRESULT (WINAPI *PCC)(void*, HWND, void*);
    HRESULT hr3=((PCC)(*(void***)g_env)[3])(g_env, hw, &ch);
    printf("create-ctl hr=%08lx\n",(unsigned long)hr3);
    for (int i=0;i<500 && !g_ctl;i++){ while(PeekMessageW(&msg,NULL,0,0,PM_REMOVE)){TranslateMessage(&msg);DispatchMessageW(&msg);} Sleep(20);}
    printf("ctl=%p ctlhr=%08lx\n", g_ctl, (unsigned long)g_ctlhr);
    if (g_ctl) {
        void **cv = *(void***)g_ctl;
        printf("ctl vtable slots: %p %p %p %p %p %p\n", cv[3], cv[4], cv[5], cv[6], cv[7], cv[8]);
        /* ICoreWebView2Controller::get_IsVisible is slot 5 (after IUnknown 0-2, put_IsVisible 3?, get_IsVisible 4?) */
    }
    return 0;
}
