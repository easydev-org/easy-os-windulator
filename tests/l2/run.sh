#!/usr/bin/env bash
# L2 tests: real prebuilt modern Win64 applications.
#   * curl 8.24.0 (mingw-w64 build, curl.se/windows): UCRT api-sets, CRT,
#     Winsock over host sockets
#   * jq 1.8.2 (jq-win64.exe, MSVC-built with UCRT api-sets): MSVC CRT,
#     math/wide runtime, console, file input
# Binaries are looked up under /tmp; individual apps are skipped if absent.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

CURL_EXE="${CURL_EXE:-$WTMP/curl/curl-8.24.0_4-win64-mingw/bin/curl.exe}"
JQ_EXE="${JQ_EXE:-$WTMP/jq.exe}"
ok=1

if [ -f "$CURL_EXE" ]; then
  ver="$("$RT" "$CURL_EXE" --version 2>/dev/null | head -1)"
  echo "curl version: $ver"
  printf 'hello-l2-curl\n' > $WTMP/windulator_l2_curl.txt
  body="$("$RT" "$CURL_EXE" -s file://$WTMP/windulator_l2_curl.txt 2>/dev/null)"
  echo "curl body: $body"
  echo "$ver" | grep -q "^curl 8\." || ok=0
  [ "$body" = "hello-l2-curl" ] || ok=0

  # HTTP over Winsock against a local loopback server.
  PORT=$(( 18000 + ($$ % 2000) ))
  mkdir -p $WTMP/windulator_l2_www
  printf 'hello-l2-http\n' > $WTMP/windulator_l2_www/hello.txt
  ( cd $WTMP/windulator_l2_www && timeout 20 python3 -m http.server "$PORT" >/dev/null 2>&1 ) &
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

TRURL_EXE="${TRURL_EXE:-$WTMP/curl/curl-8.24.0_4-win64-mingw/bin/trurl.exe}"
if [ -f "$TRURL_EXE" ]; then
  tv="$("$RT" "$TRURL_EXE" --version 2>/dev/null | head -1)"
  echo "trurl version: $tv"
  echo "$tv" | grep -q "^trurl version 0\." || ok=0
  tj="$("$RT" "$TRURL_EXE" 'http://Example.COM:8080/path?q=1#frag' --json 2>/dev/null)"
  echo "trurl json: $(echo "$tj" | grep -c '"host"') host field(s)"
  echo "$tj" | grep -q '"host": "Example.COM"' || ok=0
  echo "$tj" | grep -q '"path": "/path"' || ok=0
  tr="$("$RT" "$TRURL_EXE" 'https://example.com/a/b' --set host=example.org --set path=/z 2>/dev/null)"
  echo "trurl rewrite: $tr"
  [ "$tr" = "https://example.org/z" ] || ok=0
else
  echo "SKIP trurl (not present)"
fi

if [ -f "$JQ_EXE" ]; then
  echo '{"a":1,"b":[2,3]}' > $WTMP/windulator_l2_in.json
  jqv="$("$RT" "$JQ_EXE" --version 2>/dev/null | head -1)"
  echo "jq version: $jqv"
  echo "$jqv" | grep -q "^jq-1\." || ok=0
  jq1="$("$RT" "$JQ_EXE" -n '[1,2,3] | map(.*2)' 2>/dev/null)"
  echo "jq -n: $(echo "$jq1" | tr -d '\n ')"
  [ "$(echo "$jq1" | tr -d '\n ')" = "[2,4,6]" ] || ok=0
  jq2="$("$RT" "$JQ_EXE" '.b[1]' $WTMP/windulator_l2_in.json 2>/dev/null)"
  echo "jq file: $jq2"
  [ "$jq2" = "3" ] || ok=0
  jq3="$("$RT" "$JQ_EXE" -n --arg x hi '$x' 2>/dev/null)"
  echo "jq arg: $jq3"
  [ "$jq3" = '"hi"' ] || ok=0
