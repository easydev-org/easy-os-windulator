#include <stdio.h>
#include <stddef.h>
#include <windows.h>
#include <winternl.h>
int main(void) {
    printf("CONTEXT %zu %zu %zu %zu\n", sizeof(CONTEXT), offsetof(CONTEXT, Rip), offsetof(CONTEXT, Rsp), offsetof(CONTEXT, ContextFlags));
    printf("MBI %zu %zu %zu %zu %zu\n", sizeof(MEMORY_BASIC_INFORMATION), offsetof(MEMORY_BASIC_INFORMATION, BaseAddress), offsetof(MEMORY_BASIC_INFORMATION, RegionSize), offsetof(MEMORY_BASIC_INFORMATION, State), offsetof(MEMORY_BASIC_INFORMATION, Protect));
    printf("EXCREC %zu %zu %zu %zu\n", sizeof(EXCEPTION_RECORD), offsetof(EXCEPTION_RECORD, ExceptionCode), offsetof(EXCEPTION_RECORD, ExceptionAddress), offsetof(EXCEPTION_RECORD, ExceptionInformation));
    printf("RF %zu %zu %zu %zu\n", sizeof(RUNTIME_FUNCTION), offsetof(RUNTIME_FUNCTION, BeginAddress), offsetof(RUNTIME_FUNCTION, EndAddress), offsetof(RUNTIME_FUNCTION, UnwindData));
    printf("SYSTEM_INFO %zu\n", sizeof(SYSTEM_INFO));
    printf("OVERLAPPED %zu %zu %zu\n", sizeof(OVERLAPPED), offsetof(OVERLAPPED, Internal), offsetof(OVERLAPPED, hEvent));
    printf("CRITICAL_SECTION %zu\n", sizeof(CRITICAL_SECTION));
    printf("SECURITY_ATTRIBUTES %zu %zu %zu\n", sizeof(SECURITY_ATTRIBUTES), offsetof(SECURITY_ATTRIBUTES, lpSecurityDescriptor), offsetof(SECURITY_ATTRIBUTES, bInheritHandle));
    printf("PROCESSOR_NUMBER %zu %zu %zu\n", sizeof(PROCESSOR_NUMBER), offsetof(PROCESSOR_NUMBER, Group), offsetof(PROCESSOR_NUMBER, Number));
    printf("GROUP_AFFINITY %zu %zu %zu\n", sizeof(GROUP_AFFINITY), offsetof(GROUP_AFFINITY, Mask), offsetof(GROUP_AFFINITY, Group));
    printf("SLPI %zu %zu %zu\n", sizeof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION, ProcessorMask), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION, Relationship));
    printf("SLPIEX %zu %zu %zu\n", sizeof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Relationship), offsetof(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size));
    printf("GROUP_REL %zu %zu %zu\n", sizeof(GROUP_RELATIONSHIP), offsetof(GROUP_RELATIONSHIP, MaximumGroupCount), offsetof(GROUP_RELATIONSHIP, GroupInfo));
    printf("SYSTEM_INFO_FIELDS %zu %zu %zu %zu %zu\n", offsetof(SYSTEM_INFO, wProcessorArchitecture), offsetof(SYSTEM_INFO, dwPageSize), offsetof(SYSTEM_INFO, dwActiveProcessorMask), offsetof(SYSTEM_INFO, dwNumberOfProcessors), offsetof(SYSTEM_INFO, dwAllocationGranularity));
    printf("STARTUPINFO %zu %zu\n", sizeof(STARTUPINFOW), offsetof(STARTUPINFOW, hStdInput));
    printf("PROCESS_INFORMATION %zu %zu %zu\n", sizeof(PROCESS_INFORMATION), offsetof(PROCESS_INFORMATION, hProcess), offsetof(PROCESS_INFORMATION, dwProcessId));
    printf("UNICODE_STRING %zu %zu %zu\n", sizeof(UNICODE_STRING), offsetof(UNICODE_STRING, Buffer), offsetof(UNICODE_STRING, Length));
    printf("SYSTEMTIME %zu %zu %zu\n", sizeof(SYSTEMTIME), offsetof(SYSTEMTIME, wYear), offsetof(SYSTEMTIME, wMilliseconds));
    printf("SYNC_SIZES %zu %zu %zu\n", sizeof(SRWLOCK), sizeof(CONDITION_VARIABLE), sizeof(INIT_ONCE));
    return 0;
}
