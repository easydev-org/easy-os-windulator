/* P5.18 XAML visual renderer: XamlReader.Load a StackPanel (TextBlock "Hi" +
   Button "OK") -> Measure/Arrange -> D2D1 bitmap 120x80 -> XamlRender::
   RenderTree(root, dc) rasterizes: white background, Button fill 0xE0E0E0
   + border, text pixels black.  Map + inspect the bitmap. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
typedef struct { void *qi,*ar,*rel,*gf; void *m[100]; } DcVt; typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DevVt; typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf; void *m[40]; } B1Vt; typedef struct { B1Vt *vt; } B1;
static unsigned px_at(unsigned *bits, unsigned pitch, int x, int y) { return bits[y * (pitch / 4) + x] & 0xffffff; }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll"), d2d = LoadLibraryA("d2d1.dll");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }
    void *reader = NULL, *render = NULL;
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    HRESULT hr = g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlRender"), IID_ANY, &render);
    printf("render hr=%08lx ok=%d\n", (unsigned long)hr, render != NULL);
    if (!reader || !render) return 1;
    const wchar_t *xaml = L"<StackPanel><TextBlock Text=\"Hi\"/><Button Content=\"OK\"/></StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    if (!root) { printf("load failed\n"); return 1; }
    void **rv = *(void***)root;
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 120.0, 80.0);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 0.0, 0.0, 120.0, 80.0);
    /* D2D factory1 -> device -> devctx -> bitmap1 120x80 */
    typedef HRESULT (WINAPI *PCreateFactory)(UINT, const GUID*, const void*, void**);
    PCreateFactory pF = (PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory");
    void *fac = NULL; pF(1, &IID_ID2D1Factory1, NULL, &fac);
    void *dev = NULL; ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    Dc *dc = NULL; ((HRESULT(*)(Dev*, UINT, Dc**))(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    B1 *bmp = NULL;
    ((HRESULT(*)(Dc*, UINT, UINT, const void*, UINT, const void*, B1**))(*(void***)dc)[57])(dc, 120, 80, NULL, 0, NULL, &bmp);
    ((void(*)(Dc*, void*))(*(void***)dc)[78])(dc, bmp);
    /* render: XamlRender slot 6 = RenderTree(root, dc) */
    hr = ((HRESULT(WINAPI*)(void*, void*, void*))(*(void***)render)[6])(render, root, dc);
    printf("render hr=%08lx\n", (unsigned long)hr);
    struct { unsigned *bits; unsigned pitch; } m = {0, 0};
    ((HRESULT(*)(B1*, UINT, void*))(*(void***)bmp)[17])(bmp, 0, &m);
    unsigned bg = px_at(m.bits, m.pitch, 110, 70);
    unsigned btn = px_at(m.bits, m.pitch, 4, 30);       /* inside button (0..30 x 16..40) */
    unsigned txt = 0;
    for (int y = 2; y < 16; y++) for (int x = 2; x < 16; x++) { unsigned p = px_at(m.bits, m.pitch, x, y); if (p != 0xffffff) txt = p; }
    printf("bg=%06x btn=%06x txt=%06x\n", bg, btn, txt);
    int ok = (hr == 0 && bg == 0xffffff && btn == 0xe0e0e0 && txt != 0xffffff);
    printf("xaml-render-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
