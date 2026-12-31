/* P5.26 XAML state properties: Foreground (text color), IsEnabled (disabled
   control), SelectedIndex (ListBox selection) — attributes + vtable setters. */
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
        L"<TextBlock Text=\"Colored\" Foreground=\"#ff0000\"/>"
        L"<Button Content=\"Disabled\" IsEnabled=\"False\"/>"
        L"<ListBox SelectedIndex=\"1\"><TextBlock Text=\"One\"/><TextBlock Text=\"Two\"/></ListBox>"
        L"</StackPanel>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    void *tb = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *btn = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    void *lb = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 2);
    unsigned char en = 1; ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)btn)[31])(btn, &en);
    int sel = -1; ((HRESULT(WINAPI*)(void*, int*))(*(void***)lb)[33])(lb, &sel);
    printf("btn_enabled=%d lb_selected=%d\n", (int)en, sel);
    /* setters: enable button, select row 0 */
    ((HRESULT(WINAPI*)(void*, unsigned char))(*(void***)btn)[30])(btn, 1);
    ((HRESULT(WINAPI*)(void*, int))(*(void***)lb)[32])(lb, 0);
    unsigned char en2 = 0; int sel2 = -1;
    ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)btn)[31])(btn, &en2);
    ((HRESULT(WINAPI*)(void*, int*))(*(void***)lb)[33])(lb, &sel2);
    printf("after btn_enabled=%d lb_selected=%d\n", (int)en2, sel2);
    int ok = (en == 0 && sel == 1 && en2 == 1 && sel2 == 0);
    printf("xaml-state-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
