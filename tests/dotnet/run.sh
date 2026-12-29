#!/usr/bin/env bash
# M14 .NET 8 / CoreCLR E2E: run a real self-contained .NET 8 Win64 app.
# Exercises hostfxr/hostpolicy/coreclr startup, GC heap reservation, threadpool
# named events, System.Private.CoreLib / System.Linq assembly loading, ICU
# globalization (or invariant mode on hosts without libicu), MSVC C++ SEH
# consolidate unwinding of CoreCLR startup exceptions, and JIT-compiled code.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="${RT:-$ROOT/target/release/windulator-rt}"
APP="${DOTNET_APP:-$WTMP/dnapp/out/hello.exe}"

if [ ! -f "$APP" ]; then
  echo "SKIP .NET app not present"
  exit 0
fi

# CoreCLR needs host libicuuc/libicui18n for its default globalization path;
# without them use invariant globalization (same app output).
if (ldconfig -p 2>/dev/null || true) | grep -q 'libicuuc\.so'; then
  RUN() { "$RT" "$@"; }
else
  echo "dotnet: libicu not present, using invariant globalization"
  RUN() { DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1 "$RT" "$@"; }
fi

ok=1
out="$(RUN "$APP" a b 2>/dev/null | tr -d '\r' || true)"
printf '%s\n' "$out" | sed 's/^/dotnet: /'
echo "$out" | grep -q '^hello dotnet on windulator' || ok=0
echo "$out" | grep -q '^squares=1,4,9,16,25$' || ok=0
echo "$out" | grep -q '^args=a|b$' || ok=0

out2="$(RUN "$APP" x y z 2>/dev/null | tr -d '\r' || true)"
echo "$out2" | grep -q '^args=x|y|z$' || ok=0

out3="$(RUN "$APP" 2>/dev/null | tr -d '\r' || true)"
echo "$out3" | grep -q '^squares=1,4,9,16,25$' || ok=0
echo "$out3" | grep -q '^args=$' || ok=0

# Managed exception dispatch: swap the app assembly for a hand-written IL
# test (tests/dotnet/throwtest.il) exercising recursion, loops, nested
# try/finally + catch, rethrow, throw-inside-catch and filter clauses.
THROW_DLL="$HERE/throwtest.dll"
if [ -f "$THROW_DLL" ]; then
  TDIR="$(mktemp -d)"
  cp -a "$(dirname "$APP")/." "$TDIR/"
  cp "$THROW_DLL" "$TDIR/hello.dll"
  rm -f "$TDIR/hello.pdb"
  tout="$(RUN "$TDIR/hello.exe" x y 2>/dev/null | tr -d '\r' || true)"
  rm -rf "$TDIR"
  printf '%s\n' "$tout" | sed 's/^/dotnet-throw: /'
  expected='fib10=55
sum=385
finally
catch=boom
innercatch
outercatch=one
innercatch2
outercatch2=two
filter
filtercatch
argc=2
after'
  [ "$tout" = "$expected" ] || ok=0
fi

# Managed compatibility breadth: swap in a C# app (tests/dotnet/compat.dll,
# built with mcs) exercising custom/inner exceptions, using/IDisposable,
# generics, iterators, lambdas, List/Dictionary/LINQ, StringBuilder, DateTime
# formatting, Thread, Task.Run (PortableThreadPool/IOCP), GC.Collect after
# Task, string.Format and Array.Sort.
COMPAT_DLL="$HERE/compat.dll"
if [ -f "$COMPAT_DLL" ]; then
  CDIR="$(mktemp -d)"
  cp -a "$(dirname "$APP")/." "$CDIR/"
  cp "$COMPAT_DLL" "$CDIR/hello.dll"
  rm -f "$CDIR/hello.pdb"
  cout="$(RUN "$CDIR/hello.exe" 2>/dev/null | tr -d '\r' || true)"
  rm -rf "$CDIR"
  printf '%s\n' "$cout" | sed 's/^/dotnet-compat: /'
  cexp='myex=outer type=MyEx
inner=in
in using
disposed
gen=0,1,4,9,16
swap=ba
lambda=21
thread=42
task=42
gc ok
x 5 3.14
hash=Int32
arr=123'
  [ "$cout" = "$cexp" ] || ok=0
fi

# Extra ability probes: async/await (needs TimerQueue: QueryUnbiasedInterruptTime,
# NtQuerySystemInformation leap-second, CreateEventEx), reflection, serialization
# primitives, and GC pressure (many GC.Collect + Task.Run rounds).
run_dll() {
  dll="$1"; label="$2"; expected="$3"
  [ -f "$dll" ] || return 0
  tdir="$(mktemp -d)"
  cp -a "$(dirname "$APP")/." "$tdir/"
  cp "$dll" "$tdir/hello.dll"
  rm -f "$tdir/hello.pdb"
  out="$(RUN "$tdir/hello.exe" 2>/dev/null | tr -d '\r' || true)"
  rm -rf "$tdir"
  printf '%s\n' "$out" | sed "s/^/dotnet-$label: /"
  [ "$out" = "$expected" ] || ok=0
}
run_dll "$HERE/async.dll" async 'before
awaited=42
task=7
done'
run_dll "$HERE/reflection.dll" reflection 'prop=Name
methods=6
name=refl
asm=System.Private.CoreLib
enum=Sunday,Monday,Tuesday,Wednesday,Thursday,Friday,Saturday
generic=True'
run_dll "$HERE/serialization.dll" serialization 'b=42,hello,3.5
json={"a":1,"b":"x"}
sb=x1True'
P="$HERE/gcpressure.dll"
if [ -f "$P" ]; then
  tdir="$(mktemp -d)"
  cp -a "$(dirname "$APP")/." "$tdir/"
  cp "$P" "$tdir/hello.dll"
  rm -f "$tdir/hello.pdb"
  out="$(RUN "$tdir/hello.exe" 2>/dev/null | tr -d '\r' || true)"
  rm -rf "$tdir"
  printf '%s\n' "$out" | sed 's/^/dotnet-gcpressure: /'
  printf '%s\n' "$out" | grep -q '^gcp ok count=1000$' || ok=0
fi

if [ "$ok" -eq 1 ]; then
  echo "DOTNET_E2E_PASS"
else
  echo "DOTNET_E2E_FAIL"
  exit 1
fi
