#!/usr/bin/env bash
# M7: per-handle flags and inheritance beyond std handles + Job objects.
#  * SetHandleInformation/GetHandleInformation roundtrip on a pipe handle
#  * CreateProcess with bInheritHandles=TRUE inherits an extra (non-std)
#    pipe handle: the child writes to the inherited handle, the parent reads
#  * Job objects: CreateJobObject, AssignProcessToJobObject,
#    IsProcessInJob, QueryInformationJobObject (accounting + pid list),
#    SetInformationJobObject active-process limit, TerminateJobObject.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/hchild.c" <<'C'
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    // The parent passed an inheritable pipe write handle value as argv[1].
    HANDLE h = (HANDLE)(uintptr_t)strtoull(argv[1], NULL, 0);
    DWORD flags = 0;
    BOOL gi = GetHandleInformation(h, &flags);
    const char *msg = "hello inherited pipe";
    DWORD w = 0;
    BOOL ok = WriteFile(h, msg, (DWORD)strlen(msg), &w, NULL);
    printf("child gi=%d flags=%lu write=%d bytes=%lu\n", gi, (unsigned long)flags, ok, (unsigned long)w);
    fflush(stdout);
    return 0;
}
C
cat > "$OUT/hparent.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
struct WaitCtx { HANDLE ev; };
static DWORD WINAPI setter(LPVOID p) {
    HANDLE ev = ((struct WaitCtx *)p)->ev;
    Sleep(60);
    SetEvent(ev);
    return 0;
}
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    // 1) handle flags roundtrip
    SECURITY_ATTRIBUTES sa = { sizeof(sa), NULL, TRUE };
    HANDLE rd, wr;
    if (!CreatePipe(&rd, &wr, &sa, 0)) { printf("pipe fail\n"); return 1; }
    DWORD f1 = 0, f2 = 0;
    GetHandleInformation(wr, &f1);
    SetHandleInformation(wr, HANDLE_FLAG_INHERIT, 0);
    GetHandleInformation(wr, &f2);
    SetHandleInformation(wr, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
    DWORD f3 = 0; GetHandleInformation(wr, &f3);
    printf("flags=%lu,%lu,%lu\n", (unsigned long)f1, (unsigned long)f2, (unsigned long)f3);

    // 2) CreateProcess inherits the non-std write handle (passed in the cmdline)
    char cmd[1024];
    snprintf(cmd, sizeof(cmd), "\"%s\" %llu", argv[1], (unsigned long long)(uintptr_t)wr);
    STARTUPINFOA si; memset(&si, 0, sizeof(si)); si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION pi; memset(&pi, 0, sizeof(pi));
    BOOL cp = CreateProcessA(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
    printf("spawn=%d\n", cp);
    if (!cp) return 1;
    CloseHandle(wr);
    char buf[128] = {0}; DWORD got = 0, total = 0;
    while (ReadFile(rd, buf + total, (DWORD)(sizeof(buf) - 1 - total), &got, NULL) && got > 0) {
        total += got; if (total >= sizeof(buf) - 1) break;
    }
    WaitForSingleObject(pi.hProcess, 10000);
    printf("pipe=%s\n", buf);
    CloseHandle(rd); CloseHandle(pi.hThread); CloseHandle(pi.hProcess);

    // 3) Job object: assign a sleeping child, query, terminate the job
    HANDLE job = CreateJobObjectW(NULL, L"WindulatorTestJob");
    printf("job=%d\n", job != NULL);
    char cmd2[1024];
    snprintf(cmd2, sizeof(cmd2), "\"%s\" 0", argv[1]);
    PROCESS_INFORMATION pi2; memset(&pi2, 0, sizeof(pi2));
    if (!CreateProcessA(NULL, cmd2, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi2)) { printf("spawn2 fail\n"); return 1; }
    BOOL asg = AssignProcessToJobObject(job, pi2.hProcess);
    BOOL in1 = 0, in2 = 0;
    IsProcessInJob(pi2.hProcess, job, &in1);
    IsProcessInJob(pi2.hProcess, NULL, &in2);
    printf("assign=%d in=%d any=%d\n", asg, in1, in2);
    struct { unsigned long a, b, c, pad; unsigned long long ut, kt; unsigned long long pad2[4]; unsigned long exit; unsigned long pad3; } acc;
    memset(&acc, 0, sizeof(acc));
    DWORD ret = 0;
    BOOL qa = QueryInformationJobObject(job, 1, &acc, sizeof(acc), &ret);
    printf("acct=%d total=%lu active=%lu\n", qa, acc.a, acc.b);
    // active-process limit = 1: assigning a second process must fail.
    struct { unsigned long long per_proc, per_job; unsigned long flags, limit; unsigned long pad[10]; } lim;
    memset(&lim, 0, sizeof(lim));
    lim.flags = 0x8; lim.limit = 1;
    BOOL sl = SetInformationJobObject(job, 2, &lim, sizeof(lim));
    PROCESS_INFORMATION pi3; memset(&pi3, 0, sizeof(pi3));
    BOOL cp3 = CreateProcessA(NULL, cmd2, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi3);
    BOOL asg3 = cp3 ? AssignProcessToJobObject(job, pi3.hProcess) : 0;
    printf("limit set=%d second=%d\n", sl, asg3);
    if (cp3) { TerminateProcess(pi3.hProcess, 1); CloseHandle(pi3.hProcess); CloseHandle(pi3.hThread); }
    // TerminateJobObject kills the first child.
    BOOL tj = TerminateJobObject(job, 42);
    WaitForSingleObject(pi2.hProcess, 5000);
    DWORD code = 0; GetExitCodeProcess(pi2.hProcess, &code);
    printf("terminate=%d code=%lu\n", tj, (unsigned long)code);
    CloseHandle(pi2.hProcess); CloseHandle(pi2.hThread);
    CloseHandle(job);

    // 4) Blocking wait: a worker thread sets an event after 60 ms; the main
    // thread waits with INFINITE and must be woken by SetEvent.
    HANDLE ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    struct WaitCtx ctx = { ev };
    HANDLE th = CreateThread(NULL, 0, setter, &ctx, 0, NULL);
    DWORD t0 = GetTickCount();
    DWORD wres = WaitForSingleObject(ev, INFINITE);
    DWORD dt = GetTickCount() - t0;
    WaitForSingleObject(th, 5000);
    printf("blocking wr=%lu waited=%d\n", (unsigned long)wres, dt >= 50 ? 1 : 0);
    CloseHandle(th); CloseHandle(ev);
    return 0;
}

C
"$CC" -O1 "$OUT/hchild.c" -o "$OUT/hchild.exe"
"$CC" -O1 "$OUT/hparent.c" -o "$OUT/hparent.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

set +e
out="$("$RT" "$OUT/hparent.exe" "$OUT/hchild.exe" 2>/dev/null)"; rc=$?
set -e
echo "--- handles"; echo "$out"
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q '^flags=1,0,1$' || ok=0
echo "$out" | grep -q '^spawn=1$' || ok=0
echo "$out" | grep -q '^pipe=hello inherited pipe$' || ok=0
echo "$out" | grep -q '^job=1$' || ok=0
echo "$out" | grep -q '^assign=1 in=1 any=1$' || ok=0
echo "$out" | grep -qE '^acct=1 total=[12] active=[12]$' || ok=0
echo "$out" | grep -q '^limit set=1 second=0$' || ok=0
echo "$out" | grep -q '^terminate=1 code=42$' || ok=0
echo "$out" | grep -q '^blocking wr=0 waited=1$' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M7_HANDLES_PASS"; else echo "PHASE_M7_HANDLES_FAIL"; exit 1; fi
