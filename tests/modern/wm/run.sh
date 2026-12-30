#!/usr/bin/env bash
# P4.0 window-manager gate: GWL index round-trips (STYLE/EXSTYLE/WNDPROC/ID/
# USERDATA), child navigation (GetTopWindow/GetWindow GW_HWNDNEXT/PREV/
# GW_CHILD), GetAncestor/IsChild, z-order (HWND_TOP/BOTTOM/TOPMOST/NOTOPMOST/
# after), FindWindowW, EnableWindow/IsWindowEnabled, SetActiveWindow ->
# WM_ACTIVATE + GetForegroundWindow, and WS_CLIPCHILDREN compositing verified
# from the frame-buffer PPM (child blue survives the parent's full red paint).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_wm (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/wm_probe.c" -o "$OUT/wm_probe.exe" -luser32 -lgdi32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_wm.XXXXXX")"
PPM="$WROOT/wm.ppm"
INP=$(printf 'timer\ntimer\ntimer\nquit\n')
set +e
out="$(WINDULATOR_INPUT="$INP" WINDULATOR_ROOT="$WROOT" WINDULATOR_FRAMEBUFFER="$PPM" timeout 20 "$RT" "$OUT/wm_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'gwl style_ok=1 exstyle_tool=1 proc_ok=1 id=119 ud=abcd style_set=1 clip=1' || { echo "GWL round-trip failed"; ok=0; }
echo "$out" | grep -qx 'child top=1 next=1 prev=1 anc_root=1 ischild=1/0' || { echo "child navigation failed"; ok=0; }
echo "$out" | grep -qx 'zorder top_first=1 a_topmost=1 b_above_c=1 c_above_w=1 b_bottom=1' || { echo "z-order failed"; ok=0; }
echo "$out" | grep -qx 'zorder notopmost=1' || { echo "HWND_NOTOPMOST failed"; ok=0; }
echo "$out" | grep -qx 'zorder after=1' || { echo "z-order after-hwnd failed"; ok=0; }
echo "$out" | grep -qx 'find=1/1/1' || { echo "FindWindowW failed"; ok=0; }
echo "$out" | grep -qx 'enable was=1 disabled=1 enabled=1' || { echo "EnableWindow failed"; ok=0; }
echo "$out" | grep -qx 'activate msgs=1 active_ok=1 fg=1' || { echo "activation failed"; ok=0; }
# P4.0b: drag-move (caption), drag-resize (corner + right edge), WM_NCHITTEST
# defaults and the modal input queue (dialog intercepts keys/clicks).
"$CC" -O1 "$HERE/wm2_probe.c" -o "$OUT/wm2_probe.exe" -luser32 -lgdi32 2>/dev/null
INP_DRAG=$(printf 'click:200,108\nmousemove:240,138\nmouseup:240,138\nclick:438,328\nmousemove:468,348\nmouseup:468,348\nclick:468,200\nmousemove:488,200\nmouseup:488,200\nquit\n')
o2="$(WM2_PHASE=drag WINDULATOR_INPUT="$INP_DRAG" WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/wm2_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$o2"
echo "$o2" | grep -qx 'nchittest cap=2 right=11 bottom=15 corner=17 client=1' || { echo "WM_NCHITTEST default failed"; ok=0; }
echo "$o2" | grep -qE '^drag move=140,130 size=300x200 size_msgs=[0-9]+$' || { echo "caption drag-move failed"; ok=0; }
echo "$o2" | grep -qE '^drag corner=350x220 size_msgs=[0-9]+$' || { echo "corner drag-resize failed"; ok=0; }
echo "$o2" | grep -qE '^drag right=350x220$' || { echo "right-edge drag-resize failed"; ok=0; }
INP_MODAL=$(printf 'click:150,150\nkey:0x41\nkey:0x0d\nclick:200,200\nkey:0x42\nquit\n')
o3="$(WM2_PHASE=modal WINDULATOR_INPUT="$INP_MODAL" WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/wm2_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$o3"
echo "$o3" | grep -qx 'modal ret=2 owner_clicked=0 owner_keyed=0 dlg_keyed=1 owner_enabled=1' || { echo "modal input queue failed"; ok=0; }
echo "$o3" | grep -qx 'after owner_clicked=1 owner_keyed=1' || { echo "post-modal input routing failed"; ok=0; }
python3 - "$PPM" <<'PYE'
import sys
d = open(sys.argv[1], 'rb').read()
i = d.index(b'255\n') + 4
W = 1024
def px(x, y):
    o = i + (y * W + x) * 3
    return d[o], d[o+1], d[o+2]
# w at (20,20): parent red at client (200,100) -> screen (220,120);
# c2 blue at client (20,20) -> screen (40,40); c3 blue at (120,40).
parent = px(220, 120); child = px(40, 40); child3 = px(120, 40)
print(f"frame parent={parent} child={child} child3={child3}")
sys.exit(0 if parent == (255, 0, 0) and child == (0, 0, 255) and child3 == (0, 0, 255) else 1)
PYE
[ $? -eq 0 ] || { echo "WS_CLIPCHILDREN compositing failed"; ok=0; }
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P4_MODERN_WM_PASS"; else echo "P4_MODERN_WM_FAIL"; exit 1; fi
