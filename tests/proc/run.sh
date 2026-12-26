#!/usr/bin/env bash
# M7 process/object-manager test: a Win32 parent spawns a real child process
# via CreateProcessW with a redirected stdout pipe, inherits an environment
# variable, waits for exit, reads the pipe and checks the exit code; also
# exercises CreatePipe/DuplicateHandle/CloseHandle and OpenProcess/GetProcessId.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/child.c" <<'C'
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
int main(int argc, char **argv) {
    const char *e = getenv("WINDULATOR_CHILD_ENV");
    printf("child argc=%d arg1=%s env=%s\n", argc, argc > 1 ? argv[1] : "-", e ? e : "-");
    fflush(stdout);
    return 7;
}
C

cat > "$OUT/parent.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
int main(int argc, char **argv) {
    if (argc < 2) { printf("usage: parent CHILD.EXE\n"); return 2; }
    // Build an environment block that adds WINDULATOR_CHILD_ENV=inherited.
    const wchar_t *envsrc = L"WINDULATOR_CHILD_ENV=inherited\0PATH=C:\\Windows\\System32\0\0";
    // Create a stdout pipe for the child.
    SECURITY_ATTRIBUTES sa = { sizeof(sa), NULL, TRUE };
    HANDLE rd = NULL, wr = NULL;
    if (!CreatePipe(&rd, &wr, &sa, 0)) { printf("CreatePipe failed %lu\n", GetLastError()); return 1; }
    // Make the write end inheritable, then build STARTUPINFO with std handles.
    SetHandleInformation(wr, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
    STARTUPINFOW si;
    memset(&si, 0, sizeof(si));
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = wr;
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION pi;
    memset(&pi, 0, sizeof(pi));
    wchar_t cmd[1024];
    int n = MultiByteToWideChar(CP_UTF8, 0, argv[1], -1, cmd, 1024);
    if (n <= 0) { printf("mb2wc failed\n"); return 1; }
    wcscat(cmd, L" arg-one");
    if (!CreateProcessW(NULL, cmd, NULL, NULL, TRUE, 0, (LPVOID)envsrc, NULL, &si, &pi)) {
        printf("CreateProcessW failed %lu\n", GetLastError());
        return 1;
    }
    printf("pid=%lu\n", (unsigned long)pi.dwProcessId);
    // Close our copy of the write end so the pipe reaches EOF when the child exits.
    CloseHandle(wr);
    // Wait for the child and read its output.
    DWORD wr2 = WaitForSingleObject(pi.hProcess, 10000);
    printf("wait=%lu\n", (unsigned long)wr2);
    char buf[512]; DWORD got = 0, total = 0;
    while (ReadFile(rd, buf + total, (DWORD)(sizeof(buf) - 1 - total), &got, NULL) && got > 0) {
        total += got;
        if (total >= sizeof(buf) - 1) break;
    }
    buf[total] = 0;
    printf("childout=%s", buf);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("exit=%lu\n", (unsigned long)code);
    // OpenProcess by pid and query its id.
    HANDLE op = OpenProcess(PROCESS_QUERY_INFORMATION, FALSE, pi.dwProcessId);
    printf("open=%d id=%lu\n", op != NULL, op ? (unsigned long)GetProcessId(op) : 0UL);
    // DuplicateHandle on the pipe read end: duplicate and close original.
    HANDLE rd2 = NULL;
    DuplicateHandle(GetCurrentProcess(), rd, GetCurrentProcess(), &rd2, 0, FALSE, DUPLICATE_SAME_ACCESS);
    printf("dup=%d\n", rd2 != NULL && rd2 != rd);
    CloseHandle(rd2);
    CloseHandle(rd);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return 0;
}
C

"$CC" -O1 "$OUT/child.c" -o "$OUT/child.exe"
"$CC" -O1 "$OUT/parent.c" -o "$OUT/parent.exe"
( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$("$RT" "$OUT/parent.exe" "$OUT/child.exe" 2>/dev/null)"; rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^wait=0$' || ok=0
echo "$out" | grep -q '^childout=child argc=2 arg1=arg-one env=inherited$' || ok=0
echo "$out" | grep -q '^exit=7$' || ok=0
echo "$out" | grep -q '^open=1 id=' || ok=0
echo "$out" | grep -q '^dup=1$' || ok=0
# Real prebuilt L2 child: parent launches BusyBox (if present) with a pipe.
BB_EXE="${BB_EXE:-/tmp/busybox64.exe}"
if [ -f "$BB_EXE" ]; then
  set +e
  bbout="$("$RT" "$OUT/parent.exe" "$BB_EXE" 2>/dev/null)"; bbrc=$?
  set -e
  echo "busybox-child: $(echo "$bbout" | tr '\n' ' ')"
  # BusyBox with an unknown arg prints usage and returns non-zero; the parent
  # itself must succeed and report the child's exit code.
  # The parent appends "arg-one" to the child command line; BusyBox sees an
  # unknown applet and exits 127 without output.  What matters is that the
  # parent observed the wait and the real child exit code.
  echo "$bbout" | grep -q '^wait=0$' || ok=0
  echo "$bbout" | grep -q 'childout=exit=127' || ok=0
fi

if [ "$ok" -eq 1 ]; then echo "PHASE_M7_PROC_PASS"; else echo "PHASE_M7_PROC_FAIL"; exit 1; fi
