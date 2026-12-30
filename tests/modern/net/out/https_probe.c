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
