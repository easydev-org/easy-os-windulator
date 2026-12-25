#!/usr/bin/env bash
# Phase 0 host test: a mingw-w64 Win64 PE64 hello.exe runs under windulator-rt.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/hello.c" <<'C'
#include <windows.h>
void __main(void) {}
C
# Build using only GetStdHandle/WriteFile, no CRT startup, entry = main.
"$CC" -O1 -nostdlib -Wl,--subsystem,console -Wl,-e,main \
  "$HERE/hello.c" -o "$OUT/hello.exe" -lkernel32

( cd "$ROOT" && cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

out="$(cd "$ROOT" && "$RT" "$OUT/hello.exe" 2>/dev/null)"
echo "$out"
if echo "$out" | grep -q "hello windulator"; then
  echo "PHASE0_PASS"
else
  echo "PHASE0_FAIL"
  exit 1
fi
