#!/usr/bin/env bash
# P6.1 cross-toolchain gate: build an MSVC-ABI Win64 PE with the MSVC-compatible
# toolchain (clang-cl + lld-link + xwin MSVC CRT/SDK headers — the same ABI and
# CRT the windulator-native MSVC tools will emit), run it on windulator-rt and
# on the real Windows 11 guest, and require identical output.  Skips the live
# diff when the Windows 11 VM/agent is not running (but still checks windulator).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
SDK="${XWIN_SDK:-$HOME/xwin-sdk}"
CC="${CC_CL:-clang-cl}"
if ! command -v "$CC" >/dev/null 2>&1 || [ ! -d "$SDK/crt/include" ]; then
  echo "SKIP toolchain_cross (clang-cl or xwin SDK not present at $SDK)"; exit 0
fi
OUT="$HERE/out"; mkdir -p "$OUT"
INC="-imsvc $SDK/crt/include -imsvc $SDK/sdk/include/ucrt -imsvc $SDK/sdk/include/shared -imsvc $SDK/sdk/include/um"
LIBS="-Xlinker /libpath:$SDK/crt/lib/x86_64 -Xlinker /libpath:$SDK/sdk/lib/ucrt/x86_64 -Xlinker /libpath:$SDK/sdk/lib/um/x86_64 -fuse-ld=lld"
"$CC" --target=x86_64-pc-windows-msvc -O1 /MT $INC $LIBS "$HERE/hello.c" -o "$OUT/hello.exe" 2>"$OUT/build.log" || { cat "$OUT/build.log"; echo "TOOLCHAIN_CROSS_FAIL"; exit 1; }
WROOT="$(mktemp -d "${TMPDIR:-/tmp}/windulator_cross.XXXXXX")"
trap 'rm -rf "$WROOT"' EXIT
WINDULATOR_ROOT="$WROOT" timeout 30 "$RT" "$OUT/hello.exe" 2>/dev/null | tr -d '\r' > "$OUT/windulator.out" || true
cat "$OUT/windulator.out"
echo "$(cat "$OUT/windulator.out")" | grep -qx 'hello from MSVC-ABI PE64' || { echo "windulator run failed"; echo "TOOLCHAIN_CROSS_FAIL"; exit 1; }
WINVM="${WINVM_DIR:-$HOME/winvm}"; G="$WINVM/g.py"
if [ ! -f "$G" ] || ! timeout 10 python3 "$G" exec "cmd /c echo ping" >/dev/null 2>&1; then
  echo "SKIP live Win11 diff (VM/agent not running); windulator run OK"
  echo "TOOLCHAIN_CROSS_PASS (windulator only)"
  exit 0
fi
python3 "$G" put "$OUT/hello.exe" 'C:\Users\user\AppData\Local\Temp\hello.exe' >/dev/null
timeout 120 python3 "$G" exec 'cmd /c C:\Users\user\AppData\Local\Temp\hello.exe' 2>/dev/null | tr -d '\r' | head -4 > "$OUT/win11.out"
if diff -u "$OUT/windulator.out" "$OUT/win11.out" > "$OUT/diff.txt"; then
  echo "real Win11 == windulator-rt (4 lines match)"
  echo "TOOLCHAIN_CROSS_PASS"
else
  echo "DIFF windulator vs real Win11:"; cat "$OUT/diff.txt"
  echo "TOOLCHAIN_CROSS_FAIL"; exit 1
fi
