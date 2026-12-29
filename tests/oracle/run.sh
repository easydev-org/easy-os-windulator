#!/usr/bin/env bash
# P2 behavior oracle gate: run the Win32 behavior probe under windulator and
# under Wine (used strictly as a Windows-compatible reference oracle; Wine
# code is not vendored and no runtime dependency exists), then compare the
# normalized output streams.  Skipped when Wine is unavailable.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
OUT="$HERE/out"; mkdir -p "$OUT"
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP oracle (mingw compiler not present)"; exit 0; fi
"$CC" -O1 "$HERE/probe.c" -o "$OUT/probe.exe" 2>/dev/null
if ! command -v wine64 >/dev/null 2>&1; then echo "SKIP oracle (wine64 not present)"; exit 0; fi
export WINEPREFIX="${WINEPREFIX:-$WTMP/windulator-wineprefix}" WINEDEBUG=-all
if [ ! -d "$WINEPREFIX" ]; then timeout 120 wine64 wineboot -u >/dev/null 2>&1 || true; fi
"$CC" -O1 "$HERE/probe2.c" -o "$OUT/probe2.exe" 2>/dev/null
norm() { tr -d '\r' | sed -E 's/^tmpname\.ok=[0-9]+/tmpname.ok=X/'; }
( cd "$ROOT" && "$RT" "$OUT/probe.exe" arg1 2>/dev/null | norm ) > "$OUT/ours.txt"
( cd "$ROOT" && timeout 60 wine64 "$OUT/probe.exe" arg1 2>/dev/null | norm ) > "$OUT/wine.txt"
( cd "$ROOT" && "$RT" "$OUT/probe2.exe" 2>/dev/null | norm ) > "$OUT/ours2.txt"
( cd "$ROOT" && timeout 60 wine64 "$OUT/probe2.exe" 2>/dev/null | norm ) > "$OUT/wine2.txt"
if diff -u "$OUT/wine.txt" "$OUT/ours.txt" > "$OUT/diff.txt" && diff -u "$OUT/wine2.txt" "$OUT/ours2.txt" >> "$OUT/diff.txt"; then
  echo "oracle: $(cat "$OUT/ours.txt" "$OUT/ours2.txt" | wc -l) behavior lines match"; echo "ORACLE_WINE_PASS"
else
  echo "--- wine vs windulator diff"; head -40 "$OUT/diff.txt"; echo "ORACLE_WINE_FAIL"; exit 1
fi
