/* P5.14 XAML Toggle controls: CheckBox IsChecked + ToggleSwitch + get/put/
   Toggle slots (23/24/25). */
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
    HRESULT hr = g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    if (!reader) { printf("reader failed\n"); return 1; }
    const wchar_t *xaml =
        L"<StackPanel>"
        L"<CheckBox x:Name=\"c1\" Content=\"Accept\" IsChecked=\"true\"/>"
        L"<CheckBox x:Name=\"c2\" Content=\"Later\"/>"
        L"<ToggleSwitch x:Name=\"t1\" Content=\"On\"/>"
        L"</StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    void *c1 = NULL, *c2 = NULL, *t1 = NULL;
    ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[7])(reader, S(L"c1"), &c1);
    ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[7])(reader, S(L"c2"), &c2);
    ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[7])(reader, S(L"t1"), &t1);
    unsigned char v1 = 9, v2 = 9, v3 = 9;
    if (c1) ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)c1)[23])(c1, &v1);
    if (c2) ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)c2)[23])(c2, &v2);
    if (t1) ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)t1)[23])(t1, &v3);
    /* toggle c2 on, toggle t1 on, then toggle c1 off */
    if (c2) ((int(WINAPI*)(void*))(*(void***)c2)[25])(c2);
    if (t1) ((int(WINAPI*)(void*))(*(void***)t1)[25])(t1);
    if (c1) ((int(WINAPI*)(void*))(*(void***)c1)[25])(c1);
    unsigned char w1 = 9, w2 = 9, w3 = 9;
    if (c1) ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)c1)[23])(c1, &w1);
    if (c2) ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)c2)[23])(c2, &w2);
    if (t1) ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)t1)[23])(t1, &w3);
    double d[2] = {0, 0};
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 400.0, 200.0);
    if (c1) ((HRESULT(WINAPI*)(void*, double*))(*(void***)c1)[11])(c1, d);
    printf("children=%d init=%d/%d/%d after=%d/%d/%d c1_desired=%gx%g\n", n, v1, v2, v3, w1, w2, w3, d[0], d[1]);
    int ok = (n == 3 && v1 == 1 && v2 == 0 && v3 == 0 && w1 == 0 && w2 == 1 && w3 == 1 && d[0] == 58.0 && d[1] == 24.0);
    printf("xaml-toggle-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
