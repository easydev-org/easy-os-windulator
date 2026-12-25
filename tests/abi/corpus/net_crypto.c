/* Winsock / BCrypt / Crypt32 / WinHTTP surface */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <bcrypt.h>
#include <wincrypt.h>
#include <winhttp.h>

int main(void) {
    WSADATA wd; WSAStartup(MAKEWORD(2,2), &wd);
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in a = {0};
    a.sin_family = AF_INET; a.sin_port = htons(80);
    inet_pton(AF_INET, "127.0.0.1", &a.sin_addr);
    bind(s, (struct sockaddr *)&a, sizeof a);
    listen(s, 1);
    accept(s, NULL, NULL);
    connect(s, (struct sockaddr *)&a, sizeof a);
    send(s, "x", 1, 0); recv(s, NULL, 0, 0);
    select(0, NULL, NULL, NULL, NULL);
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, (const char*)&(int){1}, sizeof(int));
    int opt = 0, olen = sizeof opt;
    getsockopt(s, SOL_SOCKET, SO_ERROR, (char*)&opt, &olen);
    closesocket(s);
    WSACleanup();
    struct addrinfo *ai = NULL;
    getaddrinfo("localhost", "80", NULL, &ai);
    freeaddrinfo(ai);

    BCRYPT_ALG_HANDLE alg;
    BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, NULL, 0);
    BCRYPT_HASH_HANDLE hh;
    BCryptCreateHash(alg, &hh, NULL, 0, NULL, 0, 0);
    BCryptHashData(hh, (PUCHAR)"x", 1, 0);
    BCryptFinishHash(hh, (PUCHAR)"01234567890123456789012345678901", 32, 0);
    BCryptDestroyHash(hh);
    BCryptCloseAlgorithmProvider(alg, 0);
    BCryptGenRandom(NULL, (PUCHAR)"x", 1, BCRYPT_USE_SYSTEM_PREFERRED_RNG);

    HCERTSTORE st = CertOpenStore(CERT_STORE_PROV_SYSTEM_A, 0, 0, 0, "ROOT");
    CertEnumCertificatesInStore(st, NULL);
    CertCloseStore(st, 0);

    HINTERNET ses = WinHttpOpen(L"x", WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, NULL, NULL, 0);
    WinHttpConnect(ses, L"localhost", 80, 0);
    WinHttpOpenRequest(ses, L"GET", L"/", NULL, NULL, NULL, 0);
    WinHttpSendRequest(NULL, NULL, 0, NULL, 0, 0, 0);
    WinHttpReceiveResponse(NULL, NULL);
    WinHttpCloseHandle(ses);
    return 0;
}
