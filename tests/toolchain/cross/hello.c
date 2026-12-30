/* P6.1 cross-toolchain gate: compiled with the MSVC-compatible toolchain
 * (clang-cl + lld-link + xwin MSVC CRT/SDK headers on the host), then run on
 * both windulator-rt and the real Windows 11 guest; outputs must match. */
#include <stdio.h>
#include <string.h>
#include <windows.h>

int main(int argc, char **argv) {
    char buf[64];
    snprintf(buf, sizeof buf, "%d", argc > 1 ? (int)strlen(argv[1]) : -1);
    DWORD pid = GetCurrentProcessId();
    BOOL cur = pid != 0;
    char ver[32];
    DWORD v = GetVersion();
    snprintf(ver, sizeof ver, "%lu.%lu", (unsigned long)(v & 0xff), (unsigned long)((v >> 8) & 0xff));
    printf("hello from MSVC-ABI PE64\n");
    printf("argc=%d arglen=%s current=%d\n", argc > 1 ? 2 : 1, buf, (int)cur);
    printf("version-prefix=%s\n", ver[0] ? "ok" : "bad");
    printf("sizeof=%d/%d\n", (int)sizeof(void *), (int)sizeof(DWORD));
    return 0;
}
