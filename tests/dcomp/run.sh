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
# P4.4: WS_EX_LAYERED windows (SetLayeredWindowAttributes LWA_ALPHA +
# UpdateLayeredWindow with a premultiplied 32bpp BGRA DIB) verified from the
# composited framebuffer PPM: 50% red over white = (255,127,127); premultiplied
# 50%-alpha blue over white = (127,127,255).
"$CC" -O1 "$HERE/layered_probe.c" -o "$OUT/layered_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT2="$(mktemp -d "$WTMP/windulator_layered.XXXXXX")"
PPM="$WROOT2/layered.ppm"
set +e
lout="$(WINDULATOR_ROOT="$WROOT2" WINDULATOR_FRAMEBUFFER="$PPM" timeout 20 "$RT" "$OUT/layered_probe.exe" 2>/dev/null | tr -d '\r')"; lrc=$?
set -e
echo "$lout"
[ "$lrc" -eq 0 ] || { echo "layered probe exit $lrc"; ok=0; }
echo "$lout" | grep -qx 'set-lwa=1 get-lwa=1 alpha=128 flags=2' || { echo "Set/GetLayeredWindowAttributes failed"; ok=0; }
echo "$lout" | grep -qx 'update-layered=1' || { echo "UpdateLayeredWindow failed"; ok=0; }
echo "$lout" | grep -qx 'layered-done' || { echo "layered probe did not finish"; ok=0; }
if [ -f "$PPM" ]; then
  python3 - "$PPM" <<'PYE' || ok=0
import sys
d = open(sys.argv[1], 'rb').read()
i = d.index(b'255\n') + 4
W = 1024
def px(x, y):
    o = i + (y * W + x) * 3
    return d[o], d[o+1], d[o+2]
lwa = px(20, 20); ulw = px(70, 20); bg = px(150, 100)
print(f"layered lwa={lwa} ulw={ulw} bg={bg}")
ok = (lwa[0] > 240 and 100 <= lwa[1] <= 150 and 100 <= lwa[2] <= 150
      and ulw[2] > 240 and 100 <= ulw[0] <= 150 and 100 <= ulw[1] <= 150
      and bg == (255, 255, 255))
sys.exit(0 if ok else 1)
PYE
else
  echo "layered framebuffer missing"; ok=0
