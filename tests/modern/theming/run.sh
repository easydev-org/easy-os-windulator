#!/usr/bin/env bash
# P3.3 theming/DWM/TaskDialog gate: DWM attributes (dark, corner, caption,
# composition, extend frame); UxTheme active, theme handle, DrawThemeBackground
# pixel output for button/edit/progress, GetThemeColor/GetPartSize, SetWindowTheme;
# TaskDialogIndirect with 3 buttons + verification checkbox selected by scripted
# clicks (Discard + checkbox) and Enter.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_theming (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/theming_probe.c" -o "$OUT/theming_probe.exe" -luxtheme -ldwmapi -lcomctl32 -luser32 -lgdi32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_theming.XXXXXX")"
INP=$(printf 'click:630,465\nclick:338,459\nkey:13')
set +e
out="$(WINDULATOR_INPUT="$INP" WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/theming_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
rm -rf "$WROOT"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'dwm set=00000000/00000000/00000000 dark=1 corner=2 caption=302010' || { echo "DWM attributes failed"; ok=0; }
echo "$out" | grep -qx 'dwm comp=1 flush=00000000 frame=00000000' || { echo "DWM composition failed"; ok=0; }
echo "$out" | grep -qx 'uxtheme active=1 app=1' || { echo "uxtheme active failed"; ok=0; }
echo "$out" | grep -qx 'theme handle=1' || { echo "OpenThemeData failed"; ok=0; }
echo "$out" | grep -qx 'theme draw=00000000/00000000/00000000 px btn=3399ff edit=ffffff prog=00a020' || { echo "DrawThemeBackground pixels failed"; ok=0; }
echo "$out" | grep -qx 'theme color hr=00000000 fill=000000 part=00000000/0x32' || { echo "theme color/part size failed"; ok=0; }
echo "$out" | grep -qx 'setwindowtheme=00000000' || { echo "SetWindowTheme failed"; ok=0; }
echo "$out" | grep -qx 'taskdialog hr=00000000 btn=8 verify=1' || { echo "TaskDialogIndirect failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_THEMING_PASS"; else echo "P3_MODERN_THEMING_FAIL"; exit 1; fi
