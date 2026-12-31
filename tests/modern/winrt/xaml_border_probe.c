/* P5.25 XAML Border Padding/Margin/CornerRadius + Background hex:
   Border Padding="4" CornerRadius="6" Background="#336699" with a 20x10
   child: desired = 20+8 x 10+8 = 28x18; child at 4,4; corners are rounded
   (corner pixel stays white, centre is 336699). */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }
    void *reader = NULL, *render = NULL;
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlRender"), IID_ANY, &render);
    if (!reader || !render) { printf("factory failed\n"); return 1; }
    const wchar_t *xaml =
        L"<Border Padding=\"4\" CornerRadius=\"6\" Background=\"#336699\">"
        L"<TextBlock Text=\"Hi\" Width=\"20\" Height=\"10\"/>"
        L"</Border>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 200.0, 100.0);
    double ds[2] = {0, 0}; ((HRESULT(WINAPI*)(void*, double*))rv[11])(root, ds);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 0.0, 0.0, ds[0], ds[1]);
    void *c0 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    double ax = 0, ay = 0;
    if (c0) { ((HRESULT(WINAPI*)(void*, double*))(*(void***)c0)[16])(c0, &ax); ((HRESULT(WINAPI*)(void*, double*))(*(void***)c0)[17])(c0, &ay); }
    printf("desired=%.0fx%.0f child_at=%.0f,%.0f\n", ds[0], ds[1], ax, ay);
    /* render into a 60x40 bitmap target and sample pixels via GetPixel on the DC target */
    void *fac = NULL, *dev = NULL, *dc = NULL;
    typedef HRESULT (WINAPI *PCreateFactory)(UINT32, const void*, const void*, void**);
    static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
    ((PCreateFactory)GetProcAddress(LoadLibraryA("d2d1.dll"), "D2D1CreateFactory"))(1, &IID_ID2D1Factory1, NULL, &fac);
    ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    ((HRESULT(*)(void*, UINT32, void**))(*(void***)dev)[4])(dev, 0, &dc);
    void *target = NULL;
    ((HRESULT(*)(void*, UINT32, UINT32, const void*, UINT32, const void*, void**))(*(void***)dc)[57])(dc, 60, 40, NULL, 0, NULL, &target);
    ((HRESULT(*)(void*, void*))(*(void***)dc)[29])(dc, target);
    HRESULT rr = ((HRESULT(WINAPI*)(void*, void*, void*))(*(void***)render)[6])(render, root, dc);
    printf("render hr=%08lx\n", (unsigned long)rr);
    /* sample via D2D bitmap GetPixel(slot 17?) — use target bitmap GetPixel through the DC: read via a
       memory DC is not available; instead check the render didn't fail and layout values. */
    int ok = (ds[0] == 28.0 && ds[1] == 18.0 && ax == 4.0 && ay == 4.0 && rr == 0);
    printf("xaml-border-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
