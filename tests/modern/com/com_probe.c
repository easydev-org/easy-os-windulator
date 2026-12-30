/* P3.10 COM/storage probe: CoInitializeEx refcount, registered class factory
 * (CoRegisterClassObject -> CoGetClassObject -> IClassFactory::CreateInstance),
 * CLSIDFromProgID / ProgIDFromCLSID, IStream over memory
 * (CreateStreamOnHGlobal: write/seek/read/stat/clone), IStorage
 * (StgCreateDocfile + CreateStream/Commit, reopen StgOpenStorage + OpenStream),
 * OleGetClipboard (empty). */
#include <windows.h>
#include <objbase.h>
#include <ole2.h>
#include <stdio.h>
#include <string.h>

static int factory_creates = 0;
static HRESULT STDMETHODCALLTYPE ob_qi(void *t, REFIID r, void **p) { (void)t; (void)r; *p = t; return S_OK; }
static ULONG STDMETHODCALLTYPE ob_addref(void *t) { (void)t; return 2; }
static ULONG STDMETHODCALLTYPE ob_release(void *t) { (void)t; return 1; }
static struct { void *qi,*ar,*rel; } g_ob_vt = { ob_qi, ob_addref, ob_release };
static struct { void *vt; } g_obj = { &g_ob_vt };
static HRESULT STDMETHODCALLTYPE cf_qi(void *t, REFIID r, void **p) { (void)r; *p = t; return S_OK; }
static ULONG STDMETHODCALLTYPE cf_addref(void *t) { (void)t; return 2; }
static ULONG STDMETHODCALLTYPE cf_release(void *t) { (void)t; return 1; }
static HRESULT STDMETHODCALLTYPE cf_lock(void *t, BOOL l) { (void)t; (void)l; return S_OK; }
static HRESULT STDMETHODCALLTYPE cf_create(void *t, IUnknown *outer, REFIID r, void **p) { (void)t; (void)outer; (void)r; factory_creates++; *p = &g_obj; return S_OK; }
static struct { void *qi,*ar,*rel,*create,*lock; } g_cf_vt = { cf_qi, cf_addref, cf_release, cf_create, cf_lock };
static struct { void *vt; } g_cf = { &g_cf_vt };

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HRESULT h1 = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    HRESULT h2 = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    CoUninitialize(); CoUninitialize();
    printf("coinit first=%08lx second=%08lx\n", (unsigned long)h1, (unsigned long)h2);
    /* Real Windows: CoRegisterClassObject / CoGetClassObject / OleGetClipboard
       need a COM apartment on the thread (else CO_E_NOTINITIALIZED 0x800401f0 /
       E_INVALIDARG).  Initialize an MTA for the remaining tests. */
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    static const GUID CLSID_Demo = {0x11112222,0x3333,0x4444,{0x55,0x55,0x66,0x66,0x77,0x77,0x88,0x88}};
    DWORD cookie = 0;
    HRESULT hr = CoRegisterClassObject(&CLSID_Demo, (IUnknown*)&g_cf, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie);
    IClassFactory *cf = NULL;
    HRESULT hg = CoGetClassObject(&CLSID_Demo, CLSCTX_INPROC_SERVER, NULL, &IID_IClassFactory, (void**)&cf);
    void *obj = NULL;
    if (cf) cf->lpVtbl->CreateInstance(cf, NULL, &IID_IUnknown, &obj);
    printf("factory register=%08lx cookie=%d get=%08lx created=%d obj=%d creates=%d\n", (unsigned long)hr, cookie != 0, (unsigned long)hg, cf != NULL, obj != NULL, factory_creates);
    CoRevokeClassObject(cookie);
    IClassFactory *cf2 = NULL;
    HRESULT hg2 = CoGetClassObject(&CLSID_Demo, CLSCTX_INPROC_SERVER, NULL, &IID_IClassFactory, (void**)&cf2);
    printf("factory after revoke=%08lx\n", (unsigned long)hg2);
    CLSID c1; CLSID c2;
    HRESULT p1 = CLSIDFromProgID(L"Scripting.Dictionary", &c1);
    HRESULT p2 = CLSIDFromProgID(L"No.Such.ProgId", &c2);
    wchar_t pid[128] = L"";
    HRESULT p3 = ProgIDFromCLSID(&c1, pid);
    printf("progid to-clsid=%08lx missing=%08lx back=%08lx name=%ls\n", (unsigned long)p1, (unsigned long)p2, (unsigned long)p3, pid);
    IStream *st = NULL;
    HRESULT hs = CreateStreamOnHGlobal(NULL, TRUE, &st);
    const char *msg = "stream-data";
    ULONG wr = 0; st->lpVtbl->Write(st, msg, 11, &wr);
    LARGE_INTEGER zero = {0}; ULARGE_INTEGER np; st->lpVtbl->Seek(st, zero, STREAM_SEEK_SET, &np);
    char rb[32]; memset(rb, 0, sizeof rb); ULONG rd = 0; st->lpVtbl->Read(st, rb, 11, &rd);
    STATSTG stg; memset(&stg, 0, sizeof stg);
    st->lpVtbl->Stat(st, &stg, 0);
    IStream *cl = NULL; HRESULT hc = st->lpVtbl->Clone(st, &cl);
    printf("stream create=%08lx write=%lu read=%lu size=%llu clone=%08lx clone_ok=%d data=%s\n", (unsigned long)hs, (unsigned long)wr, (unsigned long)rd, (unsigned long long)stg.cbSize.QuadPart, (unsigned long)hc, cl != NULL, rb);
    IStorage *root = NULL, *root2 = NULL;
    wchar_t stgpath[MAX_PATH]; GetTempPathW(MAX_PATH, stgpath); wcscat(stgpath, L"p3stg_doc.stg");
    HRESULT hst1 = StgCreateDocfile(stgpath, STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE, 0, &root);
    IStream *ss = NULL;
    /* real Windows: a substream inside a transacted STGM_CREATE|STGM_READWRITE
       docfile needs STGM_SHARE_EXCLUSIVE (else STG_E_INVALIDFLAG 0x800300ff) */
    HRESULT hs2 = root ? root->lpVtbl->CreateStream(root, L"Hello", STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE, 0, 0, &ss) : E_FAIL;
    if (ss) { ULONG w2 = 0; ss->lpVtbl->Write(ss, "stored!", 7, &w2); }
    HRESULT hcm = root ? root->lpVtbl->Commit(root, 0) : E_FAIL;
    printf("storage create=%08lx stream=%08lx commit=%08lx\n", (unsigned long)hst1, (unsigned long)hs2, (unsigned long)hcm);
    if (root) root->lpVtbl->Release(root);
    HRESULT hso = StgOpenStorage(stgpath, NULL, STGM_READWRITE | STGM_SHARE_EXCLUSIVE, NULL, 0, &root2);
    IStream *os = NULL;
    HRESULT hos = root2 ? root2->lpVtbl->OpenStream(root2, L"Hello", NULL, STGM_READ | STGM_SHARE_EXCLUSIVE, 0, &os) : E_FAIL;
    char sb[32]; memset(sb, 0, sizeof sb); ULONG r2 = 0;
    if (os) os->lpVtbl->Read(os, sb, 7, &r2);
    printf("storage reopen=%08lx open=%08lx read=%lu data=%s\n", (unsigned long)hso, (unsigned long)hos, (unsigned long)r2, sb);
    IDataObject *dobj = NULL;
    HRESULT hgc = OleGetClipboard(&dobj);
    printf("ole clipboard empty-get=%08lx obj=%d\n", (unsigned long)hgc, dobj != NULL);
    return 0;
}
