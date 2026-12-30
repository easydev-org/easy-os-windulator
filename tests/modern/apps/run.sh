#!/usr/bin/env bash
# P4.6 real-app gate: run prebuilt real Windows applications under the modern
# stack and verify their actual output:
#   * jq 1.8.2 (MSVC/UCRT)        — JSON filter output
#   * sqlite3 3.50 (MSVC/UCRT)    — in-memory SQL create/insert/select
#   * busybox 1.39 (mingw64)      — sha256sum over a file (GetFinalPathNameByHandleA)
#   * ripgrep 14.1 (MSVC/UCRT)    — regex search
#   * curl 8.24 (mingw64)         — --version + file:// transfer
#   * PuTTYgen (MSVC, GUI-linked) — startup banner
# Apps are looked up under $HOME/assets; missing ones are skipped.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
ASSETS="${WINDULATOR_ASSETS:-$ROOT/../assets}"
WROOT="$(mktemp -d "$WTMP/windulator_modern_apps.XXXXXX")"
DATA="$WROOT/data"; mkdir -p "$DATA"
printf '{"a":[1,2,3],"b":{"c":"x"}}\n' > "$DATA/t.json"
printf 'alpha\nbeta\ngamma\nalphabet\n' > "$DATA/lines.txt"
ok=1
run() { WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$@" 2>/dev/null | tr -d '\r'; }

JQ="$ASSETS/jq.exe"
if [ -f "$JQ" ]; then
  o="$(run "$JQ" -c '.a[1:], .b.c' "$DATA/t.json")"
  echo "jq: $(echo "$o" | tr '\n' ' ')"
  echo "$o" | grep -qx '\[2,3\]' && echo "$o" | grep -qx '"x"' || { echo "jq failed"; ok=0; }
else echo "SKIP jq"; fi

SQLITE="$ASSETS/sqlite/sqlite3.exe"
if [ -f "$SQLITE" ]; then
  o="$(run "$SQLITE" :memory: "create table t(a,b); insert into t values(1,'x'),(2,'y'); select a||':'||b from t order by a desc;")"
  echo "sqlite: $(echo "$o" | tr '\n' ' ')"
  echo "$o" | grep -qx '2:y' && echo "$o" | grep -qx '1:x' || { echo "sqlite3 failed"; ok=0; }
else echo "SKIP sqlite3"; fi

BB="$ASSETS/busybox64.exe"
if [ -f "$BB" ]; then
  want="$(sha256sum "$DATA/t.json" | awk '{print $1}')"
  o="$(run "$BB" sha256sum "$DATA/t.json")"
  echo "busybox: $o"
  echo "$o" | grep -q "^$want" || { echo "busybox sha256sum failed"; ok=0; }
else echo "SKIP busybox"; fi

RG="$ASSETS/wapps/ripgrep-14.1.1-x86_64-pc-windows-msvc/rg.exe"
if [ -f "$RG" ]; then
  o="$(run "$RG" -N '^alpha' "$DATA/lines.txt")"
  echo "rg: $(echo "$o" | tr '\n' ' ')"
  echo "$o" | grep -qx 'alpha' && echo "$o" | grep -qx 'alphabet' || { echo "ripgrep failed"; ok=0; }
else echo "SKIP ripgrep"; fi

CURL="$ASSETS/curl-8.24.0_5-win64-mingw/bin/curl.exe"
if [ -f "$CURL" ]; then
  v="$(run "$CURL" --version | head -1)"
  echo "curl: $v"
  echo "$v" | grep -q '^curl 8\.' || { echo "curl --version failed"; ok=0; }
  printf 'hello-modern-curl\n' > "$DATA/c.txt"
  b="$(run "$CURL" -s "file://$DATA/c.txt")"
  echo "curl body: $b"
  [ "$b" = "hello-modern-curl" ] || { echo "curl file:// failed"; ok=0; }
else echo "SKIP curl"; fi

PLINK="$ASSETS/putty/PLINK.EXE"
if [ -f "$PLINK" ]; then
  o="$(run "$PLINK" -V | head -2)"
  echo "plink: $(echo "$o" | head -1)"
  echo "$o" | grep -q '^plink: Release 0\.' || { echo "plink -V failed"; ok=0; }
else echo "SKIP plink"; fi

rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P4_MODERN_APPS_PASS"; else echo "P4_MODERN_APPS_FAIL"; exit 1; fi