fi
rm -rf "$WROOT2"
# P4.5: DirectComposition animation (CreateAnimation/AddCubic/End) +
# effect group opacity (CreateEffectGroup/SetOpacity/SetEffect): 50%-opacity
# green bitmap composed at the animated offset -> (128,255,128).
"$CC" -O1 "$HERE/dcomp_anim_probe.c" -o "$OUT/dcomp_anim_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT3="$(mktemp -d "$WTMP/windulator_dcompanim.XXXXXX")"
set +e
aout="$(WINDULATOR_ROOT="$WROOT3" timeout 20 "$RT" "$OUT/dcomp_anim_probe.exe" 2>/dev/null | tr -d '\r')"; arc=$?
set -e
echo "$aout"
[ "$arc" -eq 0 ] || { echo "dcomp anim probe exit $arc"; ok=0; }
echo "$aout" | grep -qx 'create-anim hr=00000000 ok=1' || { echo "CreateAnimation failed"; ok=0; }
echo "$aout" | grep -qx 'anim-addcubic=00000000 anim-end=00000000' || { echo "AddCubic/End failed"; ok=0; }
echo "$aout" | grep -qx 'create-effect hr=00000000 ok=1' || { echo "CreateEffectGroup failed"; ok=0; }
echo "$aout" | grep -qx 'set-opacity=00000000' || { echo "SetOpacity failed"; ok=0; }
echo "$aout" | grep -qx 'set-effect=00000000' || { echo "SetEffect failed"; ok=0; }
echo "$aout" | grep -qx 'pixel in=80ff80 out=ffffff' || { echo "animated opacity pixel mismatch"; ok=0; }
echo "$aout" | grep -qx 'dcomp-anim-probe-done ok=1' || { echo "dcomp anim probe did not finish"; ok=0; }
rm -rf "$WROOT3"
# P4.6: DirectComposition transforms (translate + scale -> transform group ->
# visual SetTransform) and IDCompositionRectangleClip (CreateRectangleClip /
# SetLeft/Top/Right/Bottom -> SetClip): 8x8 bitmap -> 16x16 at (10,10), clipped
# to local x<5 -> screen x<20.
"$CC" -O1 "$HERE/dcomp_xform_probe.c" -o "$OUT/dcomp_xform_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT4="$(mktemp -d "$WTMP/windulator_dcompxf.XXXXXX")"
set +e
xout="$(WINDULATOR_ROOT="$WROOT4" timeout 20 "$RT" "$OUT/dcomp_xform_probe.exe" 2>/dev/null | tr -d '\r')"; xrc=$?
set -e
echo "$xout"
[ "$xrc" -eq 0 ] || { echo "dcomp xform probe exit $xrc"; ok=0; }
echo "$xout" | grep -qx 'translate hr=00000000 ok=1' || { echo "CreateTranslateTransform failed"; ok=0; }
echo "$xout" | grep -qx 'scale hr=00000000 ok=1' || { echo "CreateScaleTransform failed"; ok=0; }
echo "$xout" | grep -qx 'group hr=00000000 ok=1' || { echo "CreateTransformGroup failed"; ok=0; }
echo "$xout" | grep -qx 'set-transform hr=00000000' || { echo "SetTransform failed"; ok=0; }
echo "$xout" | grep -qx 'clip hr=00000000 ok=1' || { echo "CreateRectangleClip failed"; ok=0; }
echo "$xout" | grep -qx 'set-clip hr=00000000' || { echo "SetClip failed"; ok=0; }
echo "$xout" | grep -qx 'pixel in=00ff00 clipped=ffffff below=ffffff' || { echo "transform/clip pixel mismatch"; ok=0; }
echo "$xout" | grep -qx 'dcomp-xform-probe-done ok=1' || { echo "dcomp xform probe did not finish"; ok=0; }
rm -rf "$WROOT4"
# P4.7: DirectComposition drop shadow (CreateShadow: blur 4, black, offset
# 4,4 -> Visual::SetEffect): green 8x8 bitmap at (10,10) with a dark shadow.
"$CC" -O1 "$HERE/dcomp_shadow_probe.c" -o "$OUT/dcomp_shadow_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT5="$(mktemp -d "$WTMP/windulator_dcompsh.XXXXXX")"
set +e
shout="$(WINDULATOR_ROOT="$WROOT5" timeout 20 "$RT" "$OUT/dcomp_shadow_probe.exe" 2>/dev/null | tr -d '\r')"; shrc=$?
set -e
echo "$shout"
[ "$shrc" -eq 0 ] || { echo "dcomp shadow probe exit $shrc"; ok=0; }
echo "$shout" | grep -qx 'create-shadow hr=00000000 ok=1' || { echo "CreateShadow failed"; ok=0; }
echo "$shout" | grep -qx 'set-effect hr=00000000' || { echo "SetEffect(shadow) failed"; ok=0; }
echo "$shout" | grep -qx 'pixel inside=00ff00 shadow=7f7f7f far=ffffff' || { echo "shadow pixel mismatch"; ok=0; }
echo "$shout" | grep -qx 'dcomp-shadow-probe-done ok=1' || { echo "dcomp shadow probe did not finish"; ok=0; }
rm -rf "$WROOT5"
# P4.8: DWM backdrop (Mica DWMWA_SYSTEMBACKDROP_TYPE=2 -> 0xF3F3F3,
# DwmEnableBlurBehindWindow -> 0xE0E0E0) tints white client pixels; a normal
# window stays white.
"$CC" -O1 "$HERE/dwm_backdrop_probe.c" -o "$OUT/dwm_backdrop_probe.exe" -lgdi32 -luser32 -ldwmapi 2>/dev/null
WROOT6="$(mktemp -d "$WTMP/windulator_dwm.XXXXXX")"
PPM2="$WROOT6/backdrop.ppm"
set +e
dout="$(WINDULATOR_ROOT="$WROOT6" WINDULATOR_FRAMEBUFFER="$PPM2" timeout 20 "$RT" "$OUT/dwm_backdrop_probe.exe" 2>/dev/null | tr -d '\r')"; drc=$?
set -e
echo "$dout"
[ "$drc" -eq 0 ] || { echo "dwm backdrop probe exit $drc"; ok=0; }
echo "$dout" | grep -qx 'set-mica hr=00000000 set-blur hr=00000000 mica_type=2 blur_type=1' || { echo "DWM backdrop attributes wrong"; ok=0; }
echo "$dout" | grep -qx 'dwm-backdrop-done' || { echo "DWM backdrop probe did not finish"; ok=0; }
if [ -f "$PPM2" ]; then
  python3 - "$PPM2" <<'PYE' || ok=0
import sys
d = open(sys.argv[1], 'rb').read()
i = d.index(b'255\n') + 4
W = 1024
def px(x, y):
    o = i + (y * W + x) * 3
    return d[o], d[o+1], d[o+2]
n = px(50, 50); m = px(170, 50); b = px(290, 50)
print(f"backdrop normal={n} mica={m} blur={b}")
ok = n == (255, 255, 255) and m == (243, 243, 243) and b == (224, 224, 224)
sys.exit(0 if ok else 1)
PYE
else
  echo "backdrop framebuffer missing"; ok=0
