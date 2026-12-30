/* P4.5 WinRT + MSIX probe: RoGetActivationFactory for Windows.Foundation.Uri
 * (IUriRuntimeClassFactory::CreateUri/CreateWithRelativeUri -> IUriRuntimeClass
 * props Equals/CombineUri), PropertyValue (IPropertyValueStatics CreateUInt32/
 * CreateString/CreateBoolean -> IPropertyValue Type/GetUInt32/GetString),
 * Collections.ValueSet (IMap Lookup/Insert/Size/Remove via RoActivateInstance),
 * WwwFormUrlDecoder (GetFirstValueByName), unknown class -> REGDB_E_CLASSNOTREG;
 * package identity: unpackaged -> 15700; with WINDULATOR_PACKAGE_FAMILY/FULL_NAME
 * -> ERROR_INSUFFICIENT_BUFFER length negotiation then success for
 * GetCurrentPackageFullName/GetCurrentPackageFamilyName/GetCurrentPackageId/
 * GetCurrentApplicationUserModelId/AppPolicyGetWindowingModel. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>

#include <hstring.h>
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, UINT32, void**);
typedef const wchar_t *(WINAPI *PFN_WindowsGetStringRawBuffer)(void*, UINT32*);
/* Use the combase HSTRING implementation (WindowsCreateString /
 * WindowsGetStringRawBuffer) so the probe doesn't depend on our header layout. */
static PFN_WindowsCreateString g_create = NULL;
static PFN_WindowsGetStringRawBuffer g_raw = NULL;
static void *WINAPI CreateString(const wchar_t *s) {
    void *h = NULL;
    g_create(s, (UINT32)wcslen(s), &h);
    return h;
}
static const wchar_t *StrRaw(void *h) { return h ? g_raw(h, NULL) : L""; }
typedef int32_t (WINAPI *PFN_RoGetActivationFactory)(void *cls, const GUID *iid, void **out);
typedef int32_t (WINAPI *PFN_RoActivateInstance)(void *cls, void **out);
typedef int32_t (WINAPI *PFN_WindowsDeleteString)(void *h);
LONG WINAPI GetCurrentPackageFullName(UINT32*, wchar_t*);
LONG WINAPI GetCurrentPackageFamilyName(UINT32*, wchar_t*);
LONG WINAPI GetCurrentApplicationUserModelId(UINT32*, wchar_t*);
LONG WINAPI GetCurrentPackageId(UINT32*, BYTE*);
LONG WINAPI GetPackagePathByFullName(const wchar_t*, UINT32*, wchar_t*);
LONG WINAPI AppPolicyGetWindowingModel(HANDLE, UINT32*);

static const GUID IID_IUriRuntimeClassFactory = {0x44a9796f,0x723e,0x4fdf,{0xa2,0x18,0x03,0x3e,0x75,0xb0,0xc0,0x84}};
static const GUID IID_IUriRuntimeClass = {0x9e365e57,0x48b2,0x4160,{0x95,0x6f,0xc7,0x38,0x51,0x20,0xbb,0xfc}};
static const GUID IID_IPropertyValueStatics = {0x629bdbc8,0xd932,0x4ff4,{0x96,0xb9,0x8d,0x96,0xc5,0xc1,0xe8,0x58}};
static const GUID IID_IPropertyValue = {0x4bd682dd,0x7554,0x40e9,{0x9a,0x9b,0x82,0x65,0x4e,0xdd,0x84,0x64}};
static const GUID IID_IWwwFormUrlDecoderRuntimeClassFactory = {0x5b8c6b3d,0x24ae,0x41b5,{0xa1,0xbf,0xf0,0xc3,0xd5,0x44,0x84,0x5b}};
static const GUID IID_IMap = {0x0};
static const GUID IID_IVectorView_DecoderEntry = {0x1ed5c6a3,0xf280,0x52fa,{0x84,0x5f,0xa3,0x96,0xac,0xed,0x88,0x61}};

/* IUriRuntimeClassFactory vtbl: 0-5 IInspectable, 6 CreateUri, 7 CreateWithRelativeUri */
typedef struct { void *i[8]; } UriFacVt; typedef struct { UriFacVt *vt; } UriFac;
/* IUriRuntimeClass: 0-5, 6 AbsoluteUri,7 DisplayUri,8 Domain,9 Extension,10 Fragment,
 * 11 Host,12 Password,13 Path,14 Query,15 QueryParsed,16 RawUri,17 SchemeName,
 * 18 UserName,19 Port,20 Suspicious,21 Equals,22 CombineUri,23/24 canonical,25 ToString */