else
  echo "SKIP jq (not present)"
fi

BB_EXE="${BB_EXE:-$WTMP/busybox64.exe}"
if [ -f "$BB_EXE" ]; then
  printf 'alpha\nbeta\ngamma\n' > $WTMP/windulator_bb.txt
  bb1="$("$RT" "$BB_EXE" echo hello 2>/dev/null)"
  echo "busybox echo: $bb1"
  [ "$bb1" = "hello" ] || ok=0
  bb2="$("$RT" "$BB_EXE" wc -l < $WTMP/windulator_bb.txt 2>/dev/null)"
  echo "busybox wc: $bb2"
  [ "$bb2" = "3" ] || ok=0
  bb3="$("$RT" "$BB_EXE" grep beta $WTMP/windulator_bb.txt 2>/dev/null)"
  echo "busybox grep: $bb3"
  [ "$bb3" = "beta" ] || ok=0
  bb4="$("$RT" "$BB_EXE" cat $WTMP/windulator_bb.txt 2>/dev/null | tr '\n' ',')"
  echo "busybox cat: $bb4"
  [ "$bb4" = "alpha,beta,gamma," ] || ok=0
else
  echo "SKIP busybox (not present)"
fi

# ripgrep 14.1.1 (Rust MSVC binary): Rust std runtime, real heap, NtReadFile/
# NtWriteFile, file mappings, ProcessPrng, environment/string APIs.
RG_EXE="${RG_EXE:-$WTMP/wapps/ripgrep-14.1.1-x86_64-pc-windows-msvc/rg.exe}"
if [ -f "$RG_EXE" ]; then
  rgv="$("$RT" "$RG_EXE" --version 2>/dev/null | head -1)"
  echo "ripgrep version: $rgv"
  echo "$rgv" | grep -q '^ripgrep 14\.' || ok=0
  rgdir="$(mktemp -d $WTMP/windulator_rg.XXXXXX)"
  printf 'hello world\nfoo bar\nhello again\n' > "$rgdir/a.txt"
  rg1="$("$RT" "$RG_EXE" -n hello "$rgdir/a.txt" 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g')"
  echo "ripgrep mmap: $(echo "$rg1" | tr '\n' ' ')"
  echo "$rg1" | grep -q '1:hello world' || ok=0
  echo "$rg1" | grep -q '3:hello again' || ok=0
  rg2="$("$RT" "$RG_EXE" --no-mmap -c 'h\w+o' "$rgdir/a.txt" 2>/dev/null)"
  echo "ripgrep no-mmap count: $rg2"
  [ "$rg2" = "2" ] || ok=0
  rg3="$(printf 'alpha\nbeta\ngamma\n' | "$RT" "$RG_EXE" beta 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g')"
  echo "ripgrep stdin: $rg3"
  [ "$rg3" = "beta" ] || ok=0
  rm -rf "$rgdir"
else
  echo "SKIP ripgrep (not present)"
fi

