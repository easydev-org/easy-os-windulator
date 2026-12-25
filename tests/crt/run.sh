#!/usr/bin/env bash
# Phase 1 host test: a normal mingw-w64 CRT program (printf/malloc/qsort/getenv)
# runs under windulator-rt and returns its real exit code.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

# qsort comparator must be outside main for this C file; write a complete source.
cat > "$OUT/crt.c" <<'C'
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static int cmp(const void *a, const void *b) {
    int x = *(const int *)a, y = *(const int *)b;
    return (x > y) - (x < y);
}
int main(int argc, char **argv) {
    printf("argc=%d argv1=%s\n", argc, argc > 1 ? argv[1] : "(none)");
    char *p = malloc(64);
    strcpy(p, "malloc works");
    puts(p);
    free(p);
    int arr[5] = {5, 2, 4, 1, 3};
    qsort(arr, 5, sizeof(int), cmp);
    printf("qsort=%d%d%d%d%d\n", arr[0], arr[1], arr[2], arr[3], arr[4]);
    printf("fmt %04d %.2f %s %x\n", 7, 3.14159, "str", 0xbeef);
    printf("env=%s\n", getenv("WINDULATOR_TEST_ENV") ? getenv("WINDULATOR_TEST_ENV") : "unset");
    return 3;
}
C
"$CC" -O1 "$OUT/crt.c" -o "$OUT/crt.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$(WINDULATOR_TEST_ENV=ok "$RT" "$OUT/crt.exe" alpha 2>/dev/null)"
rc=$?
set -e
echo "$out"
echo "exit=$rc"
want='argc=2 argv1=alpha
malloc works
qsort=12345
fmt 0007 3.14 str beef
env=ok'
if [ "$out" = "$want" ] && [ "$rc" -eq 3 ]; then
  echo "PHASE1_CRT_PASS"
else
  echo "PHASE1_CRT_FAIL"
  exit 1
fi
