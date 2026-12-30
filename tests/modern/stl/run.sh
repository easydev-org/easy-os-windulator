#!/usr/bin/env bash
# P4.2 MSVC STL /MD gate: std::regex (match/replace), std::async/future,
# std::promise/std::thread, std::filesystem (temp_directory_path,
# create_directories/exists/filename/extension, recursive_directory_iterator,
# copy_file/rename/resize_file/relative/weakly_canonical/remove_all),
# std::shared_mutex, std::condition_variable_any, std::mt19937 +
# uniform_int_distribution, std::wstring_convert<codecvt_utf8_utf16<wchar_t>>
# (UTF-8 <-> UTF-16).  Compiled with clang-cl /MD against the MSVC SDK
# (xwin-sdk) so the code links the real msvcp140.dll exports.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
SDK="${XWIN_SDK:-$WTMP/xwin-sdk}"
if ! command -v clang-cl >/dev/null 2>&1 || [ ! -d "$SDK/crt/include" ]; then
  echo "SKIP modern_stl (clang-cl or xwin SDK not present at $SDK)"; exit 0
fi
OUT="$HERE/out"; mkdir -p "$OUT"
INC="-imsvc $SDK/crt/include -imsvc $SDK/sdk/include/ucrt -imsvc $SDK/sdk/include/shared -imsvc $SDK/sdk/include/um"
LIBS="-Xlinker /libpath:$SDK/crt/lib/x86_64 -Xlinker /libpath:$SDK/sdk/lib/ucrt/x86_64 -Xlinker /libpath:$SDK/sdk/lib/um/x86_64 -fuse-ld=lld"
CC=(clang-cl --target=x86_64-pc-windows-msvc -O1 /MD /std:c++17 /EHsc $INC $LIBS)
ok=1
"${CC[@]}" "$HERE/stl_probe.cpp" -o "$OUT/stl_probe.exe" 2>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
"${CC[@]}" "$HERE/stl_fs_probe.cpp" -o "$OUT/stl_fs_probe.exe" 2>>"$OUT/build.log" || { cat "$OUT/build.log"; ok=0; }
WROOT="$(mktemp -d "$WTMP/windulator_modern_stl.XXXXXX")"
if [ "$ok" -eq 1 ]; then
  out="$(cd "$WROOT" && WINDULATOR_AUTOSTUB_REPORT=1 WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/stl_probe.exe" 2>&1 | tr -d '\r' || true)"
  echo "$out"
  echo "$out" | grep -qx 're=1:abc:123' || { echo "std::regex_match failed"; ok=0; }
  echo "$out" | grep -qx 'rep=x#y#' || { echo "std::regex_replace failed"; ok=0; }
  echo "$out" | grep -qx 'async=42' || { echo "std::async failed"; ok=0; }
  echo "$out" | grep -qx 'promise=99' || { echo "std::promise/std::thread failed"; ok=0; }
  echo "$out" | grep -qx 'tmp_nonempty=1' || { echo "filesystem::temp_directory_path failed"; ok=0; }
  echo "$out" | grep -qx 'mkdir=1' || { echo "filesystem::create_directories failed"; ok=0; }
  echo "$out" | grep -qx 'filename=c.txt ext=.txt' || { echo "filesystem::path failed"; ok=0; }
  echo "$out" | grep -qx 'sync=ok' || { echo "shared_mutex/condition_variable_any failed"; ok=0; }
  echo "$out" | grep -qx 'rnd_in_range=1' || { echo "std::random failed"; ok=0; }
  echo "$out" | grep -qx 'codecvt=1 len=6' || { echo "codecvt_utf8_utf16 failed"; ok=0; }
  echo "$out" | grep -q 'AUTOSTUB_REPORT total_hits=0' || { echo "auto-stub hits in STL probe"; ok=0; }
  out2="$(cd "$WROOT" && WINDULATOR_AUTOSTUB_REPORT=1 WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/stl_fs_probe.exe" 2>&1 | tr -d '\r' || true)"
  echo "$out2"
  echo "$out2" | grep -qx 'exists=1 size=5' || { echo "filesystem exists/file_size failed"; ok=0; }
  echo "$out2" | grep -qx 'dir=1 reg=1' || { echo "filesystem is_directory/is_regular_file failed"; ok=0; }
  echo "$out2" | grep -qx 'parent=a stem=foo.bar' || { echo "filesystem path ops failed"; ok=0; }
  echo "$out2" | grep -qx 'abs=0 rel=1' || { echo "filesystem absolute/relative failed"; ok=0; }
  echo "$out2" | grep -qx 'relative=a/b/y.txt' || { echo "filesystem::relative failed"; ok=0; }
  echo "$out2" | grep -qx 'rec=a,b,x.txt,y.txt,' || { echo "recursive_directory_iterator failed"; ok=0; }
  echo "$out2" | grep -qx 'copy=1' || { echo "filesystem::copy_file failed"; ok=0; }
  echo "$out2" | grep -qx 'rename=1' || { echo "filesystem::rename failed"; ok=0; }
  echo "$out2" | grep -qx 'resize=2' || { echo "filesystem::resize_file failed"; ok=0; }
  echo "$out2" | grep -qx 'temp_nonempty=1 canon=stl_fs2' || { echo "temp/weakly_canonical failed"; ok=0; }
  echo "$out2" | grep -qx 'removed=0' || { echo "filesystem::remove_all failed"; ok=0; }
  echo "$out2" | grep -q 'AUTOSTUB_REPORT total_hits=0' || { echo "auto-stub hits in STL fs probe"; ok=0; }
fi
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P4_MODERN_STL_PASS"; else echo "P4_MODERN_STL_FAIL"; exit 1; fi
