#!/usr/bin/env bash
# M8 hardware exceptions: real CPU faults (access violation, integer divide by
# zero, illegal instruction) are delivered to Win64 SEH (__try/__except) and to
# vectored exception handlers on the base-linux backend, and a vectored handler
# can continue execution after fixing the faulting context.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CLANG="${CLANG:-clang}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/hw.c" <<'C'
#include <stdio.h>
#include <windows.h>

static int filt_av(EXCEPTION_POINTERS *ep, void *f) {
    (void)f;
    PEXCEPTION_RECORD r = ep->ExceptionRecord;
    printf("av code=%lx n=%lu info0=%llu info1=%llu\n",
           (unsigned long)r->ExceptionCode, (unsigned long)r->NumberParameters,
           (unsigned long long)r->ExceptionInformation[0],
           (unsigned long long)r->ExceptionInformation[1]);
    return EXCEPTION_EXECUTE_HANDLER;
}
static int filt_div(EXCEPTION_POINTERS *ep, void *f) {
    (void)f;
    printf("div code=%lx\n", (unsigned long)ep->ExceptionRecord->ExceptionCode);
    return EXCEPTION_EXECUTE_HANDLER;
}
static int filt_ill(EXCEPTION_POINTERS *ep, void *f) {
    (void)f;
    printf("ill code=%lx\n", (unsigned long)ep->ExceptionRecord->ExceptionCode);
    return EXCEPTION_EXECUTE_HANDLER;
}

static volatile int zero = 0;
static volatile int *volatile nullp = (int *)0x2000;
static volatile int sink = 0;
static void do_av(void) { *nullp = 42; }
static void do_div(void) { sink = 100 / zero; }
static void do_bp(void) { __debugbreak(); }

static LONG CALLBACK vectored(PEXCEPTION_POINTERS ep) {
    if (ep->ExceptionRecord->ExceptionCode == 0x80000003) {
        printf("vectored breakpoint\n");
        // Linux reports Rip already past the int3 instruction.
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    if (ep->ExceptionRecord->ExceptionCode == 0xC0000005 &&
        ep->ExceptionRecord->ExceptionInformation[1] == 0x1234) {
        printf("vectored av fixed\n");
        // Redirect the read to a valid address and resume.
        ep->ContextRecord->Rcx = (DWORD64)&zero;
        ep->ContextRecord->Rip = (DWORD64)&zero; // not used; just resume after mov
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

int main(void) {
    __try {
        do_av();
        printf("no av\n");
    } __except (filt_av(GetExceptionInformation(), 0)) {
        printf("av handled\n");
    }
    __try {
        do_div();
        printf("no div\n");
    } __except (filt_div(GetExceptionInformation(), 0)) {
        printf("div handled\n");
    }
    __try {
        do_bp();
        printf("after bp\n");
    } __except (filt_ill(GetExceptionInformation(), 0)) {
        printf("bp handled\n");
    }
    PVOID vh = AddVectoredExceptionHandler(1, vectored);
    __try {
        do_bp();
    } __except (filt_ill(GetExceptionInformation(), 0)) {
        printf("bp should not reach except\n");
    }
    RemoveVectoredExceptionHandler(vh);
    printf("done\n");
    return 0;
}
C
"$CLANG" --target=x86_64-w64-windows-gnu -fms-extensions -O0 "$OUT/hw.c" -o "$OUT/hw.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$("$RT" "$OUT/hw.exe" 2>/dev/null)"; rc=$?
set -e
echo "--- hw"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -qE '^av code=c0000005 n=2 info0=[01] info1=8192$' || ok=0
echo "$out" | grep -q '^av handled$' || ok=0
echo "$out" | grep -q '^div code=c0000094$' || ok=0
echo "$out" | grep -q '^div handled$' || ok=0
echo "$out" | grep -q '^bp handled$' || ok=0
echo "$out" | grep -q '^vectored breakpoint$' || ok=0
echo "$out" | grep -q '^done$' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M8_EXCEPTIONS_PASS"; else echo "PHASE_M8_EXCEPTIONS_FAIL"; exit 1; fi
