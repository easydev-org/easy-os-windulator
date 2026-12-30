/* P4.3b real RPC/NDR probe (no midl): a hand-written -Oicf style interface.
 *
 * Interface RPCDEMO:
 *   long Add(long a, long b);                     -> returns a+b
 *   long Mul(long a, long b);                     -> returns a*b
 *   void Swap([in,out] long *a, [in,out] long *b)-> swaps through pointers
 *   long StrLen([in, string] wchar_t *s)          -> returns length
 *   long Sum3(long a, long b, long c)             -> third arg on the stack
 *
 * Format strings (exactly what MIDL -Oicf emits for this subset):
 *   NDR_PROC_HEADER { handle_type=0x32 (implicit primitive), Oi_flags=0,
 *                     proc_num, stack_size }
 *   handle description: none (implicit handle -> no extra bytes)
 *   NDR_PROC_PARTIAL_OIF_HEADER { const_client u16, const_server u16,
 *                                 Oi2Flags u8, number_of_params u8 }
 *   NDR_PARAM_OIF params[] { attr u16, stack_offset u16,
 *                            (IsBasetype: type_char u8) | (offset u16) }
 *   type format table (MIDL_STUB_DESC.pFormatTypes)
 *
 * The server registers the interface with RpcServerRegisterIf and runs
 * RpcServerListen on a thread; the client creates a binding with
 * RpcStringBindingComposeW/RpcBindingFromStringBindingW and calls the methods
 * through a vtable of NdrClientCall2(desc, fmt, handle, args...). */
#include <windows.h>
#include <rpc.h>
#include <rpcndr.h>
#include <stdio.h>
#include <string.h>

/* ---- format characters ---------------------------------------------------- */
#define FC_LONG 0x08
#define FC_RP   0x11
#define FC_C_WSTRING 0x25
#define FC_IN_PARAM 0x4d
#define FC_IN_PARAM_BASETYPE 0x4e
#define FC_IN_OUT_PARAM 0x50
#define FC_RETURN_PARAM_BASETYPE 0x53

/* PARAM_ATTRIBUTES bits */
#define A_IN 0x0008
#define A_OUT 0x0010
#define A_RET 0x0020
#define A_BASE 0x0040
#define A_SIMPLEREF 0x0100

/* type format table:
 *   0: FC_RP FC_C_WSTRING  (wchar_t* string, conformance count on wire)
 *   3: FC_LONG (return/out basetype target)
 */
static const unsigned char TYPES[] = { 0x11, 0x25, 0x00, 0x08, 0x00,
    /* 5: FC_CARRAY: fc=0x1b, align=2, elem_size=4, conformance FC_SHORT(0x06)+pad, elem FC_LONG */
    0x1b, 0x02, 0x04, 0x00, 0x06, 0x00, 0x00, 0x00, 0x08 };

/* Format layout (packed): NDR_PROC_HEADER 6 bytes (handle, Oi, proc u16,
 * stack u16) + NDR_PROC_PARTIAL_OIF_HEADER 6 bytes (const_c u16, const_s u16,
 * Oi2 u8, nparams u8) + NDR_PARAM_OIF 6 bytes each:
 *   attr u16, stack_offset u16, union u16 (basetype: fc + pad; other: type offset u16).
 * Helper macros for readable param rows. */
