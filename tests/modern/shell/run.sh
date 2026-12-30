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
# P3.4 depth: HDROP DragQueryFileW, IFileOperation (copy/move/perform),
# IShellItemImageFactory thumbnail (PNG 32x32 red pixel), ITaskbarList3.
"$CC" -O1 "$HERE/shell2_drop.c" -o "$OUT/shell2_drop.exe" -lshell32 -luser32 2>/dev/null
"$CC" -O1 "$HERE/shell2_probe.c" -o "$OUT/shell2_probe.exe" -lole32 -lshell32 -luuid -luser32 -lgdi32 2>/dev/null
WROOT2="$(mktemp -d "$WTMP/windulator_modern_shell2.XXXXXX")"
mkdir -p "$WROOT2/C:/work"
printf 'A' > "$WROOT2/C:/work/a.txt"; printf 'B' > "$WROOT2/C:/work/b.txt"
python3 - "$WROOT2/C:/work/thumb.png" <<'PYE'
import struct, zlib, sys
def png(w, h, rgb):
    raw = b''.join(b'\x00' + bytes(rgb) * w for _ in range(h))
    def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b'')
open(sys.argv[1], 'wb').write(png(8, 8, (255, 0, 0)))
PYE
drop_out="$(WINDULATOR_ROOT="$WROOT2" timeout 15 "$RT" "$OUT/shell2_drop.exe" 2>/dev/null | tr -d '\r')"
echo "$drop_out"
echo "$drop_out" | grep -qx 'hdrop count=2 f0=C:\\work\\one.txt (16) f1=C:\\work\\two.txt (16) point=1' || { echo "HDROP DragQueryFile failed"; ok=0; }
s2="$(WINDULATOR_ROOT="$WROOT2" timeout 20 "$RT" "$OUT/shell2_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$s2"
echo "$s2" | grep -qx 'fileop create=00000000 ok=1' || { echo "IFileOperation create failed"; ok=0; }
echo "$s2" | grep -qx 'fileop copy=00000000 move=00000000 perform=00000000 aborted=0' || { echo "IFileOperation perform failed"; ok=0; }
echo "$s2" | grep -qx 'imagefactory create=00000000 ok=1 get=00000000 hbm=1 size=32x32 red=1' || { echo "IShellItemImageFactory failed"; ok=0; }
echo "$s2" | grep -qx 'taskbar create=00000000 init=00000000 progress=00000000 state=00000000 overlay=00000000 tip=00000000' || { echo "ITaskbarList3 failed"; ok=0; }
[ -f "$WROOT2/C:/work/dest/a.txt" ] && [ -f "$WROOT2/C:/work/dest/b.txt" ] || { echo "IFileOperation files not copied/moved"; ok=0; }
rm -rf "$WROOT2"
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_SHELL_PASS"; else echo "P3_MODERN_SHELL_FAIL"; exit 1; fi
