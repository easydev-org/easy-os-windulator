/* P5.13 XAML Grid definitions + attached props + horizontal StackPanel:
   Grid ColumnDefinitions="100,*" RowDefinitions="30,Auto" with Grid.Row/
   Grid.Column placed children; StackPanel Orientation="Horizontal". */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
static void at(void *o, double *x, double *y) { *x = 0; *y = 0; if (o) { ((HRESULT(WINAPI*)(void*, double*))(*(void***)o)[16])(o, x); ((HRESULT(WINAPI*)(void*, double*))(*(void***)o)[17])(o, y); } }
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
        L"<Grid ColumnDefinitions=\"100,*\" RowDefinitions=\"30,Auto\">"
        L"<TextBlock Grid.Row=\"0\" Grid.Column=\"0\" Text=\"a\"/>"
        L"<TextBlock Grid.Row=\"0\" Grid.Column=\"1\" Text=\"b\"/>"
        L"<TextBlock Grid.Row=\"1\" Grid.Column=\"0\" Text=\"c\" Width=\"50\" Height=\"18\"/>"
        L"</Grid>"
        L"<StackPanel Orientation=\"Horizontal\"><TextBlock Text=\"x\" Width=\"20\" Height=\"10\"/><TextBlock Text=\"y\" Width=\"30\" Height=\"12\"/></StackPanel>"
        L"</StackPanel>";
    void *root = NULL;
    hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 300.0, 100.0);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 10.0, 20.0, 300.0, 100.0);
    void *grid = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *hs = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    double gd[2] = {0, 0}; if (grid) ((HRESULT(WINAPI*)(void*, double*))(*(void***)grid)[11])(grid, gd);
    double gw = gd[0], gh = gd[1];
    /* grid desired: w = 100 + 300-100 = 300, h = 30 + auto(18) = 48 */
    double gx = 0, gy = 0; at(grid, &gx, &gy);
    void *c0 = grid ? ((void*(WINAPI*)(void*, unsigned))(*(void***)grid)[21])(grid, 0) : NULL;
    void *c1 = grid ? ((void*(WINAPI*)(void*, unsigned))(*(void***)grid)[21])(grid, 1) : NULL;
    void *c2 = grid ? ((void*(WINAPI*)(void*, unsigned))(*(void***)grid)[21])(grid, 2) : NULL;
    double ax=0,ay=0,bx=0,by=0,cx=0,cy=0; at(c0,&ax,&ay); at(c1,&bx,&by); at(c2,&cx,&cy);
    /* c0 at col0 row0 -> (10,20); c1 at col1 row0 -> (110,20); c2 col0 row1 -> (10,50) */
    double hd[2] = {0, 0}; if (hs) ((HRESULT(WINAPI*)(void*, double*))(*(void***)hs)[11])(hs, hd);
    double hw = hd[0], hh = hd[1];
    double sx=0,sy=0; at(hs, &sx, &sy);
    printf("grid desired=%gx%g at %g,%g cells=(%g,%g)(%g,%g)(%g,%g) hstack=%gx%g at %g,%g\n", gw, gh, gx, gy, ax, ay, bx, by, cx, cy, hw, hh, sx, sy);
    int ok = (gw == 300.0 && gh == 48.0 && gx == 10.0 && gy == 20.0 && ax == 10.0 && ay == 20.0 && bx == 110.0 && by == 20.0 && cx == 10.0 && cy == 50.0 && hw == 50.0 && hh == 12.0 && sx == 10.0 && sy == 68.0);
    printf("xaml-grid-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
