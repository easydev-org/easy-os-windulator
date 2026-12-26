#!/usr/bin/env bash
# M11/M12 GUI application test: real 7-Zip File Manager (7zFM.exe, x64 MSVC)
# starts, creates its main window (7-Zip, 800x540 with toolbar + panel children),
# runs its message loop and renders the window into the software framebuffer.
# Skipped when the 7zFM binary is not present.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
SZFM="${SZFM_EXE:-/tmp/x64ex/7zFM.exe}"
if [ ! -f "$SZFM" ]; then echo "SKIP (7zFM.exe not present)"; exit 0; fi
export WINDULATOR_ROOT="$(mktemp -d /tmp/windulator_7zfm_root.XXXXXX)"
PPM="$HERE/out/7zfm.ppm"; mkdir -p "$HERE/out"; rm -f "$PPM"
set +e
WINDULATOR_FRAMEBUFFER="$PPM" WINDULATOR_INPUT=$'timer\nquit' timeout 8 "$RT" "$SZFM" > "$HERE/out/7zfm.log" 2>&1
rc=$?
set -e
ok=1
[ "$rc" -eq 0 ] || [ "$rc" -eq 124 ] || ok=0
[ -f "$PPM" ] || ok=0
if [ -f "$PPM" ]; then
  python3 - "$PPM" <<'PY' || ok=0
import sys
d = open(sys.argv[1], 'rb').read()
hdr = d.index(b'255\n') + 4
px = d[hdr:]
nb = sum(1 for i in range(0, len(px), 3) if px[i] or px[i+1] or px[i+2])
pct = 100.0 * nb / (len(px) // 3)
# The 7zFM window (800x540) fills ~40% of the 1024x768 frame.
print(f"7zfm framebuffer nonblack={nb} ({pct:.1f}%)")
assert pct > 20.0, f"window not rendered ({pct:.1f}%)"
# Window region at (80,60)..(880,600) must be mostly painted.
region = 0; total = 0
for y in range(60, 540, 4):
    for x in range(80, 800, 4):
        o = (y * 1024 + x) * 3
        total += 1
        if px[o] or px[o+1] or px[o+2]: region += 1
assert region * 100 // total > 90, f"window region not painted ({region}/{total})"
PY
fi
if grep -qE "unhandled|PANIC|MISSING import" "$HERE/out/7zfm.log" 2>/dev/null; then ok=0; fi
rm -rf "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "PHASE_M12_GUI_APP_PASS"; else echo "--- log ---"; tail -5 "$HERE/out/7zfm.log" 2>/dev/null || true; echo "PHASE_M12_GUI_APP_FAIL"; exit 1; fi
