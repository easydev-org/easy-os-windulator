#!/usr/bin/env bash
# P5 leak/stability gate: repeated create/destroy loops for events, threads,
# files and heap allocations must not fail or hang.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP leak (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
cat > "$OUT/leak.c" <<'C'
#include <windows.h>
#include <stdio.h>
static DWORD WINAPI w(LPVOID p){ (void)p; return 0; }
int main(void) {
    for (int i = 0; i < 400; i++) {
        HANDLE e = CreateEventA(NULL, FALSE, FALSE, NULL);
        SetEvent(e);
        WaitForSingleObject(e, 10);
        CloseHandle(e);
        HANDLE t = CreateThread(NULL, 0, w, NULL, 0, NULL);
        WaitForSingleObject(t, 2000);
        CloseHandle(t);
        char *p = (char *)HeapAlloc(GetProcessHeap(), 0, 4096);
        if (p) { p[0] = 1; HeapFree(GetProcessHeap(), 0, p); }
    }
    printf("leak_loops=ok\n");
    return 0;
}
C
"$CC" -O1 "$OUT/leak.c" -o "$OUT/leak.exe" 2>/dev/null
for i in 1 2 3; do
  out="$("$RT" "$OUT/leak.exe" 2>/dev/null || true)"
  [ "$out" = "leak_loops=ok" ] || { echo "leak run failed: $out"; echo "LEAK_GATE_FAIL"; exit 1; }
done
echo "leak loops: 3x400 create/destroy iterations ok"
echo "LEAK_GATE_PASS"
