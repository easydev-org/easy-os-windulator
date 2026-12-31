/* P5.11 XAML {Binding}: DataContext="Name=Alice;Role=Admin" on a StackPanel,
   TextBlock Text="{Binding Name}" resolves to Alice; a nested Border with
   BindingContext="Name=Bob" overrides for its child. */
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
        L"<StackPanel BindingContext=\"Name=Alice;Role=Admin\">"
        L"<TextBlock Text=\"{Binding Name}\"/>"
        L"<TextBlock Text=\"{Binding Role}\"/>"
        L"<Border BindingContext=\"Name=Bob\"><TextBlock Text=\"{Binding Name}\"/></Border>"
        L"</StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    void *c0 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *c1 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    void *c2 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 2);
    void *c3 = c2 ? ((void*(WINAPI*)(void*, unsigned))(*(void***)c2)[21])(c2, 0) : NULL;
    char t0[32], t1[32], t3[32];
    get_text(c0, t0, sizeof t0); get_text(c1, t1, sizeof t1); get_text(c3, t3, sizeof t3);
    printf("children=%d t0=%s t1=%s nested=%s\n", n, t0, t1, t3);
    int ok = (n == 3 && strcmp(t0, "Alice") == 0 && strcmp(t1, "Admin") == 0 && strcmp(t3, "Bob") == 0);
    printf("xaml-binding-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
