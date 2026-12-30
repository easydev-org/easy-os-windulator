#!/usr/bin/env bash
# P3.1 imaging gate: WIC (windowscodecs.dll) PNG/BMP decode, 24bpp conversion,
# bilinear scaling, PNG encode round-trip, JPEG encode+decode round-trip;
# GDI+ (gdiplus.dll) startup, bitmap load, image graphics fill, TrueType text
# draw, PNG save.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_imaging (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/imaging_probe.c" -o "$OUT/imaging_probe.exe" -lole32 -luser32 2>/dev/null
IMGDIR="/home/easy-os-windulator/tmp/p3img"; rm -rf "$IMGDIR"; mkdir -p "$IMGDIR"
WROOT="$(mktemp -d "$WTMP/windulator_modern_imaging.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/imaging_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || { echo "exit code $rc"; ok=0; }
echo "$out" | grep -qx 'wic factory hr=00000000 ok=1' || { echo "WIC factory failed"; ok=0; }
echo "$out" | grep -qx 'wic decode init=00000000 hr=00000000 frames=1 frame=00000000 size=8x8 copy=00000000' || { echo "PNG decode failed"; ok=0; }
echo "$out" | grep -qx 'wic px TL=ff0000 TR=00ff00 BL=0000ff BR=ffffff' || { echo "PNG pixels wrong"; ok=0; }
echo "$out" | grep -qx 'wic bmp hr=00000000 px=ff0000/00ff00/0000ff/ffffff' || { echo "BMP decode failed"; ok=0; }
echo "$out" | grep -qx 'wic convert hr=00000000 copy=00000000 bgr=0000ff' || { echo "format convert failed"; ok=0; }
echo "$out" | grep -qx 'wic scale hr=00000000 copy=00000000 center=9fbfbf' || { echo "scaler failed"; ok=0; }
echo "$out" | grep -qx 'wic encode hr=00000000/00000000 init=00000000 write=00000000 commit=00000000/00000000 reopen=00000000 px=ff0000/00ff00/0000ff/ffffff' || { echo "PNG encode roundtrip failed"; ok=0; }
echo "$out" | grep -qE '^wic jpeg enc=00000000/00000000 decode=00000000 TL=[1-9][0-9]*/0/0 BR=[1-9][0-9]*/[1-9][0-9]*/[1-9][0-9]*$' || { echo "JPEG roundtrip failed"; ok=0; }
echo "$out" | grep -qx 'gdiplus startup=0 ok=1' || { echo "GDI+ startup failed"; ok=0; }
echo "$out" | grep -qx 'gdiplus load=0 size=8x8' || { echo "GDI+ load failed"; ok=0; }
echo "$out" | grep -qx 'gdiplus px before=00ff00 c1=00ff00 c2=ffffff' || { echo "GDI+ fill/read failed"; ok=0; }
echo "$out" | grep -qE '^gdiplus text draw=0 dark=[1-9][0-9]* bg=ffffffff$' || { echo "GDI+ text failed"; ok=0; }
echo "$out" | grep -qx 'gdiplus save=0' || { echo "GDI+ save failed"; ok=0; }
[ -s "$IMGDIR/gdiplus_out.png" ] || { echo "gdiplus_out.png missing"; ok=0; }
[ -s "$IMGDIR/roundtrip.png" ] || { echo "roundtrip.png missing"; ok=0; }
[ -s "$IMGDIR/rt.jpg" ] || { echo "rt.jpg missing"; ok=0; }
# PNG signature check on the saved files
head -c 8 "$IMGDIR/gdiplus_out.png" 2>/dev/null | od -An -tx1 | tr -d ' \n' | grep -q '89504e470d0a1a0a' || { echo "gdiplus_out.png bad signature"; ok=0; }
rm -rf "$WROOT" "$IMGDIR"
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_IMAGING_PASS"; else echo "P3_MODERN_IMAGING_FAIL"; exit 1; fi
