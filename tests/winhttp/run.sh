#!/usr/bin/env bash
# M10: real WinHTTP client against a local loopback HTTP server (GET/POST,
# status code, response headers, body read, WinHttpCrackUrl).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/http.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <winhttp.h>

int main(int argc, char **argv) {
    if (argc < 3) return 2;
    const char *host = argv[1];
    int port = atoi(argv[2]);
    wchar_t whost[128];
    MultiByteToWideChar(CP_UTF8, 0, host, -1, whost, 128);
    HINTERNET ses = WinHttpOpen(L"windulator-test/1.0", WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    printf("open=%d\n", ses != NULL);
    HINTERNET con = WinHttpConnect(ses, whost, (INTERNET_PORT)port, 0);
    printf("connect=%d\n", con != NULL);

    // GET /hello.txt
    HINTERNET req = WinHttpOpenRequest(con, L"GET", L"/hello.txt", NULL, WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, 0);
    printf("req=%d\n", req != NULL);
    BOOL sent = WinHttpSendRequest(req, WINHTTP_NO_ADDITIONAL_HEADERS, 0, WINHTTP_NO_REQUEST_DATA, 0, 0, 0);
    BOOL recv = WinHttpReceiveResponse(req, NULL);
    printf("send=%d recv=%d\n", sent, recv);
    DWORD status = 0, slen = sizeof(status);
    WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_HEADER_NAME_BY_INDEX, &status, &slen, WINHTTP_NO_HEADER_INDEX);
    wchar_t ctype[128] = {0}; DWORD clen = sizeof(ctype);
    WinHttpQueryHeaders(req, WINHTTP_QUERY_CONTENT_TYPE, WINHTTP_HEADER_NAME_BY_INDEX, ctype, &clen, WINHTTP_NO_HEADER_INDEX);
    printf("status=%lu ctype=%ls\n", (unsigned long)status, ctype);
    char body[256] = {0}; DWORD got = 0, total = 0, avail = 0;
    while (WinHttpQueryDataAvailable(req, &avail) && avail > 0) {
        DWORD r = 0;
        if (!WinHttpReadData(req, body + total, avail < sizeof(body) - 1 - total ? avail : (DWORD)(sizeof(body) - 1 - total), &r) || r == 0) break;
        total += r;
        if (total >= sizeof(body) - 1) break;
    }
    printf("body=%s\n", body);
    WinHttpCloseHandle(req);

    // POST /echo with a body.
    HINTERNET req2 = WinHttpOpenRequest(con, L"POST", L"/echo", NULL, WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, 0);
    const char *payload = "name=windulator&v=42";
    WinHttpAddRequestHeaders(req2, L"Content-Type: application/x-www-form-urlencoded", (DWORD)-1L, WINHTTP_ADDREQ_FLAG_ADD);
    BOOL sent2 = WinHttpSendRequest(req2, WINHTTP_NO_ADDITIONAL_HEADERS, 0, (LPVOID)payload, (DWORD)strlen(payload), (DWORD)strlen(payload), 0);
    BOOL recv2 = WinHttpReceiveResponse(req2, NULL);
    DWORD status2 = 0, slen2 = sizeof(status2);
    WinHttpQueryHeaders(req2, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_HEADER_NAME_BY_INDEX, &status2, &slen2, WINHTTP_NO_HEADER_INDEX);
    char body2[256] = {0}; DWORD tot2 = 0;
    while (WinHttpQueryDataAvailable(req2, &avail) && avail > 0) {
        DWORD r = 0;
        if (!WinHttpReadData(req2, body2 + tot2, avail < sizeof(body2) - 1 - tot2 ? avail : (DWORD)(sizeof(body2) - 1 - tot2), &r) || r == 0) break;
        tot2 += r;
        if (tot2 >= sizeof(body2) - 1) break;
    }
    printf("post=%d %d status=%lu body=%s\n", sent2, recv2, (unsigned long)status2, body2);
    WinHttpCloseHandle(req2);

    // 404 path
    HINTERNET req3 = WinHttpOpenRequest(con, L"GET", L"/missing", NULL, WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, 0);
    WinHttpSendRequest(req3, WINHTTP_NO_ADDITIONAL_HEADERS, 0, WINHTTP_NO_REQUEST_DATA, 0, 0, 0);
    WinHttpReceiveResponse(req3, NULL);
    DWORD status3 = 0, slen3 = sizeof(status3);
    WinHttpQueryHeaders(req3, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_HEADER_NAME_BY_INDEX, &status3, &slen3, WINHTTP_NO_HEADER_INDEX);
    printf("missing=%lu\n", (unsigned long)status3);
    WinHttpCloseHandle(req3);

    // CrackUrl
    URL_COMPONENTS uc; memset(&uc, 0, sizeof(uc)); uc.dwStructSize = sizeof(uc);
    wchar_t sbuf[16], hbuf[64], pathbuf[128], xbuf[32];
    uc.lpszScheme = sbuf; uc.dwSchemeLength = 16;
    uc.lpszHostName = hbuf; uc.dwHostNameLength = 64;
    uc.lpszUrlPath = pathbuf; uc.dwUrlPathLength = 128;
    uc.lpszExtraInfo = xbuf; uc.dwExtraInfoLength = 32;
    BOOL cr = WinHttpCrackUrl(L"http://example.org:8080/a/b?x=1", 0, 0, &uc);
    printf("crack=%d scheme=%ls host=%ls port=%u path=%ls extra=%ls\n", cr, sbuf, hbuf, (unsigned)uc.nPort, pathbuf, xbuf);

    WinHttpCloseHandle(con);
    WinHttpCloseHandle(ses);
    return 0;
}
C
"$CC" -O1 "$OUT/http.c" -o "$OUT/http.exe" -lwinhttp

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