#define PROC_HDR(proc, stack, oi2, n) 0x32, 0x00, (proc)&0xff, ((proc)>>8)&0xff, (stack)&0xff, ((stack)>>8)&0xff, 0x10, 0x00, 0x10, 0x00, (oi2), (n)
#define P_BASE(attr, off, fc) (attr)&0xff, ((attr)>>8)&0xff, (off)&0xff, ((off)>>8)&0xff, (fc), 0x00
#define P_PTR(attr, off, toff) (attr)&0xff, ((attr)>>8)&0xff, (off)&0xff, ((off)>>8)&0xff, (toff)&0xff, ((toff)>>8)&0xff
/* proc 0: long Add(long a, long b)  rcx=a, rdx=b */
static const unsigned char FMT_ADD[] = {
    PROC_HDR(0, 0x18, 0x04, 3),
    P_BASE(A_RET | A_OUT | A_BASE, 0x00, FC_LONG),
    P_BASE(A_IN | A_BASE, 0x08, FC_LONG),
    P_BASE(A_IN | A_BASE, 0x10, FC_LONG),
};
/* proc 1: long Mul(long a, long b) */
static const unsigned char FMT_MUL[] = {
    PROC_HDR(1, 0x18, 0x04, 3),
    P_BASE(A_RET | A_OUT | A_BASE, 0x00, FC_LONG),
    P_BASE(A_IN | A_BASE, 0x08, FC_LONG),
    P_BASE(A_IN | A_BASE, 0x10, FC_LONG),
};
/* proc 2: void Swap([in,out] long *a, [in,out] long *b): type offset 3 = FC_RP FC_LONG */
static const unsigned char FMT_SWAP[] = {
    PROC_HDR(2, 0x10, 0x00, 2),
    P_PTR(A_IN | A_OUT | A_SIMPLEREF, 0x00, 3),
    P_PTR(A_IN | A_OUT | A_SIMPLEREF, 0x08, 3),
};
/* proc 3: long StrLen([in, string] wchar_t *s): type offset 0 = FC_RP FC_C_WSTRING */
static const unsigned char FMT_STRLEN[] = {
    PROC_HDR(3, 0x10, 0x04, 2),
    P_BASE(A_RET | A_OUT | A_BASE, 0x00, FC_LONG),
    P_PTR(A_IN, 0x08, 0),
};
/* proc 4: long Sum3(long a, long b, long c)  rcx,rdx,r8 */
static const unsigned char FMT_SUM3[] = {
    PROC_HDR(4, 0x20, 0x04, 4),
    P_BASE(A_RET | A_OUT | A_BASE, 0x00, FC_LONG),
    P_BASE(A_IN | A_BASE, 0x08, FC_LONG),
    P_BASE(A_IN | A_BASE, 0x10, FC_LONG),
    P_BASE(A_IN | A_BASE, 0x18, FC_LONG),
    /* NOTE: stack_size 0x20 = 8 (return slot) + 3 args (24): 4 params total */
};

/* proc 5: long SumArray([in, size_is(count)] long *arr, [in] long count)
 *   type format at offset 6: FC_CARRAY 0x1b, align 0, elem size 4, 0, 0, 0, 0, FC_LONG
 *   (the conformance descriptor bytes are skipped by our parser; count is the
 *   next [in] long param). */
static const unsigned char FMT_SUMARRAY[] = {
    PROC_HDR(5, 0x18, 0x04, 3),
    P_BASE(A_RET | A_OUT | A_BASE, 0x00, FC_LONG),
    P_PTR(A_IN, 0x08, 5),                 /* arr: FC_CARRAY FC_LONG (type offset 5) */
    P_BASE(A_IN | A_BASE, 0x10, FC_LONG), /* count */
};

static const unsigned char PROC_STRING[] = {
    0 /* FMT_ADD filled at runtime: concatenated below */
};
/* concatenated proc format string with offsets table */
static unsigned char PROCS[512];
static unsigned short OFFS[6];
static void build_procs(void) {
    int n = 0;
#define APPEND(arr) do { OFFS[(&arr == &FMT_ADD)?0:0] = 0; } while (0)
    (void)n;
    OFFS[0] = 0; memcpy(PROCS + 0, FMT_ADD, sizeof FMT_ADD);
    OFFS[1] = sizeof FMT_ADD; memcpy(PROCS + OFFS[1], FMT_MUL, sizeof FMT_MUL);
    OFFS[2] = OFFS[1] + sizeof FMT_MUL; memcpy(PROCS + OFFS[2], FMT_SWAP, sizeof FMT_SWAP);
    OFFS[3] = OFFS[2] + sizeof FMT_SWAP; memcpy(PROCS + OFFS[3], FMT_STRLEN, sizeof FMT_STRLEN);
    OFFS[4] = OFFS[3] + sizeof FMT_STRLEN; memcpy(PROCS + OFFS[4], FMT_SUM3, sizeof FMT_SUM3);
    OFFS[5] = OFFS[4] + sizeof FMT_SUM3; memcpy(PROCS + OFFS[5], FMT_SUMARRAY, sizeof FMT_SUMARRAY);
}

/* ---- server routines -------------------------------------------------------- */
static long srv_add(long a, long b) { return a + b; }
static long srv_mul(long a, long b) { return a * b; }
static void srv_swap(long *a, long *b) { long t = *a; *a = *b; *b = t; }
static long srv_strlen(wchar_t *s) { return (long)wcslen(s); }
static long srv_sum3(long a, long b, long c) { return a + b + c; }
static long srv_sumarray(long *arr, long count) { long s = 0; for (long i = 0; i < count; i++) s += arr[i]; return s; }

