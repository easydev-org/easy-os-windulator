/* In-proc COM server DLL registered under CLSID {7d2b1e4a-...}\InprocServer32:
 * DllGetClassObject returns an IClassFactory whose CreateInstance yields an
 * object implementing IRegDemo::GetValue() = 0x1234. */
#include <windows.h>
#include <objbase.h>
#include <shlwapi.h>
#include <stdio.h>
static const GUID CLSID_RegDemo = {0x7d2b1e4a,0x5c3d,0x4f2a,{0x9e,0x8b,0x11,0x22,0x33,0x44,0x55,0x66}};
static const GUID IID_IRegDemo = {0xa1b2c3d4,0x1111,0x2222,{0x33,0x33,0x44,0x44,0x55,0x55,0x66,0x66}};
typedef struct IRegDemo IRegDemo;
typedef struct IRegDemoVtbl { HRESULT (STDMETHODCALLTYPE *qi)(IRegDemo*, REFIID, void**); ULONG (STDMETHODCALLTYPE *ar)(IRegDemo*); ULONG (STDMETHODCALLTYPE *rel)(IRegDemo*); int (STDMETHODCALLTYPE *getval)(IRegDemo*); } IRegDemoVtbl;
struct IRegDemo { const IRegDemoVtbl *lpVtbl; };
static HRESULT STDMETHODCALLTYPE d_qi(IRegDemo *t, REFIID r, void **p) { (void)r; *p = t; return S_OK; }
static ULONG STDMETHODCALLTYPE d_ar(IRegDemo *t) { (void)t; return 2; }
static ULONG STDMETHODCALLTYPE d_rel(IRegDemo *t) { (void)t; return 1; }
static int STDMETHODCALLTYPE d_getval(IRegDemo *t) { (void)t; return 0x1234; }
static const IRegDemoVtbl demo_vt = { d_qi, d_ar, d_rel, d_getval };
static IRegDemo g_demo = { &demo_vt };
static HRESULT STDMETHODCALLTYPE f_qi(void *t, REFIID r, void **p) { (void)r; *p = t; return S_OK; }
static ULONG STDMETHODCALLTYPE f_ar(void *t) { (void)t; return 2; }
static ULONG STDMETHODCALLTYPE f_rel(void *t) { (void)t; return 1; }
static HRESULT STDMETHODCALLTYPE f_lock(void *t, BOOL l) { (void)t; (void)l; return S_OK; }
static HRESULT STDMETHODCALLTYPE f_create(void *t, IUnknown *o, REFIID r, void **p) { (void)t; (void)o; (void)r; *p = &g_demo; return S_OK; }
static struct { void *qi,*ar,*rel,*create,*lock; } fac_vt = { f_qi, f_ar, f_rel, f_create, f_lock };
static struct { void *vt; } g_fac = { &fac_vt };
__declspec(dllexport) HRESULT STDMETHODCALLTYPE DllGetClassObject(REFCLSID clsid, REFIID riid, void **ppv) {
    (void)riid;
    if (!IsEqualCLSID(clsid, &CLSID_RegDemo)) return CLASS_E_CLASSNOTAVAILABLE;
    *ppv = &g_fac; return S_OK;
}
