#!/usr/bin/env bash
# P5 malformed PE fuzz gate (no panic / hang on corrupt headers/imports/relocs).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
python3 "$HERE/fuzz.py"

# P2-c: D2D/DWrite object robustness (NULL args, wrong kinds, truncated UTF-16)
# and leak check (300 create/release rounds of RT/compatible RT/bitmap/layout).
CC="${CC:-x86_64-w64-mingw32-gcc}"
if command -v "$CC" >/dev/null 2>&1; then
  OUT="$HERE/out"; mkdir -p "$OUT"
  "$CC" -O1 "$HERE/d2d_fuzz.c" -o "$OUT/d2d_fuzz.exe" -luser32 -lgdi32 2>/dev/null
  "$CC" -O1 "$HERE/d2d_leak.c" -o "$OUT/d2d_leak.exe" -luser32 -lgdi32 2>/dev/null
  WROOT="$(mktemp -d "${TMPDIR:-/tmp}/windulator_fuzz_root.XXXXXX")"
  out="$(WINDULATOR_ROOT="$WROOT" timeout 10 "$ROOT/target/release/windulator-rt" "$OUT/d2d_fuzz.exe" 2>/dev/null | tr -d '\r')"
  if [ "$out" != "d2d_fuzz ok=1" ]; then echo "D2D_FUZZ_FAIL ($out)"; exit 1; fi
  echo "D2D_FUZZ_PASS"
  out2="$(WINDULATOR_ROOT="$WROOT" timeout 30 "$ROOT/target/release/windulator-rt" "$OUT/d2d_leak.exe" 2>/dev/null | tr -d '\r')"
  rm -rf "$WROOT"
  if [ "$out2" != "d2d_leak rounds=300 ok=1" ]; then echo "D2D_LEAK_FAIL ($out2)"; exit 1; fi
  echo "D2D_LEAK_PASS"
fi
