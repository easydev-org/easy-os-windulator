#!/usr/bin/env bash
# P1: observable auto-stub gate.
# 1. A fully implemented program (tests/hello) runs clean under
#    WINDULATOR_AUTOSTUB_STRICT=1 (no auto-stub hits).
# 2. A program calling an unimplemented API (user32!MessageBeep) logs
#    AUTO-STUB and aborts with 86 under strict mode.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
  echo "SKIP autostub (mingw compiler not present)"; exit 0
fi
OUT="$HERE/out"; mkdir -p "$OUT"
x86_64-w64-mingw32-gcc -O1 "$HERE/probe.c" -o "$OUT/probe.exe" 2>/dev/null
ok=1
so="$(WINDULATOR_VERBOSE=1 WINDULATOR_AUTOSTUB_STRICT=1 "$RT" "$OUT/probe.exe" 2>&1 >/dev/null || true)"
echo "$so" | grep -q 'AUTO-STUB user32.dll!MessageBeep' || { echo "missing AUTO-STUB log: $so"; ok=0; }
set +e
WINDULATOR_AUTOSTUB_STRICT=1 "$RT" "$OUT/probe.exe" >/dev/null 2>&1
rc=$?
set -e
[ "$rc" -eq 86 ] || { echo "strict exit=$rc expected 86"; ok=0; }
# hello has no auto-stub calls.
HELLO="$ROOT/tests/hello/out/hello.exe"
if [ -f "$HELLO" ]; then
  hout="$(WINDULATOR_VERBOSE=1 WINDULATOR_AUTOSTUB_STRICT=1 "$RT" "$HELLO" 2>&1 >/dev/null || true)"
  if echo "$hout" | grep -q 'AUTO-STUB'; then echo "hello hit auto-stub: $hout"; ok=0; fi
fi
if [ "$ok" -eq 1 ]; then echo "AUTOSTUB_GATE_PASS"; else echo "AUTOSTUB_GATE_FAIL"; exit 1; fi
