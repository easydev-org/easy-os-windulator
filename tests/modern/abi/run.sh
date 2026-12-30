#!/usr/bin/env bash
# P3.0 modern ABI/CRT gate: API-set contract loading (synch/winrt-string/file/
# shcore), combase WinRT HSTRING helpers + RoGetActivationFactory failure,
# UCRT qsort_s/bsearch_s/_aligned_malloc, SEH unhandled filter registration.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_abi (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/abi_probe.c" -o "$OUT/abi_probe.exe" 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_abi.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/abi_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
rm -rf "$WROOT"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -qx 'apiset synch=1 winrt_string=1 file=1 shcore=1' || ok=0
echo "$out" | grep -qx 'hstring create=00000000 raw=1 len=34' || ok=0
echo "$out" | grep -qx 'hstring ref=00000000 raw=1' || ok=0
echo "$out" | grep -qx 'winrt activate hr=800401f0 null=0 init_hr=80070057 cleared=1' || ok=0
echo "$out" | grep -qx 'qsort_s=1234 bsearch_s=4' || ok=0
echo "$out" | grep -qx 'aligned=1' || ok=0
echo "$out" | grep -qx 'uef prev_null=0 prev2_ok=1' || ok=0
echo "$out" | grep -qx 'vch=1' || ok=0
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_ABI_PASS"; else echo "P3_MODERN_ABI_FAIL"; exit 1; fi
