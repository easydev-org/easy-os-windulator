#!/usr/bin/env bash
# P29 real GUI app gate: matepath.exe (the file manager shipped with the
# Notepad4 bundle, x64 MSVC C++).  Exercises shell32 IShellFolder COM objects
# (SHGetDesktopFolder/EnumObjects/BindToObject/GetDisplayNameOf), known-folder
# PIDLs, window properties (SetProp/GetProp), batched SetWindowPos
# (BeginDeferWindowPos/DeferWindowPos/EndDeferWindowPos), the syslistview32 /
# comboboxex32 / toolbar / rebar / statusbar controls, and timer scheduling.
# Skipped when matepath.exe is not present.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
MATEPATH="${MATEPATH_EXE:-$WTMP/notepad4/matepath.exe}"
if [ ! -f "$MATEPATH" ]; then echo "SKIP (matepath.exe not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
export WINDULATOR_ROOT="$(mktemp -d "$WTMP/windulator_matepath_root.XXXXXX")"
PPM="$OUT/matepath.ppm"; DUMP="$OUT/matepath.windows"; LOG="$OUT/matepath.log"
rm -f "$PPM" "$DUMP" "$LOG"
set +e
WINDULATOR_FRAMEBUFFER="$PPM" WINDULATOR_WINDOWS_DUMP=1 WINDULATOR_AUTOSTUB_REPORT=1 \
  WINDULATOR_INPUT=$'timer\ntimer\ntimer\nquit' timeout 10 "$RT" "$MATEPATH" > "$LOG" 2> "$DUMP"
rc=$?
set -e
ok=1
[ "$rc" -eq 0 ] || [ "$rc" -eq 124 ] || ok=0
if grep -qE "unhandled hardware exception|panicked at|MISSING import" "$DUMP" "$LOG" 2>/dev/null; then
  echo "crash/panic detected"; ok=0
fi
if grep -q 'AUTO-STUB' "$DUMP" "$LOG" 2>/dev/null; then echo "auto-stub hit"; ok=0; fi
grep -q 'window\] hwnd=.*cls="matepath"' "$DUMP" || { echo "main window missing"; ok=0; }
grep -q 'window\] hwnd=.*cls="syslistview32"' "$DUMP" || { echo "file list control missing"; ok=0; }
grep -q 'window\] hwnd=.*cls="toolbarwindow32"' "$DUMP" || { echo "toolbar missing"; ok=0; }
grep -q 'window\] hwnd=.*cls="msctls_statusbar32"' "$DUMP" || { echo "status bar missing"; ok=0; }
# The file list must be populated from IShellFolder enumeration: the status
# bar reports "N Object(s)" and the list control holds that many rows.
grep -qE 'sb_text="[1-9][0-9]* Object\(s\)"' "$DUMP" || { echo "status bar shows no objects"; ok=0; }
grep -qE 'ctl hwnd=[^ ]+ lv_items=[1-9]' "$DUMP" || { echo "file list not populated from IShellFolder"; ok=0; }
if [ -f "$PPM" ]; then
  python3 - "$PPM" <<'PY' || ok=0
import sys
d = open(sys.argv[1], 'rb').read()
px = d[d.index(b'255\n') + 4:]
nb = sum(1 for i in range(0, len(px), 3) if px[i] or px[i+1] or px[i+2])
pct = 100.0 * nb / (len(px) // 3)
from collections import Counter
colors = len(Counter(px[k:k+3] for k in range(0, len(px), 3)))
print(f"matepath framebuffer nonblack={nb} ({pct:.1f}%) colors={colors}")
assert pct > 5.0, f"window not rendered ({pct:.1f}%)"
assert colors >= 5, f"too few colors ({colors})"
PY
else
  echo "framebuffer missing"; ok=0
fi
rm -rf "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "PHASE_P29_MATEPATH_PASS"; else echo "PHASE_P29_MATEPATH_FAIL"; exit 1; fi
