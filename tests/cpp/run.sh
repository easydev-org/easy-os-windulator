#!/usr/bin/env bash
# Phase 2 test: mingw-w64 C++ program using std::string/std::vector/std::to_string,
# throw/catch by base class (RTTI), destructors during unwinding, across frames,
# and returns a non-zero exit code.  Exercises Win64 SEH table unwinding:
# RtlLookupFunctionEntry/RtlVirtualUnwind/RtlUnwindEx/RtlCaptureContext/
# RaiseException + GCC's _GCC_specific_handler/__gxx_personality_seh0.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CXX="${CXX:-x86_64-w64-mingw32-g++}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/cpp.cpp" <<'CPP'
#include <cstdio>
#include <string>
#include <vector>
#include <algorithm>
#include <stdexcept>

struct Guard {
    const char *n;
    Guard(const char *n) : n(n) { printf("enter %s\n", n); }
    ~Guard() { printf("leave %s\n", n); }
};
static void inner() { Guard g("inner"); throw std::runtime_error("deep"); }

int main() {
    std::vector<int> v = {3, 1, 2};
    std::sort(v.begin(), v.end());
    std::string s = "sum=" + std::to_string(v[0] + v[1] + v[2]);
    printf("%s\n", s.c_str());
    try { Guard g("outer"); inner(); }
    catch (const std::exception& e) { printf("caught: %s\n", e.what()); }
    printf("after\n");
    return 5;
}
CPP
"$CXX" -O1 -static-libgcc -static-libstdc++ "$OUT/cpp.cpp" -o "$OUT/cpp.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$("$RT" "$OUT/cpp.exe" 2>/dev/null)"
rc=$?
set -e
echo "$out"
echo "exit=$rc"
want='sum=6
enter outer
enter inner
leave inner
leave outer
caught: deep
after'
if [ "$out" = "$want" ] && [ "$rc" -eq 5 ]; then
  echo "PHASE2_CPP_PASS"
else
  echo "PHASE2_CPP_FAIL"
  exit 1
fi
