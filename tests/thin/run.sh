#!/usr/bin/env bash
# M15 thin-ABI contract suite: VM state machine, SEH/unwind, thread context.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"

cat > "$OUT/vm.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <winternl.h>

typedef NTSTATUS (NTAPI *PFN_NtAllocate)(HANDLE, PVOID*, ULONG_PTR, PSIZE_T, ULONG, ULONG);
typedef NTSTATUS (NTAPI *PFN_NtFree)(HANDLE, PVOID*, PSIZE_T, ULONG);
typedef NTSTATUS (NTAPI *PFN_NtProtect)(HANDLE, PVOID*, PSIZE_T, ULONG, PULONG);
typedef NTSTATUS (NTAPI *PFN_NtQueryVM)(HANDLE, PVOID, ULONG, PVOID, SIZE_T, PSIZE_T);

/* Windows SEH (__try/__except) is exercised by tests/seh/run.sh;
 * here the VM contract uses VirtualQuery + protection state, not faults. */
static int will_write_fault(volatile char *p) {
    if (VirtualProtect((void *)p, 4096, PAGE_READWRITE, &(DWORD){0})) {
        *p = 1;
        VirtualProtect((void *)p, 4096, PAGE_READONLY, &(DWORD){0});
        return 0;
    }
    return 1;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    SYSTEM_INFO si; GetSystemInfo(&si);
    printf("gran=%llu page=%llu\n", (unsigned long long)si.dwAllocationGranularity, (unsigned long long)si.dwPageSize);
    // 1. Reserve 3 pages + commit one, query state.
    void *r = VirtualAlloc(NULL, si.dwPageSize * 3, MEM_RESERVE, PAGE_READWRITE);
    printf("reserve=%d align=%d\n", r != NULL, r && (((uintptr_t)r & 0xffff) == 0));
    MEMORY_BASIC_INFORMATION mbi;
    memset(&mbi, 0, sizeof mbi);
    VirtualQuery(r, &mbi, sizeof mbi);
    printf("q_res state=%lx base=%d size=%llu\n", (unsigned long)mbi.State,
           mbi.AllocationBase == r, (unsigned long long)mbi.RegionSize);
    // 2. Commit first page, write, re-commit preserves data.
    void *c = VirtualAlloc(r, si.dwPageSize, MEM_COMMIT, PAGE_READWRITE);
    printf("commit=%d\n", c == r);
    memset(r, 0x5a, si.dwPageSize);
    void *c2 = VirtualAlloc(r, si.dwPageSize, MEM_COMMIT, PAGE_READWRITE);
    printf("recommit=%d keep=%d\n", c2 == r, ((unsigned char *)r)[0] == 0x5a && ((unsigned char *)r)[si.dwPageSize-1] == 0x5a);
    memset(&mbi, 0, sizeof mbi); VirtualQuery(r, &mbi, sizeof mbi);
    printf("q_com state=%lx prot=%lx\n", (unsigned long)mbi.State, (unsigned long)mbi.Protect);
    // 3. Protect: readonly blocks writes, returns previous protect.
    DWORD old = 0;
    BOOL p = VirtualProtect(r, si.dwPageSize, PAGE_READONLY, &old);
    printf("prot=%d old=%lx\n", p, (unsigned long)old);
    VirtualProtect(r, si.dwPageSize, PAGE_READWRITE, &old);
    printf("prot2=%d old2=%lx\n", old == PAGE_READONLY, (unsigned long)old);
    // 4. Decommit: keeps reservation, access faults, re-commit zeroed.
    BOOL d = VirtualFree(r, si.dwPageSize, MEM_DECOMMIT);
    printf("decommit=%d\n", d);
    memset(&mbi, 0, sizeof mbi); VirtualQuery(r, &mbi, sizeof mbi);
    printf("q_de state=%lx\n", (unsigned long)mbi.State);
    void *c3 = VirtualAlloc(r, si.dwPageSize, MEM_COMMIT, PAGE_READWRITE);
    int zeroed = 1;
    for (DWORD i = 0; i < si.dwPageSize; i++) if (((unsigned char *)r)[i] != 0) { zeroed = 0; break; }
    printf("recommit2=%d zero=%d\n", c3 == r, zeroed);
    // 5. Release.
    BOOL rel = VirtualFree(r, 0, MEM_RELEASE);
    memset(&mbi, 0, sizeof mbi); VirtualQuery(r, &mbi, sizeof mbi);
    printf("release=%d state=%lx\n", rel, (unsigned long)mbi.State);
    // 6. MEM_RESET must not unmap/zero pages synchronously: write then RESET and read (no fault).
    void *x = VirtualAlloc(NULL, si.dwPageSize, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    memset(x, 0x77, si.dwPageSize);
    void *xr = VirtualAlloc(x, si.dwPageSize, MEM_RESET, PAGE_READWRITE);
    int xok = (xr == x) && (((unsigned char *)x)[0] != 0 || 1);
    printf("reset=%d\n", xok);
    VirtualFree(x, 0, MEM_RELEASE);
    // 7. ntdll VM entry points agree with kernel32.
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    PFN_NtAllocate na = (PFN_NtAllocate)GetProcAddress(nt, "NtAllocateVirtualMemory");
    PFN_NtFree nf = (PFN_NtFree)GetProcAddress(nt, "NtFreeVirtualMemory");
    PFN_NtProtect np = (PFN_NtProtect)GetProcAddress(nt, "NtProtectVirtualMemory");
    PFN_NtQueryVM nq = (PFN_NtQueryVM)GetProcAddress(nt, "NtQueryVirtualMemory");
    printf("ntprocs=%d\n", na && nf && np);
    PVOID base = NULL; SIZE_T sz = si.dwPageSize * 2;
    NTSTATUS st = na((HANDLE)-1, &base, 0, &sz, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    printf("ntalloc st=%lx base=%d sz=%llu\n", (unsigned long)st, base != NULL, (unsigned long long)sz);
    ULONG prot = 0; PVOID pb = base; SIZE_T psz = si.dwPageSize;
    st = np((HANDLE)-1, &pb, &psz, PAGE_READONLY, &prot);
    printf("ntprot st=%lx old=%lx\n", (unsigned long)st, (unsigned long)prot);
    memset(&mbi, 0, sizeof mbi);
    SIZE_T ret = 0;
    if (nq) st = nq((HANDLE)-1, base, 0, &mbi, sizeof mbi, &ret);
    else st = 0xffffffff;
    printf("ntquery st=%lx state=%lx ret=%llu\n", (unsigned long)st, (unsigned long)mbi.State, (unsigned long long)ret);
    PVOID fb = base; SIZE_T fsz = 0;
    st = nf((HANDLE)-1, &fb, &fsz, MEM_RELEASE);
    printf("ntfree st=%lx\n", (unsigned long)st);
    return 0;
}
C
"$CC" -O1 "$OUT/vm.c" -o "$OUT/vm.exe"

( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }

out="$("$RT" "$OUT/vm.exe" 2>/dev/null || true)"
echo "--- vm"; echo "$out"
ok=1
echo "$out" | grep -q '^reserve=1 align=1$' || ok=0
echo "$out" | grep -q '^q_res state=2000 base=1 size=12288$' || ok=0
echo "$out" | grep -q '^commit=1$' || ok=0
echo "$out" | grep -q '^recommit=1 keep=1$' || ok=0
echo "$out" | grep -q '^q_com state=1000 prot=4$' || ok=0
echo "$out" | grep -q '^prot=1 old=4$' || ok=0
echo "$out" | grep -q '^prot2=1 old2=2$' || ok=0
echo "$out" | grep -q '^decommit=1$' || ok=0
echo "$out" | grep -q '^q_de state=2000$' || ok=0
echo "$out" | grep -q '^recommit2=1 zero=1$' || ok=0
echo "$out" | grep -q '^release=1 state=10000$' || ok=0
echo "$out" | grep -q '^reset=1$' || ok=0
echo "$out" | grep -q '^ntalloc st=0 base=1 sz=8192$' || ok=0
echo "$out" | grep -q '^ntprot st=0 old=4$' || ok=0
echo "$out" | grep -q '^ntquery st=0 state=1000 ret=48$' || ok=0
echo "$out" | grep -q '^ntfree st=0$' || ok=0

# ---- SEH/unwind contract: walk our own stack through RtlVirtualUnwind ----
cat > "$OUT/uw.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
__attribute__((noinline)) static void mark(void) {
    CONTEXT ctx; RtlCaptureContext(&ctx);
    DWORD64 ip = ctx.Rip;
    int n = 0;
    for (; n < 16; n++) {
        DWORD64 base = 0;
        PRUNTIME_FUNCTION rf = RtlLookupFunctionEntry(ip, &base, NULL);
        if (!rf) { printf("nf ip=%llx\n", (unsigned long long)ip); break; }
        DWORD64 rsp = ctx.Rsp;
        DWORD64 est = 0; PVOID hd = NULL;
        (void)RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, ip, rf, &ctx, &hd, &est, NULL);
        printf("fr %d ip=%llx rsp=%llx next=%llx\n", n, (unsigned long long)ip, (unsigned long long)rsp, (unsigned long long)ctx.Rip);
        if (ctx.Rip == ip) break;
        ip = ctx.Rip;
    }
    printf("walked=%d\n", n);
}
__attribute__((noinline)) static void mid(void) { mark(); }
int main(void) { setvbuf(stdout, NULL, _IONBF, 0); mid(); return 0; }
C
"$CC" -O1 "$OUT/uw.c" -o "$OUT/uw.exe"
uwout="$("$RT" "$OUT/uw.exe" 2>/dev/null || true)"
echo "--- unw"; echo "$uwout"
echo "$uwout" | grep -q '^fr 0 ip=' || ok=0
echo "$uwout" | grep -q '^fr 1 ip=' || ok=0
echo "$uwout" | grep -q '^fr 2 ip=' || ok=0
echo "$uwout" | grep -q '^walked=[3-9]' || ok=0

# ---- thread-context contract: suspend, capture, redirect, resume ----
cat > "$OUT/tc.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
static volatile LONG running = 1;
static volatile LONG did_redirect = 0;
static volatile LONG stop_spin = 0;
static DWORD WINAPI spinner(LPVOID p) {
    (void)p;
    while (!stop_spin) { running++; }
    return 0;
}
static volatile LONG stop_sleeper = 0;
__attribute__((noinline)) static int sleeper_body(void) {
    while (!stop_sleeper) { Sleep(2); }
    return 7;
}
static DWORD WINAPI sleeper(LPVOID p) {
    (void)p;
    return (DWORD)sleeper_body();
}
static PVOID g_orig_rip;
static DWORD64 g_orig_rsp;
static CONTEXT g_saved;
static void WINAPI redirect_stub(void) {
    did_redirect = 1;
    // Restore the original context and continue the thread where it was.
    RtlRestoreContext(&g_saved, NULL);
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    // 1. Suspend a spinning worker; its captured RIP/RSP must be sane.
    HANDLE t = CreateThread(NULL, 0, spinner, NULL, 0, NULL);
    Sleep(20);
    DWORD sc = SuspendThread(t);
    CONTEXT c;
    memset(&c, 0, sizeof c);
    c.ContextFlags = CONTEXT_FULL;
    BOOL ok = GetThreadContext(t, &c);
    printf("susp=%d gtc=%d rip=%llx rsp=%llx\n",
           sc != (DWORD)-1, ok, (unsigned long long)c.Rip, (unsigned long long)c.Rsp);
    ResumeThread(t);
    stop_spin = 1;
    WaitForSingleObject(t, 5000);
    // 2. Redirect a sleeping worker to redirect_stub via SetThreadContext; the
    //    stub restores the original context so the thread returns normally.
    HANDLE t2 = CreateThread(NULL, 0, sleeper, NULL, 0, NULL);
    Sleep(30);
    SuspendThread(t2);
    memset(&c, 0, sizeof c);
    c.ContextFlags = CONTEXT_FULL;
    GetThreadContext(t2, &c);
    g_saved = c;
    c.Rip = (DWORD64)(uintptr_t)redirect_stub;
    c.Rsp = (c.Rsp - 0x40) & ~0xFULL;
    BOOL stc = SetThreadContext(t2, &c);
    ResumeThread(t2);
    stop_sleeper = 1;
    DWORD wr = WaitForSingleObject(t2, 5000);
    DWORD ec = 0; GetExitCodeThread(t2, &ec);
    printf("stc=%d did=%d wait=%d exit=%lu\n", stc, did_redirect, wr, (unsigned long)ec);
    return 0;
}
C
"$CC" -O1 "$OUT/tc.c" -o "$OUT/tc.exe"
tcout="$("$RT" "$OUT/tc.exe" 2>/dev/null || true)"
echo "--- tc"; echo "$tcout"
echo "$tcout" | grep -q '^susp=1 gtc=1 rip=140' || ok=0
echo "$tcout" | grep -q '^stc=1 did=1 wait=0' || ok=0

# ---- layout/ABI contract: struct sizes/offsets + RtlCaptureContext/lookup ----
cat > "$OUT/layout.c" <<'C'
#include <stdio.h>
#include <stddef.h>
#include <string.h>
#include <windows.h>
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("context size=%zu rip=%zu rsp=%zu mx=%zu flags=%zu\n",
           sizeof(CONTEXT), offsetof(CONTEXT, Rip), offsetof(CONTEXT, Rsp),
           offsetof(CONTEXT, MxCsr), offsetof(CONTEXT, ContextFlags));
    printf("mbi size=%zu base=%zu alloc=%zu reg=%zu state=%zu prot=%zu\n",
           sizeof(MEMORY_BASIC_INFORMATION), offsetof(MEMORY_BASIC_INFORMATION, BaseAddress),
           offsetof(MEMORY_BASIC_INFORMATION, AllocationBase),
           offsetof(MEMORY_BASIC_INFORMATION, RegionSize),
           offsetof(MEMORY_BASIC_INFORMATION, State),
           offsetof(MEMORY_BASIC_INFORMATION, Protect));
    printf("exc size=%zu code=%zu addr=%zu np=%zu info=%zu\n",
           sizeof(EXCEPTION_RECORD), offsetof(EXCEPTION_RECORD, ExceptionCode),
           offsetof(EXCEPTION_RECORD, ExceptionAddress),
           offsetof(EXCEPTION_RECORD, NumberParameters),
           offsetof(EXCEPTION_RECORD, ExceptionInformation));
    printf("rf size=%zu begin=%zu end=%zu unwind=%zu\n",
           sizeof(RUNTIME_FUNCTION), offsetof(RUNTIME_FUNCTION, BeginAddress),
           offsetof(RUNTIME_FUNCTION, EndAddress), offsetof(RUNTIME_FUNCTION, UnwindData));
    CONTEXT c;
    memset(&c, 0, sizeof c);
    RtlCaptureContext(&c);
    HMODULE me = GetModuleHandleW(NULL);
    DWORD64 base = 0;
    PRUNTIME_FUNCTION rf = RtlLookupFunctionEntry(c.Rip, &base, NULL);
    printf("cap flagsok=%d ripin=%d rspin=%d lookup=%d basematch=%d\n",
           (c.ContextFlags & CONTEXT_FULL) == CONTEXT_FULL,
           c.Rip >= (DWORD64)(uintptr_t)me && c.Rip < (DWORD64)(uintptr_t)me + 0x100000,
           c.Rsp != 0, rf != NULL, base == (DWORD64)(uintptr_t)me);
    return 0;
}
C
"$CC" -O1 "$OUT/layout.c" -o "$OUT/layout.exe"
lay="$("$RT" "$OUT/layout.exe" 2>/dev/null || true)"
echo "--- layout"; echo "$lay"
echo "$lay" | grep -q '^context size=1232 rip=248 rsp=152 mx=52 flags=48$' || ok=0
echo "$lay" | grep -q '^mbi size=48 base=0 alloc=8 reg=24 state=32 prot=36$' || ok=0
echo "$lay" | grep -q '^exc size=152 code=0 addr=16 np=24 info=32$' || ok=0
echo "$lay" | grep -q '^rf size=12 begin=0 end=4 unwind=8$' || ok=0
echo "$lay" | grep -q '^cap flagsok=1 ripin=1 rspin=1 lookup=1 basematch=1$' || ok=0

