#!/usr/bin/env bash
# P4.3 IPC gate: named pipe server/client echo (CreateNamedPipeW +
# ConnectNamedPipe + ReadFile/WriteFile, WaitNamedPipeW + CreateFileW(
# \\.\pipe\p4ipc) + WriteFile/ReadFile), rpcrt4 UUID round-trip
# (UuidCreate/UuidToStringW/UuidFromStringW/UuidEqual/UuidIsNil/
# RpcStringFreeW), and registry-driven COM activation: a CLSID registered under
# HKCR\CLSID\{...}\InprocServer32 -> CoCreateInstance loads the DLL
# (DllGetClassObject) and IClassFactory::CreateInstance returns an object whose
# GetValue() is 0x1234.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_ipc (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/ipc_probe.c" -o "$OUT/ipc_probe.exe" -lole32 -lrpcrt4 -luser32 2>/dev/null
"$CC" -O1 -shared "$HERE/regdemo.c" -o "$OUT/regdemo.dll" -lole32 -lshlwapi 2>/dev/null
"$CC" -O1 "$HERE/regfile.c" -o "$OUT/regfile.exe" -ladvapi32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_ipc.XXXXXX")"
REGF="$WROOT/reg.txt"
mkdir -p "$WROOT/C:/work"
cp "$OUT/regdemo.dll" "$WROOT/C:/work/"
regout="$(WINDULATOR_REGISTRY="$REGF" WINDULATOR_ROOT="$WROOT" timeout 10 "$RT" "$OUT/regfile.exe" 'C:\work\regdemo.dll' 2>/dev/null | tr -d '\r')"
echo "$regout"
ok=1
echo "$regout" | grep -qx 'reg create=0 set=0' || { echo "registry setup failed"; ok=0; }
set +e
out="$(WINDULATOR_REGISTRY="$REGF" WINDULATOR_ROOT="$WROOT" WINDULATOR_PIPE_DIR="$WROOT" timeout 20 "$RT" "$OUT/ipc_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qE '^pipe wait=[01] client=1 wrote=5 read=10 reply=echo:hello server_ok=1$' || { echo "named pipe failed"; ok=0; }
echo "$out" | grep -qx 'uuid create=0 tostr=0 fromstr=0 equal=1 nil=0/0 len=36' || { echo "UUID round-trip failed"; ok=0; }
echo "$out" | grep -qx 'comreg create=00000000 value=4660' || { echo "registry-driven COM activation failed"; ok=0; }
# P4.3b real RPC/NDR: hand-written -Oicf interface (server RpcServerListen on a
# thread, client NdrClientCall2): Add/Mul/Swap/StrLen/Sum3 through NDR
# marshalling and a named-pipe transport.
"$CC" -O1 "$HERE/rpc2_probe.c" -o "$OUT/rpc2_probe.exe" -lrpcrt4 -luser32 2>/dev/null
set +e
rout="$(WINDULATOR_PIPE_DIR="$WROOT" WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/rpc2_probe.exe" 2>/dev/null | tr -d '\r')"
rrc=$?
set -e
echo "$rout"
[ "$rrc" -eq 0 ] || { echo "rpc2 exit $rrc"; ok=0; }
echo "$rout" | grep -qx 'server protseq=0 register=0' || { echo "RPC server register failed"; ok=0; }
echo "$rout" | grep -qx 'client compose=0 binding=0 handle=1' || { echo "RPC binding failed"; ok=0; }
echo "$rout" | grep -qx 'add=42 mul=42 swap=20/10 strlen=5 sum3=123 sumarray=50' || { echo "RPC/NDR calls failed"; ok=0; }
echo "$rout" | grep -qx 'listen_stopped=0' || { echo "RPC server stop failed"; ok=0; }
# P5.4b COM LocalServer32: CoCreateInstance starts the out-of-proc server
# (registered under HKCR\CLSID\{...}\LocalServer32) and talks to it over
# \.\pipe\comls_<clsid>; the proxy returns the server's value (0x1234).
"$CC" -O1 "$HERE/ls_server.c" -o "$OUT/ls_server.exe" -lole32 -luser32 2>/dev/null
"$CC" -O1 "$HERE/ls_probe.c" -o "$OUT/ls_probe.exe" -lole32 -ladvapi32 2>/dev/null
REGF2="$WROOT/reg_ls.txt"
lout="$(WINDULATOR_REGISTRY="$REGF2" WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/ls_probe.exe" "$OUT/ls_server.exe" 2>/dev/null | tr -d '\r')"
echo "$lout"
echo "$lout" | grep -qx 'localserver hr=00000000 value=4660' || { echo "COM LocalServer32 activation failed"; ok=0; }
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P4_MODERN_IPC_PASS"; else echo "P4_MODERN_IPC_FAIL"; exit 1; fi
