/* P5.21 XAML ThemeResource: ResourceDictionary statics (Get/Set), and
   Fill="{ThemeResource CustomFill}" on a Button resolves through the theme
   dictionary, so RenderTree paints the button with the theme color. */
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
    void *reader = NULL, *render = NULL, *res = NULL;
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlRender"), IID_ANY, &render);
    HRESULT hr = g_getFac(S(L"Microsoft.UI.Xaml.ResourceDictionary"), IID_ANY, &res);
    printf("res hr=%08lx ok=%d\n", (unsigned long)hr, res != NULL);
    if (!reader || !render || !res) return 1;
    void **rv = *(void***)res;
    unsigned accent = 0;
    ((HRESULT(WINAPI*)(void*, void*, unsigned*))rv[6])(res, S(L"SystemAccentColor"), &accent);
    printf("accent=%06x\n", accent);
    ((HRESULT(WINAPI*)(void*, void*, unsigned))rv[7])(res, S(L"CustomFill"), 0x336699u);
    const wchar_t *xaml = L"<StackPanel><Button Content=\"OK\" Fill=\"{ThemeResource CustomFill}\"/></StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    if (!root) { printf("load failed\n"); return 1; }
    void **wv = *(void***)root;
    ((void(WINAPI*)(void*, double, double))wv[9])(root, 100.0, 40.0);
    ((void(WINAPI*)(void*, double, double, double, double))wv[10])(root, 0.0, 0.0, 100.0, 40.0);
    typedef HRESULT (WINAPI *PCreateFactory)(UINT, const GUID*, const void*, void**);
    PCreateFactory pF = (PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory");
    void *fac = NULL; pF(1, &IID_ID2D1Factory1, NULL, &fac);
    void *dev = NULL; ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    Dc *dc = NULL; ((HRESULT(*)(Dev*, UINT, Dc**))(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    B1 *bmp = NULL;
    ((HRESULT(*)(Dc*, UINT, UINT, const void*, UINT, const void*, B1**))(*(void***)dc)[57])(dc, 100, 40, NULL, 0, NULL, &bmp);
    ((void(*)(Dc*, void*))(*(void***)dc)[78])(dc, bmp);
    hr = ((HRESULT(WINAPI*)(void*, void*, void*))(*(void***)render)[6])(render, root, dc);
    struct { unsigned *bits; unsigned pitch; } m = {0, 0};
    ((HRESULT(*)(B1*, UINT, void*))(*(void***)bmp)[17])(bmp, 0, &m);
    unsigned bg = px_at(m.bits, m.pitch, 90, 35);
    unsigned btn = px_at(m.bits, m.pitch, 25, 20);
    printf("accent=%06x bg=%06x btn=%06x\n", accent, bg, btn);
    int ok = (accent == 0x0078d7 && btn == 0x336699 && bg == 0xffffff);
    printf("xaml-theme-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
