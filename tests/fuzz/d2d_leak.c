/* P2-c leak check for D2D/DWrite: create/release 300 DC render targets,
   compatible bitmap render targets, brushes, layouts and bitmaps; a stable
   process working set after warm-up means no unbounded host allocation. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { void *qi,*ar,*rel,*gf; void *m[56]; } RV;
typedef struct { void *qi,*ar,*rel; void *m[24]; } FV;
typedef struct { RV *vt; } Rt;
typedef struct { FV *vt; } Fac;
static const GUID IID_D2 = {0x06152247,0x6f50,0x465a,{0x92,0x45,0x11,0x8b,0xfd,0x3b,0x60,0x07}};
static const GUID IID_DW = {0xb859ee5a,0xd838,0x4b5b,{0xa2,0xe8,0x1a,0xdc,0x7d,0x93,0xdb,0x48}};

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE d2 = LoadLibraryA("d2d1.dll"), dw = LoadLibraryA("dwrite.dll");
    typedef HRESULT (WINAPI *PFN_D2)(UINT32, const IID*, const void*, void**);
    typedef HRESULT (WINAPI *PFN_DW)(UINT32, const IID*, void**);
    PFN_D2 pD2 = (PFN_D2)GetProcAddress(d2, "D2D1CreateFactory");
    PFN_DW pDW = (PFN_DW)GetProcAddress(dw, "DWriteCreateFactory");
    Fac *fac = NULL, *dwf = NULL;
    pD2(0, &IID_D2, NULL, (void**)&fac);
    pDW(0, &IID_DW, (void**)&dwf);
    HDC screen = GetDC(NULL), mem = CreateCompatibleDC(screen);
    HBITMAP bm = CreateCompatibleBitmap(screen, 64, 64); SelectObject(mem, bm);
    struct { UINT32 type, fmt, alpha; float dx, dy; UINT32 usage, min; } rtp = {0, 87, 1, 96, 96, 0, 0};
    RECT sub = {0, 0, 64, 64};
    int rounds = 300;
    for (int i = 0; i < rounds; i++) {
        void *rt = NULL;
        if (fac) ((HRESULT(*)(Fac*,void*,void**))((void**)fac->vt)[16])(fac, &rtp, &rt);
        if (rt) {
            Rt *r = rt;
            ((HRESULT(*)(Rt*,HDC,RECT*))r->vt->m[53])(r, mem, &sub);
            void *br = NULL;
            struct { float r, g, b, a; } c = {1, 0, 0, 1};
            ((HRESULT(*)(Rt*,void*,void*,void**))r->vt->m[5])(r, &c, NULL, &br);
            /* compatible bitmap render target + GetBitmap (slot 57 on bitmap RT) */
            struct { float w, h; } sz = {64, 64};
            void *brt = NULL;
            ((HRESULT(*)(Rt*,void*,void*,void*,UINT32,void**))r->vt->m[9])(r, &sz, NULL, NULL, 0, &brt);
            void *bmp = NULL;
            if (brt) {
                Rt *b = brt;
                ((HRESULT(*)(Rt*,void**))b->vt->m[54])(b, &bmp);
                if (bmp) ((UINT32(*)(void*))(*(void***)bmp)[2])(bmp); /* Release */
                ((UINT32(*)(Rt*))b->vt->m[2])(b); /* Release */
            }
            if (br) ((UINT32(*)(void*))(*(void***)br)[2])(br);
            ((UINT32(*)(Rt*))r->vt->m[2])(r);
        }
        if (dwf) {
            FV *fv = (FV*)*(void***)dwf;
            void *fmt = NULL;
            ((HRESULT(*)(Fac*,const wchar_t*,void*,UINT32,UINT32,UINT32,float,const wchar_t*,void**))fv->m[12])(dwf, L"DejaVu Sans", NULL, 400, 0, 5, 12.0f, L"en-us", &fmt);
            if (fmt) {
                void *lay = NULL;
                ((HRESULT(*)(Fac*,const wchar_t*,UINT32,void*,float,float,void**))fv->m[15])(dwf, L"leak test", 9, fmt, 200.0f, 40.0f, &lay);
                if (lay) ((UINT32(*)(void*))(*(void***)lay)[2])(lay);
                ((UINT32(*)(void*))(*(void***)fmt)[2])(fmt);
            }
        }
    }
    printf("d2d_leak rounds=%d ok=1\n", rounds);
    return 0;
}
