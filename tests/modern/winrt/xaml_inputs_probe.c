/* P5.20 XAML TextBox/Slider controls: XamlReader.Load a StackPanel with a
   TextBox (Text=, Width=) and a Slider; Measure/Arrange; XamlRender::RenderTree
   into a 140x80 D2D bitmap: TextBox white fill + gray border, Slider track
   0xC0C0C0 + blue thumb. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>
typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const unsigned char IID_ANY[16] = {0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,0x01};
static const GUID IID_ID2D1Factory1 = {0xbb12d362,0xdaee,0x4b9a,{0xaa,0x1d,0x14,0xba,0x40,0x1c,0xfa,0x1f}};
typedef struct { void *qi,*ar,*rel,*gf; void *m[100]; } DcVt; typedef struct { DcVt *vt; } Dc;
typedef struct { void *qi,*ar,*rel,*gf; void *m[60]; } DevVt; typedef struct { DevVt *vt; } Dev;
typedef struct { void *qi,*ar,*rel,*gf; void *m[40]; } B1Vt; typedef struct { B1Vt *vt; } B1;
static unsigned px_at(unsigned *bits, unsigned pitch, int x, int y) { return bits[y * (pitch / 4) + x] & 0xffffff; }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll"), d2d = LoadLibraryA("d2d1.dll");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }
    void *reader = NULL, *render = NULL;
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlReader"), IID_ANY, &reader);
    g_getFac(S(L"Microsoft.UI.Xaml.Markup.XamlRender"), IID_ANY, &render);
    if (!reader || !render) { printf("markup missing\n"); return 1; }
    const wchar_t *xaml = L"<StackPanel><TextBox Text=\"Name\" Width=\"120\"/><Slider/></StackPanel>";
    void *root = NULL;
    HRESULT hr = ((HRESULT(WINAPI*)(void*, void*, void**))(*(void***)reader)[6])(reader, S(xaml), &root);
    printf("load hr=%08lx root=%d\n", (unsigned long)hr, root != NULL);
    if (!root) return 1;
    void **rv = *(void***)root;
    ((void(WINAPI*)(void*, double, double))rv[9])(root, 140.0, 80.0);
    ((void(WINAPI*)(void*, double, double, double, double))rv[10])(root, 0.0, 0.0, 140.0, 80.0);
    double ds[2] = {0, 0}; ((HRESULT(WINAPI*)(void*, double*))rv[11])(root, ds);
    void *tb = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 0);
    void *sl = ((void*(WINAPI*)(void*, unsigned))rv[21])(root, 1);
    double td[2] = {0, 0}, sd[2] = {0, 0};
    if (tb) ((HRESULT(WINAPI*)(void*, double*))(*(void***)tb)[11])(tb, td);
    if (sl) ((HRESULT(WINAPI*)(void*, double*))(*(void***)sl)[11])(sl, sd);
    printf("children=2 desired=%gx%g tb=%gx%g slider=%gx%g\n", ds[0], ds[1], td[0], td[1], sd[0], sd[1]);
    typedef HRESULT (WINAPI *PCreateFactory)(UINT, const GUID*, const void*, void**);
    PCreateFactory pF = (PCreateFactory)GetProcAddress(d2d, "D2D1CreateFactory");
    void *fac = NULL; pF(1, &IID_ID2D1Factory1, NULL, &fac);
    void *dev = NULL; ((HRESULT(*)(void*, void*, void**))(*(void***)fac)[17])(fac, NULL, &dev);
    Dc *dc = NULL; ((HRESULT(*)(Dev*, UINT, Dc**))(*(void***)dev)[4])((Dev*)dev, 0, &dc);
    B1 *bmp = NULL;
    ((HRESULT(*)(Dc*, UINT, UINT, const void*, UINT, const void*, B1**))(*(void***)dc)[57])(dc, 140, 80, NULL, 0, NULL, &bmp);
    ((void(*)(Dc*, void*))(*(void***)dc)[78])(dc, bmp);
    hr = ((HRESULT(WINAPI*)(void*, void*, void*))(*(void***)render)[6])(render, root, dc);
    struct { unsigned *bits; unsigned pitch; } m = {0, 0};
    ((HRESULT(*)(B1*, UINT, void*))(*(void***)bmp)[17])(bmp, 0, &m);
    /* TextBox at y 0..24: interior (60,12) white, border (0,12) gray 808080 */
    /* Slider at y 24..44: track center (90,34) c0c0c0, thumb (4,34) 0078d7 */
    unsigned tb_in = px_at(m.bits, m.pitch, 60, 12);
    unsigned tb_bd = px_at(m.bits, m.pitch, 0, 12);
    unsigned sl_tr = px_at(m.bits, m.pitch, 90, 34);
    unsigned sl_th = px_at(m.bits, m.pitch, 4, 34);
    printf("tb_in=%06x tb_bd=%06x sl_track=%06x sl_thumb=%06x\n", tb_in, tb_bd, sl_tr, sl_th);
    int ok = (hr == 0 && ds[0] == 120.0 && ds[1] == 44.0 && tb_in == 0xffffff && tb_bd == 0x808080 && sl_tr == 0xc0c0c0 && sl_th == 0x0078d7);
    printf("xaml-inputs-done ok=%d\n", ok);
    return ok ? 0 : 1;
}
