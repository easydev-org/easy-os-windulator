/* P5.28 XAML TextBox extras: PlaceholderText (empty text), AcceptsReturn
   multiline height, RadioButton maps to the check control. */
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
        L"<TextBox PlaceholderText=\"Type here\"/>"
        L"<TextBox AcceptsReturn=\"True\">"
        L"<TextBox.Text>a\nb\nc</TextBox.Text>"
        L"</TextBox>"
        L"<RadioButton Content=\"Pick\" IsChecked=\"True\"/>"
        L"</StackPanel>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    void *tb0 = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *rb = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 2);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 300.0, 200.0);
    double d0[2] = {0,0}; ((HRESULT(WINAPI*)(void*, double*))(*(void***)tb0)[11])(tb0, d0);
    unsigned char ck = 0; if (rb) ((HRESULT(WINAPI*)(void*, unsigned char*))(*(void***)rb)[23])(rb, &ck);
    printf("children=%d tb0=%.0fx%.0f radio_checked=%d\n", n, d0[0], d0[1], (int)ck);
    int ok = (n == 3 && d0[0] == 80.0 && d0[1] == 24.0 && ck == 1);
    printf("xaml-inputs2-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
