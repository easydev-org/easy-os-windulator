/* P5.16 XAML Composition island: Window get_Island (slot 26) returns a
   compositor island; island slot 3 get_Device and slot 4 get_RootVisual
   lazily create a DComp device + root visual; get_Island twice returns the
   same island; the root visual accepts SetContent/SetOffsetX/Y through the
   normal IDCompositionVisual vtable; the device returns a target for a real
   hwnd (CreateTargetForHwnd slot 6) and SetRoot (slot 3) + Commit (slot 3). */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoActivateInstance)(void *cls, void **out);
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoActivateInstance g_act; static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll");
    g_act = (PFN_RoActivateInstance)GetProcAddress(cb, "RoActivateInstance");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }
    void *win = NULL;
    HRESULT hr = g_act(S(L"Microsoft.UI.Xaml.Window"), &win);
    printf("window hr=%08lx ok=%d\n", (unsigned long)hr, win != NULL);
    if (!win) return 1;
    void **wv = *(void***)win;
    /* window put_Hwnd slot 29 */
    HWND hw = CreateWindowExW(0, L"STATIC", L"island", WS_OVERLAPPEDWINDOW, 40, 40, 160, 120, NULL, NULL, NULL, NULL);
    ((int(WINAPI*)(void*, unsigned long long))wv[29])(win, (unsigned long long)(ULONG_PTR)hw);
    void *isl = NULL, *isl2 = NULL;
    HRESULT h1 = ((HRESULT(WINAPI*)(void*, void**))wv[26])(win, &isl);
    ((HRESULT(WINAPI*)(void*, void**))wv[26])(win, &isl2);
    printf("island hr=%08lx ok=%d same=%d\n", (unsigned long)h1, isl != NULL, isl == isl2);
    if (!isl) return 1;
    void **iv = *(void***)isl;
    void *dev = NULL, *root = NULL;
    HRESULT h2 = ((HRESULT(WINAPI*)(void*, void**))iv[3])(isl, &dev);
    HRESULT h3 = ((HRESULT(WINAPI*)(void*, void**))iv[4])(isl, &root);
    printf("device=%d (hr=%08lx) root=%d (hr=%08lx)\n", dev != NULL, (unsigned long)h2, root != NULL, (unsigned long)h3);
    if (!dev || !root) return 1;
    /* root visual: SetOffsetX(slot 3)/SetOffsetY(4), Put_Offset ops via vtable */
    HRESULT h4 = ((HRESULT(WINAPI*)(void*, float))(*(void***)root)[3])(root, 8.0f);
    printf("set-offset hr=%08lx\n", (unsigned long)h4);
    /* device: CreateTargetForHwnd(slot 6), target SetRoot(slot 3), device Commit(slot 3) */
    void *tgt = NULL;
    HRESULT h5 = ((HRESULT(WINAPI*)(void*, unsigned long long, int, void**))(*(void***)dev)[6])(dev, (unsigned long long)(ULONG_PTR)hw, 0, &tgt);
    HRESULT h6 = tgt ? ((HRESULT(WINAPI*)(void*, void*))(*(void***)tgt)[3])(tgt, root) : E_FAIL;
    HRESULT h7 = ((HRESULT(WINAPI*)(void*))(*(void***)dev)[3])(dev);
    printf("target=%d set-root=%08lx commit=%08lx\n", tgt != NULL, (unsigned long)h6, (unsigned long)h7);
    int ok = (h1 == 0 && isl && isl == isl2 && dev && root && h4 == 0 && tgt && h6 == 0 && h7 == 0);
    printf("xaml-island-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
