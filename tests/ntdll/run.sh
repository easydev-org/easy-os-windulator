#!/usr/bin/env bash
# M8 ntdll surface: direct ntdll.dll imports — NtCreateFile/NtWriteFile/
# NtReadFile/NtQueryInformationFile/NtClose, NtAllocateVirtualMemory/
# NtProtectVirtualMemory/NtFreeVirtualMemory, NtQueryInformationProcess,
# NtQuerySystemTime, NtDelayExecution, RtlInitUnicodeString,
# RtlAnsiStringToUnicodeString/RtlFreeUnicodeString, RtlNtStatusToDosError,
# RtlGetVersion, RtlCopyMemory/RtlZeroMemory.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/nt.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <winternl.h>

typedef NTSTATUS (NTAPI *PFN_NtCreateFile)(PHANDLE, ACCESS_MASK, POBJECT_ATTRIBUTES, PIO_STATUS_BLOCK, PLARGE_INTEGER, ULONG, ULONG, ULONG, ULONG, PVOID, ULONG);
typedef NTSTATUS (NTAPI *PFN_NtWriteFile)(HANDLE, HANDLE, PVOID, PVOID, PIO_STATUS_BLOCK, PVOID, ULONG, PLARGE_INTEGER, PULONG);
typedef NTSTATUS (NTAPI *PFN_NtReadFile)(HANDLE, HANDLE, PVOID, PVOID, PIO_STATUS_BLOCK, PVOID, ULONG, PLARGE_INTEGER, PULONG);
typedef NTSTATUS (NTAPI *PFN_NtQueryInformationFile)(HANDLE, PIO_STATUS_BLOCK, PVOID, ULONG, ULONG);
typedef NTSTATUS (NTAPI *PFN_NtClose)(HANDLE);
typedef NTSTATUS (NTAPI *PFN_NtAllocateVirtualMemory)(HANDLE, PVOID *, ULONG_PTR, PSIZE_T, ULONG, ULONG);
typedef NTSTATUS (NTAPI *PFN_NtFreeVirtualMemory)(HANDLE, PVOID *, PSIZE_T, ULONG);
typedef NTSTATUS (NTAPI *PFN_NtQueryInformationProcess)(HANDLE, ULONG, PVOID, ULONG, PULONG);
typedef NTSTATUS (NTAPI *PFN_NtQuerySystemTime)(PLARGE_INTEGER);
typedef NTSTATUS (NTAPI *PFN_NtDelayExecution)(BOOLEAN, PLARGE_INTEGER);
typedef NTSTATUS (NTAPI *PFN_RtlGetVersion)(PRTL_OSVERSIONINFOW);
typedef VOID (NTAPI *PFN_RtlInitUnicodeString)(PUNICODE_STRING, PCWSTR);
typedef NTSTATUS (NTAPI *PFN_RtlAnsiStringToUnicodeString)(PUNICODE_STRING, PCANSI_STRING, BOOLEAN);
typedef VOID (NTAPI *PFN_RtlFreeUnicodeString)(PUNICODE_STRING);
typedef ULONG (NTAPI *PFN_RtlNtStatusToDosError)(NTSTATUS);
typedef VOID (NTAPI *PFN_RtlCopyMemory)(PVOID, const VOID *, SIZE_T);
typedef VOID (NTAPI *PFN_RtlZeroMemory)(PVOID, SIZE_T);

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
    printf("ntdll=%d\n", ntdll != NULL);
    PFN_NtCreateFile pNtCreateFile = (PFN_NtCreateFile)GetProcAddress(ntdll, "NtCreateFile");
    PFN_NtWriteFile pNtWriteFile = (PFN_NtWriteFile)GetProcAddress(ntdll, "NtWriteFile");
    PFN_NtReadFile pNtReadFile = (PFN_NtReadFile)GetProcAddress(ntdll, "NtReadFile");
    PFN_NtQueryInformationFile pNtQIF = (PFN_NtQueryInformationFile)GetProcAddress(ntdll, "NtQueryInformationFile");
    PFN_NtClose pNtClose = (PFN_NtClose)GetProcAddress(ntdll, "NtClose");
    PFN_NtAllocateVirtualMemory pNtAlloc = (PFN_NtAllocateVirtualMemory)GetProcAddress(ntdll, "NtAllocateVirtualMemory");
    PFN_NtFreeVirtualMemory pNtFree = (PFN_NtFreeVirtualMemory)GetProcAddress(ntdll, "NtFreeVirtualMemory");
    PFN_NtQueryInformationProcess pNtQIP = (PFN_NtQueryInformationProcess)GetProcAddress(ntdll, "NtQueryInformationProcess");
    PFN_NtQuerySystemTime pNtTime = (PFN_NtQuerySystemTime)GetProcAddress(ntdll, "NtQuerySystemTime");
    PFN_NtDelayExecution pNtDelay = (PFN_NtDelayExecution)GetProcAddress(ntdll, "NtDelayExecution");
    PFN_RtlGetVersion pRtlVer = (PFN_RtlGetVersion)GetProcAddress(ntdll, "RtlGetVersion");
    PFN_RtlInitUnicodeString pRtlInitUS = (PFN_RtlInitUnicodeString)GetProcAddress(ntdll, "RtlInitUnicodeString");
    PFN_RtlAnsiStringToUnicodeString pRtlA2U = (PFN_RtlAnsiStringToUnicodeString)GetProcAddress(ntdll, "RtlAnsiStringToUnicodeString");
    PFN_RtlFreeUnicodeString pRtlFreeUS = (PFN_RtlFreeUnicodeString)GetProcAddress(ntdll, "RtlFreeUnicodeString");
    PFN_RtlNtStatusToDosError pRtlStatus = (PFN_RtlNtStatusToDosError)GetProcAddress(ntdll, "RtlNtStatusToDosError");
    PFN_RtlCopyMemory pRtlCopy = (PFN_RtlCopyMemory)GetProcAddress(ntdll, "RtlCopyMemory");
    PFN_RtlZeroMemory pRtlZero = (PFN_RtlZeroMemory)GetProcAddress(ntdll, "RtlZeroMemory");
    printf("procs=%d\n", pNtCreateFile && pNtWriteFile && pNtReadFile && pNtQIF && pNtClose && pNtAlloc && pNtFree && pNtQIP && pNtTime && pNtDelay && pRtlVer && pRtlInitUS && pRtlA2U && pRtlFreeUS && pRtlStatus && pRtlCopy && pRtlZero);

    // Build a path in Windows form.
    wchar_t wpath[512];
    int n = MultiByteToWideChar(CP_UTF8, 0, argv[1], -1, wpath, 512);
    UNICODE_STRING us;
    pRtlInitUS(&us, wpath);
    OBJECT_ATTRIBUTES oa;
    memset(&oa, 0, sizeof(oa));
    oa.Length = sizeof(oa);
    oa.ObjectName = &us;
    HANDLE h = NULL;
    IO_STATUS_BLOCK iosb;
    NTSTATUS st = pNtCreateFile(&h, GENERIC_READ | GENERIC_WRITE, &oa, &iosb, NULL, FILE_ATTRIBUTE_NORMAL, 0, FILE_OVERWRITE_IF, 0, NULL, 0);
    printf("create st=%lx info=%llu\n", (unsigned long)st, (unsigned long long)iosb.Information);
    const char *msg = "ntdll says hi";
    st = pNtWriteFile(h, NULL, NULL, NULL, &iosb, (PVOID)msg, 13, NULL, NULL);
    printf("write st=%lx n=%llu\n", (unsigned long)st, (unsigned long long)iosb.Information);
    FILE_STANDARD_INFORMATION fsi;
    memset(&fsi, 0, sizeof(fsi));
    st = pNtQIF(h, &iosb, &fsi, sizeof(fsi), 5);
    printf("qif st=%lx size=%lld\n", (unsigned long)st, (long long)fsi.EndOfFile.QuadPart);
    LARGE_INTEGER zero; zero.QuadPart = 0;
    char buf[64] = {0};
    st = pNtReadFile(h, NULL, NULL, NULL, &iosb, buf, 13, &zero, NULL);
    printf("read st=%lx n=%llu data=%.13s\n", (unsigned long)st, (unsigned long long)iosb.Information, buf);
    st = pNtClose(h);
    printf("close st=%lx\n", (unsigned long)st);

    // Missing file -> object name not found, mapped to ERROR_FILE_NOT_FOUND.
    UNICODE_STRING us2;
    pRtlInitUS(&us2, L"C:\\windulator_missing_9f3a2b.txt");
    OBJECT_ATTRIBUTES oa2 = oa; oa2.ObjectName = &us2;
    HANDLE h2 = NULL;
    st = pNtCreateFile(&h2, GENERIC_READ, &oa2, &iosb, NULL, 0, 0, FILE_OPEN, 0, NULL, 0);
    printf("missing st=%lx dos=%lu\n", (unsigned long)st, (unsigned long)pRtlStatus(st));

    // Virtual memory.
    PVOID mem = NULL; SIZE_T sz = 8192;
    st = pNtAlloc((HANDLE)-1, &mem, 0, &sz, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    memset(mem, 0x5a, 8192);
    printf("alloc st=%lx mem=%d size=%llu\n", (unsigned long)st, mem != NULL, (unsigned long long)sz);
    SIZE_T fsz = 0;
    st = pNtFree((HANDLE)-1, &mem, &fsz, MEM_RELEASE);
    printf("free st=%lx\n", (unsigned long)st);

    // Process debug port query (ProcessDebugPort = 7).
    ULONG_PTR dbg = 123;
    st = pNtQIP((HANDLE)-1, 7, &dbg, sizeof(dbg), NULL);
    printf("debug st=%lx port=%llu\n", (unsigned long)st, (unsigned long long)dbg);

    // Time + delay.
    LARGE_INTEGER now; now.QuadPart = 0;
    pNtTime(&now);
    LARGE_INTEGER iv; iv.QuadPart = -1000000; // 100 ms
    pNtDelay(FALSE, &iv);
    printf("time=%d delay=1\n", now.QuadPart > 0);

    // RTL helpers.
    RTL_OSVERSIONINFOW ver;
    memset(&ver, 0, sizeof(ver));
    st = pRtlVer(&ver);
    printf("ver st=%lx %lu.%lu.%lu\n", (unsigned long)st, (unsigned long)ver.dwMajorVersion, (unsigned long)ver.dwMinorVersion, (unsigned long)ver.dwBuildNumber);
    ANSI_STRING as;
    as.Buffer = (PCHAR)"hello ansi";
    as.Length = 10;
    as.MaximumLength = 11;
    UNICODE_STRING u2;
    st = pRtlA2U(&u2, &as, TRUE);
    printf("a2u st=%lx len=%u text=%ls\n", (unsigned long)st, (unsigned)u2.Length, u2.Buffer);
    pRtlFreeUS(&u2);
    char cbuf[16];
    pRtlZero(cbuf, sizeof(cbuf));
    pRtlCopy(cbuf, "abc", 4);
    printf("mem=%s\n", cbuf);
    return 0;
}
C
"$CC" -O1 "$OUT/nt.c" -o "$OUT/nt.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

