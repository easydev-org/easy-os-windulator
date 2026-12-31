#!/usr/bin/env bash
# P6.1 real MSVC gate: official cl.exe + link.exe (VS 2022 14.44 toolset,
# extracted from the VS manifest) run INSIDE windulator-rt.
#
#   cl.exe /nologo /c hello.c        -> hello.obj (COFF)
#   link.exe /nologo hello.obj /out:hello.exe -> hello.exe (PE32+)
#   windulator-rt hello.exe          -> "hello from real MSVC"
#
# The toolset root is taken from $MSVC_REAL_ROOT (the WINDULATOR_ROOT that
# contains C:\tools\msvc).  When the toolset is absent the gate reports GAP.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
WROOT="${MSVC_REAL_ROOT:-$HOME/tmp/w.q7Zh}"
BIN="$WROOT/C:/tools/msvc/bin"
INC="$WROOT/C:/tools/msvc/include"
LIB="$WROOT/C:/tools/msvc/lib"
if [ ! -f "$BIN/cl.exe" ] || [ ! -f "$BIN/link.exe" ]; then
  echo "msvc-real GAP no real MSVC toolset under $WROOT/C:/tools/msvc (set MSVC_REAL_ROOT)"
  exit 0
fi
WORK="$WROOT/C:/work-real"
rm -rf "$WORK"; mkdir -p "$WORK"
cp "$HERE/hello.c" "$WORK/hello.c"
ok=1
# Run a guest tool; its stdout+stderr go to $1, remaining args are the tool.
run_to() { local log="$1"; shift; ( cd "$WORK" && env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WROOT" \
    INCLUDE='C:\tools\msvc\include;C:\tools\msvc\include\ucrt' \
    timeout 180 "$RT" "$@" >"$log" 2>&1 ); }
if run_to "$WORK/cl.log" "$BIN/cl.exe" /nologo /c hello.c && [ -s "$WORK/hello.obj" ]; then
  echo "msvc-real OK cl.exe compiled hello.c -> hello.obj ($(stat -c%s "$WORK/hello.obj") bytes)"
else
  echo "msvc-real GAP cl.exe failed: $(tail -1 "$WORK/cl.log" | cut -c1-120)"; ok=0
fi
if [ "$ok" -eq 1 ] && run_to "$WORK/link.log" "$BIN/link.exe" /nologo hello.obj /out:hello.exe /LIBPATH:'C:\tools\msvc\lib' && [ -s "$WORK/hello.exe" ]; then
  echo "msvc-real OK link.exe linked hello.obj -> hello.exe ($(stat -c%s "$WORK/hello.exe") bytes)"
else
  echo "msvc-real GAP link.exe failed: $(tail -1 "$WORK/link.log" | cut -c1-120)"; ok=0
fi
if [ "$ok" -eq 1 ]; then
  out="$( cd "$WORK" && env -u WINDULATOR_AUTOSTUB_STRICT WINDULATOR_ROOT="$WROOT" timeout 30 "$RT" "$WORK/hello.exe" 2>/dev/null | tr -d '\r' | head -1 )"
  if [ "$out" = "hello from real MSVC" ]; then
    echo "msvc-real OK hello.exe printed 'hello from real MSVC' under windulator-rt"
  else
    echo "msvc-real GAP hello.exe printed [$out]"; ok=0
  fi
fi
rm -rf "$WORK"
if [ "$ok" -eq 1 ]; then echo "MSVC_REAL_PASS"; else echo "MSVC_REAL_FAIL"; exit 1; fi