# 7-Zip 24.09 (MSVC build, loads 7z.dll): MSVC C++ exception personality
# (__CxxFrameHandler FuncInfo/try-map/RTTI + RtlUnwindEx consolidate),
# oleaut32 BSTR/VARIANT, real file APIs.
SZ7_EXE="${SZ7_EXE:-$WTMP/x64ex/7z.exe}"
SZ7_LIB="${SZ7_LIB:-$WTMP/x64ex}"
if [ -f "$SZ7_EXE" ] && [ -f "$SZ7_LIB/7z.dll" ]; then
  work="$(mktemp -d $WTMP/windulator_7z.XXXXXX)"
  printf 'hello 7zip\n' > "$work/a.txt"
  printf 'second line\n' > "$work/b.txt"
  ( cd "$work" && 7z a test.7z a.txt b.txt >/dev/null 2>&1 )
  zinfo="$(WINDULATOR_LIBPATH="$SZ7_LIB" "$RT" "$SZ7_EXE" i 2>/dev/null | grep -m1 '^7-Zip ')"
  echo "7z version: $zinfo"
  echo "$zinfo" | grep -q '^7-Zip 24\.' || ok=0
  zt="$(cd "$work" && WINDULATOR_LIBPATH="$SZ7_LIB" "$RT" "$SZ7_EXE" t test.7z 2>/dev/null || true)"
  echo "$zt" | grep -q 'Everything is Ok' || ok=0
  zl="$(cd "$work" && WINDULATOR_LIBPATH="$SZ7_LIB" "$RT" "$SZ7_EXE" l test.7z 2>/dev/null || true)"
  echo "$zl" | grep -q 'a.txt' || ok=0
  echo "$zl" | grep -q 'b.txt' || ok=0
  mkdir -p "$work/out"
  ( cd "$work" && WINDULATOR_LIBPATH="$SZ7_LIB" "$RT" "$SZ7_EXE" x test.7z -oout -y >/dev/null 2>&1 || true )
  if [ -f "$work/out/a.txt" ] && [ -f "$work/out/b.txt" ] \
     && [ "$(cat "$work/out/a.txt")" = "hello 7zip" ] && [ "$(cat "$work/out/b.txt")" = "second line" ]; then
    echo "7z extract: a.txt/b.txt contents match"
  else
    echo "7z extract FAILED"; ok=0
  fi
  rm -rf "$work"
else
  echo "SKIP 7z (not present)"
fi


# SQLite 3.50 (MSVC /MD build from the official amalgamation + official
# sqlite-tools win-x64 build): modern C/C++ database engine exercises UCRT
# heap/_msize, file I/O, SQL execution and persistence.
SQLITE_MSVC="${SQLITE_MSVC_EXE:-$WTMP/sqlite3_msvc.exe}"
if [ -f "$SQLITE_MSVC" ]; then
  sver="$("$RT" "$SQLITE_MSVC" -version 2>/dev/null | head -1)"
  echo "sqlite(msvc) version: $sver"
  echo "$sver" | grep -q '^3\.50\.' || ok=0
  sdb="$(mktemp -u $WTMP/windulator_sqlite_msvc.XXXXXX.db)"
  printf 'CREATE TABLE t(a INTEGER, b TEXT); INSERT INTO t VALUES(1,'"'"'x'"'"'),(2,'"'"'y'"'"'),(3,'"'"'z'"'"'); SELECT count(*), sum(a), group_concat(b) FROM t;\n' \
    | "$RT" "$SQLITE_MSVC" "$sdb" 2>/dev/null | tr -d '\r' > "$sdb.out" || ok=0
  echo "sqlite(msvc) query: $(cat "$sdb.out")"
  grep -q '^3|6|x,y,z$' "$sdb.out" || ok=0
  tbl="$("$RT" "$SQLITE_MSVC" "$sdb" ".tables" 2>/dev/null | tr -d '\r')"
  echo "sqlite(msvc) tables: $tbl"
  [ "$tbl" = "t" ] || ok=0
  rm -f "$sdb" "$sdb.out"
else
  echo "SKIP sqlite3 (msvc) (not present)"
fi

SQLITE_MINGW="${SQLITE_EXE:-$WTMP/sqlite3.exe}"
if [ -f "$SQLITE_MINGW" ]; then
  mver="$("$RT" "$SQLITE_MINGW" -version 2>/dev/null | head -1)"
  echo "sqlite(mingw) version: $mver"
  echo "$mver" | grep -q '^3\.50\.' || ok=0
  mres="$("$RT" "$SQLITE_MINGW" :memory: "SELECT 40+2;" 2>/dev/null | tr -d '\r')"
  echo "sqlite(mingw) arg query: $mres"
  [ "$mres" = "42" ] || ok=0
else
  echo "SKIP sqlite3 (mingw) (not present)"
fi

if [ "$ok" -eq 1 ]; then
  echo "L2_APPS_PASS"
else
  echo "L2_APPS_FAIL"
  exit 1
fi
