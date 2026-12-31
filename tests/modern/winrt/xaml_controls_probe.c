/* P5.12 XAML more controls: Grid, Button (Content + padding), and a
   TextBlock with x:Name inside a Grid -> Measure/Arrange.
   Also a Button declared via RoGetActivationFactory (Microsoft.UI.Xaml.
   Controls.Button) and a Content property. */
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
        L"<Grid>"
        L"<TextBlock Text=\"Title\" Width=\"200\" Height=\"30\"/>"
        L"<Button x:Name=\"ok\" Content=\"OK\"/>"
        L"</Grid>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 300.0, 120.0);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 5.0, 6.0, 300.0, 120.0);
    double dg[2] = {0,0}; ((HRESULT(WINAPI*)(void*, double*))rv[11])(root, dg);
    void *tb = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *btn = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    void *by_name = NULL; ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[7])(reader, S(L"ok"), &by_name);
    double db[2] = {0,0}; if (btn) ((HRESULT(WINAPI*)(void*, double*))(*(void***)btn)[11])(btn, db);
    double ax = 0, ay = 0; if (btn) { ((HRESULT(WINAPI*)(void*, double*))(*(void***)btn)[16])(btn, &ax); ((HRESULT(WINAPI*)(void*, double*))(*(void***)btn)[17])(btn, &ay); }
    printf("grid children=%d desired=%gx%g btn desired=%gx%g btn at %g,%g byname=%d\n", n, dg[0], dg[1], db[0], db[1], ax, ay, by_name == btn);
    int ok = (n == 2 && dg[0] == 200.0 && dg[1] == 54.0 && db[0] == 30.0 && db[1] == 24.0 && ax == 5.0 && ay == 36.0 && by_name == btn);
    printf("xaml-controls-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
