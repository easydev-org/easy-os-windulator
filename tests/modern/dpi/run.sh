#!/usr/bin/env bash
# P3.5 DPI + multi-monitor gate: WINDULATOR_DPI=96 + two monitors
# (0,0,1024,768 @96 and 1024,0,1024,768 @144). Checks SetProcessDpiAwarenessContext
# (per-monitor V2 -> awareness 2), EnumDisplayMonitors/GetMonitorInfoW,
# MonitorFromPoint(1500,200) -> second monitor, GetDpiForMonitor 96 vs 144,
# SM_CMONITORS=2, SPI work area, AdjustWindowRectExForDpi@144, GetDpiForWindow
# 96 -> SetWindowPos to second monitor -> WM_DPICHANGED (newdpi=144, DPI 144).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_dpi (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/dpi_probe.c" -o "$OUT/dpi_probe.exe" -luser32 -lgdi32 -lshcore 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_dpi.XXXXXX")"
set +e
out="$(WINDULATOR_DPI=96 WINDULATOR_MONITORS="0,0,1024,768;1024,0,1024,768,144" WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/dpi_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
rm -rf "$WROOT"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'dpi sys=96' || { echo "GetDpiForSystem failed"; ok=0; }
echo "$out" | grep -qx 'dpi context old_unaware=1 awareness=2 dpi=96' || { echo "DPI awareness context failed"; ok=0; }
echo "$out" | grep -qx 'monitors=2 m0=0,0,1024,768 m1=1024,0,2048,768' || { echo "EnumDisplayMonitors failed"; ok=0; }
echo "$out" | grep -qx 'point1500 monitor=1024,0,2048,768 primary=1' || { echo "MonitorFromPoint/GetMonitorInfoW failed"; ok=0; }
echo "$out" | grep -qx 'dpi m0=96x96 m1=144x144' || { echo "GetDpiForMonitor failed"; ok=0; }
echo "$out" | grep -qx 'screens=2 work=0,0,1024,728' || { echo "SM_CMONITORS/work area failed"; ok=0; }
echo "$out" | grep -qx 'adjust@144=0,0,150,60' || { echo "AdjustWindowRectExForDpi failed"; ok=0; }
echo "$out" | grep -qx 'window dpi=96' || { echo "initial GetDpiForWindow failed"; ok=0; }
echo "$out" | grep -qx 'setwindowpos=1' || { echo "SetWindowPos failed"; ok=0; }
echo "$out" | grep -qx 'after move dpi=144' || { echo "moved GetDpiForWindow failed"; ok=0; }
echo "$out" | grep -qx 'dpichanged=1 newdpi=144 after=144' || { echo "WM_DPICHANGED failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_DPI_PASS"; else echo "P3_MODERN_DPI_FAIL"; exit 1; fi
