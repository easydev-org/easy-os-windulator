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

( cd "$ROOT" && "$RT" "$OUT/probe.exe" arg1 2>/dev/null ) > "$OUT/ours_raw.txt"
( cd "$ROOT" && "$RT" "$OUT/probe2.exe" 2>/dev/null ) > "$OUT/ours2_raw.txt"
norm < "$OUT/ours_raw.txt" > "$OUT/ours.txt"
norm < "$HERE/golden/win11_probe.txt" > "$OUT/win.txt"
norm2 < "$OUT/ours2_raw.txt" > "$OUT/ours2.txt"
norm2 < "$HERE/golden/win11_probe2.txt" > "$OUT/win2.txt"
if diff -u "$OUT/win.txt" "$OUT/ours.txt" > "$OUT/diff.txt" && diff -u "$OUT/win2.txt" "$OUT/ours2.txt" >> "$OUT/diff.txt"; then
  echo "oracle: $(cat "$OUT/ours.txt" "$OUT/ours2.txt" | wc -l) behavior lines match the Windows 11 golden"
  echo "ORACLE_WINDOWS_GOLDEN_PASS"
else
  echo "--- windows golden vs windulator diff"; head -60 "$OUT/diff.txt"; echo "ORACLE_WINDOWS_GOLDEN_FAIL"; exit 1
fi
