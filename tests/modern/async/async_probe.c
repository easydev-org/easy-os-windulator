/* P3.7 async/threadpool/IOCP probe: threadpool work runs on another thread;
 * threadpool timer fires; TrySubmitThreadpoolCallback; QueueUserWorkItem;
 * retired wait (RegisterWaitForSingleObject -> callback on event);
 * timer queue timer; overlapped file ReadFile associated with an IOCP ->
 * GetQueuedCompletionStatus returns the completion packet with bytes + key,
 * GetOverlappedResult reports transferred bytes. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static volatile LONG work_ran = 0, timer_ran = 0, cbfn_ran = 0, qwi_ran = 0, wait_ran = 0, tq_ran = 0;
static volatile LONG work_tid = 0;
static HANDLE g_ev;
static VOID CALLBACK work_cb(PTP_CALLBACK_INSTANCE i, PVOID ctx, PTP_WORK w) { (void)i;(void)ctx;(void)w; InterlockedExchange(&work_tid, (LONG)GetCurrentThreadId()); InterlockedIncrement(&work_ran); }
static VOID CALLBACK timer_cb(PTP_CALLBACK_INSTANCE i, PVOID ctx, PTP_TIMER t) { (void)i;(void)ctx;(void)t; InterlockedIncrement(&timer_ran); }
static VOID CALLBACK cbfn(PTP_CALLBACK_INSTANCE i, PVOID ctx) { (void)i;(void)ctx; InterlockedIncrement(&cbfn_ran); }
static DWORD WINAPI qwi_cb(PVOID ctx) { (void)ctx; InterlockedIncrement(&qwi_ran); return 0; }
static VOID CALLBACK wait_cb(PVOID ctx, BOOLEAN timed_out) { (void)ctx;(void)timed_out; InterlockedIncrement(&wait_ran); }
static VOID CALLBACK tq_cb(PVOID ctx, BOOLEAN timed_out) { (void)ctx;(void)timed_out; InterlockedIncrement(&tq_ran); }

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    DWORD main_tid = GetCurrentThreadId();
    /* --- threadpool work --- */
    PTP_WORK w = CreateThreadpoolWork(work_cb, NULL, NULL);
    SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    CloseThreadpoolWork(w);
    printf("work ran=%ld other_thread=%d\n", (long)work_ran, work_tid != 0 && (DWORD)work_tid != main_tid);
    /* --- threadpool timer (fires after 10ms) --- */
    PTP_TIMER t = CreateThreadpoolTimer(timer_cb, NULL, NULL);
    LARGE_INTEGER due; due.QuadPart = 10;
    SetThreadpoolTimer(t, &due, 0, 0);
    for (int i = 0; i < 100 && timer_ran == 0; i++) Sleep(5);
    WaitForThreadpoolTimerCallbacks(t, TRUE);
    CloseThreadpoolTimer(t);
    printf("timer ran=%ld\n", (long)timer_ran);
    /* --- TrySubmitThreadpoolCallback + QueueUserWorkItem --- */
    TrySubmitThreadpoolCallback(cbfn, NULL, NULL);
    QueueUserWorkItem(qwi_cb, NULL, 0);
    for (int i = 0; i < 100 && (cbfn_ran == 0 || qwi_ran == 0); i++) Sleep(5);
    printf("callbacks cb=%ld qwi=%ld\n", (long)cbfn_ran, (long)qwi_ran);
    /* --- RegisterWaitForSingleObject --- */
    g_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    HANDLE reg = NULL;
    RegisterWaitForSingleObject(&reg, g_ev, wait_cb, NULL, 500, 0);
    SetEvent(g_ev);
    for (int i = 0; i < 100 && wait_ran == 0; i++) Sleep(5);
    UnregisterWaitEx(reg, NULL);
    CloseHandle(g_ev);
    printf("wait ran=%ld\n", (long)wait_ran);
    /* --- timer queue --- */
    HANDLE tq = CreateTimerQueue(); HANDLE tqh = NULL;
    CreateTimerQueueTimer(&tqh, tq, tq_cb, NULL, 5, 0, 0);
    for (int i = 0; i < 100 && tq_ran == 0; i++) Sleep(5);
    DeleteTimerQueueTimer(tq, tqh, NULL);
    printf("timerqueue ran=%ld\n", (long)tq_ran);
    /* --- IOCP + overlapped file read --- */
    wchar_t path[MAX_PATH]; GetTempPathW(MAX_PATH, path); wcscat(path, L"p3async.txt");
    HANDLE fw = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    DWORD wr = 0; WriteFile(fw, "hello-async", 11, &wr, NULL); CloseHandle(fw);
    HANDLE f = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    HANDLE port = CreateIoCompletionPort(f, NULL, 0x42, 0);
    char buf[32]; memset(buf, 0, sizeof buf);
    OVERLAPPED ov; memset(&ov, 0, sizeof ov);
    DWORD got = 0;
    BOOL rr = ReadFile(f, buf, 11, NULL, &ov);
    DWORD last = GetLastError();
    DWORD bytes = 0; ULONG_PTR key = 0; LPOVERLAPPED pov = NULL;
    BOOL gq = GetQueuedCompletionStatus(port, &bytes, &key, &pov, 2000);
    DWORD xfer = 0; BOOL gr = GetOverlappedResult(f, &ov, &xfer, FALSE);
    printf("iocp port=%d read=%d last=%lu gq=%d key=%llu bytes=%lu pov=%d gr=%d xfer=%lu data=%s\n",
           port != NULL, rr, (unsigned long)last, gq, (unsigned long long)key, (unsigned long)bytes,
           pov == &ov, gr, (unsigned long)xfer, buf);
    CloseHandle(f); CloseHandle(port); DeleteFileW(path);
    return 0;
}
