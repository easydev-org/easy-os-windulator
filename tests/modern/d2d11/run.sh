#!/usr/bin/env bash
# P3.2 Direct2D 1.1 + DirectWrite 1.x gate: Factory1::CreateDevice,
# Device::CreateDeviceContext, Bitmap1 (Map/Unmap), Clear/FillRectangle,
# ColorMatrix effect via DrawImage; DW Factory2 font fallback MapCharacters,
# TextLayout1 character spacing in DrawGlyphRun advances, underline +
# strikethrough callbacks, FontFace glyph indices / design metrics / face metrics.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_d2d11 (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/d2d11_probe.c" -o "$OUT/d2d11_probe.exe" 2>/dev/null
"$CC" -O1 "$HERE/dwrite1_probe.c" -o "$OUT/dwrite1_probe.exe" 2>/dev/null
"$CC" -O1 "$HERE/d2d_on_d3d11_probe.c" -o "$OUT/d2d_on_d3d11_probe.exe" 2>/dev/null
"$CC" -O1 "$HERE/d2d_present_probe.c" -o "$OUT/d2d_present_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_d2d11.XXXXXX")"
set +e
o1="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/d2d11_probe.exe" 2>/dev/null | tr -d '\r')"; r1=$?
o2="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/dwrite1_probe.exe" 2>/dev/null | tr -d '\r')"; r2=$?
o3="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/d2d_on_d3d11_probe.exe" 2>/dev/null | tr -d '\r')"; r3=$?
o4="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/d2d_present_probe.exe" 2>/dev/null | tr -d '\r')"; r4=$?
set -e
echo "$o1"; echo "$o2"; echo "$o3"; echo "$o4"
rm -rf "$WROOT"
ok=1
[ "$r1" -eq 0 ] || { echo "d2d11 exit $r1"; ok=0; }
[ "$r2" -eq 0 ] || { echo "dwrite1 exit $r2"; ok=0; }
echo "$o1" | grep -qx 'factory1 hr=00000000 ok=1' || { echo "Factory1 failed"; ok=0; }
echo "$o1" | grep -qx 'create-device hr=00000000 ok=1' || { echo "CreateDevice failed"; ok=0; }
echo "$o1" | grep -qx 'create-dc hr=00000000 ok=1' || { echo "CreateDeviceContext failed"; ok=0; }
echo "$o1" | grep -qx 'create-bitmap1 hr=00000000 ok=1' || { echo "CreateBitmap1 failed"; ok=0; }
echo "$o1" | grep -qx 'bitmap1 size=8x8 options=0' || { echo "Bitmap1 size failed"; ok=0; }
echo "$o1" | grep -qx 'target-set=1' || { echo "SetTarget failed"; ok=0; }
echo "$o1" | grep -qx 'map hr=00000000 pitch=32 px00=ff0000 px55=ffffff' || { echo "Bitmap1 fill failed"; ok=0; }
echo "$o1" | grep -qx 'create-effect hr=00000000 ok=1 props=3' || { echo "CreateEffect failed"; ok=0; }
echo "$o1" | grep -qx 'effect-set value=00000000 inputs=1' || { echo "Effect property failed"; ok=0; }
echo "$o1" | grep -qx 'colormatrix swap px=0000ff/00ff00/ff0000/ffffff' || { echo "ColorMatrix effect pixels wrong"; ok=0; }
echo "$o2" | grep -qx 'dw factory2 hr=00000000 ok=1' || { echo "DWriteFactory2 failed"; ok=0; }
echo "$o2" | grep -qx 'fallback hr=00000000 ok=1' || { echo "GetSystemFontFallback failed"; ok=0; }
echo "$o2" | grep -qx 'mapchars hr=00000000 mapped=3 font=1 scale=1.0' || { echo "MapCharacters failed"; ok=0; }
echo "$o2" | grep -qE '^draw0 hr=00000000 runs=1 adv=[0-9.]+$' || { echo "layout draw failed"; ok=0; }
echo "$o2" | grep -qx 'spacing set=00000000 get=00000000 lead=5.0 trail=5.0 adv_delta=20.0' || { echo "character spacing failed"; ok=0; }
echo "$o2" | grep -qx 'underline=1 strike=1' || { echo "underline/strikethrough callbacks failed"; ok=0; }
echo "$o2" | grep -qE '^fontface glyphcount=4000 indices=65/66/67 metrics=00000000/00000000 awA=[1-9][0-9]* em=2048 asc=1901 desc=483$' || { echo "FontFace metrics failed"; ok=0; }
# P4: real D2D1-on-D3D11 interop (CreateBitmapFromDxgiSurface -> render ->
# D3D11 staging readback)
[ "$r3" -eq 0 ] || { echo "d2d_on_d3d11 exit $r3"; ok=0; }
echo "$o3" | grep -qx 'bitmap-from-dxgi hr=00000000 ok=1' || { echo "CreateBitmapFromDxgiSurface failed"; ok=0; }
echo "$o3" | grep -qx 'bitmap size=8x8' || { echo "DXGI bitmap size wrong"; ok=0; }
echo "$o3" | grep -qx 'pixel in=ff0000 out=ffffff' || { echo "D2D-on-D3D11 pixels wrong"; ok=0; }
echo "$o3" | grep -qx 'd2d-on-d3d11-done ok=1' || { echo "D2D-on-D3D11 probe did not finish"; ok=0; }
# P4: end-to-end D2D1-on-D3D11 present (swap chain back buffer -> D2D ->
# Present -> window DC readback)
[ "$r4" -eq 0 ] || { echo "d2d_present exit $r4"; ok=0; }
echo "$o4" | grep -qx 'getbuffer hr=00000000 back=1' || { echo "swapchain GetBuffer failed"; ok=0; }
echo "$o4" | grep -qx 'bitmap-from-dxgi hr=00000000 ok=1' || { echo "present probe bitmap-from-dxgi failed"; ok=0; }
echo "$o4" | grep -qx 'present hr=00000000' || { echo "Present failed"; ok=0; }
echo "$o4" | grep -qx 'client=200x160 pixel in=ff0000 out=ffffff' || { echo "present readback pixels wrong"; ok=0; }
echo "$o4" | grep -qx 'd2d-present-done ok=1' || { echo "present probe did not finish"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_D2D11_PASS"; else echo "P3_MODERN_D2D11_FAIL"; exit 1; fi
