#!/usr/bin/env bash
# M10 COM runtime: CoInitializeEx, user-registered IClassFactory via
# CoRegisterClassObject/CoGetClassObject/CoCreateInstance, IUnknown
# QueryInterface/AddRef/Release, CoTaskMem*, GUID conversions, CoCreateGuid.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/com.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <objbase.h>

// A tiny COM object: { vtable, refs, value }
typedef struct {
    void **vtbl;
    LONG refs;
    int value;
} Obj;

static const GUID CLSID_Test = {0x12345678, 0x1234, 0x5678, {0x9a,0xbc,0xde,0xf0,0x11,0x22,0x33,0x44}};
static const GUID IID_ITest = {0xabcdef01, 0x2222, 0x3333, {0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb}};
static const GUID IID_IUnknown_ = {0, 0, 0, {0xc0,0,0,0,0,0,0,0x46}};

static HRESULT WINAPI qI(void *self, REFIID riid, void **out);
static ULONG WINAPI addR(void *self);
static ULONG WINAPI rel(void *self);
static HRESULT WINAPI create(void *factory, IUnknown *outer, REFIID riid, void **out);

typedef HRESULT (WINAPI *PFN_QI)(void *, REFIID, void **);
typedef ULONG (WINAPI *PFN_RR)(void *);
static void *obj_vtbl[3] = { (void *)qI, (void *)addR, (void *)rel };
static void *fac_vtbl[4] = { (void *)qI, (void *)addR, (void *)rel, (void *)create };
static Obj g_factory = { fac_vtbl, 1, 0 };
static int g_created = 0;

static HRESULT WINAPI qI(void *self, REFIID riid, void **out) {
    if (!out) return E_POINTER;
    if (IsEqualIID(riid, &IID_IUnknown_) || IsEqualIID(riid, &IID_ITest)) {
        addR(self); *out = self; return S_OK;
    }
    *out = NULL; return E_NOINTERFACE;
}
static ULONG WINAPI addR(void *self) { return InterlockedIncrement(&((Obj*)self)->refs); }
static ULONG WINAPI rel(void *self) { return InterlockedDecrement(&((Obj*)self)->refs); }
static HRESULT WINAPI create(void *factory, IUnknown *outer, REFIID riid, void **out) {
    (void)outer; (void)factory;
    Obj *o = (Obj *)CoTaskMemAlloc(sizeof(Obj));
    if (!o) return E_OUTOFMEMORY;
    o->vtbl = obj_vtbl; o->refs = 0; o->value = 4242;
    g_created++;
    return qI(o, riid, out);
}

