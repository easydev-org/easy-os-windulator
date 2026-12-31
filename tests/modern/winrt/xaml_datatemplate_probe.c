/* P5.24 XAML ItemsControl + DataTemplate: <ListBox ItemTemplate="...">
   with child items (TextBlocks whose Text is the item data) instantiates the
   template per item; {Binding Name}/{x:Bind Name} in the template resolves to
   each item's text. */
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
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    if (!reader) { printf("reader failed\n"); return 1; }
    const wchar_t *xaml =
        L"<ListBox ItemTemplate=\"&lt;Border&gt;&lt;TextBlock Text=&quot;{Binding Name}&quot;/&gt;&lt;/Border&gt;\">"
        L"<TextBlock Text=\"Alpha\"/>"
        L"<TextBlock Text=\"Beta\"/>"
        L"</ListBox>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    void *i0 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *i1 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    /* each item is a Border -> TextBlock */
    int b0kids = i0 ? ((int(WINAPI*)(void*))(*(void***)i0)[20])(i0) : -1;
    void *t0 = (i0 && b0kids > 0) ? ((void*(WINAPI*)(void*, unsigned))(*(void***)i0)[21])(i0, 0) : NULL;
    void *t1 = (i1 && b0kids > 0) ? ((void*(WINAPI*)(void*, unsigned))(*(void***)i1)[21])(i1, 0) : NULL;
    char s0[32], s1[32];
    get_text(t0, s0, sizeof s0); get_text(t1, s1, sizeof s1);
    printf("children=%d item0=%s item1=%s border_kids=%d\n", n, s0, s1, b0kids);
    /* Measure/Arrange: each instantiated Border (text width+16, height 16+16) rows */
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 200.0, 100.0);
    double ds[2] = {0, 0}; ((HRESULT(WINAPI*)(void*, double*))rv[11])(root, ds);
    printf("desired=%gx%g\n", ds[0], ds[1]);
    int ok = (n == 2 && b0kids == 1 && strcmp(s0, "Alpha") == 0 && strcmp(s1, "Beta") == 0);
    printf("xaml-datatemplate-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
