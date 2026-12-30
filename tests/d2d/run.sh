#!/usr/bin/env bash
# P2 Direct2D-on-GDI gate: a software d2d1.dll (ID2D1Factory, DC and Hwnd
# render targets, solid brushes, rectangle/ellipse/line/geometry drawing,
# transform, opacity, clip, bitmap, DrawText) rendered into the GDI software
# surfaces.  d2d.exe asserts the rasterizer output via GetDIBits and the
# HwndRenderTarget output via the composited framebuffer.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP d2d (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/d2d.c" -o "$OUT/d2d.exe" -luser32 -lgdi32 2>/dev/null

WROOT="$(mktemp -d "$WTMP/windulator_d2d_root.XXXXXX")"
set +e
out="$(WINDULATOR_FRAMEBUFFER="$OUT/d2d.ppm" WINDULATOR_WINDOWS_DUMP=1 WINDULATOR_AUTOSTUB_REPORT=1 \
  WINDULATOR_INPUT=$'timer\ntimer\nquit' WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/d2d.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -qx 'd2d1.dll=1 proc=1' || ok=0
echo "$out" | grep -qx 'factory hr=00000000 ok=1' || ok=0
echo "$out" | grep -qx 'factory1=00000000/1 qi=1 factory2=00000000/1 qi=1 factory3=00000000/1 qi=1' || ok=0
echo "$out" | grep -qx 'dpi=96,96' || ok=0
echo "$out" | grep -qx 'qi-rt=80004002 bad=0' || ok=0
echo "$out" | grep -qx 'dcrt hr=00000000 ok=1' || ok=0
echo "$out" | grep -qx 'bind hr=00000000' || ok=0
echo "$out" | grep -qx 'brushes=1111' || ok=0
echo "$out" | grep -qx 'fill red=ff0000 white=ffffff ellipse=0000ff stroke=00ff00 line=ff0000' || ok=0
echo "$out" | grep -qE '^aa_edge=[1-9][0-9]*$' || ok=0
echo "$out" | grep -qx 'path geom=00000000 sink=00000000 in=ff0000 out=ffffff contains=1 curve=[1-9][0-9]*' || ok=0
echo "$out" | grep -qx 'geom hr=00000000 ok=1' || ok=0
echo "$out" | grep -qx 'geom red=ff0000' || ok=0
echo "$out" | grep -qx 'opacity=0.50 pink=ff7f7f' || ok=0
echo "$out" | grep -qx 'clip in=00ff00 out=ffffff' || ok=0
echo "$out" | grep -qx 'bitmap hr=00000000 ok=1' || ok=0
echo "$out" | grep -qx 'bitmap size=4x4' || ok=0
echo "$out" | grep -qE '^drawn bitmap=00ff00 text_px=[1-9][0-9]*$' || ok=0
echo "$out" | grep -qx 'size=64x64 pixel=64x64 dpi=96 fmt=87/1 max=4096' || ok=0
echo "$out" | grep -qx 'hrt hr=00000000 ok=1 hwnd=1' || ok=0
echo "$out" | grep -qx 'hrt size=200x120' || ok=0
echo "$out" | grep -q 'AUTO-STUB' && ok=0
if [ -f "$OUT/d2d.ppm" ]; then
  python3 - "$OUT/d2d.ppm" <<'PY' || ok=0
import sys
from collections import Counter
d = open(sys.argv[1], 'rb').read(); px = d[d.index(b'255\n') + 4:]; W = 1024
c = Counter()
for y in range(90, 270):
    for x in range(90, 350):
        o = (y * W + x) * 3; c[px[o:o+3]] += 1
blue = c.get(b'\x00\x00\xff', 0); green = c.get(b'\x00\xff\x00', 0)
print(f"d2d hwnd frame blue={blue} green={green}")
assert blue > 30000, f"HwndRenderTarget clear not composited ({blue})"
assert green > 1000, f"HwndRenderTarget fill not composited ({green})"
PY
else
  echo "framebuffer missing"; ok=0
fi
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P2_DIRECT2D_GDI_PASS"; else echo "P2_DIRECT2D_GDI_FAIL"; exit 1; fi
