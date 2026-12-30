#!/usr/bin/env bash
# P0-5 real GUI app gate: 7zG.exe (7-Zip GUI, x64 MSVC build).
# Runs a real extraction (`7zG x demo.zip -o<out>`) which drives 7z.dll
# through the GUI progress dialog (RT_DIALOG + progress bar + static text),
# writes the extracted files and renders the dialog into the framebuffer.
# Also checks zero auto-stub hits (DosDateTimeToFileTime /
# LocalFileTimeToFileTime are implemented).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
SZ7G="${SZ7G_EXE:-$WTMP/x64ex/7zG.exe}"
if [ ! -f "$SZ7G" ]; then echo "SKIP (7zG.exe not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
export WINDULATOR_ROOT="$(mktemp -d "$WTMP/windulator_7zg_root.XXXXXX")"
DEST="$OUT/extract"; rm -rf "$DEST"; mkdir -p "$DEST"
PPM="$OUT/7zg.ppm"; DUMP="$OUT/7zg.windows"; LOG="$OUT/7zg.log"
rm -f "$PPM" "$DUMP" "$LOG"
# build a deterministic zip
python3 - "$OUT/demo.zip" <<'PYZ'
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1], 'w', zipfile.ZIP_DEFLATED)
z.writestr('a.txt', 'hello a' * 10)
z.writestr('b.txt', 'hello b' * 10)
z.close()
PYZ
set +e
WINDULATOR_FRAMEBUFFER="$PPM" WINDULATOR_WINDOWS_DUMP=1 WINDULATOR_AUTOSTUB_REPORT=1 \
  WINDULATOR_INPUT=$'timer\ntimer\ntimer\ntimer\nquit' \
  timeout 15 "$RT" "$SZ7G" x "$OUT/demo.zip" "-o$DEST" > "$LOG" 2> "$DUMP"
rc=$?
set -e
ok=1
[ "$rc" -eq 0 ] || [ "$rc" -eq 124 ] || ok=0
if grep -qE "unhandled hardware exception|panicked at|MISSING import" "$DUMP" "$LOG" 2>/dev/null; then
  echo "crash/panic detected"; ok=0
fi
if grep -q 'AUTO-STUB' "$DUMP" "$LOG" 2>/dev/null; then echo "auto-stub hit"; ok=0; fi
if grep -q 'AUTOSTUB_REPORT total_hits=[1-9]' "$DUMP" "$LOG" 2>/dev/null; then echo "auto-stub hits > 0"; ok=0; fi
# extraction result
[ -f "$DEST/a.txt" ] && [ -f "$DEST/b.txt" ] || { echo "files not extracted"; ok=0; }
[ "$(cat "$DEST/a.txt" 2>/dev/null)" = "$(python3 -c 'print("hello a"*10, end="")')" ] || { echo "a.txt content mismatch"; ok=0; }
[ "$(cat "$DEST/b.txt" 2>/dev/null)" = "$(python3 -c 'print("hello b"*10, end="")')" ] || { echo "b.txt content mismatch"; ok=0; }
# GUI: the progress dialog is a real window with buttons/static/progress controls
grep -q 'window\] hwnd=.*cls="button".*title="&Close"' "$DUMP" || { echo "progress dialog buttons missing"; ok=0; }
grep -q 'window\] hwnd=.*cls="msctls_progress32"' "$DUMP" || { echo "progress bar missing"; ok=0; }
if [ -f "$PPM" ]; then
  python3 - "$PPM" <<'PYP' || ok=0
import sys
d = open(sys.argv[1], 'rb').read()
px = d[d.index(b'255\n') + 4:]
W = 1024
nb = sum(1 for i in range(0, len(px), 3) if px[i] or px[i+1] or px[i+2])
pct = 100.0 * nb / (len(px) // 3)
print(f"7zg framebuffer nonblack={nb} ({pct:.1f}%)")
assert pct > 10.0, f"dialog not rendered ({pct:.1f}%)"
PYP
else
  echo "framebuffer missing"; ok=0
fi
rm -rf "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "P0_7ZG_GUI_PASS"; else echo "P0_7ZG_GUI_FAIL"; exit 1; fi