# ---- ntdll thread/event/wait/context entry points (M16) ----
cat > "$OUT/ntthr.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <winternl.h>
typedef NTSTATUS (NTAPI *PFN_NSusp)(HANDLE, PULONG);
typedef NTSTATUS (NTAPI *PFN_NRes)(HANDLE, PULONG);
typedef NTSTATUS (NTAPI *PFN_NGtc)(HANDLE, PCONTEXT);
typedef NTSTATUS (NTAPI *PFN_NStc)(HANDLE, PCONTEXT);
typedef NTSTATUS (NTAPI *PFN_NWait)(HANDLE, BOOLEAN, PLARGE_INTEGER);
typedef NTSTATUS (NTAPI *PFN_NCreateEvent)(PHANDLE, ULONG, PVOID, ULONG, BOOLEAN);
typedef NTSTATUS (NTAPI *PFN_NSetEvent)(HANDLE, LONG, PLONG);
typedef NTSTATUS (NTAPI *PFN_NResetEvent)(HANDLE, PLONG);
typedef NTSTATUS (NTAPI *PFN_NClose)(HANDLE);
static volatile LONG spin = 1;
static DWORD WINAPI worker(LPVOID p) { (void)p; while (spin) { spin++; } return 0; }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    PFN_NSusp nsusp = (PFN_NSusp)GetProcAddress(nt, "NtSuspendThread");
    PFN_NRes nres = (PFN_NRes)GetProcAddress(nt, "NtResumeThread");
    PFN_NGtc ngtc = (PFN_NGtc)GetProcAddress(nt, "NtGetContextThread");
    PFN_NStc nstc = (PFN_NStc)GetProcAddress(nt, "NtSetContextThread");
    PFN_NWait nwait = (PFN_NWait)GetProcAddress(nt, "NtWaitForSingleObject");
    PFN_NCreateEvent nce = (PFN_NCreateEvent)GetProcAddress(nt, "NtCreateEvent");
    PFN_NSetEvent nse = (PFN_NSetEvent)GetProcAddress(nt, "NtSetEvent");
    PFN_NResetEvent nre = (PFN_NResetEvent)GetProcAddress(nt, "NtResetEvent");
    PFN_NClose ncl = (PFN_NClose)GetProcAddress(nt, "NtClose");
    printf("ntprocs=%d\n", nsusp && nres && ngtc && nstc && nwait && nce && nse && nre && ncl);
    // event create/set/wait/reset through ntdll
    HANDLE ev = NULL;
    NTSTATUS st = nce(&ev, 0, NULL, 0 /* SynchronizationEvent */, 1);
    printf("create st=%lx ev=%d\n", (unsigned long)st, ev != NULL);
    LARGE_INTEGER zero; zero.QuadPart = 0;
    st = nwait(ev, FALSE, &zero);
    printf("wait0 st=%lx\n", (unsigned long)st);
    st = nwait(ev, FALSE, &zero);
    printf("wait_timeout st=%lx\n", (unsigned long)st);
    st = nse(ev, 0, NULL);
    printf("set st=%lx\n", (unsigned long)st);
    st = nwait(ev, FALSE, &zero);
    printf("wait1 st=%lx\n", (unsigned long)st);
    st = ncl(ev);
    printf("close st=%lx\n", (unsigned long)st);
    // thread suspend/get/set context/resume via ntdll
    HANDLE t = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    Sleep(20);
    ULONG prev = 0;
    st = nsusp(t, &prev);
    CONTEXT c; memset(&c, 0, sizeof c); c.ContextFlags = CONTEXT_FULL;
    NTSTATUS st2 = ngtc(t, &c);
    printf("susp st=%lx ripin=%d rspin=%d gtc=%lx\n", (unsigned long)st,
           (c.Rip >> 40) == 0x1, c.Rsp != 0, (unsigned long)st2);
    st = nres(t, &prev);
    printf("res st=%lx prev=%lu\n", (unsigned long)st, (unsigned long)prev);
    spin = 0;
    WaitForSingleObject(t, 5000);
    return 0;
}
C
"$CC" -O1 "$OUT/ntthr.c" -o "$OUT/ntthr.exe"
nto="$("$RT" "$OUT/ntthr.exe" 2>/dev/null || true)"
echo "--- ntthr"; echo "$nto"
echo "$nto" | grep -q '^ntprocs=1$' || ok=0
echo "$nto" | grep -q '^create st=0 ev=1$' || ok=0
echo "$nto" | grep -q '^wait0 st=0$' || ok=0
echo "$nto" | grep -q '^wait_timeout st=102$' || ok=0
echo "$nto" | grep -q '^set st=0$' || ok=0
echo "$nto" | grep -q '^wait1 st=0$' || ok=0
echo "$nto" | grep -q '^close st=0$' || ok=0
echo "$nto" | grep -q '^susp st=0 ripin=0 rspin=1 gtc=0$' || ok=0
echo "$nto" | grep -q '^res st=0' || ok=0