int main(void) {
    HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    printf("init=%lx\n", (unsigned long)hr);
    DWORD cookie = 0;
    hr = CoRegisterClassObject(&CLSID_Test, (IUnknown *)&g_factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE, &cookie);
    printf("reg=%lx cookie=%d\n", (unsigned long)hr, cookie != 0);

    // CoGetClassObject returns the IClassFactory itself.
    IClassFactory *fac = NULL;
    hr = CoGetClassObject(&CLSID_Test, CLSCTX_INPROC_SERVER, NULL, &IID_IUnknown_, (void **)&fac);
    printf("getfactory=%lx fac=%d\n", (unsigned long)hr, fac != NULL);

    // CoCreateInstance -> our factory's CreateInstance -> Obj.
    void *p = NULL;
    hr = CoCreateInstance(&CLSID_Test, NULL, CLSCTX_INPROC_SERVER, &IID_ITest, &p);
    printf("create=%lx p=%d value=%d created=%d\n", (unsigned long)hr, p != NULL, p ? ((Obj*)p)->value : 0, g_created);
    ULONG r1 = ((PFN_RR)((Obj*)p)->vtbl[1])(p); // AddRef -> 2
    ULONG r2 = ((PFN_RR)((Obj*)p)->vtbl[2])(p); // Release -> 1
    ULONG r3 = ((PFN_RR)((Obj*)p)->vtbl[2])(p); // Release -> 0
    printf("refs=%lu,%lu,%lu\n", (unsigned long)r1, (unsigned long)r2, (unsigned long)r3);
    CoTaskMemFree(p);

    // E_NOINTERFACE for unknown IID.
    void *q = NULL;
    GUID bad = {1,2,3,{4,5,6,7,8,9,10,11}};
    hr = CoCreateInstance(&CLSID_Test, NULL, CLSCTX_INPROC_SERVER, &bad, &q);
    printf("nointf=%lx q=%d\n", (unsigned long)hr, q != NULL);

    // Unknown CLSID.
    GUID unknown = {0xdead,0,0,{0,0,0,0,0,0,0,1}};
    hr = CoCreateInstance(&unknown, NULL, CLSCTX_INPROC_SERVER, &IID_ITest, &q);
    printf("noclass=%lx\n", (unsigned long)hr);

    CoRevokeClassObject(cookie);
    hr = CoCreateInstance(&CLSID_Test, NULL, CLSCTX_INPROC_SERVER, &IID_ITest, &q);
    printf("revoked=%lx\n", (unsigned long)hr);

    // Built-in test class {00000000-0000-0000-0000-000000000001}
    GUID builtin = {0,0,0,{0,0,0,0,0,0,0,1}};
    void *b = NULL;
    hr = CoCreateInstance(&builtin, NULL, CLSCTX_INPROC_SERVER, &IID_IUnknown_, &b);
    printf("builtin=%lx b=%d\n", (unsigned long)hr, b != NULL);
    if (b) ((PFN_RR)((Obj*)b)->vtbl[2])(b);

    // Task memory + GUIDs.
    char *buf = (char *)CoTaskMemAlloc(64);
    strcpy(buf, "taskmem");
    buf = (char *)CoTaskMemRealloc(buf, 128);
    printf("taskmem=%s\n", buf);
    CoTaskMemFree(buf);

    wchar_t gs[64];
    int n = StringFromGUID2(&CLSID_Test, gs, 64);
    printf("guid=%ls n=%d\n", gs, n);
    GUID back;
    hr = CLSIDFromString(gs, &back);
    printf("parse=%lx eq=%d\n", (unsigned long)hr, IsEqualGUID(&back, &CLSID_Test));
    GUID gen1, gen2;
    CoCreateGuid(&gen1); CoCreateGuid(&gen2);
    printf("gen=%d\n", !IsEqualGUID(&gen1, &gen2));

    CoUninitialize();
    printf("done\n");
    return 0;
}
C
"$CC" -O1 "$OUT/com.c" -o "$OUT/com.exe" -lole32 -luuid

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$("$RT" "$OUT/com.exe" 2>/dev/null)"; rc=$?
set -e
echo "--- com"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^init=0$' || ok=0
echo "$out" | grep -q '^reg=0 cookie=1$' || ok=0
echo "$out" | grep -q '^getfactory=0 fac=1$' || ok=0
echo "$out" | grep -q '^create=0 p=1 value=4242 created=1$' || ok=0
echo "$out" | grep -q '^refs=2,1,0$' || ok=0
echo "$out" | grep -q '^nointf=80004002 q=0$' || ok=0
echo "$out" | grep -q '^noclass=80040154$' || ok=0
echo "$out" | grep -q '^revoked=80040154$' || ok=0
echo "$out" | grep -q '^builtin=0 b=1$' || ok=0
echo "$out" | grep -q '^taskmem=taskmem$' || ok=0
echo "$out" | grep -q '^guid={12345678-1234-5678-9ABC-DEF011223344} n=39$' || ok=0
echo "$out" | grep -q '^parse=0 eq=1$' || ok=0
echo "$out" | grep -q '^gen=1$' || ok=0
echo "$out" | grep -q '^done$' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M10_COM_PASS"; else echo "PHASE_M10_COM_FAIL"; exit 1; fi
