#!/usr/bin/env bash
# P3.8 networking/TLS gate: local HTTP server (GET/POST echo/chunked/redirect/
# 404), WinHttpCrackUrl, Winsock WSASocketW/WSAConnect/WSASend/WSARecv/WSAPoll
# over a local TCP echo, WinINet InternetOpenUrl/InternetReadFile; HTTPS via
# self-signed openssl server with WINDULATOR_INSECURE_TLS=1 (OpenSSL dlopen).
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_net (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/net_probe.c" -o "$OUT/net_probe.exe" -lwinhttp -lwininet -lws2_32 -luser32 2>/dev/null
"$CC" -O1 "$HERE/net_probe.c" -o "$OUT/net_probe.exe" -lwinhttp -lwininet -lws2_32 -luser32 2>/dev/null
python3 "$HERE/server.py" & SRV=$!
sleep 1
WROOT="$(mktemp -d "$WTMP/windulator_modern_net.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/net_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'http get ok=1 status=200 body=hello' || { echo "GET failed"; ok=0; }
echo "$out" | grep -qx 'http post ok=1 status=200 body=echo:ping-body' || { echo "POST failed"; ok=0; }
echo "$out" | grep -qx 'http chunked ok=1 status=200 body=chunk-ok' || { echo "chunked failed"; ok=0; }
echo "$out" | grep -qx 'http redirect ok=1 status=200 body=landed!' || { echo "redirect failed"; ok=0; }
echo "$out" | grep -qx 'http 404 ok=1 status=404' || { echo "404 failed"; ok=0; }
echo "$out" | grep -qx 'crack=1 scheme=http host=example.com port=8080 path=/a/b' || { echo "CrackUrl failed"; ok=0; }
echo "$out" | grep -qx 'winsock connect=0 poll=1/0 send=0/13 recv=0/13 data=winsock-hello' || { echo "Winsock failed"; ok=0; }
echo "$out" | grep -qx 'wininet opened=1 read=1 data=hello' || { echo "WinInet failed"; ok=0; }
# HTTPS: self-signed openssl s_server on 18443
CERT="$WROOT/cert.pem"; KEY="$WROOT/key.pem"
if command -v openssl >/dev/null 2>&1; then
  openssl req -x509 -newkey rsa:2048 -nodes -keyout "$KEY" -out "$CERT" -days 2 -subj "/CN=127.0.0.1" >/dev/null 2>&1
  python3 - "$CERT" "$KEY" <<'PYE' &
import ssl, socket, sys, threading
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); ctx.load_cert_chain(sys.argv[1], sys.argv[2])
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(('127.0.0.1', 18443)); s.listen(4)
def serve():
    try:
        c, _ = s.accept()
        with ctx.wrap_socket(c, server_side=True) as t:
            t.recv(4096); t.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecure')
    except Exception:
        pass
for _ in range(3): threading.Thread(target=serve, daemon=True).start()
import time; time.sleep(30)
PYE
  SS=$!
  sleep 1
  cat > "$OUT/https_probe.c" <<'CEOF'
#include <windows.h>
#include <winhttp.h>
#include <stdio.h>
#include <string.h>
int main(void) {
    HINTERNET ses = WinHttpOpen(L"tls", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    HINTERNET con = WinHttpConnect(ses, L"127.0.0.1", 18443, 0);
    HINTERNET req = WinHttpOpenRequest(con, L"GET", L"/secure", NULL, NULL, NULL, WINHTTP_FLAG_SECURE);
    BOOL a = WinHttpSendRequest(req, NULL, (DWORD)-1L, NULL, 0, 0, 0);
    BOOL b = WinHttpReceiveResponse(req, NULL);
    DWORD st = 0, sl = sizeof st; WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &st, &sl, NULL);
    char body[64]; memset(body, 0, sizeof body); DWORD rd = 0;
    BOOL r = WinHttpReadData(req, body, 63, &rd);
    printf("https send=%d recv=%d status=%lu body=%s\n", a, b, (unsigned long)st, body);
    return (a && b && st == 200 && strcmp(body, "secure") == 0) ? 0 : 1;
}
CEOF
  "$CC" -O1 "$OUT/https_probe.c" -o "$OUT/https_probe.exe" -lwinhttp 2>/dev/null
  hs="$(WINDULATOR_INSECURE_TLS=1 WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/https_probe.exe" 2>/dev/null | tr -d '\r')"
  echo "$hs"
  echo "$hs" | grep -qx 'https send=1 recv=1 status=200 body=secure' || { echo "HTTPS failed"; ok=0; }
  # P4.4b: HTTPS through the named proxy (CONNECT tunnel + TLS over it).
  cat > "$OUT/https_proxy_probe.c" <<'CEOF'