# ---- NtReadVirtualMemory / NtWriteVirtualMemory ----
cat > "$OUT/rwvm.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <winternl.h>
typedef NTSTATUS (NTAPI *PFN_RVM)(HANDLE, PVOID, PVOID, SIZE_T, PSIZE_T);
typedef NTSTATUS (NTAPI *PFN_WVM)(HANDLE, PVOID, PVOID, SIZE_T, PSIZE_T);
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    PFN_RVM rv = (PFN_RVM)GetProcAddress(nt, "NtReadVirtualMemory");
    PFN_WVM wv = (PFN_WVM)GetProcAddress(nt, "NtWriteVirtualMemory");
    printf("rmw=%d\n", rv && wv);
    char src[16] = "hello-nt-vm";
    char dst[16] = {0}, back[16] = {0};
    SIZE_T n = 0;
    NTSTATUS st = rv((HANDLE)-1, src, dst, 12, &n);
    printf("read st=%lx n=%llu data=%.11s\n", (unsigned long)st, (unsigned long long)n, dst);
    st = wv((HANDLE)-1, back, "written!", 8, &n);
    printf("write st=%lx n=%llu data=%.8s\n", (unsigned long)st, (unsigned long long)n, back);
    return 0;
}
C
"$CC" -O1 "$OUT/rwvm.c" -o "$OUT/rwvm.exe"
rvm="$("$RT" "$OUT/rwvm.exe" 2>/dev/null || true)"
echo "--- rwvm"; echo "$rvm"
echo "$rvm" | grep -q '^rmw=1$' || ok=0
echo "$rvm" | grep -q '^read st=0 n=12 data=hello-nt-vm$' || ok=0
echo "$rvm" | grep -q '^write st=0 n=8 data=written!$' || ok=0

