#!/usr/bin/env bash
# P3.11 modern fs/console gate: MoveFileExW, CopyFile2 + progress callback,
# GetTempFileNameW, GetLongPathNameW, GetFileInformationByHandleEx
# (FileStandardInfo), GetFinalPathNameByHandleW, ReadDirectoryChangesW
# (FILE_ACTION_ADDED), console VT processing (SGR colors, CUP, cursor pos,
# screen buffer readback).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_fs (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/fs_probe.c" -o "$OUT/fs_probe.exe" 2>/dev/null
DIR="/home/easy-os-windulator/tmp/p3fs"
rm -rf "$DIR"
WROOT="$(mktemp -d "$WTMP/windulator_modern_fs.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/fs_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
rm -rf "$WROOT" "$DIR"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^move=1 copy2=00000000 cb=1$' || { echo "move/copy2 failed"; ok=0; }
echo "$out" | grep -q '^tempfile=1 exists=1$' || { echo "tempfile failed"; ok=0; }
echo "$out" | grep -q '^longpath=[0-9]* match=1$' || { echo "longpath failed"; ok=0; }
echo "$out" | grep -q '^stdinfo=1 size=8 final=[1-9][0-9]*$' || { echo "stdinfo failed"; ok=0; }
echo "$out" | grep -q '^rdc init=0 changed=1 action=1 name=newfile.txt$' || { echo "ReadDirectoryChangesW failed"; ok=0; }
echo "$out" | grep -q 'console cursor=10,4 cell0=R attr0=0041 cell94=X' || { echo "console VT failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_FS_PASS"; else echo "P3_MODERN_FS_FAIL"; exit 1; fi
