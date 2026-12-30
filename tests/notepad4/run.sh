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
# Run a private copy of Notepad4 with a portable UTF-16LE Notepad4.ini that
# pins RenderingTechnology=0 (GDI).  The D2D/DirectWrite path is exercised by
# tests/d2d and tests/dwrite; the editor gate targets the GDI text path.
NP4DIR="$(mktemp -d "$WTMP/windulator_np4_app.XXXXXX")"
cp "$NP4" "$NP4DIR/Notepad4.exe"
[ -f "$(dirname "$NP4")/matepath.exe" ] && cp "$(dirname "$NP4")/matepath.exe" "$NP4DIR/"
python3 - "$NP4DIR/Notepad4.ini" <<'PYI'
import sys
ini = "[Notepad4]\r\n[Settings]\r\nRenderingTechnology=0\r\n[Settings2]\r\n"
open(sys.argv[1], "wb").write(b"\xff\xfe" + ini.encode("utf-16-le"))
PYI
NP4="$NP4DIR/Notepad4.exe"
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
# ---- interactive editing: click into the Scintilla editor, type characters,
# let the editor re-layout/paint, then assert the document was modified (title
# gains the "* " marker) and the rendered text actually changed. ----
if [ "$ok" -eq 1 ]; then
  TYPED_PPM="$OUT/notepad4_typed.ppm"; TYPED_DUMP="$OUT/notepad4_typed.windows"
  rm -f "$TYPED_PPM" "$TYPED_DUMP"
  set +e
  WINDULATOR_FRAMEBUFFER="$TYPED_PPM" WINDULATOR_WINDOWS_DUMP=1 \
    WINDULATOR_INPUT=$'click:600,300\nchar:90\nchar:89\nchar:88\ntimer\ntimer\ntimer\ntimer\nquit' \
    timeout 10 "$RT" "$NP4" "$DOC" > "$OUT/notepad4_typed.log" 2> "$TYPED_DUMP"
  rc2=$?
  set -e
  [ "$rc2" -eq 0 ] || [ "$rc2" -eq 124 ] || ok=0
  if grep -qE "unhandled hardware exception|panicked at|MISSING import" "$TYPED_DUMP" "$OUT/notepad4_typed.log" 2>/dev/null; then
    echo "crash/panic during typing"; ok=0
  fi
  if ! grep -q 'cls="notepad4".*title="\* .* - Notepad4"' "$TYPED_DUMP"; then
    echo "document was not modified (no '*' title marker after typing)"; ok=0
  fi
  if [ -f "$TYPED_PPM" ] && [ -f "$PPM" ]; then
    python3 - "$PPM" "$TYPED_PPM" "$TYPED_DUMP" <<'PYT' || ok=0
import sys, re
W = 1024
def load(p):
    d = open(p, 'rb').read()
    return d[d.index(b'255\n') + 4:]
def dark(px, x0, y0, x1, y1):
    n = 0
    for y in range(y0, min(y1, 768)):
        for x in range(x0, min(x1, W)):
            o = (y * W + x) * 3
            if px[o] < 80 and px[o+1] < 80 and px[o+2] < 80:
                n += 1
    return n
m = re.search(r'cls="scintilla".*rect=\((\d+),(\d+),(\d+),(\d+)\)', open(sys.argv[3]).read())
assert m, "scintilla rect missing after typing"
x0, y0, x1, y1 = map(int, m.groups())
before = dark(load(sys.argv[1]), x0, y0, x1, y1)
after = dark(load(sys.argv[2]), x0, y0, x1, y1)
print(f"notepad4 typed text pixels dark={after} (before={before})")
assert after > before, f"typing did not add rendered text ({before} -> {after} dark pixels)"
assert after > 500, f"typed text not rendered ({after} dark pixels)"
PYT
  else
    echo "typed framebuffer missing"; ok=0
  fi
fi
# ---- DirectWrite path (RenderingTechnology=1): Scintilla SurfaceD2D over our
# software d2d1.dll + dwrite.dll.  Text is laid out with IDWriteTextLayout and
# drawn with DrawTextLayout; verify the initial frame and typing.
if [ "$ok" -eq 1 ]; then
  NP4DW="$(mktemp -d "$WTMP/windulator_np4_dw.XXXXXX")"
  cp "$NP4" "$NP4DW/Notepad4.exe"
  [ -f "$(dirname "$NP4")/matepath.exe" ] && cp "$(dirname "$NP4")/matepath.exe" "$NP4DW/"
  python3 - "$NP4DW/Notepad4.ini" <<'PYI'