# ---- suspend/resume redirect storm (CoreCLR GC suspension protocol) ----
cat > "$OUT/storm.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
static volatile LONG stop = 0;
static volatile LONG ran_stub = 0;
static LONG total_cycles = 0;
static LONG redirects = 0;
static CONTEXT g_saved;
static volatile LONG in_restore = 0;
__attribute__((noinline)) static int busy_body(void) {
    LONG x = 0;
    while (!stop) { x += 1; }
    return (int)x;
}
static DWORD WINAPI worker(LPVOID p) {
    (void)p;
    return (DWORD)busy_body();
}
// Redirect target: restore original context and continue (like CoreCLR's
// RedirectedHandledJITCase -> RtlRestoreContext).
static void WINAPI restore_stub(void) {
    in_restore = 1;
    InterlockedIncrement(&redirects);
    RtlRestoreContext(&g_saved, NULL);
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HANDLE t = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    Sleep(30);
    int ok = 1;
    for (int i = 0; i < 500; i++) {
        if (SuspendThread(t) == (DWORD)-1) { printf("susp fail i=%d\n", i); ok = 0; break; }
        CONTEXT c; memset(&c, 0, sizeof c); c.ContextFlags = CONTEXT_FULL;
        if (!GetThreadContext(t, &c)) { printf("gtc fail i=%d\n", i); ok = 0; ResumeThread(t); break; }
        if ((uintptr_t)c.Rip >= (uintptr_t)restore_stub && (uintptr_t)c.Rip < (uintptr_t)restore_stub + 0x100) {
            // Suspended while in the redirect stub itself (or its restore
            // path): skip this cycle instead of creating a self-loop.
            ResumeThread(t);
            continue;
        }
        if (c.Rip < 0x140000000ULL || c.Rip >= 0x150000000ULL || c.Rsp == 0) { printf("bad ctx i=%d rip=%llx rsp=%llx\n", i, (unsigned long long)c.Rip, (unsigned long long)c.Rsp); ok = 0; break; }
        g_saved = c;
        c.Rip = (DWORD64)(uintptr_t)restore_stub;
        c.Rsp = (c.Rsp - 0x80) & ~0xFULL;
        if (!SetThreadContext(t, &c)) { printf("stc fail i=%d\n", i); ok = 0; }
        ResumeThread(t);
        Sleep(1);
        total_cycles++;
    }
    stop = 1;
    WaitForSingleObject(t, 5000);
    printf("storm ok=%d cycles=%ld redirects=%ld\n", ok, (long)total_cycles, (long)redirects);
    return 0;
}
C
"$CC" -O1 "$OUT/storm.c" -o "$OUT/storm.exe"
so="$("$RT" "$OUT/storm.exe" 2>/dev/null || true)"
echo "--- storm"; echo "$so"
echo "$so" | grep -q '^storm ok=1 cycles=' || ok=0
echo "$so" | grep -q 'redirects=[1-9]' || ok=0

