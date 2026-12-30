#!/usr/bin/env bash
# P0 interaction-layer gate: real menus (TrackPopupMenu -> WM_COMMAND +
# TPM_RETURNCMD), keyboard (TranslateMessage WM_CHAR, GetKeyState,
# CreateAcceleratorTable/TranslateAccelerator), edit control typing +
# clipboard (WM_PASTE, CF_TEXT/CF_UNICODETEXT, EnumClipboardFormats,
# IsClipboardFormatAvailable), MessageBoxW as a real window (Enter = IDOK) and
# GetOpenFileNameW as a real file browser (click a row, OK returns the path).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP interaction (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/interact.c" -o "$OUT/interact.exe" -lcomdlg32 -luser32 -lgdi32 2>/dev/null

# Virtual Windows drive for the file dialog: C:\Users\user\Documents with
# alpha.txt, beta.txt and a sub directory.
WROOT="$(mktemp -d "$WTMP/windulator_interact_root.XXXXXX")"
DOCS="$WROOT/C:/Users/user/Documents"
mkdir -p "$DOCS/sub"
printf 'alpha\n' > "$DOCS/alpha.txt"
printf 'beta\n'  > "$DOCS/beta.txt"
printf 'inner\n' > "$DOCS/sub/inner.txt"

# Script: popup #1 click Beta (row 1) -> RETURNS 102; popup #2 click Alpha
# (row 0) -> posts WM_COMMAND 101; MessageBox Enter -> IDOK (1); file dialog
# owner (40,40,600x420) center (340,250), dialog 420x300 at (130,100), rows at
# y=154+20*i: click beta (row 1, y=184..204) at (200,204), OK at (400,382);
# then edit keys a,b,BACKSPACE, shift sentinel -> dump, paste clipboard,
# ctrl+A accelerator -> 901, F12 sentinel.
INP=$(printf '%s\n' \
  'click:40,55' 'click:40,23' 'key:13' 'timer' \
  'click:200,204' 'click:400,382' \
  'key:65' 'key:66' 'key:8' 'key:16' 'keyup:16' \
  'key:17' 'key:65' 'keyup:65' 'keyup:123' 'quit')
out="$(WINDULATOR_INPUT="$INP" WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/interact.exe" 2>/dev/null | tr -d '\r')"
echo "$out"
ok=1
echo "$out" | grep -qx 'menu_ret=102' || { echo "popup menu selection (TPM_RETURNCMD) failed"; ok=0; }
echo "$out" | grep -qx 'msgbox_ret=1' || { echo "MessageBoxW IDOK failed"; ok=0; }
echo "$out" | grep -qx 'ofn_ret=1 file_ok=1 file=\[C:\\Users\\user\\Documents\\beta.txt\]' || { echo "GetOpenFileNameW browser failed"; ok=0; }
echo "$out" | grep -qx 'edit=\[a\] changes=3' || { echo "edit control typing failed"; ok=0; }
echo "$out" | grep -qx 'clip fmts=2 ansi=clip-data avail=2' || { echo "clipboard formats failed"; ok=0; }
echo "$out" | grep -qx 'final=\[aclip-data\] menu_cmd=101 accel=901 keystate_a=0' || { echo "WM_COMMAND / paste / accelerator / key state failed"; ok=0; }
# ---- P1 interaction depth probe (interact2.c): scrollbars + wheel,
# combobox messages + dropdown, treeview keys, capture/focus/active,
# clipboard owner + WM_DESTROYCLIPBOARD, imm32 minimal API. ----
"$CC" -O1 "$HERE/interact2.c" -o "$OUT/interact2.exe" -luser32 -lgdi32 -lcomctl32 -limm32 2>/dev/null
out2="$(WINDULATOR_INPUT=$'wheel:120\nquit' WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/interact2.exe" 2>/dev/null | tr -d '\r')"
echo "$out2"
echo "$out2" | grep -qx 'scroll range=0..99 page=10 pos=25 getpos=25' || { echo "scroll info failed"; ok=0; }
echo "$out2" | grep -qx 'scroll setpos=80 now=80' || { echo "scroll setpos failed"; ok=0; }
echo "$out2" | grep -qx 'scroll range2=0..99' || { echo "scroll range failed"; ok=0; }
echo "$out2" | grep -qx 'combo count=3 set=1 cur=1 text=beta len=5 find=2' || { echo "combobox failed"; ok=0; }
echo "$out2" | grep -qx 'tree h1=1 h2=1 count=1' || { echo "treeview insert failed"; ok=0; }
echo "$out2" | grep -qx 'focus_get=1 active=0' || { echo "focus get failed"; ok=0; }
echo "$out2" | grep -qx 'active2=1' || { echo "SetActiveWindow failed"; ok=0; }
echo "$out2" | grep -qx 'capture=1' || { echo "SetCapture failed"; ok=0; }
echo "$out2" | grep -qx 'capture_released=1' || { echo "ReleaseCapture failed"; ok=0; }
echo "$out2" | grep -qx 'clip owner=1' || { echo "clipboard owner failed"; ok=0; }
echo "$out2" | grep -qx 'imm ctx=1 set=1 comp=0' || { echo "imm32 failed"; ok=0; }
echo "$out2" | grep -qx 'capture_before_click=1' || { echo "capture before click failed"; ok=0; }
echo "$out2" | grep -qx 'tree_sel_changed=1' || { echo "treeview keyboard failed"; ok=0; }
echo "$out2" | grep -qx 'wheel=1 capchanged=1 destroyclip=1 focus_got=1 focus_lost=1 vscroll=0/-1' || { echo "wheel/capture/clipboard/focus notifications failed"; ok=0; }
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P0_INTERACTION_PASS"; else echo "P0_INTERACTION_FAIL"; exit 1; fi
