/* P5.10 XAML styles + x:Name: XamlReader.Load parses a StackPanel with a
   <Style TargetType="TextBlock"> style (Setter Width/Height), a keyed
   StaticResource style (Text), and x:Name elements; XamlReader.FindName
   returns the named elements and Measure reports style-driven desired sizes. */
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
    printf("reader=%d\n", reader != NULL);
    if (!reader) return 1;
    const wchar_t *xaml =
        L"<StackPanel>"
        L"<Style TargetType=\"TextBlock\"><Setter Property=\"Width\" Value=\"100\"/><Setter Property=\"Height\" Value=\"20\"/></Style>"
        L"<Style TargetType=\"TextBlock\" x:Key=\"Big\"><Setter Property=\"Text\" Value=\"Styled\"/></Style>"
        L"<TextBlock x:Name=\"a\" Text=\"Hi\"/>"
        L"<TextBlock x:Name=\"b\" Style=\"{StaticResource Big}\"/>"
        L"</StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 200.0, 100.0);
    void *a = NULL, *b = NULL;
    ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[7])(reader, S(L"a"), &a);
    ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[7])(reader, S(L"b"), &b);
    double da[2] = {0,0}, db[2] = {0,0};
    if (a) ((HRESULT(WINAPI*)(void*, double*))(*(void***)a)[11])(a, da);
    if (b) ((HRESULT(WINAPI*)(void*, double*))(*(void***)b)[11])(b, db);
    /* b's keyed style sets Text="Styled": get_text slot 7 returns HSTRING */
    char tb[32] = {0};
    if (b) { void *h = NULL; ((HRESULT(WINAPI*)(void*, void**))(*(void***)b)[7])(b, &h); if (h) { typedef const wchar_t *(WINAPI *PG)(void*, uint32_t*); PG g = (PG)GetProcAddress(cb, "WindowsGetStringRawBuffer"); const wchar_t *w = g(h, NULL); for (int i = 0; i < 31 && w && w[i]; i++) tb[i] = (char)(w[i] & 0x7f); } }
    printf("children=%d a=%d b=%d desired_a=%gx%g desired_b=%gx%g text_b=%s\n", n, a != NULL, b != NULL, da[0], da[1], db[0], db[1], tb);
    int ok = (n == 2 && a && b && da[0] == 100.0 && da[1] == 20.0 && db[0] == 100.0 && db[1] == 20.0 && strcmp(tb, "Styled") == 0);
    printf("xaml-style-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