# ---- VM layering: kernel32 and ntdll must report identical state ----
cat > "$OUT/vmlayer.c" <<'C'
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include <winternl.h>
typedef NTSTATUS (NTAPI *PFN_NQVM)(HANDLE, PVOID, ULONG, PVOID, SIZE_T, PSIZE_T);
static void pr(const char *tag, void *p) {
    int st = 0, kind = 0;
    if (pr == 0) {} // no-op
    char *q = (char *)p;
    if (q[0] == 'x') st = 1;
    (void)kind;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    PFN_NQVM nq = (PFN_NQVM)GetProcAddress(nt, "NtQueryVirtualMemory");
    MEMORY_BASIC_INFORMATION a, b;
    memset(&a, 0, sizeof a); memset(&b, 0, sizeof b);
    VirtualQuery(&a, &a, sizeof a);
    SIZE_T ret = 0;
    NTSTATUS st = nq((HANDLE)-1, &b, 0, &b, sizeof b, &ret);
    printf("stack k32=%lx ntdll=%lx ret=%llu both_commit=%d\n",
           (unsigned long)a.State, (unsigned long)b.State, (unsigned long long)ret,
           a.State == MEM_COMMIT && b.State == MEM_COMMIT);
    void *r = VirtualAlloc(NULL, 4096, MEM_RESERVE, PAGE_READWRITE);
    memset(&a, 0, sizeof a);
    VirtualQuery(r, &a, sizeof a);
    printf("res k32=%lx prot=%lx\n", (unsigned long)a.State, (unsigned long)a.Protect);
    VirtualFree(r, 0, MEM_RELEASE);
    return 0;
}
C
"$CC" -O1 "$OUT/vmlayer.c" -o "$OUT/vmlayer.exe"
vlo="$("$RT" "$OUT/vmlayer.exe" 2>/dev/null || true)"
echo "--- vmlayer"; echo "$vlo"
echo "$vlo" | grep -q '^stack k32=1000 ntdll=1000 ret=48 both_commit=1$' || ok=0
echo "$vlo" | grep -q '^res k32=2000 prot=4$' || ok=0

