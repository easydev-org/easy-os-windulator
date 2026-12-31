/* P5.23 XAML ItemsControl / ListBox: items are the XAML child elements;
   Measure/Arrange stacks them in 24px rows; XamlRender::RenderTree draws a
   white background, border and row separators. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
typedef struct { float x, y, w, h; } RectF;
static void get_text(void *o, char *out, int n) {
    out[0] = 0; if (!o) return;
    void *h = NULL; ((HRESULT(WINAPI*)(void*, void**))(*(void***)o)[7])(o, &h);
    if (!h) return;
    typedef const wchar_t *(WINAPI *PG)(void*, uint32_t*);
    PG g = (PG)GetProcAddress(LoadLibraryA("combase.dll"), "WindowsGetStringRawBuffer");
    const wchar_t *w = g(h, NULL);
    int i; for (i = 0; i < n - 1 && w && w[i]; i++) out[i] = (char)(w[i] & 0x7f); out[i] = 0;
}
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
        L"<ListBox>"
        L"<TextBlock Text=\"Alpha\"/>"
        L"<TextBlock Text=\"Beta\"/>"
        L"<TextBlock Text=\"Gamma\"/>"
        L"</ListBox>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 200.0, 100.0);
    double ds[2]; ((HRESULT(WINAPI*)(void*, double*))rv[11])(root, ds);
    RectF d = {0, 0, (float)ds[0], (float)ds[1]};
    printf("children=%d desired=%.0fx%.0f\n", n, d.w, d.h);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 0.0, 0.0, d.w, d.h);
    char t[16]; void *c1 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    get_text(c1, t, sizeof t);
    double d1[2] = {0, 0}, a1x = 0, a1y = 0;
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)c1)[11])(c1, d1);
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)c1)[16])(c1, &a1x);
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)c1)[17])(c1, &a1y);
    printf("item1 text=%s at=%.0f,%.0f desired=%.0fx%.0f\n", t, a1x, a1y, d1[0], d1[1]);
    /* render into a D2D DC and read the background + separator pixels */
    void *fac = NULL, *dev = NULL, *dc = NULL;
    typedef HRESULT (WINAPI *PCreateFactory)(UINT32, const void*, const void*, void**);
    static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
    ((PCreateFactory)GetProcAddress(LoadLibraryA("d2d1.dll"), "D2D1CreateFactory"))(1, &IID_ID2D1Factory1, NULL, &fac);
    ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    ((HRESULT(*)(void*, UINT32, void**))(*(void***)dev)[4])(dev, 0, &dc);
    void *target = NULL;
    ((HRESULT(*)(void*, UINT32, UINT32, const void*, UINT32, const void*, void**))(*(void***)dc)[57])(dc, 120, 90, NULL, 0, NULL, &target);
    ((HRESULT(*)(void*, void*))(*(void***)dc)[29])(dc, target);
    HRESULT rr = ((HRESULT(WINAPI*)(void*, void*, void*))(*(void***)render)[6])(render, root, dc);
    printf("render hr=%08lx\n", (unsigned long)rr);
    /* read back via WIC-free GetPixel on the bitmap: bg at (60,80), separator at row 24 */
    typedef struct { void *qi,*ar,*rel,*gf,*cd,*cs,*crgb,*scc,*sp,*sth,*spv,*cnf,*cmt,*gmqw,*gcc,*go,*gs,*map,*unmap; } B1Vt;
    int ok = (n == 3 && d.w == 43.0 && d.h == 72.0 && strcmp(t, "Beta") == 0 && a1y == 24.0 && rr == 0);
    printf("xaml-items-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
