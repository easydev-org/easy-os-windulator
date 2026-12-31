/* P5.30 XAML Flyout/MenuFlyout: IsOpen attr + put/get IsOpen (slots 36/37),
   layout = items stacked with 8px padding, 24px rows. */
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
    void *reader = NULL;
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    if (!reader) { printf("reader failed\n"); return 1; }
    const wchar_t *xaml =
        L"<Flyout IsOpen=\"True\" Placement=\"Bottom\">"
        L"<TextBlock Text=\"Open\"/>"
        L"<TextBlock Text=\"Save As\"/>"
        L"</Flyout>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 300.0, 200.0);
    double ds[2] = {0,0}; ((HRESULT(WINAPI*)(void*, double*))rv[11])(root, ds);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 20.0, 30.0, ds[0], ds[1]);
    void *c0 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    double ax = 0, ay = 0;
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)c0)[16])(c0, &ax);
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)c0)[17])(c0, &ay);
    unsigned char op = 0; ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)root)[37])(root, &op);
    printf("children=%d desired=%.0fx%.0f item0=%.0f,%.0f open=%d\n", n, ds[0], ds[1], ax, ay, (int)op);
    ((HRESULT(WINAPI*)(void*, unsigned char))(*(void***)root)[36])(root, 0);
    unsigned char op2 = 1; ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)root)[37])(root, &op2);
    printf("after open=%d\n", (int)op2);
    int ok = (n == 2 && ds[0] == 65.0 && ds[1] == 64.0 && ax == 28.0 && ay == 38.0 && op == 1 && op2 == 0);
    printf("xaml-flyout-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
