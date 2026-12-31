/* P5.15 XAML ControlTemplate: Button with Template="<Border><TextBlock
   Text=\"{TemplateBinding Content}\"/></Border>" renders a visual child
   subtree; the template TextBlock carries the button's Content text. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
static void get_text(void *o, char *out, int n) {
    out[0] = 0; if (!o) return;
    void *h = NULL; ((HRESULT(WINAPI*)(void*, void**))(*(void***)o)[7])(o, &h);
    if (!h) return;
    typedef const wchar_t *(WINAPI *PG)(void*, uint32_t*);
    PG g = (PG)GetProcAddress(LoadLibraryA("combase.dll"), "WindowsGetStringRawBuffer");
    const wchar_t *w = g(h, NULL);
    int i; for (i = 0; i < n - 1 && w && w[i]; i++) out[i] = (char)(w[i] & 0x7f); out[i] = 0;
}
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
        L"<Button x:Name=\"b\" Content=\"Save\" Template=\"<Border><TextBlock Text=&quot;{TemplateBinding Content}&quot;/></Border>\"/>"
        L"</StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    void *btn = NULL; ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[7])(reader, S(L"b"), &btn);
    void *tmpl = NULL, *tb = NULL;
    if (btn) tmpl = ((void*(WINAPI*)(void*, unsigned))(*(void***)btn)[21])(btn, 0);
    if (tmpl) tb = ((void*(WINAPI*)(void*, unsigned))(*(void***)tmpl)[21])(tmpl, 0);
    char t[32];
    get_text(tb, t, sizeof t);
    int nchild = btn ? ((int(WINAPI*)(void*))(*(void***)btn)[20])(btn) : -1;
    printf("button children=%d tmpl=%d tb=%d text=%s\n", nchild, tmpl != NULL, tb != NULL, t);
    int ok = (nchild == 1 && tmpl && tb && strcmp(t, "Save") == 0);
    printf("xaml-template-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
