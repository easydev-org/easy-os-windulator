#include <windows.h>
void __main(void) {}
int main(void) {
    HANDLE h = GetStdHandle(STD_OUTPUT_HANDLE);
    const char msg[] = "hello windulator\n";
    DWORD w = 0;
    WriteFile(h, msg, (DWORD)(sizeof(msg) - 1), &w, 0);
    return 0;
}
