/* P5.33 XAML Expander: Header + IsExpanded (attr + slots 40/41), header row
   32px + content when expanded. */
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
        L"<StackPanel>"
        L"<Expander Header=\"Details\"><TextBlock Text=\"Body\" Width=\"80\" Height=\"20\"/></Expander>"
        L"<Expander Header=\"Open\" IsExpanded=\"True\"><TextBlock Text=\"Shown\" Width=\"100\" Height=\"24\"/></Expander>"
        L"</StackPanel>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    void *e0 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *e1 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 300.0, 300.0);
    double d0[2] = {0,0}, d1[2] = {0,0};
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)e0)[11])(e0, d0);
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)e1)[11])(e1, d1);
    unsigned char x0 = 9, x1 = 9;
    ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)e0)[41])(e0, &x0);
    ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)e1)[41])(e1, &x1);
    printf("e0=%.0fx%.0f exp=%d e1=%.0fx%.0f exp=%d\n", d0[0], d0[1], (int)x0, d1[0], d1[1], (int)x1);
    ((HRESULT(WINAPI*)(void*, unsigned char))(*(void***)e0)[40])(e0, 1);
    unsigned char x0b = 0; ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)e0)[41])(e0, &x0b);
    printf("after exp=%d\n", (int)x0b);
    int ok = (d0[0] == 81.0 && d0[1] == 32.0 && x0 == 0 && d1[0] == 108.0 && d1[1] == 56.0 && x1 == 1 && x0b == 1);
    printf("xaml-expander-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
