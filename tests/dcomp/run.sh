#!/usr/bin/env bash
# P4.3 DirectComposition gate: dcomp.dll -> DCompositionCreateDevice ->
# CreateTargetForHwnd/CreateVisual -> IDCompositionVisual::SetContent (ID2D1Bitmap1)
# + offsets + AddVisual + SetRoot + Commit; verifies the composed pixels land in
# the window DC at the visual offset (in=00ff00, out=ffffff).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP dcomp (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/dcomp_probe.c" -o "$OUT/dcomp_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_dcomp.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 30 "$RT" "$OUT/dcomp_probe.exe" 2>/dev/null | tr -d '\r')"; rc=$?
set -e
echo "$out"
rm -rf "$WROOT"
ok=1
[ "$rc" -eq 0 ] || { echo "dcomp exit $rc"; ok=0; }
echo "$out" | grep -qx 'dcomp.dll=1 d2d1.dll=1' || { echo "dcomp/d2d load failed"; ok=0; }
echo "$out" | grep -qx 'proc=1/1' || { echo "procs missing"; ok=0; }
echo "$out" | grep -qx 'create-device hr=00000000 ok=1' || { echo "CreateDevice failed"; ok=0; }
echo "$out" | grep -qx 'create-target hr=00000000 ok=1' || { echo "CreateTargetForHwnd failed"; ok=0; }
echo "$out" | grep -qx 'create-visual hr=00000000/00000000 ok=1/1' || { echo "CreateVisual failed"; ok=0; }
echo "$out" | grep -qx 'set-content hr=00000000' || { echo "SetContent failed"; ok=0; }
echo "$out" | grep -qx 'add-visual hr=00000000' || { echo "AddVisual failed"; ok=0; }
echo "$out" | grep -qx 'set-root hr=00000000' || { echo "SetRoot failed"; ok=0; }
echo "$out" | grep -qx 'commit hr=00000000' || { echo "Commit failed"; ok=0; }
echo "$out" | grep -qx 'pixel in=00ff00 out=ffffff' || { echo "composed pixel mismatch"; ok=0; }
echo "$out" | grep -qx 'dcomp-probe-done ok=1' || { echo "probe did not finish"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P4_DCOMP_PASS"; else echo "P4_DCOMP_FAIL"; exit 1; fi
