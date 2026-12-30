#!/usr/bin/env bash
# P3.12 packaging/WinRT-stub/system gate: WinRT HSTRING + RoGetActivationFactory
# clean REGDB_E_CLASSNOTREG; package identity APIs APPMODEL_ERROR_NO_PACKAGE;
# WinVerifyTrust TRUST_E_NOSIGNATURE; GetVersionExW 10.0.19045; GetSystemInfo /
# GlobalMemoryStatusEx / GetComputerNameExW / IsWow64Process2 (native 0x8664);
# AddDllDirectory; CreateProcessW runs a child (exit7.exe) -> exit code 7.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_sys (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/sys_probe.c" -o "$OUT/sys_probe.exe" -lwintrust -luser32 -ladvapi32 2>/dev/null
"$CC" -O1 "$HERE/exit7.c" -o "$OUT/exit7.exe" 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_sys.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/sys_probe.exe" "$OUT/exit7.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
rm -rf "$WROOT"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'winrt hstring=00000000 raw=1:1 activate=80040154 null=1' || { echo "WinRT stub failed"; ok=0; }
echo "$out" | grep -qx 'package full=15700 family=15700 aumid=15700' || { echo "package identity failed"; ok=0; }
echo "$out" | grep -qx 'wintrust=800b0100' || { echo "WinVerifyTrust failed"; ok=0; }
echo "$out" | grep -qx 'version=10.0.19045 ok=1' || { echo "GetVersionExW failed"; ok=0; }
echo "$out" | grep -qE '^sysinfo arch=9 procs=[1-9][0-9]* mem=[1-9][0-9]*MB computername_ok=1 wow64=1 native=34404$' || { echo "system info failed"; ok=0; }
echo "$out" | grep -qx 'dll_directory_ok=1' || { echo "AddDllDirectory failed"; ok=0; }
echo "$out" | grep -qx 'child created=1 exit=7' || { echo "CreateProcessW child exit failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_SYS_PASS"; else echo "P3_MODERN_SYS_FAIL"; exit 1; fi
