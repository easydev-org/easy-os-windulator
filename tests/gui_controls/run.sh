#!/usr/bin/env bash
# P3 common controls gate: ListView, TreeView, Toolbar, StatusBar, Progress,
# Tab control, Button/Edit state via real WM_USER/LVM/TVM/TCM message handling,
# plus framebuffer rendering of the controls into a PPM.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP gui_controls (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/controls.c" -o "$OUT/controls.exe" -lcomctl32 -luser32 -lgdi32 2>/dev/null
PPM="$OUT/controls.ppm"
out="$(WINDULATOR_FRAMEBUFFER="$PPM" "$RT" "$OUT/controls.exe" 2>/dev/null | tr -d '\r')"
echo "$out"
ok=1
echo "$out" | grep -q '^wins=1$' || ok=0
echo "$out" | grep -q '^lv_insert=0 count=1$' || ok=0
echo "$out" | grep -q '^lv_text=first$' || ok=0
echo "$out" | grep -q '^lv_sel=1 first=0$' || ok=0
echo "$out" | grep -q '^tv_root=1 text=root count=1$' || ok=0
echo "$out" | grep -q '^tb_add=1 state=5$' || ok=0
echo "$out" | grep -q '^sb_text=status text$' || ok=0
echo "$out" | grep -q '^pb_pos=42$' || ok=0
echo "$out" | grep -q '^tab_count=1 sel=0$' || ok=0
echo "$out" | grep -q '^input msgs=.* tab_sel_after=0$' || ok=0
echo "$out" | grep -q '^mouse lv_sel=1$' || ok=0
echo "$out" | grep -q '^btn_checked=1$' || ok=0
if [ -f "$PPM" ]; then
  python3 - "$PPM" <<'PY' || ok=0
import sys
from collections import Counter
d = open(sys.argv[1], 'rb').read()
i = d.index(b'255\n') + 4
px = d[i:]
c = Counter(px[k:k+3] for k in range(0, len(px), 3))
print(f"controls framebuffer colors={len(c)} top={c.most_common(3)}")
assert len(c) >= 8, "controls not rendered (too few colors)"
PY
else
  echo "missing framebuffer"; ok=0
fi
if [ "$ok" -eq 1 ]; then echo "PHASE_GUI_CONTROLS_PASS"; else echo "PHASE_GUI_CONTROLS_FAIL"; exit 1; fi