import sys
ini = "[Notepad4]\r\n[Settings]\r\nRenderingTechnology=1\r\n[Settings2]\r\n"
open(sys.argv[1], "wb").write(b"\xff\xfe" + ini.encode("utf-16-le"))
PYI
  DW_PPM="$OUT/notepad4_dw.ppm"; DW_DUMP="$OUT/notepad4_dw.windows"
  DW_TPPM="$OUT/notepad4_dw_typed.ppm"; DW_TDUMP="$OUT/notepad4_dw_typed.windows"
  rm -f "$DW_PPM" "$DW_DUMP" "$DW_TPPM" "$DW_TDUMP"
  TIMERS=$'timer\ntimer\ntimer\ntimer\ntimer\ntimer\ntimer\ntimer\ntimer\ntimer'
  set +e
  WINDULATOR_FRAMEBUFFER="$DW_PPM" WINDULATOR_WINDOWS_DUMP=1 \
    WINDULATOR_INPUT="$TIMERS"$'\nquit' timeout 10 "$RT" "$NP4DW/Notepad4.exe" "$DOC" > "$OUT/notepad4_dw.log" 2> "$DW_DUMP"
  rc3=$?
  WINDULATOR_FRAMEBUFFER="$DW_TPPM" WINDULATOR_WINDOWS_DUMP=1 \
    WINDULATOR_INPUT=$'click:600,300\nchar:90\nchar:89\nchar:88\n'"$TIMERS"$'\nquit' timeout 10 "$RT" "$NP4DW/Notepad4.exe" "$DOC" > "$OUT/notepad4_dw_typed.log" 2> "$DW_TDUMP"
  rc4=$?
  set -e
  [ "$rc3" -eq 0 ] || [ "$rc3" -eq 124 ] || ok=0
  [ "$rc4" -eq 0 ] || [ "$rc4" -eq 124 ] || ok=0
  if grep -qE "unhandled hardware exception|panicked at|MISSING import" "$DW_DUMP" "$DW_TDUMP" "$OUT/notepad4_dw.log" "$OUT/notepad4_dw_typed.log" 2>/dev/null; then
    echo "crash/panic in DirectWrite mode"; ok=0
  fi
  if ! grep -q 'cls="notepad4".*title="\* .* - Notepad4"' "$DW_TDUMP"; then
    echo "DirectWrite: document was not modified after typing"; ok=0
  fi
  if [ -f "$DW_PPM" ] && [ -f "$DW_TPPM" ]; then
    python3 - "$DW_PPM" "$DW_TPPM" "$DW_DUMP" <<'PYD' || ok=0
import sys, re
W = 1024
def load(p):
    d = open(p, 'rb').read()
    return d[d.index(b'255\n') + 4:]
def dark(px, x0, y0, x1, y1):
    n = 0
    for y in range(y0, min(y1, 768)):
        for x in range(x0, min(x1, W)):
            o = (y * W + x) * 3
            if px[o] < 80 and px[o+1] < 80 and px[o+2] < 80:
                n += 1
    return n
m = re.search(r'cls="scintilla".*rect=\((\d+),(\d+),(\d+),(\d+)\)', open(sys.argv[3]).read())
assert m, "scintilla rect missing (DirectWrite)"
x0, y0, x1, y1 = map(int, m.groups())
before = dark(load(sys.argv[1]), x0, y0, x1, y1)
after = dark(load(sys.argv[2]), x0, y0, x1, y1)
print(f"notepad4 DirectWrite editor text dark={before}, typed dark={after}")
assert before > 800, f"DirectWrite text not rendered ({before} dark pixels)"
assert after > before, f"DirectWrite typing did not add text ({before} -> {after})"
PYD
  else
    echo "DirectWrite framebuffer missing"; ok=0
  fi
  rm -rf "$NP4DW"
fi
rm -rf "$WINDULATOR_ROOT" "$NP4DIR"
if [ "$ok" -eq 1 ]; then echo "PHASE_P7_NOTEPAD4_PASS"; else echo "PHASE_P7_NOTEPAD4_FAIL"; exit 1; fi
