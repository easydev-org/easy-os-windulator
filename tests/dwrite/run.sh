#!/usr/bin/env bash
# P2b DirectWrite gate: software dwrite.dll (IDWriteFactory, IDWriteTextFormat,
# IDWriteTextLayout, IDWriteFontCollection) + D2D DrawText integration.
# Assert text format properties, layout wrapping metrics, line metrics, hit
# testing, and rendered pixel placement (left/center alignment, wrap bands).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP dwrite (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/dwrite.c" -o "$OUT/dwrite.exe" -luser32 -lgdi32 2>/dev/null

WROOT="$(mktemp -d "$WTMP/windulator_dwrite_root.XXXXXX")"
set +e
out="$(WINDULATOR_AUTOSTUB_REPORT=1 WINDULATOR_INPUT=$'timer\nquit' WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/dwrite.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -qx 'dwrite.dll=1 proc=1' || ok=0
echo "$out" | grep -qx 'dwfactory hr=00000000 ok=1' || ok=0
echo "$out" | grep -qx 'factory1=00000000/1 qi=1 factory2=00000000/1 qi=1 factory3=00000000/1 qi=1' || ok=0
echo "$out" | grep -qx 'bad-iid=80004002 untouched=0' || ok=0
echo "$out" | grep -qx 'collection hr=00000000 families=5' || ok=0
echo "$out" | grep -qx 'fonts families=5 family_ok=1 strings=1 name=DejaVu Sans find=1/0 missing=0' || ok=0
echo "$out" | grep -qx 'format hr=00000000 ok=1' || ok=0
echo "$out" | grep -qx 'fmt size=24 weight=700 family=DejaVu Sans' || ok=0
echo "$out" | grep -qx 'fmt wrap=0 align=2 hr=00000000' || ok=0
echo "$out" | grep -qx 'layout hr=00000000 ok=1' || ok=0
echo "$out" | grep -qE '^metrics hr=00000000 width=[0-9]+ height=[0-9]+ lines=[2-9]$' || ok=0
echo "$out" | grep -qE '^linemetrics hr=00000000 actual=[2-9] l0=[0-9]+ h0=(24|30)$' || ok=0
echo "$out" | grep -qE '^hit hr=00000000 x=[1-9][0-9]* y=0 h=(24|30)$' || ok=0
echo "$out" | grep -qE '^left-align px_left=[1-9][0-9]* px_right=[0-9]+$' || ok=0
# left-aligned text must have most pixels in the left half; centered text must be balanced
ll=$(echo "$out" | sed -n 's/^left-align px_left=\([0-9]*\) px_right=\([0-9]*\)$/\1 \2/p')
set -- $ll; [ "${1:-0}" -gt "${2:-0}" ] || ok=0
echo "$out" | grep -qE '^center-align px_left=[0-9]+ px_right=[0-9]+$' || ok=0
cc=$(echo "$out" | sed -n 's/^center-align px_left=\([0-9]*\) px_right=\([0-9]*\)$/\1 \2/p')
set -- $cc
a=${1:-0}; b=${2:-0}
# centered: both halves non-empty and within 30% of each other
[ "$a" -gt 0 ] && [ "$b" -gt 0 ] || ok=0
if [ "$a" -gt "$b" ]; then d=$(( (a - b) * 100 / a )); else d=$(( (b - a) * 100 / b )); fi
[ "$d" -lt 30 ] || ok=0
echo "$out" | grep -qE '^wrap bands=[2-9][0-9]*$' || ok=0
echo "$out" | grep -qx 'layout2 ok=1' || ok=0
echo "$out" | grep -qx 'layout-draw hr=00000000 runs=1 glyphs=2 ok=1' || ok=0
echo "$out" | grep -qE '^drawglyphrun px=[1-9][0-9]*$' || ok=0
echo "$out" | grep -q 'AUTO-STUB' && ok=0
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P2B_DWRITE_PASS"; else echo "P2B_DWRITE_FAIL"; exit 1; fi
