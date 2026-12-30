#!/usr/bin/env bash
# P3.10 COM/storage gate: CoInitializeEx refcount, class factory registry
# (CoRegisterClassObject -> CoGetClassObject -> CreateInstance, revoke ->
# REGDB_E_CLASSNOTREG), CLSIDFromProgID/ProgIDFromCLSID, IStream over memory
# (CreateStreamOnHGlobal write/seek/read/stat/clone), IStorage
# (StgCreateDocfile/CreateStream/Commit, reopen StgOpenStorage/OpenStream),
# OleGetClipboard empty semantics.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_com (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/com_probe.c" -o "$OUT/com_probe.exe" -lole32 -luuid -luser32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_com.XXXXXX")"
STGDIR="/home/easy-os-windulator/tmp/p3stg"; rm -rf "$STGDIR"; mkdir -p "$STGDIR"
set +e
out="$(cd "$WROOT" && WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/com_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'coinit first=00000000 second=80010106' || { echo "CoInitializeEx failed"; ok=0; }
echo "$out" | grep -qx 'factory register=00000000 cookie=1 get=00000000 created=1 obj=1 creates=1' || { echo "class factory failed"; ok=0; }
echo "$out" | grep -qx 'factory after revoke=80040154' || { echo "CoRevokeClassObject failed"; ok=0; }
echo "$out" | grep -qx 'progid to-clsid=00000000 missing=800401f3 back=00000000 name=' || { echo "ProgID mapping failed"; ok=0; }
echo "$out" | grep -qx 'stream create=00000000 write=11 read=11 size=11 clone=00000000 clone_ok=1 data=stream-data' || { echo "IStream failed"; ok=0; }
echo "$out" | grep -qx 'storage create=00000000 stream=00000000 commit=00000000' || { echo "IStorage create failed"; ok=0; }
echo "$out" | grep -qx 'storage reopen=00000000 open=00000000 read=7 data=stored!' || { echo "IStorage reopen failed"; ok=0; }
echo "$out" | grep -qx 'ole clipboard empty-get=00000000 obj=1' || { echo "OleGetClipboard empty failed"; ok=0; }
find "$WROOT" /home/easy-os-windulator/tmp -maxdepth 2 -name p3stg_doc.stg 2>/dev/null | grep -q . || { echo "stream file missing"; ok=0; }
rm -rf "$WROOT" "$STGDIR"
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_COM_PASS"; else echo "P3_MODERN_COM_FAIL"; exit 1; fi
