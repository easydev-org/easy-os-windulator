/* P5.8 WinUI 3 (Microsoft.UI.Xaml) minimal runtime-class probe:
   RoGetActivationFactory(Application) -> IApplicationStatics::Start(callback)
   (the callback invokes the app's OnLaunched), DispatcherQueue statics
   GetForCurrentThread -> TryEnqueue(handler) (invoked synchronously),
   DispatcherQueueController::CreateOnCurrentThread, Window::Title/Content
   (Microsoft.UI.Xaml.Controls.TextBlock), Activate/Close. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>

typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
typedef const wchar_t *(WINAPI *PFN_WindowsGetStringRawBuffer)(void*, uint32_t*);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create; static PFN_WindowsGetStringRawBuffer g_raw;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const wchar_t *R(void *h) { return h ? g_raw(h, NULL) : L""; }
typedef struct { void *i[10]; } Vt; typedef struct { Vt *vt; } Obj;

/* ApplicationInitializationCallback: IUnknown(0-2) + Invoke(params@3) */
static int app_started = 0;
static HRESULT WINAPI aic_qi(void *t, const void *r, void **p) { (void)r; *p = t; return 0; }
static uint32_t WINAPI aic_ar(void *t) { (void)t; return 2; }
static uint32_t WINAPI aic_rel(void *t) { (void)t; return 1; }
static HRESULT WINAPI aic_invoke(void *t, void *params) { (void)t; (void)params; app_started = 1; return 0; }
static void *aic_vt[4] = { (void*)aic_qi, (void*)aic_ar, (void*)aic_rel, (void*)aic_invoke };
typedef struct { void **vt; } Delegate;
static Delegate aic = { aic_vt };

/* DispatcherQueueHandler: IUnknown(0-2) + Invoke()@3 */
static int dq_ran = 0;
static HRESULT WINAPI dqh_qi(void *t, const void *r, void **p) { (void)r; *p = t; return 0; }
static uint32_t WINAPI dqh_ar(void *t) { (void)t; return 2; }
static uint32_t WINAPI dqh_rel(void *t) { (void)t; return 1; }
static HRESULT WINAPI dqh_invoke(void *t) { (void)t; dq_ran++; return 0; }
static void *dqh_vt[4] = { (void*)dqh_qi, (void*)dqh_ar, (void*)dqh_rel, (void*)dqh_invoke };
static Delegate dqh = { dqh_vt };

static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};

static void **fac(const wchar_t *name, const unsigned char *iid) {
    void *cls = S(name); Obj *f = NULL;
    HRESULT hr = g_getFac(cls, iid, (void**)&f);
    if (FAILED(hr) || !f) return NULL;
    return (void**)f->vt;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    g_raw = (PFN_WindowsGetStringRawBuffer)GetProcAddress(cb, "WindowsGetStringRawBuffer");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }

    /* Application statics: slot 6 = Start(callback, context) */
    void **app = fac(L"Microsoft.UI.Xaml.Application", IID_ANY);
    int started = 0;
    if (app) {
        HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void*))app[6])(app, &aic, NULL);
        started = SUCCEEDED(hr);
    }
    printf("app fac=%d start=%d cb=%d\n", app != NULL, started, app_started);

    /* DispatcherQueue statics: slot 6 = GetForCurrentThread(out), 7 = TryEnqueue */
    void **dqs = fac(L"Microsoft.UI.Dispatching.DispatcherQueue", IID_ANY);
    Obj *dq = NULL;
    if (dqs) ((HRESULT(WINAPI*)(void*, Obj**))dqs[6])(dqs, &dq);
    int enq = 0;
    if (dq) enq = ((int(WINAPI*)(void*, void*))((void**)dq->vt)[6])(dq, &dqh);
    printf("dispatcher statics=%d dq=%d enqueue=%d ran=%d\n", dqs != NULL, dq != NULL, enq, dq_ran);

    /* DispatcherQueueController: slot 6 = CreateOnCurrentThread(out) */
    void **dqc = fac(L"Microsoft.UI.Dispatching.DispatcherQueueController", IID_ANY);
    Obj *ctrl = NULL;
    if (dqc) ((HRESULT(WINAPI*)(void*, Obj**))dqc[6])(dqc, &ctrl);
    printf("controller fac=%d ok=%d\n", dqc != NULL, ctrl != NULL);

    /* Window: activate via RoActivateInstance-like path: use Window statics
       slot 6 = get_Current, else create via the class factory if exposed. */
    void **wins = fac(L"Microsoft.UI.Xaml.Window", IID_ANY);
    Obj *win = NULL;
    if (wins) ((HRESULT(WINAPI*)(void*, Obj**))wins[6])(wins, &win);
    if (!win) { printf("window fac=%d win=0\n", wins != NULL); return 0; }
    void **wv = (void**)win->vt;
    /* IWindow: Title get@6/put@7, Content get@8/put@9, Bounds@10, Visible@11,
       Activate@14, Close@15, Closed@16 */
    HRESULT ht = ((HRESULT(WINAPI*)(void*, void*))wv[7])(win, S(L"WinUI 3 Hello"));
    void *title = NULL; ((HRESULT(WINAPI*)(void*, void**))wv[6])(win, &title);
    /* TextBlock element via RoGetActivationFactory with its own IID (accepted) */
    void **tb = fac(L"Microsoft.UI.Xaml.Controls.TextBlock", IID_ANY);
    printf("window title=%ls hr=%08lx textblock=%d\n", title ? R(title) : L"", (unsigned long)ht, tb != NULL);
    if (tb) ((HRESULT(WINAPI*)(void*, void*))wv[9])(win, tb);
    ((HRESULT(WINAPI*)(void*))wv[14])(win);  /* Activate */
    unsigned char vis = 0; ((HRESULT(WINAPI*)(void*, unsigned char*))wv[11])(win, &vis);
    ((HRESULT(WINAPI*)(void*))wv[15])(win);  /* Close */
    printf("window activated=%d closed=1\n", vis);
    printf("winui3-probe-done\n");
    return (app && started && app_started && dqs && dq && enq && dq_ran && dqc && ctrl && wins && win && tb && vis) ? 0 : 1;
}
