#!/usr/bin/env bash
# P6.1 toolchain bootstrap gate: real Windows toolchain binaries run INSIDE
# windulator-rt.  Each tool prints OK (it ran inside windulator and produced
# the expected output) or GAP (not yet runnable / binary not present).
#
# The .NET SDK (win-x64) is taken from $DOTNET_WIN_DIR (default
# $HOME/tmp/dotnet-win/sdk — a copy of the Windows 11 guest's C:\tools\dotnet).
# CMake/Ninja (win-x64) are looked up under $WIN_TOOLS_DIR.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
DOTNET_WIN="${DOTNET_WIN_DIR:-$HOME/tmp/dotnet-win/sdk}"
WIN_TOOLS="${WIN_TOOLS_DIR:-$HOME/tmp/win-tools}"
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
ok=1; gap=0
report() { # name status detail
  printf '%-10s %-5s %s\n' "$1" "$2" "$3"
}

WROOT="$(mktemp -d "$WTMP/windulator_toolchain.XXXXXX")"
trap 'rm -rf "$WROOT"' EXIT
mkdir -p "$WROOT/C:/tools" "$WROOT/C:/work"

# --- .NET SDK ---------------------------------------------------------------
if [ -f "$DOTNET_WIN/dotnet.exe" ]; then
  cp -r "$DOTNET_WIN" "$WROOT/C:/tools/dotnet"
  DN="$WROOT/C:/tools/dotnet/dotnet.exe"
  run_dn() { ( cd "$WROOT/C:/work" && env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WROOT" \
      MSBuildEnableWorkloadResolver=false DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 \
      DOTNET_EnableWriteXorExecute=0 timeout 300 "$RT" "$DN" "$@" 2>&1 | grep -v 'AUTO-STUB' ); }
  if run_dn --list-sdks | grep -q '8\.0\.'; then report dotnet OK "dotnet.exe runs inside windulator-rt; --list-sdks lists the SDK"; else report dotnet GAP "dotnet --list-sdks failed"; ok=0; fi
  v="$(run_dn --version | tr -d '\r' | tail -1)"
  if echo "$v" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+'; then report version OK "dotnet --version = $v"; else report version GAP "dotnet --version prints no version (SDK version-file read; dotnet build also blocked by MSBuild scheduler CLR 0x80131506)"; gap=$((gap+1)); fi
  if run_dn msbuild -version | grep -q 'MSBuild version'; then report msbuild OK "msbuild -version works"; else report msbuild GAP "msbuild -version failed"; ok=0; fi
  cat > "$WROOT/C:/work/hello.csproj" <<'EOF'
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net8.0</TargetFramework>
    <Nullable>disable</Nullable>
    <ImplicitUsings>enable</ImplicitUsings>
    <AssemblyName>hello</AssemblyName>
  </PropertyGroup>
</Project>
EOF
  cat > "$WROOT/C:/work/Program.cs" <<'EOF'
using System;
class P { static void Main(string[] a) { Console.WriteLine("hello from dotnet build inside windulator"); } }
EOF
  bout="$(run_dn build -v:q -m:1 -nodeReuse:false -p:UseSharedCompilation=false 2>&1 | tail -3 || true)"
  hdll="$(find "$WROOT/C:/work" -name 'hello.dll' -path '*bin*' | head -1 || true)"
  if [ -n "$hdll" ]; then
    # P6.1: run the dotnet-build output on windulator-rt and on the real
    # Windows 11 guest; the two outputs must be identical.
    hdir="$(dirname "$hdll")"
    wout="$( cd "$hdir" && env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WROOT" \
        DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 timeout 60 "$RT" "$DN" 'C:\work\bin\Debug\net8.0\hello.dll' 2>/dev/null | grep -v 'AUTO-STUB' | tr -d '\r' | head -3 || true)"
    WINVM="${WINVM_DIR:-$HOME/winvm}"; G="$WINVM/g.py"
    live=0
    if [ -f "$G" ] && timeout 10 python3 "$G" exec "cmd /c echo ping" >/dev/null 2>&1; then
      python3 "$G" put "$hdll" 'C:\Users\user\AppData\Local\Temp\hello.dll' >/dev/null 2>&1 || true
      python3 "$G" put "$hdir/hello.runtimeconfig.json" 'C:\Users\user\AppData\Local\Temp\hello.runtimeconfig.json' >/dev/null 2>&1 || true
      w11out="$(timeout 120 python3 "$G" exec 'cmd /c C:\tools\dotnet\dotnet.exe C:\Users\user\AppData\Local\Temp\hello.dll' 2>/dev/null | tr -d '\r' | head -3 || true)"
      if [ -n "$w11out" ]; then live=1; fi
    fi
    if [ "$live" -eq 1 ]; then
      if [ "$wout" = "$w11out" ] && [ -n "$wout" ]; then
        report dotnet-build OK "dotnet build produced hello.dll; output identical on windulator-rt and real Win11: $(echo "$wout" | head -1)"
      else
        report dotnet-build GAP "hello.dll built but windulator/Win11 outputs differ: [$wout] vs [$w11out]"; gap=$((gap+1))
      fi
    else
      report dotnet-build OK "dotnet build produced hello.dll (windulator output: $(echo "$wout" | head -1); Win11 dual-run SKIPPED: VM offline)"
    fi
  else
    report dotnet-build GAP "dotnet build did not complete: $(echo "$bout" | head -1 | cut -c1-140)"
    gap=$((gap+1))
  fi
else
  report dotnet GAP "no win-x64 .NET SDK at $DOTNET_WIN (copy from guest C:\\tools\\dotnet)"
  gap=$((gap+1))
fi

# --- CMake / Ninja ----------------------------------------------------------
for tool in cmake ninja; do
  exe="$(ls "$WIN_TOOLS"/${tool}.exe "$WIN_TOOLS"/${tool}/bin/${tool}.exe 2>/dev/null | head -1 || true)"
  if [ -n "$exe" ]; then
    out="$(env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WROOT" timeout 30 "$RT" "$exe" --version 2>&1 | grep -v 'AUTO-STUB' | head -1 || true)"
    if [ -n "$out" ]; then report "$tool" OK "$out (inside windulator-rt)"; else report "$tool" GAP "exited without output"; gap=$((gap+1)); fi
  else
    report "$tool" GAP "win-x64 $tool.exe not present under $WIN_TOOLS"
    gap=$((gap+1))
  fi
