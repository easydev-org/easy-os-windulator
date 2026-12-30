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
run() { WINDULATOR_AUTOSTUB_REPORT=1 WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$@" 2>&1 | tr -d '\r'; }
# run clean: stdout only (for value assertions)
runc() { run "$@" | grep -v 'AUTOSTUB_REPORT' || true; }
# check_stubs <app> <output-with-report>: fail on unexpected auto-stub hits
check_stubs() { printf '%s\n' "$2" > "$WROOT/stub.out"; allowlist_hits "$1" "$WROOT/stub.out" || { echo "$2" | grep -o "auto-stub[^$]*" >/dev/null 2>&1; ok=0; }; }
# auto-stub whitelist gate: each app must report AUTOSTUB_REPORT total_hits=0
# (or only names listed in tests/modern/apps/stub_allowlist.txt).
allowlist_hits() { python3 "$HERE/stub_check.py" "$HERE/stub_allowlist.txt" "$1" "$2"; }

JQ="$ASSETS/jq.exe"
if [ -f "$JQ" ]; then
  o="$(runc "$JQ" -c '.a[1:], .b.c' "$DATA/t.json")"
  echo "jq: $(echo "$o" | tr '\n' ' ')"
  echo "$o" | grep -qx '\[2,3\]' && echo "$o" | grep -qx '"x"' || { echo "jq failed"; ok=0; }
  check_stubs jq "$(run "$JQ" -c '.a[1:]' "$DATA/t.json")"
else echo "SKIP jq"; fi

SQLITE="$ASSETS/sqlite/sqlite3.exe"
if [ -f "$SQLITE" ]; then
  o="$(runc "$SQLITE" :memory: "create table t(a,b); insert into t values(1,'x'),(2,'y'); select a||':'||b from t order by a desc;")"
  echo "sqlite: $(echo "$o" | tr '\n' ' ')"
  echo "$o" | grep -qx '2:y' && echo "$o" | grep -qx '1:x' || { echo "sqlite3 failed"; ok=0; }
  check_stubs sqlite3 "$(run "$SQLITE" :memory: "select 1;")"
else echo "SKIP sqlite3"; fi

BB="$ASSETS/busybox64.exe"
if [ -f "$BB" ]; then
  want="$(sha256sum "$DATA/t.json" | awk '{print $1}')"
  o="$(runc "$BB" sha256sum "$DATA/t.json")"
  echo "busybox: $o"
  echo "$o" | grep -q "^$want" || { echo "busybox sha256sum failed"; ok=0; }
  check_stubs busybox "$(run "$BB" sha256sum "$DATA/t.json")"
else echo "SKIP busybox"; fi

RG="$ASSETS/wapps/ripgrep-14.1.1-x86_64-pc-windows-msvc/rg.exe"
if [ -f "$RG" ]; then
  o="$(runc "$RG" -N '^alpha' "$DATA/lines.txt")"
  echo "rg: $(echo "$o" | tr '\n' ' ')"
  echo "$o" | grep -qx 'alpha' && echo "$o" | grep -qx 'alphabet' || { echo "ripgrep failed"; ok=0; }
  check_stubs ripgrep "$(run "$RG" -N '^alpha' "$DATA/lines.txt")"
else echo "SKIP ripgrep"; fi

CURL="$ASSETS/curl-8.24.0_5-win64-mingw/bin/curl.exe"
if [ -f "$CURL" ]; then
  v="$(runc "$CURL" --version | head -1)"
  echo "curl: $v"
  echo "$v" | grep -q '^curl 8\.' || { echo "curl --version failed"; ok=0; }
  printf 'hello-modern-curl\n' > "$DATA/c.txt"
  b="$(runc "$CURL" -s "file://$DATA/c.txt")"
  echo "curl body: $b"
  [ "$b" = "hello-modern-curl" ] || { echo "curl file:// failed"; ok=0; }
  check_stubs curl "$(run "$CURL" -s "file://$DATA/c.txt")"
else echo "SKIP curl"; fi

SEVENZ="$ASSETS/x64ex/7z.exe"
if [ -f "$SEVENZ" ]; then
  mkdir -p "$WROOT/7z"; printf 'hello-7z\n' > "$WROOT/7z/a.txt"
  ( cd "$WROOT/7z" && WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$SEVENZ" a out.zip a.txt 2>&1 | tr -d '\r' | tail -2 )
  if [ -s "$WROOT/7z/out.zip" ]; then echo "7z archive=written"; else echo "7z archive creation failed"; ok=0; fi
  check_stubs 7z "$(run "$SEVENZ" a "$WROOT/7z/out2.zip" "$WROOT/7z/a.txt" | tail -3)"
  mkdir -p "$WROOT/7z/x"; ( cd "$WROOT/7z/x" && WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$SEVENZ" x ../out.zip 2>&1 | tr -d '\r' | tail -1 )
  if [ -f "$WROOT/7z/x/a.txt" ] && grep -qx 'hello-7z' "$WROOT/7z/x/a.txt"; then echo "7z extract=ok"; else echo "7z extraction failed"; ok=0; fi
else echo "SKIP 7z"; fi

TRURL="$ASSETS/curl-8.24.0_5-win64-mingw/bin/trurl.exe"
if [ -f "$TRURL" ]; then
  o="$(runc "$TRURL" 'http://Example.COM:8080/path?q=1#frag' --json)"
  echo "trurl: $(echo "$o" | grep -c '"host"') host field(s)"
  echo "$o" | grep -q '"host": "Example.COM"' && echo "$o" | grep -q '"path": "/path"' || { echo "trurl failed"; ok=0; }
  check_stubs trurl "$(run "$TRURL" 'http://Example.COM:8080/path?q=1#frag' --json)"
else echo "SKIP trurl"; fi

PSFTP="$ASSETS/putty/PSFTP.EXE"
if [ -f "$PSFTP" ]; then
  o="$(WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$PSFTP" -V 2>&1 | tr -d '\r' | head -2)"
  echo "psftp: $(echo "$o" | head -1)"
  echo "$o" | grep -qi 'psftp' || { echo "psftp -V failed"; ok=0; }
  check_stubs psftp "$(run "$PSFTP" -V)"
else echo "SKIP psftp"; fi

ANALYZER="$ASSETS/sqlite350/sqlite3_analyzer.exe"
if [ -f "$ANALYZER" ]; then
  o="$(WINDULATOR_ROOT="$WROOT" WINDULATOR_AUTOSTUB_REPORT=1 timeout 20 "$RT" "$ANALYZER" --version 2>&1 | tr -d '\r')"
  echo "sqlite_analyzer: $(echo "$o" | head -1)"
  echo "$o" | grep -q 'AUTOSTUB_REPORT total_hits=0' || { echo "sqlite3_analyzer hit auto-stub"; ok=0; }
else echo "SKIP sqlite3_analyzer"; fi

PLINK="$ASSETS/putty/PLINK.EXE"
if [ -f "$PLINK" ]; then
  o="$(runc "$PLINK" -V | head -2)"
  echo "plink: $(echo "$o" | head -1)"
  echo "$o" | grep -q '^plink: Release 0\.' || { echo "plink -V failed"; ok=0; }
  check_stubs plink "$(run "$PLINK" -V)"
else echo "SKIP plink"; fi

rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P4_MODERN_APPS_PASS"; else echo "P4_MODERN_APPS_FAIL"; exit 1; fi
