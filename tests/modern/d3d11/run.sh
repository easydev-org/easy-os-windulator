#!/usr/bin/env bash
# P4.1 software D3D11/DXGI gate: CreateDXGIFactory1 -> EnumAdapters1 (WARP
# software adapter) -> D3D11CreateDevice (feature level 0xb100) -> texture +
# RTV + Clear + shaders + input layout + vertex buffer + Draw (triangle list /
# strip) -> CopyResource + Map readback (red pixel + second colour) ->
# CreateSwapChain + GetBuffer + Clear + Present; the presented window is
# checked in the frame-buffer PPM (red).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_d3d11 (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/d3d11_probe.c" -o "$OUT/d3d11_probe.exe" -ld3d11 -ldxgi -luser32 -ldxguid -luuid 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_d3d11.XXXXXX")"
PPM="$WROOT/d3d.ppm"
INP=$(printf 'timer\ntimer\ntimer\nquit\n')
set +e
out="$(WINDULATOR_INPUT="$INP" WINDULATOR_ROOT="$WROOT" WINDULATOR_FRAMEBUFFER="$PPM" timeout 25 "$RT" "$OUT/d3d11_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'd3d11 load=1/1/1' || { echo "d3d11/dxgi exports missing"; ok=0; }
echo "$out" | grep -qx 'dxgi factory=00000000 adapter=00000000 software=1 name=Windulator Software Adapter (WARP)' || { echo "DXGI factory/adapter failed"; ok=0; }
echo "$out" | grep -qx 'device create=00000000 ok=1/1 level=b100' || { echo "D3D11CreateDevice failed"; ok=0; }
echo "$out" | grep -qx 'device feature_level=b100' || { echo "GetFeatureLevel failed"; ok=0; }
echo "$out" | grep -qx 'rt texture=00000000 rtv=00000000 ok=1/1' || { echo "CreateTexture2D/RTV failed"; ok=0; }
echo "$out" | grep -qx 'shaders vs=00000000 ps=00000000 layout=00000000' || { echo "shaders/input layout failed"; ok=0; }
echo "$out" | grep -qx 'draw vb=00000000 drawn=1' || { echo "vertex buffer/draw failed"; ok=0; }
echo "$out" | grep -qE '^map hr=00000000 pitch=256 p00=255,0,0 pTR=0,0,64 pBR=0,[0-9]+,2[0-9][0-9]$' || { echo "Map readback pixels wrong"; ok=0; }
echo "$out" | grep -qx 'readback red=1 other=1' || { echo "draw readback failed"; ok=0; }
echo "$out" | grep -qx 'swapchain create=00000000 back=00000000 present=00000000' || { echo "swap chain failed"; ok=0; }
python3 - "$PPM" <<'PYE'
import sys
d = open(sys.argv[1], 'rb').read()
i = d.index(b'255\n') + 4
W = 1024
def px(x, y):
    o = i + (y * W + x) * 3
    return d[o], d[o+1], d[o+2]
# window at (40,40) 160x120, back buffer cleared red and presented
p = px(100, 100)
print(f"frame window={p}")
sys.exit(0 if p == (255, 0, 0) else 1)
PYE
[ $? -eq 0 ] || { echo "Present to window frame failed"; ok=0; }
rm -rf "$WROOT"
# P5.2 pipeline: texture sampling (POINT + LINEAR), depth buffer (R32_FLOAT
# DSV + LESS test), alpha blend (SRC_ALPHA/INV_SRC_ALPHA), rasterizer cull
# (BACK keeps front, FRONT culls it).
"$CC" -O1 "$HERE/d3d11_probe2.c" -o "$OUT/d3d11_probe2.exe" -ld3d11 -ldxgi -luser32 -ldxguid -luuid 2>/dev/null
o2="$(WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/d3d11_probe2.exe" 2>/dev/null | tr -d '\r')"
echo "$o2"
echo "$o2" | grep -qE '^tex srv=00000000 point TL=2[0-9][0-9],[0-9]+,([0-9]|[1-5][0-9]) TR=([0-9]|[1-5][0-9]),2[0-9][0-9],([0-9]|[1-5][0-9]) BL=([0-9]|[1-5][0-9]),([0-9]|[1-5][0-9]),2[0-9][0-9] BR=2[0-9][0-9],2[0-9][0-9],2[0-9][0-9]$' || { echo "texture POINT sampling failed"; ok=0; }
echo "$o2" | grep -qE '^tex linear mid=[0-9]+,[0-9]+,[0-9]+$' || { echo "texture LINEAR sampling failed"; ok=0; }
echo "$o2" | grep -qx 'depth pixel=0,0,255 (expect blue 0,0,255)' || { echo "depth test failed"; ok=0; }
echo "$o2" | grep -qE '^blend pixel=1[0-9][0-9],1[0-9][0-9],0 ' || { echo "alpha blend failed"; ok=0; }
echo "$o2" | grep -qx 'cull back pixel=0,0,255 (expect blue 0,0,255)' || { echo "cull back failed"; ok=0; }
echo "$o2" | grep -qx 'cull front pixel=0,0,0 (expect 0,0,0)' || { echo "cull front failed"; ok=0; }
echo "$o2" | grep -qx 'RESULT tex=1 linear=1 depth=1 blend=1 cull=1/1' || { echo "d3d11 pipeline summary failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P4_MODERN_D3D11_PASS"; else echo "P4_MODERN_D3D11_FAIL"; exit 1; fi