work="$(mktemp -d $WTMP/windulator_nt.XXXXXX)"
set +e
out="$("$RT" "$OUT/nt.exe" "$work/data.bin" 2>/dev/null)"; rc=$?
set -e
echo "--- ntdll"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^ntdll=1$' || ok=0
echo "$out" | grep -q '^procs=1$' || ok=0
echo "$out" | grep -q '^create st=0 info=2$' || ok=0
echo "$out" | grep -q '^write st=0 n=13$' || ok=0
echo "$out" | grep -q '^qif st=0 size=13$' || ok=0
echo "$out" | grep -q '^read st=0 n=13 data=ntdll says hi$' || ok=0
echo "$out" | grep -q '^close st=0$' || ok=0
echo "$out" | grep -q '^missing st=c0000034 dos=2$' || ok=0
echo "$out" | grep -q '^alloc st=0 mem=1 size=8192$' || ok=0
echo "$out" | grep -q '^free st=0$' || ok=0
echo "$out" | grep -q '^debug st=0 port=0$' || ok=0
echo "$out" | grep -q '^time=1 delay=1$' || ok=0
echo "$out" | grep -q '^ver st=0 10.0.26200$' || ok=0
echo "$out" | grep -q '^a2u st=0 len=20 text=hello ansi$' || ok=0
echo "$out" | grep -q '^mem=abc$' || ok=0
rm -rf "$work"
rm -f windulator_missing_9f3a2b.txt definitely_missing_windulator_file.txt
if [ "$ok" -eq 1 ]; then echo "PHASE_M8_NTDLL_PASS"; else echo "PHASE_M8_NTDLL_FAIL"; exit 1; fi
