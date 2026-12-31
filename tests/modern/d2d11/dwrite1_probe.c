/* P3.2 DirectWrite 1.x probe: IDWriteFactory2::GetSystemFontFallback ->
   MapCharacters; IDWriteTextLayout1 SetCharacterSpacing reflected in the
   DrawGlyphRun advances and GetMetrics width; SetUnderline triggers the
   renderer's DrawUnderline callback; IDWriteFont::CreateFontFace ->
   GetGlyphCount / GetGlyphIndices / GetDesignGlyphMetrics. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef struct { void *qi,*ar,*rel,*gsfc,*cc,*rg,*uc,*cff,*ccff,*cface,*crp,*cmrp,*ccrp,*rff,*urff,*ctf,*ctypo,*ggi,*ctl,*cgctl,*cets,*cta,*cns,*cgra,*gefc,*e1,*e2,*e3,*e4; } FacVt;
typedef struct { FacVt *vt; } Fac;
typedef struct { void *qi,*ar,*rel,*mapc; } FbVt;
typedef struct { FbVt *vt; } Fb;
typedef struct { void *qi,*ar,*rel,*gsfc,*cc,*rg,*uc,*cff,*ccff,*cface,*crp,*cmrp,*ccrp,*rff,*urff,*ctf,*ctypo,*ggi,*ctl,*cgctl,*cets,*cta,*cns,*cgra,*gefc,*e1,*e2,*e3,*e4; } Fac2Vt;
typedef struct { void *qi,*ar,*rel,*gf,*gw,*gs,*gi,*isym,*gfn,*gis,*gsim,*gm,*hc,*cface; } FontVt;
typedef struct { FontVt *vt; } Font;
typedef struct { void *qi,*ar,*rel,*gtyp,*gfiles,*gidx,*gsim,*issym,*gmet,*ggc,*gdgm,*ggi,*tft,*rft,*ggro,*grm,*ggcm; } FaceVt;
typedef struct { FaceVt *vt; } Face;
typedef struct { void *qi,*ar,*rel; } UnkVt;

static int g_runs = 0; static float g_adv_sum = 0; static int g_underline = 0; static int g_strike = 0;
static HRESULT WINAPI r_isdis(void *c, void *r, BOOL *d) { (void)c;(void)r; *d = TRUE; return 0; }
static HRESULT WINAPI r_xf(void *c, void *r, void *m) { (void)c;(void)r; float *f=(float*)m; f[0]=1;f[1]=0;f[2]=0;f[3]=1;f[4]=0;f[5]=0; return 0; }
static HRESULT WINAPI r_ppd(void *c, void *r, float *p) { (void)c;(void)r; *p=1.0f; return 0; }
static HRESULT WINAPI r_glyph(void *c, void *r, float ox, float oy, UINT32 mode, const void *run, const void *desc, void *eff) {
    (void)c;(void)r;(void)ox;(void)oy;(void)mode;(void)desc;(void)eff;
    g_runs++;
    const unsigned char *p = (const unsigned char*)run;
    UINT32 n = *(const UINT32*)(p + 12);
    const float *adv = *(const float* const*)(p + 24);
    for (UINT32 i = 0; i < n; i++) g_adv_sum += adv[i];
    return 0;
}
static HRESULT WINAPI r_ul(void *c, void *r, float bx, float by, const void *u, void *e) { (void)c;(void)r;(void)bx;(void)by;(void)u;(void)e; g_underline++; return 0; }
static HRESULT WINAPI r_st(void *c, void *r, float bx, float by, const void *u, void *e) { (void)c;(void)r;(void)bx;(void)by;(void)u;(void)e; g_strike++; return 0; }
static HRESULT WINAPI r_inl(void *c, void *r, float bx, float by, void *o, BOOL s, BOOL rr, void *e) { (void)c;(void)r;(void)bx;(void)by;(void)o;(void)s;(void)rr;(void)e; return 0; }

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE dw = LoadLibraryA("dwrite.dll");
    typedef HRESULT (WINAPI *PCreate)(UINT32, const GUID*, void**);
    PCreate pDW = (PCreate)GetProcAddress(dw, "DWriteCreateFactory");
    static const GUID IID_Fac2 = {0x0439fc60,0xca44,0x4994,{0x8d,0xee,0x3a,0x9a,0xf7,0xb7,0x32,0xec}};
    Fac *fac = NULL;
    HRESULT hr = pDW(0, &IID_Fac2, (void**)&fac);
    printf("dw factory2 hr=%08lx ok=%d\n", (unsigned long)hr, fac != NULL);
    if (!fac) return 1;
    /* slot 25 = GetSystemFontFallback (Factory2); slot 15 = CreateTextFormat */
    Fb *fb = NULL;
    hr = ((HRESULT(*)(Fac*, Fb**))fac->vt->e1)(fac, &fb);
    printf("fallback hr=%08lx ok=%d\n", (unsigned long)hr, fb != NULL);
    if (fb) {
        UINT32 mapped = 0; float scale = 0; Font *mf = NULL;
        HRESULT hm = ((HRESULT(*)(Fb*, const void*, UINT32, UINT32, const wchar_t*, void*, UINT32, UINT32, UINT32, UINT32*, Font**, float*))fb->vt->mapc)(fb, NULL, 0, 3, L"DejaVu Sans", NULL, 400, 0, 5, &mapped, &mf, &scale);
        printf("mapchars hr=%08lx mapped=%u font=%d scale=%.1f\n", (unsigned long)hm, mapped, mf != NULL, scale);
    }
    /* text format + layout */
    Fac2Vt *fv = (Fac2Vt*)*(void***)fac;
    void *fmt = NULL;
    hr = ((HRESULT(*)(Fac*, const wchar_t*, void*, UINT32, UINT32, UINT32, float, const wchar_t*, void**))fac->vt->ctf)(fac, L"DejaVu Sans", NULL, 400, 0, 5, 20.0f, L"en-us", &fmt);
    printf("format hr=%08lx ok=%d\n", (unsigned long)hr, fmt != NULL);
    void *lay = NULL;
    hr = ((HRESULT(*)(Fac*, const wchar_t*, UINT32, void*, float, float, void**))fac->vt->ctl)(fac, L"Hi", 2, fmt, 200.0f, 40.0f, &lay);
    printf("layout hr=%08lx ok=%d\n", (unsigned long)hr, lay != NULL);
    if (!lay) return 1;
    /* layout vtable: slots 0-2 IUnknown then 3 SetTextAlignment ... slot 67 SetPairKerning, 68 Get, 69 SetCharacterSpacing, 70 Get */
    typedef HRESULT (*PSetCS)(void*, UINT32, UINT32, float, float, float);
    typedef HRESULT (*PGetCS)(void*, UINT32, float*, float*, float*);
    void **lvt = *(void***)lay;
    struct { void *qi,*ar,*rel; void *isdis,*gxf,*gppd,*glyph,*ul,*st,*inl; } rvt;
    memset(&rvt, 0, sizeof rvt);
    rvt.isdis = (void*)r_isdis; rvt.gxf = (void*)r_xf; rvt.gppd = (void*)r_ppd; rvt.glyph = (void*)r_glyph; rvt.ul = (void*)r_ul; rvt.st = (void*)r_st; rvt.inl = (void*)r_inl;
    struct { void *vt; } rnd = { &rvt };
    g_runs = 0; g_adv_sum = 0;
    HRESULT hd = ((HRESULT(*)(void*, void*, void*, float, float))lvt[58])(lay, NULL, &rnd, 0.0f, 0.0f);
    float base_adv = g_adv_sum;
    printf("draw0 hr=%08lx runs=%d adv=%.1f\n", (unsigned long)hd, g_runs, base_adv);
    /* SetCharacterSpacing: leading 5 + trailing 5 = 10 per char */
    HRESULT hs = ((PSetCS)lvt[69])(lay, 0, 2, 5.0f, 5.0f, 0.0f);
    float lead = 0, trail = 0, minadv = 0;
    HRESULT hg = ((PGetCS)lvt[70])(lay, 0, &lead, &trail, &minadv);
    g_runs = 0; g_adv_sum = 0;
    hd = ((HRESULT(*)(void*, void*, void*, float, float))lvt[58])(lay, NULL, &rnd, 0.0f, 0.0f);
    printf("spacing set=%08lx get=%08lx lead=%.1f trail=%.1f adv_delta=%.1f\n", (unsigned long)hs, (unsigned long)hg, lead, trail, g_adv_sum - base_adv);
    /* underline + strikethrough callbacks */
    ((HRESULT(*)(void*, UINT32, UINT32, BOOL))lvt[36])(lay, 0, 2, TRUE);
    ((HRESULT(*)(void*, UINT32, UINT32, BOOL))lvt[37])(lay, 0, 2, TRUE);
    g_underline = 0; g_strike = 0;
    ((HRESULT(*)(void*, void*, void*, float, float))lvt[58])(lay, NULL, &rnd, 0.0f, 0.0f);
    printf("underline=%d strike=%d\n", g_underline, g_strike);
    /* Font.Face: collection -> family -> font -> CreateFontFace -> metrics */
    void *coll = NULL;
    HRESULT hgs = ((HRESULT(*)(Fac*, void**, BOOL))fac->vt->gsfc)(fac, &coll, FALSE);
    printf("coll hr=%08lx ok=%d\n", (unsigned long)hgs, coll != NULL);
    void *fam = NULL;
    HRESULT hgf = ((HRESULT(*)(void*, UINT32, void**))(*(void***)coll)[4])(coll, 0, &fam);  /* GetFontFamily */
    printf("family hr=%08lx ok=%d\n", (unsigned long)hgf, fam != NULL);
    void *font = NULL;
    /* IDWriteFontFamily: 3 GetFontCollection 4 GetFontCount 5 GetFont 6 GetFamilyNames 7 GetFirstMatchingFont */
    HRESULT hgm = ((HRESULT(*)(void*, UINT32, UINT32, UINT32, void**))(*(void***)fam)[7])(fam, 400, 0, 5, &font);
    printf("firstmatch hr=%08lx ok=%d\n", (unsigned long)hgm, font != NULL);
    Face *face = NULL;
    printf("font ok=%d\n", font != NULL);
    /* IDWriteFont::CreateFontFace(IDWriteFontFace **face) — 2 args (this + out) */
    HRESULT hcf = font ? ((HRESULT(*)(void*, Face**))(*(void***)font)[13])(font, &face) : E_FAIL;
    printf("fontface hr=%08lx ok=%d\n", (unsigned long)hcf, face != NULL);
    if (face) {
        unsigned short gc = ((unsigned short(*)(Face*))face->vt->ggc)(face);
        UINT32 cps[3] = { 'A', 'B', 'C' };
        unsigned short gids[3] = {0,0,0};
        HRESULT hgi = ((HRESULT(*)(Face*, const UINT32*, UINT32, unsigned short*))face->vt->ggi)(face, cps, 3, gids);
        /* DWRITE_GLYPH_METRICS: 7 x (INT32/UINT32) = 28 bytes */
        unsigned char gm[28 * 3]; memset(gm, 0, sizeof gm);
        HRESULT hdm = ((HRESULT(*)(Face*, const unsigned short*, UINT32, void*, BOOL))face->vt->gdgm)(face, gids, 3, gm, FALSE);
        unsigned short em = 0, asc = 0, desc = 0;
        unsigned char fm[20]; memset(fm, 0, sizeof fm);
        ((void(*)(Face*, void*))face->vt->gmet)(face, fm);
        memcpy(&em, fm, 2); memcpy(&asc, fm + 2, 2); memcpy(&desc, fm + 4, 2);
        /* DWRITE_GLYPH_METRICS: leftSideBearing(0), advanceWidth(4), rightSideBearing(8), ... */
        UINT32 aw0 = *(UINT32*)(gm + 4); UINT32 awA = *(UINT32*)(gm + 4); (void)aw0;
        printf("fontface glyphcount=%u indices=%d/%d/%d metrics=%08lx/%08lx awA=%u em=%u asc=%u desc=%u\n",
               gc, gids[0], gids[1], gids[2], (unsigned long)hgi, (unsigned long)hdm, awA, em, asc, desc);
    }
    return 0;
}