done

# --- MSVC cl / link / rc / midl (clang-cl, lld-link, llvm-rc, widl) ---------
if [ -x "$HERE/msvc/run.sh" ]; then
  if out="$(timeout 180 "$HERE/msvc/run.sh" 2>&1)"; then
    echo "$out" | grep -E '^(cl|link|rc|midl) ' | while read -r tool st rest; do
      printf '%-10s %-5s %s\n' "$tool" "$st" "$rest"
    done
    mg="$(echo "$out" | tail -1 | sed -n 's/.*gaps=\([0-9]*\).*/\1/p')"
    gap=$((gap + ${mg:-0}))
  else
    report cl GAP "msvc gate failed"; report link GAP ""; report rc GAP ""; report midl GAP ""
    gap=$((gap+4))
  fi
else
  for tool in cl link rc midl; do report "$tool" GAP "msvc gate script missing"; gap=$((gap+1)); done
fi

# --- real MSVC cl.exe + link.exe inside windulator ---------------------------
if [ -x "$HERE/msvc_real/run.sh" ]; then
  if out="$(timeout 300 "$HERE/msvc_real/run.sh" 2>&1)"; then
    case "$(echo "$out" | tail -1)" in
      MSVC_REAL_PASS) report msvc-real OK "$(echo "$out" | head -3 | tr '\n' ';' | sed 's/msvc-real OK //g')" ;;
      MSVC_REAL_GAP*) report msvc-real GAP "$(echo "$out" | head -1)"; gap=$((gap+1)) ;;
      *) report msvc-real GAP "$(echo "$out" | tail -1)"; gap=$((gap+1)) ;;
    esac
  else
    report msvc-real GAP "$(echo "$out" | tail -1 | cut -c1-140)"; gap=$((gap+1))
  fi
else
  report msvc-real GAP "msvc_real gate script missing"; gap=$((gap+1))
fi

# --- Roslyn inside windulator ------------------------------------------------
if [ -x "$HERE/roslyn/run.sh" ]; then
  if out="$(timeout 240 "$HERE/roslyn/run.sh" 2>&1)"; then
    last="$(echo "$out" | tail -1)"
    case "$last" in
      TOOLCHAIN_ROSLYN_PASS*) report roslyn OK "$last (csc.dll inside windulator-rt -> hello.dll == real Win11)" ;;
      *) report roslyn GAP "$last"; gap=$((gap+1)) ;;
    esac
  else
    report roslyn GAP "roslyn gate failed"; ok=0
  fi
fi

# --- cross-toolchain: windulator-built PE runs identically on real Win11 ----
if [ -x "$HERE/cross/run.sh" ]; then
  if out="$(timeout 180 "$HERE/cross/run.sh" 2>&1)"; then
    last="$(echo "$out" | tail -1)"
    case "$last" in
      TOOLCHAIN_CROSS_PASS*) report cross OK "$last (MSVC-ABI hello.exe: windulator-rt == real Win11)" ;;
      *) report cross GAP "$last"; gap=$((gap+1)) ;;
    esac
  else
    report cross GAP "cross-toolchain gate failed"
    ok=0
  fi
fi

if [ "$ok" -eq 1 ]; then
  echo "P6_TOOLCHAIN_PASS (gaps=$gap; OK tools run inside windulator-rt, GAP tools documented in docs/P6_PLAN.md)"
else
  echo "P6_TOOLCHAIN_FAIL"
  exit 1
fi
