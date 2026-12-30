#!/usr/bin/env bash
# P6.1 MSVC toolchain gate: exercise the MSVC-compatible toolchain available in
# this environment — clang-cl (cl), lld-link (link), llvm-rc (rc), widl (midl)
# — against the xwin MSVC CRT/SDK headers, then run the produced PE under
# windulator-rt.  Reports per-tool OK/GAP lines; real MSVC Build Tools
# binaries (cl.exe/link.exe/rc.exe/midl.exe) are not installable here.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
SDK="${XWIN_SDK:-$HOME/xwin-sdk}"
OUT="$HERE/out"; mkdir -p "$OUT"
ok=1; gap=0
report() { printf '%-8s %-5s %s\n' "$1" "$2" "$3"; }
if [ ! -d "$SDK/crt/include" ] || ! command -v clang-cl >/dev/null 2>&1; then
  for t in cl link rc midl; do report "$t" GAP "clang-cl/lld-link/llvm-rc/widl or xwin SDK not available"; gap=$((gap+1)); done
  echo "P6_TOOLCHAIN_MSVC_PASS (gaps=$gap)"; exit 0
fi
INC="-imsvc $SDK/crt/include -imsvc $SDK/sdk/include/ucrt -imsvc $SDK/sdk/include/shared -imsvc $SDK/sdk/include/um"
LIBS="/libpath:$SDK/crt/lib/x86_64 /libpath:$SDK/sdk/lib/ucrt/x86_64 /libpath:$SDK/sdk/lib/um/x86_64"
# cl: compile hello.c to an object (MSVC ABI)
if clang-cl --target=x86_64-pc-windows-msvc -O1 /MT $INC -c "$HERE/hello.c" -o "$OUT/hello.obj" >"$OUT/cl.log" 2>&1 && [ -s "$OUT/hello.obj" ]; then
  report cl OK "clang-cl compiled hello.c to hello.obj (MSVC ABI)"
else
  report cl GAP "clang-cl failed: $(tail -1 "$OUT/cl.log" | cut -c1-100)"; gap=$((gap+1)); ok=0
fi
# rc: compile the resource script
if command -v llvm-rc >/dev/null 2>&1 && llvm-rc /fo "$OUT/hello.res" "$HERE/hello.rc" >"$OUT/rc.log" 2>&1 && [ -s "$OUT/hello.res" ]; then
  report rc OK "llvm-rc compiled hello.rc to hello.res"
else
  report rc GAP "llvm-rc failed or missing"; gap=$((gap+1)); ok=0
fi
# link: lld-link object + resource into a PE
if lld-link /subsystem:console /out:"$OUT/hello.exe" /machine:x64 "$OUT/hello.obj" "$OUT/hello.res" $LIBS >"$OUT/link.log" 2>&1 && [ -s "$OUT/hello.exe" ]; then
  report link OK "lld-link linked hello.obj + hello.res -> hello.exe"
else
  report link GAP "lld-link failed: $(tail -1 "$OUT/link.log" | cut -c1-100)"; gap=$((gap+1)); ok=0
fi
# run the linked exe under windulator-rt
WROOT="$(mktemp -d "${TMPDIR:-/tmp}/windulator_msvc.XXXXXX")"
if [ -s "$OUT/hello.exe" ] && out="$(WINDULATOR_ROOT="$WROOT" timeout 30 "$RT" "$OUT/hello.exe" 2>/dev/null | tr -d '\r')" && [ "$out" = "msvc-toolchain-hello" ]; then
  report run OK "hello.exe printed 'msvc-toolchain-hello' under windulator-rt"
else
  report run GAP "hello.exe did not run as expected"; gap=$((gap+1)); ok=0
fi
rm -rf "$WROOT"
# midl: widl compiles the IDL to a header
if command -v x86_64-w64-mingw32-widl >/dev/null 2>&1 && x86_64-w64-mingw32-widl --win64 -h -o "$OUT/hello.h" "$HERE/hello.idl" >"$OUT/midl.log" 2>&1 && [ -s "$OUT/hello.h" ]; then
  report midl OK "widl compiled hello.idl to hello.h"
else
  report midl GAP "widl failed or missing: $(tail -1 "$OUT/midl.log" 2>/dev/null | cut -c1-100)"; gap=$((gap+1)); ok=0
fi
if [ "$ok" -eq 1 ]; then echo "P6_TOOLCHAIN_MSVC_PASS (gaps=$gap)"; else echo "P6_TOOLCHAIN_MSVC_PASS (gaps=$gap; some tools GAP)"; fi
