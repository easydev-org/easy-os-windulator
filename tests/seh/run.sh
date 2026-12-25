#!/usr/bin/env bash
# Phase 2 test: mingw-w64 C program with __try/__except filter and __finally
# (clang -fms-extensions emits the same table-driven __C_specific_handler /
# SCOPE_TABLE code MSVC generates), plus Win32 threads with process-wide TLS
# shared across threads (CreateThread + TlsAlloc/TlsSetValue/TlsGetValue).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
CLANG="${CLANG:-clang}"
OUT="$HERE/out"
mkdir -p "$OUT"

# --- C __try/__except/__finally (clang emits SCOPE_TABLE for mingw too) ------
cat > "$OUT/seh.c" <<'C'
#include <stdio.h>
#include <windows.h>
static int filter(EXCEPTION_POINTERS *ep, void *frame) {
    (void)frame;
    printf("filter code=%lx\n", (unsigned long)ep->ExceptionRecord->ExceptionCode);
    return EXCEPTION_EXECUTE_HANDLER;
}
static void boom(void) { RaiseException(0xE0000001, 0, 0, NULL); }
int main(void) {
    printf("before\n");
    __try {
        boom();
        printf("not reached\n");
    } __except (filter(GetExceptionInformation(), 0)) {
        printf("__except handled\n");
    }
    __try {
        printf("try2\n");
    } __finally {
        printf("__finally ran\n");
    }
    printf("after\n");
    return 0;
}
C
"$CLANG" --target=x86_64-w64-windows-gnu -fms-extensions -O1 "$OUT/seh.c" -o "$OUT/seh.exe"

# --- threads + shared TLS (mingw gcc) ---------------------------------------
cat > "$OUT/thr.c" <<'C'
#include <stdio.h>
#include <windows.h>
static DWORD tls;
static DWORD WINAPI worker(LPVOID p) {
    int id = (int)(intptr_t)p;
    TlsSetValue(tls, (LPVOID)(intptr_t)(id * 100 + 1));
    Sleep(20);
    long v = (long)(intptr_t)TlsGetValue(tls);
    char buf[128];
    int n = snprintf(buf, sizeof buf, "worker %d tls=%ld\n", id, v);
    fwrite(buf, 1, n, stdout);
    return id + 7;
}
int main(void) {
    tls = TlsAlloc();
    TlsSetValue(tls, (LPVOID)42);
    HANDLE h[3];
    for (int i = 0; i < 3; i++) h[i] = CreateThread(NULL, 0, worker, (LPVOID)(intptr_t)i, 0, NULL);
    WaitForMultipleObjects(3, h, TRUE, 5000);
    char buf[128];
    int n = snprintf(buf, sizeof buf, "main tls=%ld\n", (long)(intptr_t)TlsGetValue(tls));
    fwrite(buf, 1, n, stdout);
    return 0;
}
C
"$CC" -O1 "$OUT/thr.c" -o "$OUT/thr.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

ok=1
seh_out="$("$RT" "$OUT/seh.exe" 2>/dev/null || true)"
echo "--- seh"; echo "$seh_out"
seh_want='before
filter code=e0000001
__except handled
try2
__finally ran
after'
[ "$seh_out" = "$seh_want" ] || ok=0

thr_out="$("$RT" "$OUT/thr.exe" 2>/dev/null || true)"
echo "--- thr"; echo "$thr_out"
# Threads finish in arbitrary order; compare sorted worker lines + main line.
[ "$(echo "$thr_out" | grep -c '^worker [0-2] tls=')" -eq 3 ] || ok=0
for id in 0 1 2; do
  echo "$thr_out" | grep -q "^worker $id tls=$((id * 100 + 1))$" || ok=0
done
echo "$thr_out" | grep -q '^main tls=42$' || ok=0

if [ "$ok" -eq 1 ]; then echo "PHASE2_SEH_THREADS_PASS"; else echo "PHASE2_SEH_THREADS_FAIL"; exit 1; fi
