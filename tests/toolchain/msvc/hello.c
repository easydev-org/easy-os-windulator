/* P6.1 MSVC-toolchain gate: compiled with clang-cl (MSVC ABI + xwin CRT/SDK
 * headers), linked with lld-link and a resource object built by llvm-rc, then
 * run under windulator-rt. */
#include <stdio.h>
int main(void) { printf("msvc-toolchain-hello\n"); return 0; }