#include <windows.h>
#include <winhttp.h>
#include <stdio.h>
#include <string.h>
int main(void) {
    HINTERNET ses = WinHttpOpen(L"tls-proxy", WINHTTP_ACCESS_TYPE_NAMED_PROXY, L"http://127.0.0.1:18083", NULL, 0);
    HINTERNET con = WinHttpConnect(ses, L"127.0.0.1", 18443, 0);
    HINTERNET req = WinHttpOpenRequest(con, L"GET", L"/secure", NULL, NULL, NULL, WINHTTP_FLAG_SECURE);
    BOOL a = WinHttpSendRequest(req, NULL, (DWORD)-1L, NULL, 0, 0, 0);
    BOOL b = WinHttpReceiveResponse(req, NULL);
    DWORD st = 0, sl = sizeof st; WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &st, &sl, NULL);
    char body[64]; memset(body, 0, sizeof body); DWORD rd = 0;
    WinHttpReadData(req, body, 63, &rd);
    printf("https-proxy send=%d recv=%d status=%lu body=%s\n", a, b, (unsigned long)st, body);
    return 0;
}
CEOF
  "$CC" -O1 "$OUT/https_proxy_probe.c" -o "$OUT/https_proxy_probe.exe" -lwinhttp 2>/dev/null
  hp="$(WINDULATOR_INSECURE_TLS=1 WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/https_proxy_probe.exe" 2>/dev/null | tr -d '\r')"
  kill $SS 2>/dev/null || true
  echo "$hp"
  echo "$hp" | grep -qx 'https-proxy send=1 recv=1 status=200 body=secure' || { echo "HTTPS via proxy CONNECT failed"; ok=0; }
else
  echo "SKIP https (openssl not present)"
fi
# P3.8 depth: Winsock server/client, UDP, WSAIoctl (FIONBIO/keepalive/WSAPoll
# extension pointer), WinHTTP timeouts/options/callback.
"$CC" -O1 "$HERE/net2_probe.c" -o "$OUT/net2_probe.exe" -lwinhttp -lws2_32 -luser32 2>/dev/null
n2="$(WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/net2_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$n2"
echo "$n2" | grep -qE '^tcp bind=0 listen=0 port=1 connect=0 accept=1 send=8 recv=8/ping-tcp reply=8/pong-tcp$' || { echo "Winsock TCP server failed"; ok=0; }
echo "$n2" | grep -qE '^ioctl fionbio=0/0 keepalive=0 poll_fn=1 bytes=8 poll=0$' || { echo "WSAIoctl failed"; ok=0; }
echo "$n2" | grep -qx 'udp sendto=8 recvfrom=8 data=udp-ping fromport_ok=1' || { echo "UDP failed"; ok=0; }
echo "$n2" | grep -qx 'winhttp timeouts=1 connect=6000(1) send=7000(1) cb_prev=1/1' || { echo "WinHTTP options failed"; ok=0; }
# P4.4 depth: WinHTTP status callbacks, named proxy (absolute URI), WebSocket
# RFC 6455 handshake/send/receive/close, WinINet session API.
"$CC" -O1 "$HERE/net3_probe.c" -o "$OUT/net3_probe.exe" -lwinhttp -lwininet -lws2_32 -luser32 2>/dev/null
n3="$(WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/net3_probe.exe" 2>/dev/null | tr -d '\r')"
# P5.5 proxy auth with credentials: WINDULATOR_PROXY_USERPASS is read when set
"$CC" -O1 "$HERE/net3_probe.c" -o "$OUT/net3_probe.exe" -lwinhttp -lwininet -lws2_32 -luser32 2>/dev/null
n3auth="$(WINDULATOR_PROXY_USERPASS='user:pass' WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/net3_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$n3auth" | grep -qx 'proxy-auth status=200' || { echo "proxy Basic auth with creds failed"; ok=0; }
echo "$n3"
echo "$n3" | grep -qE '^cb calls=[0-9]+ resolving=1 connected=1 sent=1 recv=1 read=1 closed=1 body=hello$' || { echo "WinHTTP status callbacks failed"; ok=0; }
echo "$n3" | grep -qx 'proxy ok=1 status=200 body=proxied:GET http://127.0.0.1:18081/hello HTTP/1.1' || { echo "WinHTTP proxy failed"; ok=0; }
echo "$n3" | grep -qx 'ws upgrade=1 send=0 recv=0/12 data=echo:ping-ws close=0 status=1000' || { echo "WinHTTP WebSocket failed"; ok=0; }
echo "$n3" | grep -qx 'wininet open=1/1 send=1 status=200 read=1 data=hello' || { echo "WinINet session API failed"; ok=0; }
echo "$n3" | grep -qx 'proxy-auth status=407' || { echo "proxy 407 failed"; ok=0; }
echo "$n3" | grep -qx 'chunked-upload status=200 body=chunked-echo:chunk-body' || { echo "chunked upload failed"; ok=0; }
kill $SRV 2>/dev/null || true
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_NET_PASS"; else echo "P3_MODERN_NET_FAIL"; exit 1; fi
