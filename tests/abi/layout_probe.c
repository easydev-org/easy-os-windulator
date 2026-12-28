#include <stdio.h>
#include <stddef.h>
#include <windows.h>
int main(void) {
    printf("CONTEXT %zu %zu %zu %zu\n", sizeof(CONTEXT), offsetof(CONTEXT, Rip), offsetof(CONTEXT, Rsp), offsetof(CONTEXT, ContextFlags));
    printf("MBI %zu %zu %zu %zu %zu\n", sizeof(MEMORY_BASIC_INFORMATION), offsetof(MEMORY_BASIC_INFORMATION, BaseAddress), offsetof(MEMORY_BASIC_INFORMATION, RegionSize), offsetof(MEMORY_BASIC_INFORMATION, State), offsetof(MEMORY_BASIC_INFORMATION, Protect));
    printf("EXCREC %zu %zu %zu %zu\n", sizeof(EXCEPTION_RECORD), offsetof(EXCEPTION_RECORD, ExceptionCode), offsetof(EXCEPTION_RECORD, ExceptionAddress), offsetof(EXCEPTION_RECORD, ExceptionInformation));
    printf("RF %zu %zu %zu %zu\n", sizeof(RUNTIME_FUNCTION), offsetof(RUNTIME_FUNCTION, BeginAddress), offsetof(RUNTIME_FUNCTION, EndAddress), offsetof(RUNTIME_FUNCTION, UnwindData));
    printf("SYSTEM_INFO %zu\n", sizeof(SYSTEM_INFO));
    printf("OVERLAPPED %zu %zu %zu\n", sizeof(OVERLAPPED), offsetof(OVERLAPPED, Internal), offsetof(OVERLAPPED, hEvent));
    printf("CRITICAL_SECTION %zu\n", sizeof(CRITICAL_SECTION));
    printf("SECURITY_ATTRIBUTES %zu %zu %zu\n", sizeof(SECURITY_ATTRIBUTES), offsetof(SECURITY_ATTRIBUTES, lpSecurityDescriptor), offsetof(SECURITY_ATTRIBUTES, bInheritHandle));
    return 0;
}
