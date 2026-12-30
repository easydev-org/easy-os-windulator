#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>
static const GUID CLSID_RegDemo = {0x7d2b1e4a,0x5c3d,0x4f2a,{0x9e,0x8b,0x11,0x22,0x33,0x44,0x55,0x66}};
static const GUID IID_IRegDemo = {0xa1b2c3d4,0x1111,0x2222,{0x33,0x33,0x44,0x44,0x55,0x55,0x66,0x66}};
typedef struct { void *vt; } Obj;
int main(void) {
    CoInitialize(NULL);
    Obj *o = NULL;
    HRESULT hr = CoCreateInstance(&CLSID_RegDemo, NULL, CLSCTX_INPROC_SERVER, &IID_IRegDemo, (void**)&o);
    int v = -1;
    if (SUCCEEDED(hr) && o) { int (*getval)(Obj*) = (int(*)(Obj*))((void**)o->vt)[3]; v = getval(o); }
    printf("appx com hr=%08lx value=%d\n", (unsigned long)hr, v);
    return 0;
}
