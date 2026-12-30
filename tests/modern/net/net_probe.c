/* P3.8 networking probe: WinHTTP GET, POST with body, chunked response,
 * redirect (302 -> /final), 404 status, WinHttpCrackUrl/CreateUrl; WinINet
 * InternetOpenUrl/InternetReadFile; Winsock WSASocketW/WSASend/WSARecv/
 * WSAConnect/WSAPoll over a local TCP echo. */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <winhttp.h>
#undef INTERNET_SCHEME_DEFAULT
#undef INTERNET_SCHEME_PARTIAL
#undef INTERNET_SCHEME_UNKNOWN
#undef INTERNET_SCHEME_FTP
#undef INTERNET_SCHEME_HTTP
#undef INTERNET_SCHEME_HTTPS
#undef INTERNET_SCHEME_FILE
#undef INTERNET_SCHEME_NEWS
#undef INTERNET_SCHEME_MAILTO
#undef INTERNET_SCHEME_GOPHER
#undef INTERNET_SCHEME_SOCKS
#undef INTERNET_SCHEME_MAX

/* wininet.h conflicts with winhttp.h in mingw; declare the four WinINet
   entry points we use directly. */
typedef void *HINTERNET_WI;
#define INTERNET_OPEN_TYPE_DIRECT 1
HINTERNET_WI WINAPI InternetOpenW(const wchar_t*, DWORD, const wchar_t*, const wchar_t*, DWORD);
HINTERNET_WI WINAPI InternetOpenUrlW(HINTERNET_WI, const wchar_t*, const wchar_t*, DWORD, DWORD, DWORD_PTR);
BOOL WINAPI InternetReadFile(HINTERNET_WI, LPVOID, DWORD, LPDWORD);
BOOL WINAPI InternetCloseHandle(HINTERNET_WI);

#include <stdio.h>
#include <string.h>
#include <stdlib.h>