typedef struct { void *i[26]; } UriVt; typedef struct { UriVt *vt; } Uri;
/* IPropertyValueStatics: 6 CreateEmpty,7 U8,8 I16,9 U16,10 I32,11 U32,12 I64,13 U64,
 * 14 Single,15 Double,16 Char16,17 Boolean,18 String */
typedef struct { void *i[26]; } PvFacVt; typedef struct { PvFacVt *vt; } PvFac;
typedef struct { void *i[50]; } PvVt; typedef struct { PvVt *vt; } Pv;
/* IMap: 6 Lookup,7 Size,8 HasKey,9 GetView,10 Insert,11 Replace,12 Clear,13 Remove */
typedef struct { void *i[14]; } MapVt; typedef struct { MapVt *vt; } Map;
/* decoder: 6 GetFirstValueByName,7 GetAt,8 Size,9 IndexOf,10 GetMany,11 First */
typedef struct { void *i[12]; } DecVt; typedef struct { DecVt *vt; } Dec;
typedef struct { void *i[8]; } EntryVt; typedef struct { EntryVt *vt; } Entry;

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll");
    PFN_RoGetActivationFactory getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    PFN_RoActivateInstance activate = (PFN_RoActivateInstance)GetProcAddress(cb, "RoActivateInstance");
    PFN_WindowsDeleteString del = (PFN_WindowsDeleteString)GetProcAddress(cb, "WindowsDeleteString");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    g_raw = (PFN_WindowsGetStringRawBuffer)GetProcAddress(cb, "WindowsGetStringRawBuffer");
    typedef HRESULT (WINAPI *PFN_RoInitialize)(int);
    PFN_RoInitialize roInit = (PFN_RoInitialize)GetProcAddress(cb, "RoInitialize");
    if (roInit) roInit(1); /* real Windows requires RoInitialize before activation */
    void *clsUri = CreateString(L"Windows.Foundation.Uri");
    UriFac *uf = NULL;
    HRESULT hr = getFac(clsUri, &IID_IUriRuntimeClassFactory, (void**)&uf);
    Uri *u = NULL;
    HRESULT h1 = uf ? ((HRESULT(WINAPI*)(UriFac*, void*, Uri**))uf->vt->i[6])(uf, CreateString(L"https://user:pw@www.contoso.com:8443/a/b/file.txt?x=1&y=2#frag"), &u) : E_FAIL;
    Uri *u2 = NULL;
    HRESULT h2 = uf ? ((HRESULT(WINAPI*)(UriFac*, void*, void*, Uri**))uf->vt->i[7])(uf, CreateString(L"https://example.com/dir/page.html"), CreateString(L"sub/x.txt"), &u2) : E_FAIL;
    void *abs = NULL, *host = NULL, *scheme = NULL, *path = NULL, *query = NULL, *frag = NULL, *ext = NULL, *user = NULL, *dom = NULL;
    int port = -1; unsigned char susp = 1, eq = 0;
    if (u) {
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[6])(u, &abs);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[11])(u, &host);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[17])(u, &scheme);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[13])(u, &path);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[14])(u, &query);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[10])(u, &frag);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[9])(u, &ext);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[18])(u, &user);
        ((HRESULT(WINAPI*)(Uri*, void**))u->vt->i[8])(u, &dom);
        ((HRESULT(WINAPI*)(Uri*, int*))u->vt->i[19])(u, &port);
        ((HRESULT(WINAPI*)(Uri*, unsigned char*))u->vt->i[20])(u, &susp);
    }
    if (u && u2) ((HRESULT(WINAPI*)(Uri*, Uri*, unsigned char*))u->vt->i[21])(u, u2, &eq);
    void *comb = NULL;
    if (u2) { Uri *cu = NULL; ((HRESULT(WINAPI*)(Uri*, void*, Uri**))u2->vt->i[22])(u2, CreateString(L"../z.txt"), &cu); if (cu) ((HRESULT(WINAPI*)(Uri*, void**))cu->vt->i[6])(cu, &comb); }
    printf("uri fac=%08lx create=%08lx abs=%ls\n", (unsigned long)hr, (unsigned long)h1, abs ? StrRaw(abs) : L"");
    printf("uri parts scheme=%ls host=%ls port=%d path=%ls query=%ls frag=%ls ext=%ls user=%ls dom=%ls susp=%d\n",
           scheme ? StrRaw(scheme) : L"", host ? StrRaw(host) : L"", port, path ? StrRaw(path) : L"", query ? StrRaw(query) : L"",
           frag ? StrRaw(frag) : L"", ext ? StrRaw(ext) : L"", user ? StrRaw(user) : L"", dom ? StrRaw(dom) : L"", susp);
    printf("uri rel=%08lx eq=%d combined=%ls\n", (unsigned long)h2, eq, comb ? StrRaw(comb) : L"");
    /* --- PropertyValue --- */
    void *clsPv = CreateString(L"Windows.Foundation.PropertyValue");
    PvFac *pf = NULL; HRESULT hp = getFac(clsPv, &IID_IPropertyValueStatics, (void**)&pf);
    Pv *p1 = NULL, *p2 = NULL, *p3 = NULL;
    HRESULT h31 = pf ? ((HRESULT(WINAPI*)(PvFac*, uint32_t, Pv**))pf->vt->i[11])(pf, 12345, &p1) : E_FAIL;
    HRESULT h32 = pf ? ((HRESULT(WINAPI*)(PvFac*, void*, Pv**))pf->vt->i[18])(pf, CreateString(L"hello"), &p2) : E_FAIL;
    HRESULT h33 = pf ? ((HRESULT(WINAPI*)(PvFac*, unsigned char, Pv**))pf->vt->i[17])(pf, 1, &p3) : E_FAIL;
    uint32_t pvtype = 0, uval = 0; unsigned char bval = 0; void *sval = NULL;
    if (p1) { ((HRESULT(WINAPI*)(Pv*, uint32_t*))p1->vt->i[6])(p1, &pvtype); ((HRESULT(WINAPI*)(Pv*, uint32_t*))p1->vt->i[12])(p1, &uval); }
    /* real IPropertyValue slots: GetBoolean=18, GetString=19 */
    if (p2) ((HRESULT(WINAPI*)(Pv*, void**))p2->vt->i[19])(p2, &sval);
    if (p3) ((HRESULT(WINAPI*)(Pv*, unsigned char*))p3->vt->i[18])(p3, &bval);
    printf("pv fac=%08lx create=%08lx/%08lx/%08lx type=%u u32=%u str=%ls bool=%d\n",
           (unsigned long)hp, (unsigned long)h31, (unsigned long)h32, (unsigned long)h33, pvtype, uval, sval ? StrRaw(sval) : L"", bval);
    /* --- ValueSet via RoActivateInstance --- */
    void *clsVs = CreateString(L"Windows.Foundation.Collections.ValueSet");
    Map *vs = NULL; HRESULT hvs = activate(clsVs, (void**)&vs);
    unsigned char rep = 0, has = 0; uint32_t sz = 0;
    if (vs) {
        ((HRESULT(WINAPI*)(Map*, void*, Pv*, unsigned char*))vs->vt->i[10])(vs, CreateString(L"num"), p1, &rep);
        ((HRESULT(WINAPI*)(Map*, void*, void**))vs->vt->i[6])(vs, CreateString(L"num"), (void**)&p2);
        ((HRESULT(WINAPI*)(Map*, void*, unsigned char*))vs->vt->i[8])(vs, CreateString(L"num"), &has);
        ((HRESULT(WINAPI*)(Map*, uint32_t*))vs->vt->i[7])(vs, &sz);
    }
    uint32_t got = 0; if (p2) ((HRESULT(WINAPI*)(Pv*, uint32_t*))p2->vt->i[12])(p2, &got);
    printf("valueset create=%08lx size=%u has=%d lookup=%u\n", (unsigned long)hvs, sz, has, got);
    /* --- WwwFormUrlDecoder --- */
    void *clsW = CreateString(L"Windows.Foundation.WwwFormUrlDecoder");
    Dec *dec = NULL; HRESULT hd = getFac(clsW, &IID_IWwwFormUrlDecoderRuntimeClassFactory, (void**)&dec);
    Dec *dobj = NULL; void *dval = NULL; uint32_t dsz = 0;
    if (dec) ((HRESULT(WINAPI*)(Dec*, void*, Dec**))dec->vt->i[6])(dec, CreateString(L"a=one&b=two%20x&a=three"), &dobj);
    char dnames[256]; dnames[0] = 0; uint32_t dcount = 0; unsigned long long diids_ok = 0;
    if (dobj) {
        ((HRESULT(WINAPI*)(Dec*, void*, void**))dobj->vt->i[6])(dobj, CreateString(L"b"), &dval);
        /* real Windows: the decoder object implements IWwwFormUrlDecoderRuntimeClass only;
           GetIIDs lists IAgileObject + IIterable<Entry> {876be83b-...} + IVectorView<Entry>;
           enumeration goes through QI(IIterable)->First->Current/HasCurrent/MoveNext. */
        uint32_t ni = 0; GUID *gi = NULL;
        HRESULT hgi = ((HRESULT(WINAPI*)(Dec*, uint32_t*, GUID**))dobj->vt->i[3])(dobj, &ni, &gi);
        if (hgi == 0 && ni >= 3) diids_ok = 1;
        if (hgi == 0 && gi) {
            void *itp = NULL;
            HRESULT hq = ((HRESULT(WINAPI*)(Dec*, const GUID*, void**))dobj->vt->i[0])(dobj, &gi[2], &itp);
            if (hq == 0 && itp) {
                void **itv = *(void***)itp; /* itv[0] = vtable */
                void *cur = NULL; ((HRESULT(WINAPI*)(void*, void**))itv[6])(itp, &cur);
                while (cur && dcount < 8) {
                    void **cv = *(void***)cur;
                    unsigned char more = 0; ((HRESULT(WINAPI*)(void*, unsigned char*))cv[8])(cur, &more);
                    if (!more) break;
                    void *e = NULL; ((HRESULT(WINAPI*)(void*, void**))cv[6])(cur, &e);
                    if (e) {
                        void **ev = *(void***)e;
                        void *nm = NULL, *vl = NULL;
                        ((HRESULT(WINAPI*)(void*, void**))ev[6])(e, &nm);
                        ((HRESULT(WINAPI*)(void*, void**))ev[7])(e, &vl);
                        const wchar_t *n = nm ? StrRaw(nm) : L"", *v = vl ? StrRaw(vl) : L"";
                        if (dcount) strcat(dnames, ",");
                        char tmp[64]; sprintf(tmp, "%ls=%ls", n, v); strcat(dnames, tmp);
                    }
                    dcount++;
                }
            }
        }
    }
    printf("decoder fac=%08lx iids=%d size=%u entries=%s b=%ls\n", (unsigned long)hd, (int)diids_ok, dcount, dnames, dval ? StrRaw(dval) : L"");
    /* --- unknown class --- */
    void *unk = NULL;
    HRESULT hu = getFac(CreateString(L"Windows.Foundation.NoSuchClass"), &IID_IUriRuntimeClass, (void**)&unk);
    printf("unknown hr=%08lx ptr=%d\n", (unsigned long)hu, unk != NULL);
    /* --- package identity (unpackaged unless env set) --- */
    UINT32 len = 0;
    LONG r1 = GetCurrentPackageFullName(&len, NULL);
    printf("pkg unpackaged full=%ld len=%lu\n", (long)r1, (unsigned long)len);
    len = 0; LONG r2 = GetCurrentPackageFullName(&len, NULL);
    wchar_t full[256]; memset(full, 0, sizeof full); UINT32 cap = 256; LONG r3 = GetCurrentPackageFullName(&cap, full);
    wchar_t fam[256]; memset(fam, 0, sizeof fam); UINT32 fcap = 256; LONG r4 = GetCurrentPackageFamilyName(&fcap, fam);
    wchar_t aumid[256]; memset(aumid, 0, sizeof aumid); UINT32 acap = 256; LONG r5 = GetCurrentApplicationUserModelId(&acap, aumid);
    BYTE pid[128]; UINT32 pcap = sizeof pid; LONG r6 = GetCurrentPackageId(&pcap, pid);
    wchar_t pkgpath[256]; UINT32 pthcap = 256; LONG r7 = GetPackagePathByFullName(full, &pthcap, pkgpath);
    UINT32 wm = 99; LONG r8 = AppPolicyGetWindowingModel(GetCurrentProcess(), &wm);
    printf("pkg full=%ld len=%lu (%ls) fam=%ld (%ls) aumid=%ld (%ls) id=%ld wm=%lu\n",
           (long)r3, (unsigned long)cap, cap ? full : L"", (long)r4, fcap ? fam : L"", (long)r5, acap ? aumid : L"", (long)r6, (unsigned long)wm);
    printf("pkg idlen=%lu path=%ld (%ls)\n", (unsigned long)pcap, (long)r7, pthcap ? pkgpath : L"");
    return 0;
}
/* P5.3 extension (compiled as winrt2_probe.c): WinRT Storage + Async + Package. */
