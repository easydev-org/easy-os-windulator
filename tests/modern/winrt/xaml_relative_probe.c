/* P5.29 XAML RelativePanel: attached constraints Below/RightOf/Align*CenterWith.
   A header TextBlock x:Name="hdr", a body Below="hdr", a badge RightOf="hdr". */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
static void pos(void *o, double *x, double *y) {
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)o)[16])(o, x);
    ((HRESULT(WINAPI*)(void*, double*))(*(void***)o)[17])(o, y);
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
        L"<RelativePanel>"
        L"<TextBlock x:Name=\"hdr\" Text=\"Header\" Width=\"60\" Height=\"20\"/>"
        L"<TextBlock x:Name=\"body\" Text=\"Body\" Width=\"80\" Height=\"16\" RelativePanel.Below=\"hdr\"/>"
        L"<TextBlock x:Name=\"badge\" Text=\"B\" Width=\"20\" Height=\"20\" RelativePanel.RightOf=\"hdr\"/>"
        L"</RelativePanel>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    int n = ((int(WINAPI*)(void*))rv[20])(root);
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 400.0, 300.0);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 10.0, 20.0, 200.0, 100.0);
    void *h = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *b = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    void *g = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 2);
    double hx=0,hy=0,bx=0,by=0,gx=0,gy=0;
    pos(h,&hx,&hy); pos(b,&bx,&by); pos(g,&gx,&gy);
    printf("children=%d hdr=%.0f,%.0f body=%.0f,%.0f badge=%.0f,%.0f\n", n, hx,hy,bx,by,gx,gy);
    int ok = (n == 3 && hx == 10 && hy == 20 && bx == 10 && by == 40 && gx == 70 && gy == 20);
    printf("xaml-relative-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
