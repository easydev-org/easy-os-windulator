#!/usr/bin/env bash
# P3.4 modern shell gate: IFileOpenDialog (scripted click picks alpha.txt, OK
# confirms -> IShellItem display name), Shell_NotifyIconW add/modify/delete,
# DoDragDrop with a fake IDropTarget receiving CF_HDROP, IShellLinkW +
# IPersistFile .lnk Save/Load roundtrip (path/args/working dir/show cmd),
# SHCreateItemFromParsingName, SHGetFileInfoW attributes.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_shell (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/shell_probe.c" -o "$OUT/shell_probe.exe" -lole32 -lshell32 -luuid -luser32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_shell.XXXXXX")"
DOCS="$WROOT/C:/Users/user/Documents"; mkdir -p "$DOCS"
printf 'alpha\n' > "$DOCS/alpha.txt"; printf 'beta\n' > "$DOCS/beta.txt"
INP=$(printf 'click:60,70\nclick:330,372')
set +e
out="$(WINDULATOR_INPUT="$INP" WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/shell_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'filedlg create=00000000 ok=1' || { echo "IFileOpenDialog create failed"; ok=0; }
echo "$out" | grep -qx 'filedlg show=00000000 result=00000000 name=C:\\Users\\user\\Documents\\alpha.txt' || { echo "IFileOpenDialog show/result failed"; ok=0; }
echo "$out" | grep -qx 'tray add=1 mod=1 del=1' || { echo "Shell_NotifyIconW failed"; ok=0; }
echo "$out" | grep -qx 'dnd hr=00040100 enter=1 drop=1 eff=1 files=C:\\Users\\user\\Documents\\dropped.txt' || { echo "DoDragDrop failed"; ok=0; }
echo "$out" | grep -qx 'shelllink create=00000000 ok=1' || { echo "ShellLink create failed"; ok=0; }
echo "$out" | grep -qx 'shelllink save=00000000 qi=00000000' || { echo "ShellLink save failed"; ok=0; }
echo "$out" | grep -qx 'shelllink load=00000000 path=C:\\Apps\\demo.exe args=--flag 42 wd=C:\\Apps show=1' || { echo "ShellLink load roundtrip failed"; ok=0; }
echo "$out" | grep -qx 'parsing name=00000000 ok=1 name=C:\\Users\\user\\Documents\\alpha.txt' || { echo "SHCreateItemFromParsingName failed"; ok=0; }
echo "$out" | grep -qx 'shgetfileinfo=1 attrs=00000080' || { echo "SHGetFileInfoW failed"; ok=0; }
[ -s "$DOCS/demo.lnk" ] || { echo "demo.lnk not written"; ok=0; }
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_SHELL_PASS"; else echo "P3_MODERN_SHELL_FAIL"; exit 1; fi
