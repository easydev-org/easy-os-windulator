/* P3.8 depth probe: Winsock server/client (socket/bind port 0/listen/
 * getsockname/connect/accept/send/recv), UDP sendto/recvfrom loopback,
 * WSAIoctl FIONBIO + SIO_KEEPALIVE_VALS + SIO_GET_EXTENSION_FUNCTION_POINTER
 * (WSAID_WSAPOLL -> callable WSAPoll), WinHTTP WinHttpSetTimeouts /
 * WinHttpQueryOption / WinHttpSetStatusCallback on a session handle. */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <mswsock.h>
#include <windows.h>
#include <winhttp.h>
#include <stdio.h>
#include <string.h>

static DWORD WINAPI status_cb(HINTERNET h, DWORD_PTR ctx, DWORD status, LPVOID info, DWORD len) {
    (void)h; (void)ctx; (void)status; (void)info; (void)len; return 0;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    WSADATA wd; WSAStartup(MAKEWORD(2, 2), &wd);
    /* --- TCP loopback: server on ephemeral port, client connects, accept --- */
    SOCKET srv = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in sa; memset(&sa, 0, sizeof sa);
    sa.sin_family = AF_INET; sa.sin_addr.s_addr = htonl(INADDR_LOOPBACK); sa.sin_port = 0;
    int b = bind(srv, (struct sockaddr*)&sa, sizeof sa);
    int l = listen(srv, 4);
    struct sockaddr_in bound; int blen = sizeof bound; memset(&bound, 0, sizeof bound);
    getsockname(srv, (struct sockaddr*)&bound, &blen);
    unsigned short port = ntohs(bound.sin_port);
    SOCKET cli = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in dst = bound;
    int c = connect(cli, (struct sockaddr*)&dst, sizeof dst);
    SOCKET conn = accept(srv, NULL, NULL);
    int send_ok = send(cli, "ping-tcp", 8, 0);
    char rb[32]; memset(rb, 0, sizeof rb);
    int r1 = recv(conn, rb, 31, 0);
    send(conn, "pong-tcp", 8, 0);
    char rb2[32]; memset(rb2, 0, sizeof rb2);
    int r2 = recv(cli, rb2, 31, 0);
    printf("tcp bind=%d listen=%d port=%d connect=%d accept=%d send=%d recv=%d/%s reply=%d/%s\n",
           b, l, port != 0, c, conn != INVALID_SOCKET, send_ok, r1, rb, r2, rb2);
    /* --- WSAIoctl: FIONBIO, SIO_KEEPALIVE_VALS, SIO_GET_EXTENSION_FUNCTION_POINTER --- */
    u_long nb = 1; DWORD ret = 0;
    int io_nb = WSAIoctl(cli, FIONBIO, &nb, sizeof nb, NULL, 0, &ret, NULL, NULL);
    u_long nb2 = 0; DWORD got = 0;
    int io_nb2 = WSAIoctl(cli, FIONBIO, &nb2, sizeof nb2, NULL, 0, &got, NULL, NULL);
    struct { u_long onoff, time, interval; } ka = { 1, 30000, 5000 };
    DWORD ka_ret = 0;
    int io_ka = WSAIoctl(cli, SIO_KEEPALIVE_VALS, &ka, sizeof ka, NULL, 0, &ka_ret, NULL, NULL);
    LPFN_WSAPOLL poll_fn = NULL; DWORD poll_bytes = 0;
    GUID poll_guid = WSAID_WSAPOLL;
    int io_guid = WSAIoctl(cli, SIO_GET_EXTENSION_FUNCTION_POINTER, &poll_guid, sizeof poll_guid, &poll_fn, sizeof poll_fn, &poll_bytes, NULL, NULL);
    WSAPOLLFD pfd; pfd.fd = cli; pfd.events = POLLRDNORM; pfd.revents = 0;
    int poll_r = poll_fn ? poll_fn(&pfd, 1, 100) : -99;
    printf("ioctl fionbio=%d/%d keepalive=%d poll_fn=%d bytes=%lu poll=%d\n", io_nb, io_nb2, io_ka, io_guid == 0 && poll_fn != NULL, (unsigned long)poll_bytes, poll_r);
    /* --- UDP loopback --- */
    SOCKET u1 = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP), u2 = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    struct sockaddr_in ua; memset(&ua, 0, sizeof ua);
    ua.sin_family = AF_INET; ua.sin_addr.s_addr = htonl(INADDR_LOOPBACK); ua.sin_port = 0;
    bind(u1, (struct sockaddr*)&ua, sizeof ua);
    struct sockaddr_in ub; int ublen = sizeof ub; memset(&ub, 0, sizeof ub);
    getsockname(u1, (struct sockaddr*)&ub, &ublen);
    int su = sendto(u2, "udp-ping", 8, 0, (struct sockaddr*)&ub, sizeof ub);
    char ubuf[32]; memset(ubuf, 0, sizeof ubuf);
    struct sockaddr_in from; int flen = sizeof from;
    int ru = recvfrom(u1, ubuf, 31, 0, (struct sockaddr*)&from, &flen);
    printf("udp sendto=%d recvfrom=%d data=%s fromport_ok=%d\n", su, ru, ubuf, ntohs(from.sin_port) != 0);
    /* --- WinHTTP timeouts / options / status callback --- */
    HINTERNET ses = WinHttpOpen(L"net2/1.0", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    BOOL st = WinHttpSetTimeouts(ses, 5000, 6000, 7000, 8000);
    DWORD v = 0, vl = sizeof v;
    BOOL q1 = WinHttpQueryOption(ses, WINHTTP_OPTION_CONNECT_TIMEOUT, &v, &vl);
    DWORD v1 = v;
    vl = sizeof v; v = 0;
    BOOL q2 = WinHttpQueryOption(ses, WINHTTP_OPTION_SEND_TIMEOUT, &v, &vl);
    WINHTTP_STATUS_CALLBACK prev0 = WinHttpSetStatusCallback(ses, status_cb, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
    WINHTTP_STATUS_CALLBACK prev1 = WinHttpSetStatusCallback(ses, status_cb, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
    printf("winhttp timeouts=%d connect=%lu(%d) send=%lu(%d) cb_prev=%d/%d\n", st, (unsigned long)v1, q1, (unsigned long)v, q2, prev0 == NULL, prev1 == status_cb);
    WinHttpCloseHandle(ses);
    closesocket(conn); closesocket(cli); closesocket(srv); closesocket(u1); closesocket(u2);
    return 0;
}
