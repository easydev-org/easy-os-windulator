/* Shared declarations for ipc_probe.c (the CLSID is registered by the gate). */
#include <windows.h>
static const GUID CLSID_FromReg = {0x7d2b1e4a,0x5c3d,0x4f2a,{0x9e,0x8b,0x11,0x22,0x33,0x44,0x55,0x66}};
static const GUID IID_IRegDemo = {0xa1b2c3d4,0x1111,0x2222,{0x33,0x33,0x44,0x44,0x55,0x55,0x66,0x66}};
typedef struct IRegDemo IRegDemo;
typedef struct IRegDemoVtbl { HRESULT (STDMETHODCALLTYPE *qi)(IRegDemo*, REFIID, void**); ULONG (STDMETHODCALLTYPE *ar)(IRegDemo*); ULONG (STDMETHODCALLTYPE *rel)(IRegDemo*); int (STDMETHODCALLTYPE *getval)(IRegDemo*); } IRegDemoVtbl;
struct IRegDemo { const IRegDemoVtbl *lpVtbl; };
static IRegDemo *demo = NULL;
