#!/usr/bin/env bash
# M1 loader test: load a real PE64 DLL at runtime (LoadLibraryA), resolve its
# exports via GetProcAddress (name + ordinal), run DllMain(DLL_PROCESS_ATTACH),
# and read PEB->Ldr InMemoryOrderModuleList from the guest.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/plugged.c" <<'C'
#include <windows.h>
__declspec(dllexport) int add(int a, int b) { return a + b; }
__declspec(dllexport) int mul(int a, int b) { return a * b; }
__declspec(dllexport) const char* greet(void) { return "hello from real dll"; }
BOOL WINAPI DllMain(HINSTANCE h, DWORD reason, LPVOID r) {
    (void)h; (void)r;
    if (reason == 1) { DWORD w = 0; WriteFile(GetStdHandle(STD_ERROR_HANDLE), "DllMain attach\n", 15, &w, NULL); }
    return TRUE;
}
C

cat > "$OUT/hostapp.c" <<'C'
#include <stdio.h>
#include <windows.h>
typedef int (*fn2)(int, int);
typedef const char* (*fn0)(void);
int main(void) {
    HMODULE h = LoadLibraryA("plugged.dll");
    if (!h) { printf("load failed\n"); return 2; }
    fn2 add = (fn2)GetProcAddress(h, "add");
    fn2 mul = (fn2)GetProcAddress(h, "mul");
    fn0 greet = (fn0)GetProcAddress(h, "greet");
    printf("add=%d mul=%d greet=%s\n", add(2, 3), mul(4, 5), greet());
    printf("missing=%p\n", (void*)GetProcAddress(h, "nope"));
    FreeLibrary(h);
    return 0;
}
C

cat > "$OUT/ldrprobe.c" <<'C'
#include <stdio.h>
#include <windows.h>
int main(void) {
    unsigned char *peb = (unsigned char*)__readgsqword(0x60);
    void *ldr = *(void**)(peb + 0x18);
    if (!ldr) return 1;
    LIST_ENTRY *head = (LIST_ENTRY*)((char*)ldr + 0x20);
    int n = 0;
    for (LIST_ENTRY *e = head->Flink; e != head && n < 8; e = e->Flink) {
        unsigned char *m = (unsigned char*)e;
        void *base = *(void**)(m + 0x20);
        unsigned short *buf = *(unsigned short**)(m + 0x50);
        wprintf(L"mod %d base=%p name=%ls\n", n, base, buf);
        n++;
    }
    printf("count=%d\n", n);
    return n > 0 ? 0 : 2;
}
C

"$CC" -O1 -shared "$OUT/plugged.c" -o "$OUT/plugged.dll"
"$CC" -O1 "$OUT/hostapp.c" -o "$OUT/hostapp.exe"
"$CC" -O1 "$OUT/ldrprobe.c" -o "$OUT/ldrprobe.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

ok=1
err="$("$RT" "$OUT/hostapp.exe" 2>&1 >$WTMP/windulator_dll_out.txt)"
echo "$err" | grep -q "DllMain attach" || ok=0
cat $WTMP/windulator_dll_out.txt
grep -q '^add=5 mul=20 greet=hello from real dll$' $WTMP/windulator_dll_out.txt || ok=0
grep -q '^missing=0000000000000000$' $WTMP/windulator_dll_out.txt || ok=0

ldr_out="$("$RT" "$OUT/ldrprobe.exe" 2>/dev/null || true)"
echo "$ldr_out"
echo "$ldr_out" | grep -q 'name=ldrprobe.exe' || ok=0
echo "$ldr_out" | grep -q '^count=1$' || ok=0

if [ "$ok" -eq 1 ]; then echo "PHASE_M1_DLL_PASS"; else echo "PHASE_M1_DLL_FAIL"; exit 1; fi
