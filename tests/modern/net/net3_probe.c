/* P4.4 WinHTTP depth probe: status callback sequence on a GET; named proxy
 * (absolute-URI request through a local proxy); WebSocket RFC 6455 handshake +
 * text echo + close/query status; WinINet session API (InternetOpenW/
 * InternetConnectW/HttpOpenRequestW/HttpSendRequestW/HttpQueryInfoW/
 * InternetReadFile). */
#include <winsock2.h>
#include <windows.h>
#include <winhttp.h>
/* wininet.h conflicts with winhttp.h in mingw; declare what we use. */
typedef void *HINTERNET_WI;
#define INTERNET_OPEN_TYPE_DIRECT 1
#define INTERNET_SERVICE_HTTP 3
#define HTTP_QUERY_STATUS_CODE 19
#define HTTP_QUERY_FLAG_NUMBER 0x20000000
HINTERNET_WI WINAPI InternetOpenW(const wchar_t*, DWORD, const wchar_t*, const wchar_t*, DWORD);
HINTERNET_WI WINAPI InternetConnectW(HINTERNET_WI, const wchar_t*, WORD, const wchar_t*, const wchar_t*, DWORD, DWORD, DWORD_PTR);
HINTERNET_WI WINAPI HttpOpenRequestW(HINTERNET_WI, const wchar_t*, const wchar_t*, const wchar_t*, const wchar_t*, const wchar_t**, DWORD, DWORD_PTR);
BOOL WINAPI HttpSendRequestW(HINTERNET_WI, const wchar_t*, DWORD, LPVOID, DWORD);
BOOL WINAPI HttpQueryInfoW(HINTERNET_WI, DWORD, LPVOID, LPDWORD, LPDWORD);
BOOL WINAPI InternetReadFile(HINTERNET_WI, LPVOID, DWORD, LPDWORD);
BOOL WINAPI InternetCloseHandle(HINTERNET_WI);
#include <stdio.h>
#include <string.h>
static DWORD cb_mask = 0; static int cb_calls = 0;
static void CALLBACK status_cb(HINTERNET h, DWORD_PTR ctx, DWORD status, LPVOID info, DWORD len) {
    (void)h; (void)ctx; (void)info; (void)len; cb_calls++; cb_mask |= status;
}
static const wchar_t *PORT = L"18081";
static int do_req(const wchar_t *verb, const wchar_t *path, const wchar_t *hdr, char *out, int cap, DWORD *st, int use_proxy) {
    HINTERNET ses = use_proxy ? WinHttpOpen(L"probe", WINHTTP_ACCESS_TYPE_NAMED_PROXY, L"http://127.0.0.1:18083", NULL, 0)
                              : WinHttpOpen(L"probe", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    HINTERNET con = WinHttpConnect(ses, L"127.0.0.1", (INTERNET_PORT)_wtoi(PORT), 0);
    HINTERNET req = WinHttpOpenRequest(con, verb, path, NULL, NULL, NULL, 0);
    BOOL ok = WinHttpSendRequest(req, hdr, (DWORD)-1L, NULL, 0, 0, 0);
    BOOL rv = WinHttpReceiveResponse(req, NULL);
    DWORD s = 0, sl = sizeof s; WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &s, &sl, NULL);
    DWORD total = 0;
    for (;;) { DWORD av = 0; if (!WinHttpQueryDataAvailable(req, &av) || av == 0) break; DWORD got = 0; if (!WinHttpReadData(req, out + total, av, &got) || got == 0) break; total += got; }
    out[total] = 0; if (st) *st = s;
    WinHttpCloseHandle(req); WinHttpCloseHandle(con); WinHttpCloseHandle(ses);
    return ok && rv;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* --- callbacks --- */
    HINTERNET ses = WinHttpOpen(L"probe", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    WinHttpSetStatusCallback(ses, status_cb, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
    HINTERNET con = WinHttpConnect(ses, L"127.0.0.1", (INTERNET_PORT)_wtoi(PORT), 0);
    HINTERNET req = WinHttpOpenRequest(con, L"GET", L"/hello", NULL, NULL, NULL, 0);
    WinHttpSendRequest(req, NULL, (DWORD)-1L, NULL, 0, 0, 0);
    WinHttpReceiveResponse(req, NULL);
    char body[128]; memset(body, 0, sizeof body); DWORD rd = 0;
    WinHttpQueryDataAvailable(req, &rd); WinHttpReadData(req, body, 127, &rd);
    WinHttpCloseHandle(req); WinHttpCloseHandle(con); WinHttpCloseHandle(ses);
    printf("cb calls=%d resolving=%d connected=%d sent=%d recv=%d read=%d closed=%d body=%s\n", cb_calls,
           (cb_mask & WINHTTP_CALLBACK_STATUS_RESOLVING_NAME) != 0, (cb_mask & WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER) != 0,
           (cb_mask & WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE) != 0, (cb_mask & WINHTTP_CALLBACK_STATUS_RESPONSE_RECEIVED) != 0,
           (cb_mask & WINHTTP_CALLBACK_STATUS_READ_COMPLETE) != 0, (cb_mask & WINHTTP_CALLBACK_STATUS_CLOSE_COMPLETE) != 0, body);
    /* --- proxy --- */
    char pbuf[256]; memset(pbuf, 0, sizeof pbuf); DWORD pst = 0;
    int pok = do_req(L"GET", L"/hello", NULL, pbuf, 255, &pst, 1);
    char *cr = strstr(pbuf, "\r\n"); if (cr) *cr = 0;
    printf("proxy ok=%d status=%lu body=%s\n", pok, (unsigned long)pst, pbuf);
    /* --- WebSocket --- */
    HINTERNET wses = WinHttpOpen(L"ws", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    HINTERNET wcon = WinHttpConnect(wses, L"127.0.0.1", (INTERNET_PORT)_wtoi(PORT), 0);
    HINTERNET wreq = WinHttpOpenRequest(wcon, L"GET", L"/ws", NULL, NULL, NULL, 0);
    BOOL ws1 = WinHttpSendRequest(wreq, L"Connection: Upgrade\r\nUpgrade: websocket\r\n", (DWORD)-1L, NULL, 0, 0, 0);
    HINTERNET wsock = ws1 ? WinHttpWebSocketCompleteUpgrade(wreq, 0) : NULL;
    DWORD sw = wsock ? WinHttpWebSocketSend(wsock, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, (PVOID)"ping-ws", 7) : 99;
    char wbuf[128]; memset(wbuf, 0, sizeof wbuf); DWORD wgot = 0;
    WINHTTP_WEB_SOCKET_BUFFER_TYPE btype = WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE;
    DWORD srecv = wsock ? WinHttpWebSocketReceive(wsock, wbuf, 127, &wgot, &btype) : 99;
    DWORD sclose = wsock ? WinHttpWebSocketClose(wsock, 1000, NULL, 0) : 99;
    USHORT cstatus = 0; DWORD crlen = 0;
    if (wsock) WinHttpWebSocketQueryCloseStatus(wsock, &cstatus, NULL, 0, &crlen);
    printf("ws upgrade=%d send=%lu recv=%lu/%lu data=%s close=%lu status=%u\n", wsock != NULL, (unsigned long)sw, (unsigned long)srecv, (unsigned long)wgot, wbuf, (unsigned long)sclose, (unsigned)cstatus);
    /* --- P5.5: proxy auth 407 without creds (env unset) --- */
    {
        HINTERNET ases = WinHttpOpen(L"auth", WINHTTP_ACCESS_TYPE_NAMED_PROXY, L"http://127.0.0.1:18084", NULL, 0);
        HINTERNET acon = WinHttpConnect(ases, L"127.0.0.1", (INTERNET_PORT)_wtoi(PORT), 0);
        HINTERNET areq = WinHttpOpenRequest(acon, L"GET", L"/hello", NULL, NULL, NULL, 0);
        WinHttpSendRequest(areq, NULL, (DWORD)-1L, NULL, 0, 0, 0); WinHttpReceiveResponse(areq, NULL);
        DWORD ast = 0, asl = sizeof ast; WinHttpQueryHeaders(areq, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &ast, &asl, NULL);
        printf("proxy-auth status=%lu\n", (unsigned long)ast);
        WinHttpCloseHandle(areq); WinHttpCloseHandle(acon); WinHttpCloseHandle(ases);
    }
    /* --- P5.5: chunked upload --- */
    {
        HINTERNET cses = WinHttpOpen(L"chunk", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
        HINTERNET ccon = WinHttpConnect(cses, L"127.0.0.1", (INTERNET_PORT)_wtoi(PORT), 0);
        HINTERNET creq = WinHttpOpenRequest(ccon, L"POST", L"/chunked-upload", NULL, NULL, NULL, 0);
        WinHttpAddRequestHeaders(creq, L"Transfer-Encoding: chunked\r\n", (DWORD)-1L, 0);
        WinHttpSendRequest(creq, NULL, (DWORD)-1L, (LPVOID)"chunk-body", 10, 10, 0);
        WinHttpReceiveResponse(creq, NULL);
        DWORD cst = 0, csl = sizeof cst; WinHttpQueryHeaders(creq, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &cst, &csl, NULL);
        char cb[128]; memset(cb, 0, sizeof cb); DWORD crd = 0;
        WinHttpQueryDataAvailable(creq, &crd); WinHttpReadData(creq, cb, 127, &crd);
        printf("chunked-upload status=%lu body=%s\n", (unsigned long)cst, cb);
        WinHttpCloseHandle(creq); WinHttpCloseHandle(ccon); WinHttpCloseHandle(cses);
    }
    /* --- WinINet session API --- */
    HINTERNET ises = InternetOpenW(L"probe", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, 0);
    HINTERNET icon = InternetConnectW(ises, L"127.0.0.1", 18081, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0);
    HINTERNET ireq = HttpOpenRequestW(icon, L"GET", L"/hello", NULL, NULL, NULL, 0, 0);
    BOOL is1 = HttpSendRequestW(ireq, NULL, 0, NULL, 0);
    DWORD ist = 0, isl = sizeof ist; HttpQueryInfoW(ireq, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, &ist, &isl, NULL);
    char ib[128]; memset(ib, 0, sizeof ib); DWORD igot = 0;
    BOOL is2 = InternetReadFile(ireq, ib, 127, &igot);
    printf("wininet open=%d/%d send=%d status=%lu read=%d data=%s\n", ises != NULL, icon != NULL, is1, (unsigned long)ist, is2, ib);
    InternetCloseHandle(ireq); InternetCloseHandle(icon); InternetCloseHandle(ises);
    return 0;
}
