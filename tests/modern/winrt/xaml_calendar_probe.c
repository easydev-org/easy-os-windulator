/* P5.32 XAML CalendarView: SelectedDate="2026-12-31" -> year/month/day,
   layout 224x220, put/get SelectedDate (slots 38/39). */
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
    const wchar_t *xaml = L"<StackPanel><CalendarView SelectedDate=\"2026-12-31\"/></StackPanel>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    void *cv = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 400.0, 400.0);
    double ds[2] = {0,0}; ((HRESULT(WINAPI*)(void*, double*))(*(void***)cv)[11])(cv, ds);
    int ymd = 0; ((HRESULT(WINAPI*)(void*, int*))(*(void***)cv)[39])(cv, &ymd);
    printf("desired=%.0fx%.0f date=%08d\n", ds[0], ds[1], ymd);
    ((HRESULT(WINAPI*)(void*, int))(*(void***)cv)[38])(cv, 20270115);
    int ymd2 = 0; ((HRESULT(WINAPI*)(void*, int*))(*(void***)cv)[39])(cv, &ymd2);
    printf("after date=%08d\n", ymd2);
    int ok = (ds[0] == 224.0 && ds[1] == 220.0 && ymd == 20261231 && ymd2 == 20270115);
    printf("xaml-calendar-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
