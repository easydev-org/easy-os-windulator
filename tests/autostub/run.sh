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
# 3. msvcp140/concrt140 generic fallbacks are observable auto-stubs too
#    (GetProcAddress + call -> AUTO-STUB log and strict exit 86).
x86_64-w64-mingw32-gcc -O1 "$HERE/probe_msvcp.c" -o "$OUT/probe_msvcp.exe" 2>/dev/null
set +e
mout="$(WINDULATOR_VERBOSE=1 WINDULATOR_AUTOSTUB_STRICT=1 "$RT" "$OUT/probe_msvcp.exe" 2>&1 >/dev/null || true)"
mrc=$(WINDULATOR_AUTOSTUB_STRICT=1 "$RT" "$OUT/probe_msvcp.exe" >/dev/null 2>&1; echo $?)
set -e
echo "$mout" | grep -q 'AUTO-STUB msvcp140.dll!_Lock_shared_ptr_spin_lock' || { echo "missing msvcp AUTO-STUB log: $mout"; ok=0; }
[ "$mrc" -eq 86 ] || { echo "msvcp strict exit=$mrc expected 86"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "AUTOSTUB_GATE_PASS"; else echo "AUTOSTUB_GATE_FAIL"; exit 1; fi
