/* P5.22 XAML TwoWay binding: a TextBox with Text="{Binding Name, Mode=TwoWay}"
   under a StackPanel DataContext="Name=Alice"; a TextBlock binds {Binding Name}.
   Loading resolves both to Alice; setting TextBox.Text = "Bob" (put_Text)
   pushes the value back into the DataContext and re-resolves the TextBlock. */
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
        L"<StackPanel DataContext=\"Name=Alice\">"
        L"<TextBox Text=\"{Binding Name, Mode=TwoWay}\"/>"
        L"<TextBlock Text=\"{Binding Name}\"/>"
        L"</StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    if (!root) { printf("load failed hr=%08lx\n", (unsigned long)hr); return 1; }
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    void *tb = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *tx = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    char a0[32], a1[32];
    get_text(tb, a0, sizeof a0); get_text(tx, a1, sizeof a1);
    printf("children=%d init textbox=%s textblock=%s\n", n, a0, a1);
    /* TwoWay update: set the TextBox text via put_Text (slot 19). */
    void **tv = *(void***)tb;
    ((HRESULT(WINAPI*)(void*, void*))tv[19])(tb, S(L"Bob"));
    char b0[32], b1[32];
    get_text(tb, b0, sizeof b0); get_text(tx, b1, sizeof b1);
    printf("after textbox=%s textblock=%s\n", b0, b1);
    int ok = (n == 2 && strcmp(a0, "Alice") == 0 && strcmp(a1, "Alice") == 0
              && strcmp(b0, "Bob") == 0 && strcmp(b1, "Bob") == 0);
    printf("xaml-twoway-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
