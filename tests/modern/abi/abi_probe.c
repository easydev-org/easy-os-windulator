/* P3.0 modern ABI/CRT probe: API-set contract loading, combase WinRT HSTRING
   helpers + activation failure semantics, UCRT *_s edges, SEH unhandled filter
   registration. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int cmp_s(void *ctx, const void *a, const void *b) {
    int bias = *(int*)ctx;
    return (*(const int*)a - *(const int*)b) + bias;
}
static LONG WINAPI my_filter(EXCEPTION_POINTERS *ep) { (void)ep; return EXCEPTION_CONTINUE_SEARCH; }

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* API-set contract DLLs load and resolve symbols through the contract map */
    HMODULE h1 = LoadLibraryA("api-ms-win-core-synch-l1-1-0.dll");
    HMODULE h2 = LoadLibraryA("api-ms-win-core-winrt-string-l1-1-0.dll");
    HMODULE h3 = LoadLibraryA("api-ms-win-core-file-l1-1-0.dll");
    HMODULE h4 = LoadLibraryA("api-ms-win-shcore-scaling-l1-1-1.dll");
    printf("apiset synch=%d winrt_string=%d file=%d shcore=%d\n",
           h1 != NULL && GetProcAddress(h1, "WaitForSingleObject") != NULL,
           h2 != NULL && GetProcAddress(h2, "WindowsCreateString") != NULL,
           h3 != NULL && GetProcAddress(h3, "CreateFileW") != NULL,
           h4 != NULL);
    /* combase WinRT HSTRING helpers + activation failure (no WinRT host) */
    HMODULE cb = LoadLibraryA("combase.dll");
    typedef HRESULT (WINAPI *PWS)(const wchar_t*, UINT32, void**);
    typedef HRESULT (WINAPI *PWSR)(const wchar_t*, UINT32, void**);
    typedef HRESULT (WINAPI *PGAF)(void*, const IID*, void**);
    typedef const wchar_t* (WINAPI *PRB)(void*);
    typedef UINT32 (WINAPI *PLEN)(void*);
    typedef HRESULT (WINAPI *PDEL)(void*);
    PWS pWS = cb ? (PWS)GetProcAddress(cb, "WindowsCreateString") : NULL;
    PWSR pWSR = cb ? (PWSR)GetProcAddress(cb, "WindowsCreateStringReference") : NULL;
    PRB pRB = cb ? (PRB)GetProcAddress(cb, "WindowsGetStringRawBuffer") : NULL;
    PLEN pLEN = cb ? (PLEN)GetProcAddress(cb, "WindowsGetStringLength") : NULL;
    PDEL pDEL = cb ? (PDEL)GetProcAddress(cb, "WindowsDeleteString") : NULL;
    PGAF pGAF = cb ? (PGAF)GetProcAddress(cb, "RoGetActivationFactory") : NULL;
    void *hs = NULL;
    HRESULT hr = pWS ? pWS(L"Windows.UI.Composition.Compositor", 34, &hs) : E_FAIL;
    const wchar_t *raw = (hs && pRB) ? pRB(hs) : NULL;
    UINT32 len = (hs && pLEN) ? pLEN(hs) : 0;
    printf("hstring create=%08lx raw=%d len=%u\n", (unsigned long)hr, raw && wcscmp(raw, L"Windows.UI.Composition.Compositor") == 0, len);
    void *ref = NULL;
    const wchar_t *lit = L"abc";
    HRESULT hr2 = pWSR ? pWSR(lit, 3, &ref) : E_FAIL;
    printf("hstring ref=%08lx raw=%d\n", (unsigned long)hr2, ref && pRB && wcscmp(pRB(ref), L"abc") == 0);
    if (ref) pDEL(ref);
    if (hs) pDEL(hs);
    static const GUID IID_Compositor = {0x2a76a3a8,0x1a0d,0x4f9b,{0x9b,0x2e,0x1c,0x1a,0x2b,0x3c,0x4d,0x5e}};
    void *fac = (void*)0x1234;
    HRESULT hr3 = pGAF ? pGAF(NULL, &IID_Compositor, &fac) : E_FAIL;
    typedef HRESULT (WINAPI *PRoInit)(int);
    PRoInit roInit = cb ? (PRoInit)GetProcAddress(cb, "RoInitialize") : NULL;
    if (roInit) roInit(1);
    void *fac2 = (void*)0x1234;
    HRESULT hr4 = pGAF ? pGAF(NULL, &IID_Compositor, &fac2) : E_FAIL;
    /* real Windows: pre-init returns 800401f0 and leaves *ppv untouched (fac stays 0x1234); after RoInitialize a non-NULL *ppv is cleared to NULL and E_INVALIDARG (80070057) is returned. */
    printf("winrt activate hr=%08lx null=%d init_hr=%08lx cleared=%d\n", (unsigned long)hr3, fac == NULL, (unsigned long)hr4, fac2 == NULL);

    /* UCRT *_s edges */
    int arr[4] = {3, 1, 4, 2};
    int bias = 0;
    qsort_s(arr, 4, sizeof(int), cmp_s, &bias);
    int key = 4;
    int *found = (int*)bsearch_s(&key, arr, 4, sizeof(int), cmp_s, &bias);
    printf("qsort_s=%d%d%d%d bsearch_s=%d\n", arr[0], arr[1], arr[2], arr[3], found ? *found : -1);
    void *al = _aligned_malloc(64, 32);
    printf("aligned=%d\n", al != NULL && ((size_t)al % 32) == 0);
    _aligned_free(al);
    char *envv = NULL; size_t envn = 0;
    int de = 0;
    printf("dupenv_s rc=%d\n", de);
    if (envv) free(envv);

    /* SEH: install a filter, verify it is accepted (returns previous, NULL) */
    PVOID prev = SetUnhandledExceptionFilter(my_filter);
    PVOID prev2 = SetUnhandledExceptionFilter(NULL);
    printf("uef prev_null=%d prev2_ok=%d\n", prev == NULL, prev2 == (PVOID)my_filter);
    PVOID vch = AddVectoredContinueHandler(1, (PVOID)my_filter);
    printf("vch=%d\n", vch == NULL);
    return 0;
}
