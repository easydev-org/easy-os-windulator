#!/usr/bin/env bash
# P7 real GUI app gate: Notepad4 (zufuliu/notepad4, x64 MSVC build).
# Starts, creates the main "notepad4" window with the Scintilla edit child,
# toolbar, rebar, status bar and static, renders into the software framebuffer
# and stays alive in its message loop without crashing.  Skipped when
# Notepad4.exe is not present.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
NP4="${NP4_EXE:-$WTMP/notepad4/Notepad4.exe}"
if [ ! -f "$NP4" ]; then echo "SKIP (Notepad4.exe not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
export WINDULATOR_ROOT="$(mktemp -d "$WTMP/windulator_np4_root.XXXXXX")"
PPM="$OUT/notepad4.ppm"; DUMP="$OUT/notepad4.windows"; LOG="$OUT/notepad4.log"
rm -f "$PPM" "$DUMP" "$LOG"
# Open a text file so the Scintilla editor has content to paint; the GDI
# ExtTextOutW path must put real glyph pixels into the framebuffer.
DOC="$OUT/notepad4_doc.txt"
printf 'hello notepad4\nsecond line\nthird line\n' > "$DOC"
set +e
WINDULATOR_FRAMEBUFFER="$PPM" WINDULATOR_WINDOWS_DUMP=1 \
  WINDULATOR_INPUT=$'timer\ntimer\ntimer\ntimer\ntimer\nquit' timeout 10 "$RT" "$NP4" "$DOC" > "$LOG" 2> "$DUMP"
rc=$?
set -e
ok=1
[ "$rc" -eq 0 ] || [ "$rc" -eq 124 ] || ok=0
if grep -qE "unhandled hardware exception|panicked at|MISSING import" "$DUMP" "$LOG" 2>/dev/null; then
  echo "crash/panic detected"; ok=0
fi
grep -q 'cls="notepad4"' "$DUMP" || { echo "main window missing"; ok=0; }
grep -q 'cls="scintilla"' "$DUMP" || { echo "scintilla edit child missing"; ok=0; }
grep -q 'cls="msctls_statusbar32"' "$DUMP" || { echo "status bar missing"; ok=0; }
if [ -f "$PPM" ]; then
  python3 - "$PPM" "$DUMP" <<'PY' || ok=0
import sys, re
d = open(sys.argv[1], 'rb').read()
px = d[d.index(b'255\n') + 4:]
W = 1024
nb = sum(1 for i in range(0, len(px), 3) if px[i] or px[i+1] or px[i+2])
pct = 100.0 * nb / (len(px) // 3)
print(f"notepad4 framebuffer nonblack={nb} ({pct:.1f}%)")
assert pct > 20.0, f"window not rendered ({pct:.1f}%)"
# Scintilla child rect from the window dump: text must be painted inside it.
m = re.search(r'cls="scintilla".*rect=\((\d+),(\d+),(\d+),(\d+)\)', open(sys.argv[2]).read())
assert m, "scintilla rect missing"
x0, y0, x1, y1 = map(int, m.groups())
dark = 0
for y in range(y0, min(y1, 768)):
    for x in range(x0, min(x1, W)):
        o = (y * W + x) * 3
        if px[o] < 80 and px[o+1] < 80 and px[o+2] < 80:
            dark += 1
print(f"notepad4 editor text pixels dark={dark} (rect {x0},{y0},{x1},{y1})")
assert dark > 200, f"editor text not rendered ({dark} dark pixels)"
PY
else
  echo "framebuffer missing"; ok=0
fi
rm -rf "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "PHASE_P7_NOTEPAD4_PASS"; else echo "PHASE_P7_NOTEPAD4_FAIL"; exit 1; fi
