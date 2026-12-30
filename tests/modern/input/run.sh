#!/usr/bin/env bash
# P3.6 input/IME/hotkey gate: TrackMouseEvent -> WM_MOUSELEAVE, WM_SETCURSOR
# + SetCursor/GetCursor, RegisterHotKey (Ctrl+Shift+H) -> WM_HOTKEY,
# SetForegroundWindow/GetForegroundWindow -> WM_ACTIVATE/WM_ACTIVATEAPP,
# scripted IME composition (ime:ni -> WM_IME_START/COMPOSITION/END +
# ImmGetCompositionStringW "ni"), Alt+F4 -> WM_SYSCOMMAND SC_CLOSE,
# GetKeyboardLayout/MapVirtualKeyW/VkKeyScanW.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_input (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/input_probe.c" -o "$OUT/input_probe.exe" -luser32 -limm32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_input.XXXXXX")"
INP=$(printf 'mousemove:150,120\nmousemove:500,500\nkey:0x11\nkey:0x10\nkey:0x48\nkeyup:0x48\nkeyup:0x10\nkeyup:0x11\nime:ni\nkey:0x12\nkey:0x73\n')
set +e
out="$(WINDULATOR_INPUT="$INP" WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/input_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
rm -rf "$WROOT"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'setup track=1 hotkey=1 fg=1 fg_get=1' || { echo "TrackMouseEvent/hotkey/foreground setup failed"; ok=0; }
echo "$out" | grep -qx 'kbd layout=04090409 scan=65 vk=0141' || { echo "keyboard layout/map failed"; ok=0; }
echo "$out" | grep -qx 'events leave=1 hotkey=1(77) activate=1 app=1 close=1 setcursor=1' || { echo "input events failed"; ok=0; }
echo "$out" | grep -qx 'ime start=1 comp=1 end=1 str=ni' || { echo "IME composition failed"; ok=0; }
echo "$out" | grep -qx 'cursor=1234 unreg=1' || { echo "cursor/unregister hotkey failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_INPUT_PASS"; else echo "P3_MODERN_INPUT_FAIL"; exit 1; fi
