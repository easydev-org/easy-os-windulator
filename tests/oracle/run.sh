#!/usr/bin/env bash
# P2 behavior oracle gate: run the Win32 behavior probe under windulator and
# compare the normalized output with the golden output captured on real
# Windows 11 (QEMU easyvm-windows disk, 2026-12-29).
#
# The golden files live in tests/oracle/golden/ and are produced by running
# probe.exe / probe2.exe on a real Windows 11 guest and normalizing CRLF and
# non-deterministic fields (tmpname, the current directory, console ordering).
# Wine is no longer used as the oracle.
#
# Skipped when the mingw compiler is unavailable.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
OUT="$HERE/out"; mkdir -p "$OUT"
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP oracle (mingw compiler not present)"; exit 0; fi
"$CC" -O1 "$HERE/probe.c" -o "$OUT/probe.exe" 2>/dev/null
"$CC" -O1 "$HERE/probe2.c" -o "$OUT/probe2.exe" 2>/dev/null
"$CC" -O1 "$HERE/probe3.c" -o "$OUT/probe3.exe" -lshlwapi -lgdi32 2>/dev/null
"$CC" -O1 "$HERE/probe_gui.c" -o "$OUT/probe_gui.exe" -luser32 -lgdi32 -lcomctl32 2>/dev/null
"$CC" -O1 "$HERE/probe4.c" -o "$OUT/probe4.exe" -lole32 -luser32 -lgdi32 2>/dev/null

# Normalization applied to both sides:
#  * strip CR (the probe writes \r\n on Windows, \n on Linux stdout)
#  * tmpname.ok=<pid/temp name> is non-deterministic
#  * path.full / path.cwd depend on the host working directory and drive
#  * console.writefile may be emitted before or after stdout buffering flushes
norm() {
  tr -d '\r' | sed -E \
    -e 's/^tmpname\.ok=[0-9]+/tmpname.ok=X/' \
    -e 's/^path\.full=.*/path.full=X/' \
    -e 's/^path\.cwd_nonempty=.*/path.cwd_nonempty=X/' \
    -e '/^console\.writefile$/d' | LC_ALL=C sort
}
# The probe2 golden only has the tmpname field non-deterministic.
norm2() { tr -d '\r' | sed -E 's/^tmpname\.ok=[0-9]+/tmpname.ok=X/'; }
# probe3 (P1): Win32 semantics learned during the Notepad4 bring-up.  The only
# non-deterministic field is the module path length in path.long.self.
norm3() { tr -d '\r' | sed -E 's/^path\.long\.self=1 len=[0-9]+/path.long.self=1 len=X/'; }
# probe_gui: window tree in parent-client coords + GDI DIB pixels.  The
# "gdi text" line is font-dependent (bitmap vs TrueType), so the golden keeps
# the structural lines only and the gate checks the text pixel count separately.
norm_gui() { tr -d '\r' | grep -vE '^gdi (text|unicode) '; }

( cd "$ROOT" && "$RT" "$OUT/probe.exe" arg1 2>/dev/null ) > "$OUT/ours_raw.txt"
( cd "$ROOT" && "$RT" "$OUT/probe2.exe" 2>/dev/null ) > "$OUT/ours2_raw.txt"
( cd "$ROOT" && "$RT" "$OUT/probe3.exe" 2>/dev/null ) > "$OUT/ours3_raw.txt"
( cd "$ROOT" && "$RT" "$OUT/probe_gui.exe" 2>/dev/null ) > "$OUT/ours_gui_raw.txt"
( cd "$ROOT" && "$RT" "$OUT/probe4.exe" 2>/dev/null ) > "$OUT/ours4_raw.txt"
norm < "$OUT/ours_raw.txt" > "$OUT/ours.txt"
norm < "$HERE/golden/win11_probe.txt" > "$OUT/win.txt"
norm2 < "$OUT/ours2_raw.txt" > "$OUT/ours2.txt"
norm2 < "$HERE/golden/win11_probe2.txt" > "$OUT/win2.txt"
norm3 < "$OUT/ours3_raw.txt" > "$OUT/ours3.txt"
norm3 < "$HERE/golden/win11_probe3.txt" > "$OUT/win3.txt"
# probe4: registry types / UTF-16 INI / COM / clipboard; the INI file path is
# not printed (only lengths/values), so the output is deterministic.
norm4() { tr -d '\r'; }
norm4 < "$OUT/ours4_raw.txt" > "$OUT/ours4.txt"
norm4 < "$HERE/golden/win11_probe4.txt" > "$OUT/win4.txt"
norm_gui < "$OUT/ours_gui_raw.txt" > "$OUT/ours_gui.txt"
norm_gui < "$HERE/golden/win11_gui.txt" > "$OUT/win_gui.txt"
if diff -u "$OUT/win.txt" "$OUT/ours.txt" > "$OUT/diff.txt" && diff -u "$OUT/win2.txt" "$OUT/ours2.txt" >> "$OUT/diff.txt" && diff -u "$OUT/win3.txt" "$OUT/ours3.txt" >> "$OUT/diff.txt" && diff -u "$OUT/win_gui.txt" "$OUT/ours_gui.txt" >> "$OUT/diff.txt" && diff -u "$OUT/win4.txt" "$OUT/ours4.txt" >> "$OUT/diff.txt"; then
  # GUI probe text pixels (font-dependent, sanity range only)
  gui_text="$(tr -d '\r' < "$OUT/ours_gui_raw.txt" | grep -E '^gdi (text|unicode) ' || true)"
  echo "oracle gui: $(echo "$gui_text" | tr '\n' ' ')"
  echo "$gui_text" | grep -qE '^gdi text dark=[1-9][0-9]* nonwhite=[1-9][0-9]*$' || { echo "gui text not rendered"; echo ORACLE_WINDOWS_GOLDEN_FAIL; exit 1; }
  echo "$gui_text" | grep -qE '^gdi unicode nonwhite=[1-9][0-9]*$' || { echo "gui unicode text not rendered"; echo ORACLE_WINDOWS_GOLDEN_FAIL; exit 1; }
  echo "oracle: $(cat "$OUT/ours.txt" "$OUT/ours2.txt" "$OUT/ours3.txt" "$OUT/ours_gui.txt" "$OUT/ours4.txt" | wc -l) behavior lines match the Windows 11 golden"
  echo "ORACLE_WINDOWS_GOLDEN_PASS"
else
  echo "--- windows golden vs windulator diff"; head -60 "$OUT/diff.txt"; echo "ORACLE_WINDOWS_GOLDEN_FAIL"; exit 1
fi
