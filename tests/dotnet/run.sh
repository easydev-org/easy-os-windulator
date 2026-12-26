#!/usr/bin/env bash
# M14 .NET 8 / CoreCLR E2E: run a real self-contained .NET 8 Win64 app.
# Exercises hostfxr/hostpolicy/coreclr startup, GC heap reservation, threadpool
# named events, System.Private.CoreLib / System.Linq assembly loading, ICU
# globalization (libicuuc/libicui18n ABI bridge), MSVC C++ SEH consolidate
# unwinding of CoreCLR startup exceptions, and JIT-compiled managed code.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="${RT:-$ROOT/target/release/windulator-rt}"
APP="${DOTNET_APP:-/tmp/dnapp/out/hello.exe}"

if [ ! -f "$APP" ]; then
  echo "SKIP .NET app not present"
  exit 0
fi

ok=1
out="$("$RT" "$APP" a b 2>/dev/null | tr -d '\r' || true)"
printf '%s\n' "$out" | sed 's/^/dotnet: /'
echo "$out" | grep -q '^hello dotnet on windulator' || ok=0
echo "$out" | grep -q '^squares=1,4,9,16,25$' || ok=0
echo "$out" | grep -q '^args=a|b$' || ok=0

out2="$("$RT" "$APP" x y z 2>/dev/null | tr -d '\r' || true)"
echo "$out2" | grep -q '^args=x|y|z$' || ok=0

# Must also work without DOTNET_SYSTEM_GLOBALIZATION_INVARIANT (real ICU path).
out3="$(env -u DOTNET_SYSTEM_GLOBALIZATION_INVARIANT "$RT" "$APP" 2>/dev/null | tr -d '\r' || true)"
echo "$out3" | grep -q '^squares=1,4,9,16,25$' || ok=0
echo "$out3" | grep -q '^args=$' || ok=0

if [ "$ok" -eq 1 ]; then
  echo "DOTNET_E2E_PASS"
else
  echo "DOTNET_E2E_FAIL"
  exit 1
fi
