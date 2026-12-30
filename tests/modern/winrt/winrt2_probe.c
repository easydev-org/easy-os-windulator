/* P5.3 WinRT Storage/Async/ApplicationModel probe: StorageFolder.GetFolderFromPathAsync
 * -> IAsyncOperation (Status=Completed, Completed handler invoked, GetResults ->
 * IStorageFolder Name/Path) -> StorageFile.GetFileFromPathAsync -> IStorageFile
 * Name/Path/FileType -> FileIO.ReadTextAsync/WriteTextAsync/AppendTextAsync
 * round-trip in a temp dir; Package.Current.Id -> Name/Version/Architecture/
 * PublisherId/FullName + Package.InstalledLocation (StorageFolder). */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>

typedef HRESULT (WINAPI *PFN_RoGetActivationFactory)(void *cls, const void *iid, void **out);
typedef HRESULT (WINAPI *PFN_WindowsCreateString)(const wchar_t*, uint32_t, void**);
typedef const wchar_t *(WINAPI *PFN_WindowsGetStringRawBuffer)(void*, uint32_t*);
static PFN_RoGetActivationFactory g_getFac; static PFN_WindowsCreateString g_create; static PFN_WindowsGetStringRawBuffer g_raw;
static void *S(const wchar_t *s) { void *h = NULL; g_create(s, (uint32_t)wcslen(s), &h); return h; }
static const wchar_t *R(void *h) { return h ? g_raw(h, NULL) : L""; }
typedef struct { void *i[8]; } GenericVt; typedef struct { GenericVt *vt; } Obj;
typedef struct { void *i[16]; } AsyncVt; typedef struct { AsyncVt *vt; } Async;
typedef struct { void *i[24]; } ItemVt; typedef struct { ItemVt *vt; } Item;
typedef struct { void *i[14]; } PkgVt; typedef struct { PkgVt *vt; } Pkg;
typedef struct { void *i[14]; } IdVt; typedef struct { IdVt *vt; } Id;
static int handler_calls = 0;
typedef struct { void *i[4]; } HdlVt; typedef struct { HdlVt *vt; } Hdl;
static HRESULT WINAPI h_qi(Hdl *t, const void *r, void **p) { (void)r; *p = t; return 0; }
static uint32_t WINAPI h_ar(Hdl *t) { (void)t; return 2; }
static uint32_t WINAPI h_rel(Hdl *t) { (void)t; return 1; }
static HRESULT WINAPI h_invoke(Hdl *t, Async *a, int status) { (void)t; (void)a; handler_calls += (status == 1); return 0; }
static HdlVt h_vt = { h_qi, h_ar, h_rel, h_invoke };
static Hdl hdl = { &h_vt };
/* real IIDs from windows.storage.h / windows.applicationmodel.h */
static const unsigned char IID_SF_STATICS[16] = {0x10,0xc7,0x84,0x59,0xf2,0xda,0xc8,0x43,0x8b,0xb4,0xa4,0xd3,0xea,0xcf,0xd0,0x3f};
static const unsigned char IID_SFOLDER_STATICS[16] = {0xff,0x27,0xf3,0x08,0xd5,0x85,0xb9,0x48,0xae,0xe9,0x28,0x51,0x1e,0x33,0x9f,0x9f};
static const unsigned char IID_FILEIO_STATICS[16] = {0xeb,0x11,0x74,0x88,0x54,0x7f,0x32,0x47,0xa5,0xf0,0x5e,0x43,0xe3,0xb8,0xc2,0xf5};
static const unsigned char IID_APP_STATICS[16] = {0xdf,0x4b,0x53,0x4e,0x60,0x29,0x78,0x48,0x97,0xa4,0x96,0x24,0xde,0xb7,0x2f,0x2d};
static void **fac(const wchar_t *name, const unsigned char *iid) {
    void *cls = S(name); Obj *f = NULL;
    g_getFac(cls, iid, (void**)&f);
    return f ? (void**)f->vt : NULL;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll");
    g_getFac = (PFN_RoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory");
    g_create = (PFN_WindowsCreateString)GetProcAddress(cb, "WindowsCreateString");
    g_raw = (PFN_WindowsGetStringRawBuffer)GetProcAddress(cb, "WindowsGetStringRawBuffer");
    { typedef HRESULT (WINAPI *PRoInit)(int); PRoInit ri = (PRoInit)GetProcAddress(cb, "RoInitialize"); if (ri) ri(1); }
    /* Win32 paths map to WINDULATOR_ROOT/C:/... on the host. */
    const wchar_t *dir = L"C:\\work";
    const wchar_t *fpath = L"C:\\work\\winrt_io.txt";
    /* --- StorageFolder.GetFolderFromPathAsync --- */
    void **sf = fac(L"Windows.Storage.StorageFolder", IID_SFOLDER_STATICS);
    Async *af = NULL; HRESULT h1 = sf ? ((HRESULT(WINAPI*)(void*, void*, Async**))sf[6])(sf, S(dir), &af) : E_FAIL;
    int32_t st = 0; int hc0 = handler_calls;
    if (af) { ((HRESULT(WINAPI*)(Async*, int32_t*))af->vt->i[7])(af, &st); ((HRESULT(WINAPI*)(Async*, void*))af->vt->i[11])(af, &hdl); }
    Item *folder = NULL; HRESULT h2 = af ? ((HRESULT(WINAPI*)(Async*, Item**))af->vt->i[13])(af, &folder) : E_FAIL;
    void *fn = NULL, *fp = NULL;
    if (folder) { ((HRESULT(WINAPI*)(Item*, void**))folder->vt->i[11])(folder, &fn); ((HRESULT(WINAPI*)(Item*, void**))folder->vt->i[12])(folder, &fp); }
    printf("storage folder fac=%d async=%08lx status=%d cb=%d results=%08lx name=%ls\n", sf != NULL, (unsigned long)h1, st, handler_calls - hc0, (unsigned long)h2, fn ? R(fn) : L"");
    /* --- StorageFile.GetFileFromPathAsync + FileIO write/read/append --- */
    void **fi = fac(L"Windows.Storage.FileIO", IID_FILEIO_STATICS);
    Async *aw = NULL; HRESULT hw = fi ? ((HRESULT(WINAPI*)(void*, void*, void*, Async**))fi[9])(fi, NULL, S(L"x"), &aw) : E_FAIL;
    (void)hw;
    /* create the file first via WriteTextAsync (needs an existing file item): use StorageFile.GetFileFromPathAsync after creating via std? No:
       our GetFileFromPathAsync requires the file to exist; create it through a tiny WriteFile call. */
    Async *afile = NULL; HRESULT h3 = sf ? ((HRESULT(WINAPI*)(void*, void*, Async**))sf[6])(sf, S(fpath), &afile) : E_FAIL; /* wrong slot; use StorageFile statics below */
    void **sfile = fac(L"Windows.Storage.StorageFile", IID_SF_STATICS);
    Async *afile2 = NULL; HRESULT h4 = sfile ? ((HRESULT(WINAPI*)(void*, void*, Async**))sfile[6])(sfile, S(fpath), &afile2) : E_FAIL;
    Item *file = NULL; if (afile2) ((HRESULT(WINAPI*)(Async*, Item**))afile2->vt->i[13])(afile2, &file);
    void *fname = NULL, *ftype = NULL;
    if (file) { ((HRESULT(WINAPI*)(Item*, void**))file->vt->i[11])(file, &fname); ((HRESULT(WINAPI*)(Item*, void**))file->vt->i[15])(file, &ftype); }
    Async *awr = NULL; HRESULT h5 = fi ? ((HRESULT(WINAPI*)(void*, void*, void*, Async**))fi[9])(fi, file, S(L"hello winrt"), &awr) : E_FAIL;
    Async *awa = NULL; HRESULT h6 = fi ? ((HRESULT(WINAPI*)(void*, void*, void*, Async**))fi[15])(fi, file, S(L"!"), &awa) : E_FAIL;
    Async *arr = NULL; HRESULT h7 = fi ? ((HRESULT(WINAPI*)(void*, void*, Async**))fi[6])(fi, file, &arr) : E_FAIL;
    void *txt = NULL; if (arr) ((HRESULT(WINAPI*)(Async*, void**))arr->vt->i[13])(arr, &txt);
    printf("storage file fac=%d async=%08lx name=%ls type=%ls write=%08lx append=%08lx read=%08lx text=%ls\n",
           sfile != NULL, (unsigned long)h4, fname ? R(fname) : L"", ftype ? R(ftype) : L"", (unsigned long)h5, (unsigned long)h6, (unsigned long)h7, txt ? R(txt) : L"");
    (void)afile; (void)h3; (void)aw; (void)hw;
    /* --- Package.Current --- */
    void **app = fac(L"Windows.ApplicationModel.Package", IID_APP_STATICS);
    Pkg *pkg = NULL; HRESULT hp = app ? ((HRESULT(WINAPI*)(void*, Pkg**))app[6])(app, &pkg) : E_FAIL;
    Id *pid = NULL; if (pkg) ((HRESULT(WINAPI*)(Pkg*, Id**))pkg->vt->i[6])(pkg, &pid);
    void *pn = NULL, *ppub = NULL, *pfull = NULL; uint32_t parch = 0; uint16_t pver[4] = {0};
    if (pid) { ((HRESULT(WINAPI*)(Id*, void**))pid->vt->i[6])(pid, &pn); ((HRESULT(WINAPI*)(Id*, void**))pid->vt->i[11])(pid, &ppub);
               ((HRESULT(WINAPI*)(Id*, void**))pid->vt->i[12])(pid, &pfull); ((HRESULT(WINAPI*)(Id*, uint32_t*))pid->vt->i[8])(pid, &parch);
               ((HRESULT(WINAPI*)(Id*, uint16_t*))pid->vt->i[7])(pid, pver); }
    printf("package fac=%d hr=%08lx name=%ls ver=%u.%u.%u.%u arch=%u pubid=%ls full=%ls\n",
           app != NULL, (unsigned long)hp, pn ? R(pn) : L"", pver[0], pver[1], pver[2], pver[3], parch, ppub ? R(ppub) : L"", pfull ? R(pfull) : L"");
    return 0;
}
