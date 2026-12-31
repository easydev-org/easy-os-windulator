/* P5.9 XAML markup + layout probe: RoGetActivationFactory(
   Microsoft.UI.Xaml.Markup.XamlReader) -> XamlReader.Load(xaml) parses a
   StackPanel with TextBlock children + a Border; then Measure/Arrange run
   the layout engine and DesiredSize/ActualWidth/Children are checked. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>

typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
typedef const wchar_t *(WINAPI *PFN_WindowsGetStringRawBuffer)(void*, uint32_t*);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create; static PFN_WindowsGetStringRawBuffer g_raw;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const wchar_t *R(void *h) { return h ? g_raw(h, NULL) : NULL; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    g_raw = (PFN_WindowsGetStringRawBuffer)GetProcAddress(cb, "WindowsGetStringRawBuffer");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }

    const wchar_t *xaml =
        L"<StackPanel>"
        L"<TextBlock Text=\"Hello\" Width=\"120\" Height=\"24\"/>"
        L"<TextBlock Text=\"World\"/>"
        L"<Border><TextBlock Text=\"!\"/></Border>"
        L"</StackPanel>";
    void *cls = S(L"Microsoft.UI.Xaml.Markup.XamlReader");
    void *reader = NULL;
    HRESULT hr = g_getFac(cls, IID_ANY, &reader);
    printf("xamlreader hr=%08lx ok=%d\n", (unsigned long)hr, reader != NULL);
    if (!reader) return 1;
    void *root = NULL;
    /* slot 6 = Load(HSTRING) */
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx ok=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int nkids = ((int(WINAPI*)(void*))rv[20])(root);
    /* Measure(120, 72); Arrange(10, 20, 120, 72) */
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 120.0, 72.0);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 10.0, 20.0, 120.0, 72.0);
    double ds[2] = {0, 0};
    ((HRESULT(WINAPI*)(void*, double*))rv[11])(root, ds);
    printf("stack children=%d desired=%gx%g\n", nkids, ds[0], ds[1]);
    void *c0 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *c1 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    void *c2 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 2);
    double ax = 0, ay = 0, bx = 0, by = 0;
    if (c0) { ((HRESULT(WINAPI*)(void*, double*))(*(void***)c0)[16])(c0, &ax); ((HRESULT(WINAPI*)(void*, double*))(*(void***)c0)[17])(c0, &ay); }
    if (c1) { ((HRESULT(WINAPI*)(void*, double*))(*(void***)c1)[16])(c1, &bx); ((HRESULT(WINAPI*)(void*, double*))(*(void***)c1)[17])(c1, &by); }
    printf("child0 at %g,%g child1 at %g,%g\n", ax, ay, bx, by);
    char tb[64] = {0};
    if (c0) { void *h = NULL; HRESULT hh = ((HRESULT(WINAPI*)(void*, void**))(*(void***)c0)[7])(c0, &h); const wchar_t *w = R(h); if (w) { int i; for (i = 0; i < 63 && w[i]; i++) tb[i] = (char)(w[i] & 0x7f); tb[i] = 0; } (void)hh; }
    double d0[2] = {0, 0}; if (c0) ((HRESULT(WINAPI*)(void*, double*))(*(void***)c0)[11])(c0, d0);
    printf("child0 desired=%gx%g text=%s border-kids=%d\n", d0[0], d0[1], tb, c2 ? ((int(WINAPI*)(void*))(*(void***)c2)[20])(c2) : -1);
    int ok = (nkids == 3 && ds[0] == 120.0 && ds[1] == 72.0 && ax == 10.0 && ay == 20.0 && bx == 10.0 && by == 44.0 && strcmp(tb, "Hello") == 0);
    printf("xaml-layout-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
