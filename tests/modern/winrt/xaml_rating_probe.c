/* P5.31 XAML RatingControl: 5 stars of 20px (desired 100x20), Value 0..5
   via Value attr and put/get Value (slots 34/35). */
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
    const wchar_t *xaml = L"<StackPanel><RatingControl Value=\"3\"/></StackPanel>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    void *rc = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 300.0, 100.0);
    double ds[2] = {0,0}; ((HRESULT(WINAPI*)(void*, double*))(*(void***)rc)[11])(rc, ds);
    double val = -1; ((HRESULT(WINAPI*)(void*, double*))(*(void***)rc)[35])(rc, &val);
    printf("desired=%.0fx%.0f value=%.0f\n", ds[0], ds[1], val);
    ((HRESULT(WINAPI*)(void*, double))(*(void***)rc)[34])(rc, 4.0);
    double val2 = -1; ((HRESULT(WINAPI*)(void*, double*))(*(void***)rc)[35])(rc, &val2);
    printf("after value=%.0f\n", val2);
    int ok = (ds[0] == 100.0 && ds[1] == 20.0 && val == 3.0 && val2 == 4.0);
    printf("xaml-rating-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
