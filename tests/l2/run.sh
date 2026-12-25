#!/usr/bin/env bash
# L2 test: real prebuilt modern Win64 application (curl 8.24.0, mingw-w64 build
# from curl.se/windows, unmodified).  Verifies UCRT api-set resolution, CRT
# stdio, heap, time, filesystem enumeration, Winsock over host sockets and
# Win32 breadth against the real binary.  Set CURL_EXE or place the extracted
# zip under /tmp/curl; skipped if the binary is not available.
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
ok=1
echo "$ver" | grep -q "^curl 8\." || ok=0
[ "$body" = "hello-l2-curl" ] || ok=0

# HTTP over Winsock against a local loopback server on a random-ish port.
PORT=$(( 18000 + ($$ % 2000) ))
mkdir -p /tmp/windulator_l2_www
printf 'hello-l2-http\n' > /tmp/windulator_l2_www/hello.txt
( cd /tmp/windulator_l2_www && timeout 20 python3 -m http.server "$PORT" >/dev/null 2>&1 ) &
srv=$!
sleep 0.7
http_body="$("$RT" "$CURL_EXE" -s "http://127.0.0.1:$PORT/hello.txt" 2>/dev/null || true)"
kill "$srv" 2>/dev/null || true
wait "$srv" 2>/dev/null || true
echo "http: $http_body"
[ "$http_body" = "hello-l2-http" ] || ok=0

if [ "$ok" -eq 1 ]; then
  echo "L2_CURL_PASS"
else
  echo "L2_CURL_FAIL"
  exit 1
fi
