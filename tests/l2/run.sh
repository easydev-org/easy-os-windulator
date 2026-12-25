#!/usr/bin/env bash
# L2 tests: real prebuilt modern Win64 applications.
#   * curl 8.24.0 (mingw-w64 build, curl.se/windows): UCRT api-sets, CRT,
#     Winsock over host sockets
#   * jq 1.8.2 (jq-win64.exe, MSVC-built with UCRT api-sets): MSVC CRT,
#     math/wide runtime, console, file input
# Binaries are looked up under /tmp; individual apps are skipped if absent.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

CURL_EXE="${CURL_EXE:-/tmp/curl/curl-8.24.0_4-win64-mingw/bin/curl.exe}"
JQ_EXE="${JQ_EXE:-/tmp/jq.exe}"
ok=1

if [ -f "$CURL_EXE" ]; then
  ver="$("$RT" "$CURL_EXE" --version 2>/dev/null | head -1)"
  echo "curl version: $ver"
  printf 'hello-l2-curl\n' > /tmp/windulator_l2_curl.txt
  body="$("$RT" "$CURL_EXE" -s file:///tmp/windulator_l2_curl.txt 2>/dev/null)"
  echo "curl body: $body"
  echo "$ver" | grep -q "^curl 8\." || ok=0
  [ "$body" = "hello-l2-curl" ] || ok=0

  # HTTP over Winsock against a local loopback server.
  PORT=$(( 18000 + ($$ % 2000) ))
  mkdir -p /tmp/windulator_l2_www
  printf 'hello-l2-http\n' > /tmp/windulator_l2_www/hello.txt
  ( cd /tmp/windulator_l2_www && timeout 20 python3 -m http.server "$PORT" >/dev/null 2>&1 ) &
  srv=$!
  sleep 0.7
  http_body="$("$RT" "$CURL_EXE" -s "http://127.0.0.1:$PORT/hello.txt" 2>/dev/null || true)"
  kill "$srv" 2>/dev/null || true
  wait "$srv" 2>/dev/null || true
  echo "curl http: $http_body"
  [ "$http_body" = "hello-l2-http" ] || ok=0
else
  echo "SKIP curl (not present)"
fi

if [ -f "$JQ_EXE" ]; then
  echo '{"a":1,"b":[2,3]}' > /tmp/windulator_l2_in.json
  jqv="$("$RT" "$JQ_EXE" --version 2>/dev/null | head -1)"
  echo "jq version: $jqv"
  echo "$jqv" | grep -q "^jq-1\." || ok=0
  jq1="$("$RT" "$JQ_EXE" -n '[1,2,3] | map(.*2)' 2>/dev/null)"
  echo "jq -n: $(echo "$jq1" | tr -d '\n ')"
  [ "$(echo "$jq1" | tr -d '\n ')" = "[2,4,6]" ] || ok=0
  jq2="$("$RT" "$JQ_EXE" '.b[1]' /tmp/windulator_l2_in.json 2>/dev/null)"
  echo "jq file: $jq2"
  [ "$jq2" = "3" ] || ok=0
  jq3="$("$RT" "$JQ_EXE" -n --arg x hi '$x' 2>/dev/null)"
  echo "jq arg: $jq3"
  [ "$jq3" = '"hi"' ] || ok=0
else
  echo "SKIP jq (not present)"
fi

if [ "$ok" -eq 1 ]; then
  echo "L2_APPS_PASS"
else
  echo "L2_APPS_FAIL"
  exit 1
fi