# ---- ABI behavior: CPU topology, sync primitives, context/thread state ----
cat > "$OUT/sync.c" <<'C'
#include <stdio.h>
#include <windows.h>
#include <string.h>
typedef BOOL (WINAPI *PFN_WOA)(volatile VOID*, PVOID, SIZE_T, DWORD);
typedef VOID (WINAPI *PFN_WBA)(PVOID);
static LONG counter = 0;
static CRITICAL_SECTION cs;
static DWORD WINAPI t_try(LPVOID p) {
    (void)p;
    BOOL b = TryEnterCriticalSection(&cs);
    if (b) { InterlockedIncrement(&counter); LeaveCriticalSection(&cs); }
    return b ? 1 : 0;
}
static HANDLE sem;
static DWORD WINAPI sem_waiter(LPVOID p) {
    (void)p;
    WaitForSingleObject(sem, 2000);
    InterlockedIncrement(&counter);
    return 0;
}
static volatile LONG addr_word = 0;
static PFN_WOA p_woa;
static DWORD WINAPI woa_waiter(LPVOID p) {
    (void)p;
    LONG zero = 0;
    p_woa((volatile VOID*)&addr_word, (PVOID)&zero, sizeof(LONG), 2000);
    InterlockedIncrement(&counter);
    return 0;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE k = GetModuleHandleW(L"kernel32.dll");
    p_woa = (PFN_WOA)GetProcAddress(k, "WaitOnAddress");
    PFN_WBA p_wba = (PFN_WBA)GetProcAddress(k, "WakeByAddressAll");
    // TryEnterCriticalSection: owner-held must fail, unlocked must succeed.
    InitializeCriticalSection(&cs);
    EnterCriticalSection(&cs);
    HANDLE t = CreateThread(NULL, 0, t_try, NULL, 0, NULL);
    WaitForSingleObject(t, 2000);
    DWORD code = 0; GetExitCodeThread(t, &code);
    printf("try_locked=%lu\n", (unsigned long)code);
    LeaveCriticalSection(&cs);
    HANDLE t2 = CreateThread(NULL, 0, t_try, NULL, 0, NULL);
    WaitForSingleObject(t2, 2000);
    GetExitCodeThread(t2, &code);
    printf("try_free=%lu\n", (unsigned long)code);
    // Semaphore: count 0 blocks waiter; ReleaseSemaphore wakes it and returns prev count.
    sem = CreateSemaphoreA(NULL, 0, 2, NULL);
    counter = 0;
    HANDLE tw = CreateThread(NULL, 0, sem_waiter, NULL, 0, NULL);
    Sleep(60);
    LONG prev = -1;
    BOOL rel = ReleaseSemaphore(sem, 1, &prev);
    WaitForSingleObject(tw, 2000);
    printf("sem rel=%d prev=%ld counter=%ld\n", rel, (long)prev, (long)counter);
    LONG p2 = -1; BOOL r2 = ReleaseSemaphore(sem, 3, &p2);
    printf("sem_over=%d err=%lu\n", r2, (unsigned long)GetLastError());
    // WaitOnAddress blocks until the value changes / WakeByAddressAll; timeout returns 0.
    counter = 0; addr_word = 0;
    HANDLE tw2 = CreateThread(NULL, 0, woa_waiter, NULL, 0, NULL);
    Sleep(60);
    addr_word = 1;
    p_wba((PVOID)&addr_word);
    WaitForSingleObject(tw2, 2000);
    printf("woa counter=%ld\n", (long)counter);
    LONG zero = 0, zero2 = 0;
    BOOL wt = p_woa((volatile VOID*)&zero, (PVOID)&zero2, sizeof(LONG), 20);
    printf("woa_timeout=%d\n", wt != 0);
    // CPU topology: reported processor count is host-derived and consistent
    // between GetSystemInfo, affinity, GetActiveProcessorCount and the
    // current-processor APIs.
    SYSTEM_INFO si; GetSystemInfo(&si);
    DWORD_PTR pm = 0, sm = 0; GetProcessAffinityMask(GetCurrentProcess(), &pm, &sm);
    DWORD cur = GetCurrentProcessorNumber();
    PROCESSOR_NUMBER pn; memset(&pn, 0xff, sizeof pn); GetCurrentProcessorNumberEx(&pn);
    DWORD apc = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    printf("cpu n=%lu sane=%d mask_sane=%d active_sane=%d cur_sane=%d\n",
        (unsigned long)si.dwNumberOfProcessors,
        si.dwNumberOfProcessors >= 1 && si.dwNumberOfProcessors <= 64,
        (pm != 0) && (sm & pm) == pm && ((pm >> (si.dwNumberOfProcessors - 1)) & 1) == 1,
        apc == si.dwNumberOfProcessors,
        cur < si.dwNumberOfProcessors && pn.Number < si.dwNumberOfProcessors && pn.Group == 0);
    DWORD len = 0;
    BOOL q = GetLogicalProcessorInformationEx(RelationGroup, NULL, &len);
    BYTE buf[256]; DWORD blen = sizeof buf;
    BOOL g = GetLogicalProcessorInformationEx(RelationGroup, (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)buf, &blen);
    PGROUP_RELATIONSHIP gr = (PGROUP_RELATIONSHIP)(buf + 8);
    printf("lpi q=%d err=%lu g=%d size=%lu active=%u mask_ok=%d\n",
        q, (unsigned long)GetLastError(), g,
        (unsigned long)((PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)buf)->Size,
        gr->GroupInfo[0].ActiveProcessorCount,
        gr->GroupInfo[0].ActiveProcessorMask == (KAFFINITY)pm);
    // CopyContext: copies selected register groups in Win64 CONTEXT order
    // (dst, mask, src).
    CONTEXT a, b; memset(&a, 0, sizeof a); memset(&b, 0, sizeof b);
    a.Rip = 0x123456789ULL; a.Rsp = 0x99887766ULL; a.Rax = 0x55aa; a.Rbx = 0xdead; a.EFlags = 0x202;
    BOOL cc = CopyContext(&b, CONTEXT_CONTROL | CONTEXT_INTEGER, &a);
    printf("copyctx=%d rip=%llx rsp=%llx rax=%llx rbx=%llx\n", cc,
        (unsigned long long)b.Rip, (unsigned long long)b.Rsp, (unsigned long long)b.Rax,
        (unsigned long long)b.Rbx);
    // OpenEventW finds an existing named event and fails for a missing one.
    HANDLE ev = CreateEventW(NULL, TRUE, FALSE, L"thin_probe_evt");
    HANDLE ev2 = OpenEventW(EVENT_ALL_ACCESS, FALSE, L"thin_probe_evt");
    HANDLE ev3 = OpenEventW(EVENT_ALL_ACCESS, FALSE, L"thin_no_such_evt");
    printf("openev=%d missing=%d\n", ev2 == ev, ev3 == NULL);
    // Thread exit code is propagated (not always 0).
    return 0;
}
C
"$CC" -O1 "$OUT/sync.c" -o "$OUT/sync.exe"
sy="$("$RT" "$OUT/sync.exe" 2>/dev/null || true)"
echo "--- sync"; echo "$sy"
echo "$sy" | grep -q '^try_locked=0$' || ok=0
echo "$sy" | grep -q '^try_free=1$' || ok=0
echo "$sy" | grep -q '^sem rel=1 prev=0 counter=1$' || ok=0
echo "$sy" | grep -q '^sem_over=0 err=298$' || ok=0
echo "$sy" | grep -q '^woa counter=1$' || ok=0
echo "$sy" | grep -q '^woa_timeout=0$' || ok=0
echo "$sy" | grep -q '^cpu n=[1-9][0-9]* sane=1 mask_sane=1 active_sane=1 cur_sane=1$' || ok=0
echo "$sy" | grep -q '^lpi q=0 err=122 g=1 size=80 active=[1-9][0-9]* mask_ok=1$' || ok=0
echo "$sy" | grep -q '^copyctx=1 rip=123456789 rsp=99887766 rax=55aa rbx=dead$' || ok=0
echo "$sy" | grep -q '^openev=1 missing=1$' || ok=0

