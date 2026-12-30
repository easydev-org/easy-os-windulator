#!/usr/bin/env bash
# P6.1 Roslyn gate: compile Program.cs with the real .NET SDK Roslyn compiler
# (csc.dll via dotnet.exe exec) INSIDE windulator-rt, then run the produced
# hello.dll with dotnet on windulator-rt and on the real Windows 11 guest and
# require identical output.  Skips cleanly when the .NET SDK or VM is missing.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
DOTNET_WIN="${DOTNET_WIN_DIR:-$HOME/tmp/dotnet-win/sdk}"
[ -f "$DOTNET_WIN/dotnet.exe" ] || { echo "SKIP toolchain_roslyn (no win-x64 .NET SDK at $DOTNET_WIN)"; exit 0; }
WROOT="$(mktemp -d "${TMPDIR:-/tmp}/windulator_roslyn.XXXXXX")"
trap 'rm -rf "$WROOT"' EXIT
mkdir -p "$WROOT/C:/tools" "$WROOT/C:/work"
cp -r "$DOTNET_WIN" "$WROOT/C:/tools/dotnet"
cp "$HERE/Program.cs" "$WROOT/C:/work/Program.cs"
SHARED='C:\tools\dotnet\shared\Microsoft.NETCore.App\8.0.11'
REFS="-r:$SHARED\\System.Private.CoreLib.dll -r:$SHARED\\System.Runtime.dll -r:$SHARED\\System.Console.dll -r:$SHARED\\System.Collections.dll"
run_rt() { ( cd "$WROOT/C:/work" && env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WROOT" \
    DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_EnableWriteXorExecute=0 \
    timeout 180 "$RT" "$WROOT/C:/tools/dotnet/dotnet.exe" "$@" 2>&1 | grep -v 'AUTO-STUB' | tr -d '\r' ); }
out="$(run_rt exec 'C:\tools\dotnet\sdk\8.0.404\Roslyn\bincore\csc.dll' -nologo -nostdlib -target:exe -out:hello.dll $REFS Program.cs || true)"
if [ ! -s "$WROOT/C:/work/hello.dll" ]; then
  echo "$out" | head -5
  echo "TOOLCHAIN_ROSLYN_FAIL (csc did not produce hello.dll inside windulator-rt)"; exit 1
fi
echo "csc inside windulator-rt produced hello.dll ($(stat -c %s "$WROOT/C:/work/hello.dll") bytes)"
printf '{\n  "runtimeOptions": {\n    "tfm": "net8.0",\n    "framework": { "name": "Microsoft.NETCore.App", "version": "8.0.0" }\n  }\n}\n' > "$WROOT/C:/work/hello.runtimeconfig.json"
run_rt 'C:\work\hello.dll' > "$HERE/out.txt" || true
cat "$HERE/out.txt"
echo "$(cat "$HERE/out.txt")" | grep -q '^hello from Roslyn csc inside windulator' || { echo "TOOLCHAIN_ROSLYN_FAIL (dotnet hello.dll on windulator)"; exit 1; }
WINVM="${WINVM_DIR:-$HOME/winvm}"; G="$WINVM/g.py"
if [ ! -f "$G" ] || ! timeout 10 python3 "$G" exec "cmd /c echo ping" >/dev/null 2>&1; then
  echo "SKIP live Win11 dual-run (VM/agent not running)"; echo "TOOLCHAIN_ROSLYN_PASS (windulator only)"; exit 0
fi
python3 "$G" put "$WROOT/C:/work/hello.dll" 'C:\Users\user\AppData\Local\Temp\hello.dll' >/dev/null
python3 "$G" put "$WROOT/C:/work/hello.runtimeconfig.json" 'C:\Users\user\AppData\Local\Temp\hello.runtimeconfig.json' >/dev/null
# run with the same dotnet host/SDK layout on the guest
timeout 180 python3 "$G" exec 'cmd /c C:\tools\dotnet\dotnet.exe C:\Users\user\AppData\Local\Temp\hello.dll' 2>/dev/null | tr -d '\r' | head -3 > "$HERE/out_w11.txt" || true
if diff -u "$HERE/out.txt" <(tr -d '\r' < "$HERE/out_w11.txt") > "$HERE/diff.txt"; then
  echo "real Win11 == windulator-rt (dotnet hello.dll, 2 lines match)"; echo "TOOLCHAIN_ROSLYN_PASS"
else
  echo "DIFF:"; cat "$HERE/diff.txt"; cat "$HERE/out_w11.txt"; echo "TOOLCHAIN_ROSLYN_FAIL"
fi
