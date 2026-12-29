#!/usr/bin/env bash
# P0: MSVC ABI C++ client gate.  Compiles C++ with clang-cl targeting
# x86_64-pc-windows-msvc against the Microsoft CRT/SDK headers (xwin splat at
# $WTMP/xwin-sdk) and runs the resulting PE64 binaries under windulator-rt.
# Covers STL containers/iostream, std::thread/mutex/condition_variable,
# C++ exceptions, std::filesystem, __declspec(thread) TLS.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
SDK="${XWIN_SDK:-$WTMP/xwin-sdk}"
if ! command -v clang-cl >/dev/null 2>&1 || [ ! -d "$SDK/crt/include" ]; then
  echo "SKIP cpp_msvc (clang-cl or xwin SDK not present at $SDK)"; exit 0
fi
OUT="$HERE/out"; mkdir -p "$OUT"
INC="-imsvc $SDK/crt/include -imsvc $SDK/sdk/include/ucrt -imsvc $SDK/sdk/include/shared -imsvc $SDK/sdk/include/um"
LIBS="-Xlinker /libpath:$SDK/crt/lib/x86_64 -Xlinker /libpath:$SDK/sdk/lib/ucrt/x86_64 -Xlinker /libpath:$SDK/sdk/lib/um/x86_64 -fuse-ld=lld"
CC=(clang-cl --target=x86_64-pc-windows-msvc -O1 /MT /std:c++17 /EHsc $INC $LIBS)
CCMD=(clang-cl --target=x86_64-pc-windows-msvc -O1 /MD /std:c++17 /EHsc $INC $LIBS)
ok=1
"${CC[@]}" "$HERE/std.cpp" -o "$OUT/std.exe" 2>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
"${CC[@]}" "$HERE/io.cpp" -o "$OUT/io.exe" 2>>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
"${CCMD[@]}" "$HERE/std_md.cpp" -o "$OUT/std_md.exe" 2>>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
"${CCMD[@]}" "$HERE/stl20.cpp" -o "$OUT/stl20.exe" 2>>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
"${CCMD[@]}" "$HERE/except.cpp" -o "$OUT/except.exe" 2>>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
"${CCMD[@]}" "$HERE/fs.cpp" -o "$OUT/fs.exe" 2>>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
if [ "$ok" -eq 1 ]; then
  so="$("$RT" "$OUT/std.exe" 2>/dev/null | tr -d '\r' || true)"
  echo "--- std"; echo "$so"
  echo "$so" | grep -q '^std=hello:1297 a=12 sum=15 tc=7 p=shared fn=42 ex=1 caught=1 tc2=10 tls=41/5$' || ok=0
  export WINDULATOR_CPP_IO="$WTMP/windulator_cpp_io.txt"
  io="$("$RT" "$OUT/io.exe" 2>/dev/null | tr -d '\r' || true)"
  echo "--- io"; echo "$io"
  echo "$io" | grep -q '^cout val=42 neg=-7$' || ok=0
  echo "$io" | grep -q '^in=file line 1 argv0=1$' || ok=0
  rm -f $WTMP/windulator_cpp_io.txt
  # Dynamic CRT (/MD): imports std::iostream/thread/etc. from MSVCP140.dll.
  md="$("$RT" "$OUT/std_md.exe" 2>/dev/null | tr -d '\r' || true)"
  mderr="$("$RT" "$OUT/std_md.exe" 2>&1 >/dev/null | tr -d '\r' || true)"
  echo "--- std_md"; echo "$md"
  echo "$md" | grep -qF 'md x7' || ok=0
  echo "$mderr" | grep -qF 'err 5' || ok=0
  echo "$md" | grep -qF 'std=hello:1297 a=12 sum=15 tc=7 p=shared fn=42 caught=1 fmt=ff|42|   7 tls=41' || ok=0
  # Thread-teardown stress: 50 iterations of std::thread spawn/join.
  f=0
  for i in $(seq 1 50); do
    timeout 10 "$RT" "$OUT/std.exe" >/dev/null 2>&1 || f=$((f+1))
  done
  echo "stress fails=$f/50"
  [ "$f" -eq 0 ] || ok=0
  # C++20 STL breadth: filesystem/chrono/regex/random/shared_mutex/async/locale.
  s20="$("$RT" "$OUT/stl20.exe" 2>/dev/null | tr -d '\r' || true)"
  echo "--- stl20"; echo "$s20"
  echo "$s20" | grep -q '^stl20 root=1 time=1 re=10 rnd=1 shared=42 async=7 fmt=ff|0007|3.5 sum=15$' || ok=0
  # Exception / RTTI breadth: exception_ptr, nested exceptions, dynamic_cast.
  ex="$("$RT" "$OUT/except.exe" 2>/dev/null | tr -d '\r' || true)"
  echo "--- except"; echo "$ex"
  echo "$ex" | grep -q '^except rethrown=7 nested=1 rtti=1 any=1 ep=1$' || ok=0
  # std::fstream: ofstream/ifstream text + binary + append.
  fsout="$(cd "$WTMP" && "$RT" "$OUT/fs.exe" 2>/dev/null | tr -d '\r' || true)"
  echo "--- fs"; echo "$fsout"
  echo "$fsout" | grep -q '^fs content=hello-fs+more bin=BIN123 size=13 fex=1 fsz=13 fremoved=1 names=a.txt,b.txt, dirrm=1$' || ok=0
  # /MD thread-teardown stress.
  g=0
  for i in $(seq 1 20); do
    timeout 10 "$RT" "$OUT/std_md.exe" >/dev/null 2>&1 || g=$((g+1))
  done
  echo "md stress fails=$g/20"
  [ "$g" -eq 0 ] || ok=0
fi
if [ "$ok" -eq 1 ]; then echo "MSVC_CPP_PASS"; else echo "MSVC_CPP_FAIL"; exit 1; fi
