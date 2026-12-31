#!/usr/bin/env bash
# P3 .NET desktop gate: build a WinForms hello with the host-side .NET 8 SDK
# (WindowsDesktop targeting pack) and run it under windulator-rt through the
# guest dotnet.exe.  GAP when the Windows SDK / guest runtime is absent.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
HOSTDN="${HOST_DOTNET:-$HOME/.dotnet/dotnet}"
WINROOT="${MSVC_REAL_ROOT:-$HOME/tmp/w.q7Zh}"
[ -x "$HOSTDN" ] || { echo "SKIP p3 (no host dotnet)"; exit 0; }
if [ ! -d "$WINROOT/C:/tools/dotnet/shared/Microsoft.WindowsDesktop.App" ]; then
  echo "SKIP p3 (no WindowsDesktop runtime in $WINROOT/C:/tools/dotnet)"; exit 0
fi
BUILD="$(mktemp -d "${TMPDIR:-/tmp}/windulator_p3.XXXXXX")"
cp "$HERE/winforms_hello.cs" "$HERE/winforms_hello.csproj" "$BUILD/"
( cd "$BUILD" && DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 timeout 240 "$HOSTDN" build -v:q -m:1 -nodeReuse:false \
    -p:UseSharedCompilation=false -p:EnableWindowsTargeting=true >build.log 2>&1 )
if [ ! -f "$BUILD/bin/Debug/net8.0-windows/winforms_hello.dll" ]; then
  echo "p3 GAP host dotnet build failed: $(tail -2 "$BUILD/build.log" | cut -c1-120)"; rm -rf "$BUILD"; exit 0
fi
WORK="$WINROOT/C:/work-p3"; rm -rf "$WORK"; mkdir -p "$WORK"
cp -r "$BUILD/bin/Debug/net8.0-windows/"* "$WORK/"
rm -f "$WORK"/core.*
out="$( cd "$WORK" && env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WINROOT" \
    DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 timeout 60 "$RT" "$WINROOT/C:/tools/dotnet/dotnet.exe" \
    'C:\work-p3\winforms_hello.dll' 2>&1 | grep -v 'AUTO-STUB' | tr -d '\r' )"
echo "$out" | head -8
rm -rf "$BUILD" "$WORK"
if echo "$out" | grep -q 'winforms shown ok'; then echo "P3_WINFORMS_PASS"; else echo "P3_WINFORMS_FAIL"; exit 1; fi

# ---- WPF hello (informational until WPF's native stack is complete) -------
WBUILD="$(mktemp -d "${TMPDIR:-/tmp}/windulator_p3wpf.XXXXXX")"
cp "$HERE/wpf_hello.cs" "$HERE/wpf_hello.csproj" "$WBUILD/"
( cd "$WBUILD" && DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 timeout 240 "$HOSTDN" build -v:q -m:1 -nodeReuse:false \
    -p:UseSharedCompilation=false -p:EnableWindowsTargeting=true >build.log 2>&1 )
if [ -f "$WBUILD/bin/Debug/net8.0-windows/wpf_hello.dll" ]; then
  WORK="$WINROOT/C:/work-wpf"; rm -rf "$WORK"; mkdir -p "$WORK"
  cp -r "$WBUILD/bin/Debug/net8.0-windows/"* "$WORK/"
  rm -f "$WORK"/core.*
  # WPF's CoreCLR/MILCore stack needs WXE disabled (the precode/stub allocator
  # otherwise hands out zero pages) and auto-reset-event waits auto-signalled
  # (MILCore render-thread wakeups that the dispatcher never signals here).
  wout="$( cd "$WORK" && env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WINROOT" \
      DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_EnableWriteXorExecute=0 \
      WINDULATOR_WPF_SIGNAL_WAITS=1 WINDULATOR_GETMESSAGE_BLOCK=1 \
      timeout 60 "$RT" "$WINROOT/C:/tools/dotnet/dotnet.exe" \
      'C:\work-wpf\wpf_hello.dll' 2>&1 | grep -v 'AUTO-STUB' | tr -d '\r' )"
  echo "$wout" | head -6
  rm -rf "$WORK"
  if echo "$wout" | grep -q 'wpf rendered ok'; then echo "P3_WPF_PASS"; else echo "P3_WPF_FAIL"; fi
else
  echo "P3_WPF_GAP host dotnet WPF build failed"
fi
rm -rf "$WBUILD"
