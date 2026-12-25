#!/usr/bin/env bash
# L2 test: real prebuilt modern Win64 application (curl 8.24.0, mingw-w64 build
# from curl.se/windows, unmodified).  Verifies UCRT api-set resolution, CRT
# stdio, heap, time, filesystem enumeration and Win32 breadth against the real
# binary.  Set CURL_EXE or place the extracted zip under /tmp/curl; skipped if
# the binary is not available.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CURL_EXE="${CURL_EXE:-/tmp/curl/curl-8.24.0_4-win64-mingw/bin/curl.exe}"
if [ ! -f "$CURL_EXE" ]; then echo "SKIP (curl.exe not present)"; exit 0; fi
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

ver="$("$RT" "$CURL_EXE" --version 2>/dev/null | head -1)"
echo "version: $ver"
printf 'hello-l2-curl\n' > /tmp/windulator_l2_curl.txt
body="$("$RT" "$CURL_EXE" -s file:///tmp/windulator_l2_curl.txt 2>/dev/null)"
echo "body: $body"
if echo "$ver" | grep -q "^curl 8\." && [ "$body" = "hello-l2-curl" ]; then
  echo "L2_CURL_PASS"
else
  echo "L2_CURL_FAIL"
  exit 1
fi