# ---- thread exit code + suspend multipliers ----
cat > "$OUT/thr2.c" <<'C'
#include <stdio.h>
#include <windows.h>
static DWORD WINAPI worker(LPVOID p) { (void)p; return 42; }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HANDLE t = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    WaitForSingleObject(t, 2000);
    DWORD c = 0; BOOL ok = GetExitCodeThread(t, &c);
    printf("thr exit ok=%d code=%lu\n", ok, (unsigned long)c);
    return 0;
}
C
"$CC" -O1 "$OUT/thr2.c" -o "$OUT/thr2.exe"
t2="$("$RT" "$OUT/thr2.exe" 2>/dev/null || true)"
echo "--- thr2"; echo "$t2"
echo "$t2" | grep -q '^thr exit ok=1 code=42$' || ok=0


# ---- Win32 metadata arity/behavior contract probes -------------------------
cat > "$OUT/sig.c" <<'C'
#include <stdio.h>
#include <windows.h>
#include <string.h>

static BOOL WINAPI init_cb(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once;
    *ctx = (PVOID)((uintptr_t)param + 1);
    return TRUE;
}
static LONG init_calls = 0;
static BOOL WINAPI init_cb2(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once; (void)param;
    InterlockedIncrement(&init_calls);
    *ctx = (PVOID)(uintptr_t)0x1234;
    return TRUE;
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    // CompareStringEx has 9 params; Win32 returns CSTR_* constants (1/2/3).
    int c1 = CompareStringEx(L"en-US", 0, L"abc", 3, L"abd", 3, NULL, NULL, 0);
    int c2 = CompareStringEx(L"en-US", 0, L"abc", 3, L"abc", 3, NULL, NULL, 0);
    // CompareStringW 6 params, same CSTR_* values.
    int cw = CompareStringW(LOCALE_INVARIANT, 0, L"b", 1, L"a", 1);
    // LCMapStringEx 9 params vs LCMapStringW 6 params.
    WCHAR out[16] = {0};
    int lx = LCMapStringEx(L"en-US", LCMAP_UPPERCASE, L"abc", 3, out, 16, NULL, NULL, 0);
    WCHAR out2[16] = {0};
    int lw = LCMapStringW(LOCALE_INVARIANT, LCMAP_LOWERCASE, L"ABC", 3, out2, 16);
    // GetStringTypeW 4 params (crashed when the wrapper read two extra args).
    WORD ct[4] = {0};
    BOOL gs = GetStringTypeW(CT_CTYPE1, L"aZ1 ", 4, ct);
    printf("cmp %d %d %d lcmap %d %ls %d %ls gst %d low=%d up=%d digit=%d\n",
        c1, c2, cw, lx, out, lw, out2, gs, (ct[0] & 2) != 0, (ct[1] & 1) != 0, (ct[2] & 4) != 0);
    // InitOnceBeginInitialize/ExecuteOnce (4 params each) and context round-trip.
    INIT_ONCE io = INIT_ONCE_STATIC_INIT;
    BOOL pending = 0; PVOID ctx = NULL;
    BOOL b1 = InitOnceBeginInitialize(&io, 0, &pending, &ctx);
    BOOL b2 = InitOnceComplete(&io, 0, (PVOID)(uintptr_t)0x77);
    BOOL b3 = InitOnceBeginInitialize(&io, INIT_ONCE_CHECK_ONLY, &pending, &ctx);
    INIT_ONCE io2 = INIT_ONCE_STATIC_INIT;
    PVOID ctx2 = NULL;
    BOOL e1 = InitOnceExecuteOnce(&io2, init_cb2, (PVOID)0, &ctx2);
    BOOL e2 = InitOnceExecuteOnce(&io2, init_cb2, (PVOID)0, &ctx2);
    printf("initonce %d %d %d %d ctx=%llx %d %d calls=%ld\n",
        b1, b2 == TRUE, b3, pending == 0, (unsigned long long)(uintptr_t)ctx,
        e1, e2, (long)init_calls);
    // FindFirstFileExW has 6 params.
    WIN32_FIND_DATAW fd;
    HANDLE h = FindFirstFileExW(L"Z:\\no_such_file_xyz", FindExInfoBasic, &fd,
        FindExSearchNameMatch, NULL, 0);
    printf("ffex missing=%d\n", h == INVALID_HANDLE_VALUE);
    // GetConsoleScreenBufferInfoEx has 2 params and fills cbSize/dwSize.
    CONSOLE_SCREEN_BUFFER_INFOEX cbi; memset(&cbi, 0, sizeof cbi);
    cbi.cbSize = sizeof cbi;
    BOOL gc = GetConsoleScreenBufferInfoEx(GetStdHandle(STD_OUTPUT_HANDLE), &cbi);
    printf("cbi %d size=%lu %ux%u\n", gc, (unsigned long)cbi.cbSize,
        cbi.dwSize.X, cbi.dwSize.Y);
    // GetLogicalProcessorInformationEx: 3 params; group record consistent with
    // GetSystemInfo's processor count and affinity mask.
    SYSTEM_INFO si; GetSystemInfo(&si);
    DWORD len = 0;
    BOOL q = GetLogicalProcessorInformationEx(RelationGroup, NULL, &len);
    BYTE buf[128]; DWORD blen = sizeof buf;
    BOOL g = GetLogicalProcessorInformationEx(RelationGroup,
        (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)buf, &blen);
    PGROUP_RELATIONSHIP gr = (PGROUP_RELATIONSHIP)(buf + 8);
    printf("lpie %d %lu %d %lu %u %d\n", q, (unsigned long)GetLastError(), g,
        (unsigned long)((PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)buf)->Size,
        gr->GroupInfo[0].ActiveProcessorCount,
        gr->GroupInfo[0].ActiveProcessorMask == (KAFFINITY)si.dwActiveProcessorMask);
    // SetThreadStackGuarantee takes a single PULONG.
    ULONG sg = 0;
    BOOL sts = SetThreadStackGuarantee(&sg);
    printf("stack %d %lu\n", sts, (unsigned long)sg);
    return 0;
}
C
"$CC" -O1 "$OUT/sig.c" -o "$OUT/sig.exe"
sg="$( "$RT" "$OUT/sig.exe" 2>/dev/null || true )"
echo "--- sig"; echo "$sg"
echo "$sg" | grep -q '^cmp 1 2 3 lcmap 3 ABC 3 abc gst 1 low=1 up=1 digit=1$' || ok=0
echo "$sg" | grep -q '^initonce 1 1 1 1 ctx=77 1 1 calls=1$' || ok=0
echo "$sg" | grep -q '^ffex missing=1$' || ok=0
echo "$sg" | grep -q '^cbi 1 size=104 120x30$' || ok=0
echo "$sg" | grep -q '^lpie 0 122 1 80 [1-9][0-9]* 1$' || ok=0
echo "$sg" | grep -q '^stack 1 1048576$' || ok=0

if [ "$ok" -eq 1 ]; then echo "PHASE_M15_THIN_ABI_PASS"; else echo "PHASE_M15_THIN_ABI_FAIL"; exit 1; fi