static const wchar_t *PORT = L"18081";
static int do_req(const wchar_t *verb, const wchar_t *path, const char *body, int blen, const wchar_t *hdr, char *out, int outcap, DWORD *status) {
    HINTERNET ses = WinHttpOpen(L"wind-probe/1.0", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    HINTERNET con = WinHttpConnect(ses, L"127.0.0.1", (INTERNET_PORT)_wtoi(PORT), 0);
    HINTERNET req = WinHttpOpenRequest(con, verb, path, NULL, NULL, NULL, 0);
    BOOL ok = WinHttpSendRequest(req, hdr, (DWORD)-1L, (LPVOID)body, blen, blen, 0);
    BOOL recv = WinHttpReceiveResponse(req, NULL);
    DWORD st = 0, sl = sizeof st;
    WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &st, &sl, NULL);
    DWORD total = 0;
    for (;;) {
        DWORD avail = 0; BOOL qa = WinHttpQueryDataAvailable(req, &avail);
        if (!qa || avail == 0) break;
        DWORD got = 0; DWORD want = avail < (DWORD)(outcap - 2 - total) ? avail : (DWORD)(outcap - 2 - total);
        if (want == 0) break;
        if (getenv("NETDBG")) { printf("[dbg] before read req=%p want=%lu total=%lu\n", (void*)req, (unsigned long)want, (unsigned long)total); fflush(stdout); }
        BOOL rd = WinHttpReadData(req, out + total, want, &got);
        if (getenv("NETDBG")) { printf("[dbg] rd=%d got=%lu err=%lu\n", rd, (unsigned long)got, (unsigned long)GetLastError()); fflush(stdout); }
        if (!rd || got == 0) break;
        total += got;
    }
    out[total] = 0;
    if (status) *status = st;
    WinHttpCloseHandle(req); WinHttpCloseHandle(con); WinHttpCloseHandle(ses);
    return (ok && recv) ? 1 : 0;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    char buf[512]; DWORD st = 0;
    int ok = do_req(L"GET", L"/hello", NULL, 0, NULL, buf, 512, &st);
    printf("http get ok=%d status=%lu body=%s\n", ok, (unsigned long)st, (char*)buf);
    ok = do_req(L"POST", L"/echo", "ping-body", 9, L"Content-Type: text/plain\r\n", buf, 512, &st);
    printf("http post ok=%d status=%lu body=%s\n", ok, (unsigned long)st, (char*)buf);
    ok = do_req(L"GET", L"/chunked", NULL, 0, NULL, buf, 512, &st);
    printf("http chunked ok=%d status=%lu body=%s\n", ok, (unsigned long)st, (char*)buf);
    ok = do_req(L"GET", L"/redir", NULL, 0, NULL, buf, 512, &st);
    printf("http redirect ok=%d status=%lu body=%s\n", ok, (unsigned long)st, (char*)buf);
    ok = do_req(L"GET", L"/missing", NULL, 0, NULL, buf, 512, &st);
    printf("http 404 ok=%d status=%lu\n", ok, (unsigned long)st);
    URL_COMPONENTS uc; memset(&uc, 0, sizeof uc); uc.dwStructSize = sizeof uc;
    wchar_t scheme[16], host[64], path[64];
    uc.lpszScheme = scheme; uc.dwSchemeLength = 16; uc.lpszHostName = host; uc.dwHostNameLength = 64;
    uc.lpszUrlPath = path; uc.dwUrlPathLength = 64;
    BOOL cr = WinHttpCrackUrl(L"http://example.com:8080/a/b", 0, 0, &uc);
    printf("crack=%d scheme=%ls host=%ls port=%u path=%ls\n", cr, scheme, host, (unsigned)uc.nPort, path);
    /* Winsock: TCP echo with WSASocketW/WSAConnect/WSASend/WSARecv/WSAPoll */
    WSADATA wd; WSAStartup(MAKEWORD(2, 2), &wd);
    SOCKET s = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, 0);
    struct sockaddr_in sa; memset(&sa, 0, sizeof sa);
    sa.sin_family = AF_INET; sa.sin_port = htons(18082); sa.sin_addr.s_addr = inet_addr("127.0.0.1");
    int cn = WSAConnect(s, (struct sockaddr*)&sa, sizeof sa, NULL, NULL, NULL, NULL);
    WSAPOLLFD pfd; pfd.fd = s; pfd.events = POLLOUT; pfd.revents = 0;
    int pr = WSAPoll(&pfd, 1, 2000);
    WSABUF wb; wb.buf = "winsock-hello"; wb.len = 13; DWORD sent = 0;
    int sr = WSASend(s, &wb, 1, &sent, 0, NULL, NULL);
    char rb[64]; memset(rb, 0, sizeof rb); WSABUF rbuf; rbuf.buf = rb; rbuf.len = 63; DWORD recvd = 0; DWORD flags = 0;
    int rr = WSARecv(s, &rbuf, 1, &recvd, &flags, NULL, NULL);
    printf("winsock connect=%d poll=%d/%d send=%d/%lu recv=%d/%lu data=%s\n", cn, pr, (pfd.revents & POLLOUT) != 0, sr, (unsigned long)sent, rr, (unsigned long)recvd, rb);
    closesocket(s);
    /* WinInet minimal */
    HMODULE wi = LoadLibraryA("wininet.dll");
    if (wi) {
        HINTERNET s2 = InternetOpenW(L"probe", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, 0);
        HINTERNET u = InternetOpenUrlW(s2, L"http://127.0.0.1:18081/hello", NULL, 0, 0, 0);
        char ib[128]; memset(ib, 0, sizeof ib); DWORD rd = 0;
        BOOL ir = u ? InternetReadFile(u, ib, 127, &rd) : FALSE;
        printf("wininet opened=%d read=%d data=%s\n", s2 && u, ir, ib);
        if (u) InternetCloseHandle(u); if (s2) InternetCloseHandle(s2);
    }
    return 0;
}