static void *g_dispatch[] = { (void*)srv_add, (void*)srv_mul, (void*)srv_swap, (void*)srv_strlen, (void*)srv_sum3, (void*)srv_sumarray };
static MIDL_STUB_DESC g_desc;
static MIDL_SERVER_INFO g_server_info;
static RPC_SERVER_INTERFACE g_iface;

static int g_server_ready = 0, g_stop = 0;
static DWORD WINAPI listen_thread(LPVOID p) {
    (void)p;
    g_server_ready = 1;
    RpcServerListen(1, 20, 0);
    return 0;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    build_procs();
    /* Build the RPC_SERVER_INTERFACE (same layout MIDL generates). */
    memset(&g_desc, 0, sizeof g_desc);
    g_desc.RpcInterfaceInformation = &g_iface;
    g_desc.pFormatTypes = TYPES;
    g_desc.Version = 0x20000; /* -Oicf */
    g_desc.MIDLVersion = 0x500;
    memset(&g_server_info, 0, sizeof g_server_info);
    g_server_info.pStubDesc = &g_desc;
    g_server_info.DispatchTable = (const SERVER_ROUTINE*)g_dispatch;
    g_server_info.ProcString = PROCS;
    g_server_info.FmtStringOffset = OFFS;
    g_server_info.ThunkTable = NULL;
    memset(&g_iface, 0, sizeof g_iface);
    g_iface.Length = sizeof g_iface;
    g_iface.InterfaceId.SyntaxGUID.Data1 = 0x12345678;
    g_iface.InterpreterInfo = &g_server_info;
    /* register + endpoint */
    RPC_STATUS st = RpcServerUseProtseqEpW(L"ncalrpc", 20, L"rpc2demo", NULL);
    RPC_STATUS sr = RpcServerRegisterIf(&g_iface, NULL, NULL);
    printf("server protseq=%ld register=%ld\n", (long)st, (long)sr);
    HANDLE th = CreateThread(NULL, 0, listen_thread, NULL, 0, NULL);
    for (int i = 0; i < 200 && !g_server_ready; i++) Sleep(5);
    Sleep(100); /* let the listener bind */
    /* client binding */
    RPC_WSTR binding_str = NULL;
    RPC_STATUS c1 = RpcStringBindingComposeW(NULL, L"ncalrpc", NULL, L"rpc2demo", NULL, &binding_str);
    RPC_BINDING_HANDLE bh = NULL;
    RPC_STATUS c2 = RpcBindingFromStringBindingW(binding_str, &bh);
    printf("client compose=%ld binding=%ld handle=%d\n", (long)c1, (long)c2, bh != NULL);
    /* implicit primitive handle: NdrClientCall2(desc, fmt, args...) */
    g_desc.IMPLICIT_HANDLE_INFO.pPrimitiveHandle = &bh;
    /* client calls: the "stub" is just NdrClientCall2(desc, fmt, handle, args...) */
    long add = (long)NdrClientCall2(&g_desc, FMT_ADD, 20, 22).Simple;
    long mul = (long)NdrClientCall2(&g_desc, FMT_MUL, 6, 7).Simple;
    long a = 10, b = 20;
    NdrClientCall2(&g_desc, FMT_SWAP, &a, &b);
    long sl = (long)NdrClientCall2(&g_desc, FMT_STRLEN, L"hello").Simple;
    long s3 = (long)NdrClientCall2(&g_desc, FMT_SUM3, 100, 20, 3).Simple;
    long arr[4] = { 5, 10, 15, 20 };
    long sa = (long)NdrClientCall2(&g_desc, FMT_SUMARRAY, arr, 4).Simple;
    printf("add=%ld mul=%ld swap=%ld/%ld strlen=%ld sum3=%ld sumarray=%ld\n", add, mul, a, b, sl, s3, sa);
    RpcMgmtStopServerListening(NULL);
    WaitForSingleObject(th, 2000); CloseHandle(th);
    printf("listen_stopped=%d\n", RpcMgmtIsServerListening(NULL));
    return (add == 42 && mul == 42 && a == 20 && b == 10 && sl == 5 && s3 == 123 && sa == 50) ? 0 : 1;
}
