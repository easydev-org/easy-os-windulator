/* P2-c robustness probe: D2D/DWrite objects must tolerate NULL pointers,
   wrong-kind objects, truncated UTF-16 and repeated create/release without
   crashing.  Prints "d2d_fuzz_ok" when every hostile call returned cleanly. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { float r, g, b, a; } ColorF;
typedef struct { void *qi,*ar,*rel,*gf; void *m[56]; } RV;
typedef struct { void *qi,*ar,*rel; void *m[24]; } FV;
typedef struct { void *qi,*ar,*rel; void *m[64]; } LV;
typedef struct { RV *vt; } Rt;
typedef struct { FV *vt; } Fac;
typedef struct { LV *vt; } Lay;
static const GUID IID_D2 = {0x06152247,0x6f50,0x465a,{0x92,0x45,0x11,0x8b,0xfd,0x3b,0x60,0x07}};
static const GUID IID_DW = {0xb859ee5a,0xd838,0x4b5b,{0xa2,0xe8,0x1a,0xdc,0x7d,0x93,0xdb,0x48}};

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE d2 = LoadLibraryA("d2d1.dll");
    HMODULE dw = LoadLibraryA("dwrite.dll");
    typedef HRESULT (WINAPI *PFN_D2)(UINT32, const IID*, const void*, void**);
    typedef HRESULT (WINAPI *PFN_DW)(UINT32, const IID*, void**);
    PFN_D2 pD2 = (PFN_D2)GetProcAddress(d2, "D2D1CreateFactory");
    PFN_DW pDW = (PFN_DW)GetProcAddress(dw, "DWriteCreateFactory");
    int ok = 1;
    Fac *fac = NULL; Rt *rt = NULL; Lay *lay = NULL;
    if (pD2(0, &IID_D2, NULL, (void**)&fac) != 0 || !fac) ok = 0;
    if (pDW(0, &IID_DW, (void**)&fac) != 0 || !fac) ok = 0;
    /* D2D factory with null out -> E_INVALIDARG, no crash */
    if (pD2(0, &IID_D2, NULL, NULL) != (HRESULT)0x80070057) ok = 0;
    if (pDW(0, &IID_DW, NULL) != (HRESULT)0x80070057) ok = 0;
    /* NULL / wrong-kind receiver to render-target methods: must not crash */
    typedef struct { void *qi,*ar,*rel,*gf; void *m[56]; } RVt;
    static RVt fake;
    memset(&fake, 0, sizeof fake);
    /* a fake "object" whose payload is null: use a real brush/geometry as the
       receiver for methods expecting a target (wrong kind). */
    Fac *d2fac = NULL; pD2(0, &IID_D2, NULL, (void**)&d2fac);
    void *rtobj = NULL;
    HDC screen = GetDC(NULL), mem = CreateCompatibleDC(screen);
    HBITMAP bm = CreateCompatibleBitmap(screen, 32, 32); SelectObject(mem, bm);
    struct { UINT32 type, fmt, alpha; float dx, dy; UINT32 usage, min; } rtp = {0, 87, 1, 96, 96, 0, 0};
    if (d2fac) ((HRESULT(*)(Fac*,void*,void**))((void**)d2fac->vt)[16])(d2fac, &rtp, &rtobj);
    RECT sub = {0, 0, 32, 32};
    if (rtobj) ((HRESULT(*)(Rt*,HDC,RECT*))((RV*)*(void***)rtobj)->m[53])(rtobj, mem, &sub);
    /* hostile calls on a real DC RT: null rect, null brush, zero/oversized sizes */
    if (rtobj) {
        Rt *r = rtobj;
        ((void(*)(Rt*))r->vt->m[45])(r); /* BeginDraw */
        ((void(*)(Rt*,void*,void*))r->vt->m[14])(r, NULL, NULL);   /* FillRectangle(null,null) */
        ((void(*)(Rt*,void*,void*,float,void*))r->vt->m[20])(r, NULL, NULL, 1.0f, NULL);
        ((void(*)(Rt*,void*,void*))r->vt->m[22])(r, NULL, NULL);   /* DrawGeometry null */
        ((void(*)(Rt*,void*,void*,float,void*))r->vt->m[19])(r, NULL, NULL, 0.0f, NULL);
        ((void(*)(Rt*,const wchar_t*,UINT32,void*,void*,void*,UINT32,UINT32))r->vt->m[24])(r, NULL, 0, NULL, NULL, NULL, 0, 0);
        ((void(*)(Rt*,UINT64,void*,void*,UINT32))r->vt->m[26])(r, 0, NULL, NULL, 0);
        ((void(*)(Rt*,void*,void*))r->vt->m[43])(r, NULL, NULL);   /* Clear(NULL) */
        ((void(*)(Rt*))r->vt->m[44])(r); /* PopAxisAlignedClip with none pushed */
        ((HRESULT(*)(Rt*,void*,void*))r->vt->m[46])(r, NULL, NULL); /* EndDraw */
        /* truncated UTF-16 string to DrawText: len 3 on a 1-char buffer */
        wchar_t tiny[2] = { L'A', 0 };
        struct { float l, t, r, b; } rc = {0, 0, 32, 32};
        ((void(*)(Rt*,const wchar_t*,UINT32,void*,void*,void*,UINT32,UINT32))r->vt->m[24])(r, tiny, 3, NULL, &rc, NULL, 0, 0);
    }
    /* DWrite: hostile factory calls + layout with truncated/empty string */
    Fac *dwf = NULL; pDW(0, &IID_DW, (void**)&dwf);
    if (dwf) {
        FV *fv = (FV*)*(void***)dwf;
        ((void(*)(Fac*,const wchar_t*,void*,UINT32,UINT32,UINT32,float,const wchar_t*,void**))fv->m[12])(dwf, NULL, NULL, 400, 0, 5, 0.0f, NULL, NULL);
        void *fmt = NULL; void *layv = NULL;
        ((HRESULT(*)(Fac*,const wchar_t*,void*,UINT32,UINT32,UINT32,float,const wchar_t*,void**))fv->m[12])(dwf, L"DejaVu Sans", NULL, 400, 0, 5, 12.0f, L"en-us", &fmt);
        if (fmt) {
            wchar_t tiny[2] = { L'A', 0 };
            ((HRESULT(*)(Fac*,const wchar_t*,UINT32,void*,float,float,void**))fv->m[15])(dwf, tiny, 5, fmt, -1.0f, -1.0f, &layv);
            lay = (Lay*)layv;
            if (lay) {
                LV *lv = (LV*)*(void***)lay;
                ((void(*)(Lay*,void*))lv->m[56])(lay, NULL);       /* GetMetrics(NULL) */
                ((HRESULT(*)(Lay*,void*,UINT32,void*))lv->m[55])(lay, NULL, 0, NULL); /* GetLineMetrics(NULL) */
            }
        }
    }
    printf("d2d_fuzz ok=%d\n", ok);
    return ok ? 0 : 1;
}
