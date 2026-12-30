#!/usr/bin/env bash
# P3.12 packaging/WinRT-stub/system gate: WinRT HSTRING + RoGetActivationFactory
# clean REGDB_E_CLASSNOTREG; package identity APIs APPMODEL_ERROR_NO_PACKAGE;
# WinVerifyTrust TRUST_E_NOSIGNATURE (PE) / TRUST_E_SUBJECT_FORM_UNKNOWN (non-PE);
# GetVersionExW 6.2.9200 (unmanifested); GetSystemInfo /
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
echo "$out" | grep -qx 'winrt hstring=00000000 raw=1:1 activate=80040154 null=1 noinit=800401f0 roinit=00000000' || { echo "WinRT stub failed"; ok=0; }
echo "$out" | grep -qx 'package full=15700 family=15700 aumid=15703' || { echo "package identity failed"; ok=0; }
echo "$out" | grep -qx 'wintrust=800b0100 notpe=800b0003' || { echo "WinVerifyTrust failed"; ok=0; }
echo "$out" | grep -qx 'version=6.2.9200 ok=1' || { echo "GetVersionExW failed"; ok=0; }
echo "$out" | grep -qE '^sysinfo arch=9 procs=[1-9][0-9]* mem=[1-9][0-9]*MB computername_ok=1 wow64=1 native=34404$' || { echo "system info failed"; ok=0; }
echo "$out" | grep -qx 'dll_directory_ok=1' || { echo "AddDllDirectory failed"; ok=0; }
echo "$out" | grep -qx 'child created=1 exit=7' || { echo "CreateProcessW child exit failed"; ok=0; }
# P3.12 depth: STARTUPINFOEXW attribute list + CreateProcessW(EXTENDED_STARTUPINFO_PRESENT)
# and AddDllDirectory + LoadLibraryExW(LOAD_LIBRARY_SEARCH_USER_DIRS).
"$CC" -O1 "$HERE/sys2_probe.c" -o "$OUT/sys2_probe.exe" -luser32 2>/dev/null
"$CC" -O1 -shared "$HERE/p3test.c" -o "$OUT/p3test.dll" 2>/dev/null
WROOT2="$(mktemp -d "$WTMP/windulator_modern_sys2.XXXXXX")"
mkdir -p "$WROOT2/C:/Users/user/AppData/Local/Temp/p3dlls"
cp "$OUT/p3test.dll" "$WROOT2/C:/Users/user/AppData/Local/Temp/p3dlls/"
set +e
out2="$(WINDULATOR_ROOT="$WROOT2" timeout 20 "$RT" "$OUT/sys2_probe.exe" "$OUT/exit7.exe" 2>/dev/null | tr -d '\r')"
rc2=$?
set -e
echo "$out2"
rm -rf "$WROOT2"
[ "$rc2" -eq 0 ] || { echo "sys2 exit $rc2"; ok=0; }
echo "$out2" | grep -qx 'procattr size_ok=1 init=1 update=1' || { echo "procattr init failed"; ok=0; }
echo "$out2" | grep -qx 'procattr child created=1 exit=7' || { echo "CreateProcessW EXTENDED_STARTUPINFO failed"; ok=0; }
echo "$out2" | grep -qx 'dll dir cookie=1 load=1 add=42 remove=1' || { echo "AddDllDirectory/LoadLibraryExW failed"; ok=0; }
# P5.6: token info (elevation/type/user SID/groups/integrity level), Job
# object BasicProcessIdList, SCM EnumServicesStatusExW.
"$CC" -O1 "$HERE/sys3_probe.c" -o "$OUT/sys3_probe.exe" -ladvapi32 -luser32 2>/dev/null
out3="$(WINDULATOR_ROOT="$WROOT2" timeout 15 "$RT" "$OUT/sys3_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$out3"
echo "$out3" | grep -qE '^token open=1 elev=0 type=1 sess=1 ttype=0 user=S-1-5-21-[0-9-]+-1001 groups=2 everyone=1 admin=1 il=S-1-5-21-[0-9-]+-1001$' || { echo "token information failed"; ok=0; }
echo "$out3" | grep -qx 'job handle=1 assign=1 query=1 count=1 pid_ok=1' || { echo "Job object process list failed"; ok=0; }
echo "$out3" | grep -qE '^scm open=1 enum=1 count=[1-9][0-9]* first=[A-Za-z]+$' || { echo "SCM service enumeration failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_SYS_PASS"; else echo "P3_MODERN_SYS_FAIL"; exit 1; fi