fi
rm -rf "$WROOT6"
# P4.9: DirectComposition effect-group composition (opacity 0.5 + drop shadow
# in one EffectGroup via SetEffect): inside 80ff80, shadow darkened, far white.
"$CC" -O1 "$HERE/dcomp_effect_compose_probe.c" -o "$OUT/dcomp_effect_compose_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT7="$(mktemp -d "$WTMP/windulator_dcompec.XXXXXX")"
set +e
eout="$(WINDULATOR_ROOT="$WROOT7" timeout 20 "$RT" "$OUT/dcomp_effect_compose_probe.exe" 2>/dev/null | tr -d '\r')"; erc=$?
set -e
echo "$eout"
[ "$erc" -eq 0 ] || { echo "dcomp effect-compose probe exit $erc"; ok=0; }
echo "$eout" | grep -qx 'create-effect hr=00000000 ok=1' || { echo "CreateEffectGroup failed"; ok=0; }
echo "$eout" | grep -qx 'create-shadow hr=00000000 ok=1' || { echo "CreateShadow failed"; ok=0; }
echo "$eout" | grep -qx 'set-opacity=00000000 compose-shadow=00000000' || { echo "effect composition failed"; ok=0; }
echo "$eout" | grep -qx 'pixel inside=80ff80 shadow=bfbfbf far=ffffff' || { echo "effect-compose pixel mismatch"; ok=0; }
echo "$eout" | grep -qx 'dcomp-effect-compose-done ok=1' || { echo "effect-compose probe did not finish"; ok=0; }
rm -rf "$WROOT7"
# P4.10: DirectComposition SetCompositeMode(DESTINATION_INVERT): opaque black
# bitmap inverts white destination to black (in=000000 far=ffffff).
"$CC" -O1 "$HERE/dcomp_composite_probe.c" -o "$OUT/dcomp_composite_probe.exe" -lgdi32 -luser32 2>/dev/null
WROOT8="$(mktemp -d "$WTMP/windulator_dcompcm.XXXXXX")"
set +e
cmout="$(WINDULATOR_ROOT="$WROOT8" timeout 20 "$RT" "$OUT/dcomp_composite_probe.exe" 2>/dev/null | tr -d '\r')"; cmrc=$?
set -e
echo "$cmout"
[ "$cmrc" -eq 0 ] || { echo "dcomp composite probe exit $cmrc"; ok=0; }
echo "$cmout" | grep -qx 'set-composite-mode hr=00000000' || { echo "SetCompositeMode failed"; ok=0; }
echo "$cmout" | grep -qx 'pixel in=000000 far=ffffff' || { echo "composite mode pixel mismatch"; ok=0; }
echo "$cmout" | grep -qx 'dcomp-composite-done ok=1' || { echo "composite probe did not finish"; ok=0; }
rm -rf "$WROOT8"
# P4.11: DWM thumbnail (DwmRegisterThumbnail + DwmUpdateThumbnailProperties):
# red 100x100 source drawn at 50% opacity into dst rect (100,0)-(200,100) on
# white -> thumb pixel (255,127,127), dst left stays white.
"$CC" -O1 "$HERE/dwm_thumb_probe.c" -o "$OUT/dwm_thumb_probe.exe" -lgdi32 -luser32 -ldwmapi 2>/dev/null
WROOT9="$(mktemp -d "$WTMP/windulator_dwmth.XXXXXX")"
PPM3="$WROOT9/thumb.ppm"
set +e
thout="$(WINDULATOR_ROOT="$WROOT9" WINDULATOR_FRAMEBUFFER="$PPM3" timeout 20 "$RT" "$OUT/dwm_thumb_probe.exe" 2>/dev/null | tr -d '\r')"; thrc=$?
set -e
echo "$thout"
[ "$thrc" -eq 0 ] || { echo "dwm thumb probe exit $thrc"; ok=0; }
echo "$thout" | grep -qx 'register hr=00000000 ok=1' || { echo "DwmRegisterThumbnail failed"; ok=0; }
echo "$thout" | grep -qx 'update hr=00000000' || { echo "DwmUpdateThumbnailProperties failed"; ok=0; }
echo "$thout" | grep -qx 'dwm-thumb-done' || { echo "dwm thumb probe did not finish"; ok=0; }
if [ -f "$PPM3" ]; then
  python3 - "$PPM3" <<'PYE' || ok=0
import sys
d = open(sys.argv[1], 'rb').read()
i = d.index(b'255\n') + 4
W = 1024
def px(x, y):
    o = i + (y * W + x) * 3
    return d[o], d[o+1], d[o+2]
left = px(50, 50); thumb = px(150, 50)
print(f"thumb left={left} thumb={thumb}")
ok = left == (255, 255, 255) and thumb[0] > 240 and 100 <= thumb[1] <= 150 and 100 <= thumb[2] <= 150
sys.exit(0 if ok else 1)
PYE
else
  echo "thumb framebuffer missing"; ok=0
fi
rm -rf "$WROOT9"
if [ "$ok" -eq 1 ]; then echo "P4_DCOMP_PASS"; else echo "P4_DCOMP_FAIL"; exit 1; fi
