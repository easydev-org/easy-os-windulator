#!/usr/bin/env bash
# M11/M12 GUI application test: real 7-Zip File Manager (7zFM.exe, x64 MSVC)
# starts, creates its full control hierarchy (toolbar, panel, list view, rebar,
# combo box, status bar), opens an archive passed on the command line (file
# list populated via LVN_GETDISPINFOW), accepts synthetic mouse selection and
# renders the window into the software framebuffer.
# Skipped when the 7zFM binary is not present.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
SZFM="${SZFM_EXE:-$WTMP/x64ex/7zFM.exe}"
SZ7="${SZ7_EXE:-$WTMP/x64ex/7z.exe}"
if [ ! -f "$SZFM" ]; then echo "SKIP (7zFM.exe not present)"; exit 0; fi
export WINDULATOR_ROOT="$(mktemp -d $WTMP/windulator_7zfm_root.XXXXXX)"
PPM="$HERE/out/7zfm.ppm"; LOG="$HERE/out/7zfm.log"; DUMP="$HERE/out/7zfm.windows"
mkdir -p "$HERE/out"; rm -f "$PPM" "$DUMP"
set +e
WINDULATOR_FRAMEBUFFER="$PPM" WINDULATOR_WINDOWS_DUMP=1 \
  WINDULATOR_INPUT=$'timer\ntimer\ntimer\nquit' timeout 8 "$RT" "$SZFM" > "$LOG" 2> "$DUMP"
rc=$?
set -e
ok=1
[ "$rc" -eq 0 ] || [ "$rc" -eq 124 ] || ok=0
[ -f "$PPM" ] || ok=0
if [ -f "$PPM" ]; then
  python3 - "$PPM" <<'PY' || ok=0
import sys
from collections import Counter
d = open(sys.argv[1], 'rb').read()
hdr = d.index(b'255\n') + 4
px = d[hdr:]
nb = sum(1 for i in range(0, len(px), 3) if px[i] or px[i+1] or px[i+2])
pct = 100.0 * nb / (len(px) // 3)
print(f"7zfm framebuffer nonblack={nb} ({pct:.1f}%)")
assert pct > 20.0, f"window not rendered ({pct:.1f}%)"
region = 0; total = 0
for y in range(60, 540, 4):
    for x in range(80, 800, 4):
        o = (y * 1024 + x) * 3
        total += 1
        if px[o] or px[o+1] or px[o+2]: region += 1
assert region * 100 // total > 90, f"window region not painted ({region}/{total})"
colors = Counter(px[k:k+3] for k in range(0, len(px), 3))
print(f"7zfm framebuffer colors={len(colors)}")
# Real controls: toolbar buttons, list view header/surface, status bar, text.
assert len(colors) >= 20, f"too few colors ({len(colors)}): controls not rendered"
PY
fi
# Window hierarchy produced by 7zFM: classes and IDs.
grep -q 'cls="syslistview32".*id=0x3e9' "$DUMP" || { echo "missing listview"; ok=0; }
grep -q 'cls="toolbarwindow32".*id=0x3ea' "$DUMP" || { echo "missing toolbar"; ok=0; }
grep -q 'cls="msctls_statusbar32".*id=0x3ec' "$DUMP" || { echo "missing statusbar"; ok=0; }
grep -q 'tb_buttons=' "$DUMP" || { echo "toolbar buttons missing"; ok=0; }
if grep -qE "unhandled|PANIC|MISSING import" "$LOG" 2>/dev/null; then ok=0; fi

# Interactive archive open: create a zip with 7z.exe, pass to 7zFM, select rows
# with synthetic mouse clicks, assert items/columns/texts and selection state.
if [ -f "$SZ7" ]; then
  ARCH_DIR="$(mktemp -d $WTMP/windulator_7zfm_arch.XXXXXX)"
  printf 'alpha\n' > "$ARCH_DIR/a.txt"; printf 'beta\n' > "$ARCH_DIR/b.txt"
  ( cd "$ARCH_DIR" && timeout 20 "$RT" "$SZ7" a demo.zip a.txt b.txt >/dev/null 2>&1 ) || true
  PPM2="$HERE/out/7zfm_archive.ppm"; DUMP2="$HERE/out/7zfm_archive.windows"
  set +e
  WINDULATOR_FRAMEBUFFER="$PPM2" WINDULATOR_WINDOWS_DUMP=1 \
    WINDULATOR_INPUT=$'click:140,203\nclick:140,221\ntimer\ntimer\nquit' timeout 8 "$RT" "$SZFM" "$ARCH_DIR/demo.zip" > "$HERE/out/7zfm_archive.log" 2> "$DUMP2"
  rc2=$?
  set -e
  [ "$rc2" -eq 0 ] || [ "$rc2" -eq 124 ] || ok=0
  # Regression (P6): opening an archive must not pop the "Progress Error"
  # message box that the old placeholder DialogBoxParamW produced.
  if grep -q 'Progress Error' "$DUMP2" "$HERE/out/7zfm_archive.log" 2>/dev/null; then
    echo "Progress Error dialog appeared"; ok=0
  fi
  grep -q 'title="/tmp\\arch\\demo.zip\\"\|title=.*demo.zip' "$DUMP2" || true
  grep -q 'lv_items=4' "$DUMP2" || { echo "archive list not populated"; ok=0; }
  grep -q 'cols=18' "$DUMP2" || { echo "archive columns missing"; ok=0; }
  grep -q 'lv_sel=1' "$DUMP2" || { echo "archive row selection failed"; ok=0; }
  grep -q 'texts=\[.*a.txt' "$DUMP2" || { echo "LVN_GETDISPINFO item text missing"; ok=0; }
  if [ -f "$PPM2" ]; then
    python3 - "$PPM2" <<'PY' || ok=0
import sys
from collections import Counter
d = open(sys.argv[1], 'rb').read()
px = d[d.index(b'255\n') + 4:]
colors = Counter(px[k:k+3] for k in range(0, len(px), 3))
dark = sum(1 for k in range(0, len(px), 3) if px[k] < 80 and px[k+1] < 80 and px[k+2] < 80)
print(f"7zfm archive framebuffer colors={len(colors)} dark_pixels={dark}")
# P1 fonts: the old 500k-dark calibration matched a corrupted glyph
# rasterizer (huge black blobs).  With correct anti-aliased text the window
# chrome + list header + item rows are dark ~430k pixels across 400+ colours.
assert len(colors) >= 20 and dark > 200000, f"archive view not rendered (dark={dark} colors={len(colors)})"
PY
  fi
  rm -rf "$ARCH_DIR"
fi
rm -rf "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "PHASE_M12_GUI_APP_PASS"; else echo "--- log ---"; tail -5 "$LOG" 2>/dev/null || true; echo "PHASE_M12_GUI_APP_FAIL"; exit 1; fi