PORT=$(( 19000 + ($$ % 2000) ))
WWW="$(mktemp -d $WTMP/windulator_wh.XXXXXX)"
printf 'hello-winhttp' > "$WWW/hello.txt"
cat > "$WWW/server.py" <<'PY'
import http.server, sys, os
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        if self.path == '/hello.txt':
            body = open(os.path.join(os.getcwd(), 'hello.txt'), 'rb').read()
            self.send_response(200)
            self.send_header('Content-Type', 'text/plain')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(404)
            self.end_headers()
    def do_POST(self):
        n = int(self.headers.get('Content-Length', '0'))
        data = self.rfile.read(n).decode('utf-8', 'replace')
        body = ('echo:' + data).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/plain')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
http.server.HTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
PY
( cd "$WWW" && timeout 20 python3 server.py "$PORT" >/dev/null 2>&1 ) &
srv=$!
# Wait for the server to accept connections (avoid a startup race).
python3 - "$PORT" <<'PY' || true
import socket, sys, time
port = int(sys.argv[1])
for _ in range(100):
    try:
        s = socket.create_connection(('127.0.0.1', port), 0.2)
        s.close()
        break
    except OSError:
        time.sleep(0.1)
PY
set +e
out="$("$RT" "$OUT/http.exe" 127.0.0.1 "$PORT" 2>/dev/null)"; rc=$?
if [ "$rc" -ne 0 ] || ! echo "$out" | grep -q '^missing=404$'; then
  # Retry once if the server was still warming up.
  out="$("$RT" "$OUT/http.exe" 127.0.0.1 "$PORT" 2>/dev/null)"; rc=$?
fi
set -e
kill "$srv" 2>/dev/null || true
wait "$srv" 2>/dev/null || true
echo "--- winhttp"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^open=1$' || ok=0
echo "$out" | grep -q '^connect=1$' || ok=0
echo "$out" | grep -q '^req=1$' || ok=0
echo "$out" | grep -q '^send=1 recv=1$' || ok=0
echo "$out" | grep -q '^status=200 ctype=text/plain$' || ok=0
echo "$out" | grep -q '^body=hello-winhttp$' || ok=0
echo "$out" | grep -q '^post=1 1 status=200 body=echo:name=windulator&v=42$' || ok=0
echo "$out" | grep -q '^missing=404$' || ok=0
echo "$out" | grep -q '^crack=1 scheme=http host=example.org port=8080 path=/a/b extra=?x=1$' || ok=0
rm -rf "$WWW"
if [ "$ok" -eq 1 ]; then echo "PHASE_M10_WINHTTP_PASS"; else echo "PHASE_M10_WINHTTP_FAIL"; exit 1; fi
