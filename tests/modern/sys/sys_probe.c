/* P3.12 packaging/WinRT-stub/system probe: WinRT activation fails cleanly
 * (REGDB_E_CLASSNOTREG); package identity APIs report
 * APPMODEL_ERROR_NO_PACKAGE; WinVerifyTrust on unsigned file returns
 * TRUST_E_NOSIGNATURE; GetVersionExW 10.0.19045; GetSystemInfo /
 * GlobalMemoryStatusEx / GetComputerNameExW / IsWow64Process2;
 * AddDllDirectory; CreateProcessW cmd /c exit 7 -> exit code 7. */
#include <windows.h>
#include <wintrust.h>
#include <softpub.h>
#include <stdio.h>
#include <string.h>

typedef struct HSTRING__ *HSTRING;
typedef HRESULT (WINAPI *PWindowsCreateString)(const wchar_t*, UINT32, HSTRING*);
typedef const wchar_t* (WINAPI *PGetRaw)(HSTRING, UINT32*);
typedef HRESULT (WINAPI *PRoGetActivationFactory)(HSTRING, REFIID, void**);
typedef HRESULT (WINAPI *PWindowsDeleteString)(HSTRING);

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE cb = LoadLibraryA("combase.dll");
    PWindowsCreateString pWS = cb ? (PWindowsCreateString)GetProcAddress(cb, "WindowsCreateString") : NULL;
    PGetRaw pRaw = cb ? (PGetRaw)GetProcAddress(cb, "WindowsGetStringRawBuffer") : NULL;
    PWindowsDeleteString pDel = cb ? (PWindowsDeleteString)GetProcAddress(cb, "WindowsDeleteString") : NULL;
    PRoGetActivationFactory pGAF = cb ? (PRoGetActivationFactory)GetProcAddress(cb, "RoGetActivationFactory") : NULL;
    HSTRING hs = NULL;
    HRESULT hc = pWS ? pWS(L"Windows.UI.Composition.Compositor", 34, &hs) : E_FAIL;
    const wchar_t *raw = (hs && pRaw) ? pRaw(hs, NULL) : NULL;
    static const IID IID_Comp = {0x2a76a3a8,0x1a0d,0x4f9b,{0x9b,0x2e,0x1c,0x1a,0x2b,0x3c,0x4d,0x5e}};
    void *fac = (void*)0x1234;
    /* real Windows: RoGetActivationFactory before RoInitialize -> CO_E_NOTINITIALIZED 0x800401f0 */
    HRESULT ha0 = (hs && pGAF) ? pGAF(hs, &IID_Comp, &fac) : E_FAIL;
    typedef HRESULT (WINAPI *PRoInitialize)(int);
    PRoInitialize pRoInit = cb ? (PRoInitialize)GetProcAddress(cb, "RoInitialize") : NULL;
    HRESULT hri = pRoInit ? pRoInit(1) : E_FAIL;
    fac = (void*)0x1234;
    HRESULT ha = (hs && pGAF) ? pGAF(hs, &IID_Comp, &fac) : E_FAIL;
    printf("winrt hstring=%08lx raw=1:%d activate=%08lx null=%d noinit=%08lx roinit=%08lx\n", (unsigned long)hc,
           raw && wcscmp(raw, L"Windows.UI.Composition.Compositor") == 0, (unsigned long)ha, fac == NULL, (unsigned long)ha0, (unsigned long)hri);
    if (hs && pDel) pDel(hs);
    UINT32 plen = 0;
    LONG pr = GetCurrentPackageFullName(&plen, NULL);
    wchar_t fam[64]; UINT32 flen = 64; memset(fam, 0, sizeof fam);
    LONG fr = GetPackageFamilyName(GetCurrentProcess(), &flen, fam);
    wchar_t aumid[64]; UINT32 alen = 64; memset(aumid, 0, sizeof aumid);
    LONG ar = GetCurrentApplicationUserModelId(&alen, aumid);
    printf("package full=%ld family=%ld aumid=%ld\n", pr, fr, ar);
    wchar_t tmp[MAX_PATH]; GetTempPathW(MAX_PATH, tmp); wcscat(tmp, L"p3unsigned.txt");
    HANDLE f = CreateFileW(tmp, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD w = 0; WriteFile(f, "unsigned", 8, &w, NULL); CloseHandle(f);
    WINTRUST_FILE_INFO fi; memset(&fi, 0, sizeof fi); fi.cbStruct = sizeof fi; fi.pcwszFilePath = tmp;
    GUID action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    WINTRUST_DATA wd; memset(&wd, 0, sizeof wd); wd.cbStruct = sizeof wd; wd.dwUIChoice = WTD_UI_NONE;
    wd.fdwRevocationChecks = WTD_REVOKE_NONE; wd.dwUnionChoice = WTD_CHOICE_FILE; wd.pFile = &fi; wd.dwStateAction = WTD_STATEACTION_VERIFY;
    LONG vt = WinVerifyTrust(NULL, &action, &wd);
    wd.dwStateAction = WTD_STATEACTION_CLOSE; WinVerifyTrust(NULL, &action, &wd);
    DeleteFileW(tmp);
    wchar_t tmp2[MAX_PATH]; GetTempPathW(MAX_PATH, tmp2); wcscat(tmp2, L"p3notpe.txt");
    HANDLE f2 = CreateFileW(tmp2, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL); DWORD w2 = 0; WriteFile(f2, "plain text", 10, &w2, NULL); CloseHandle(f2);
    WINTRUST_FILE_INFO fi2; memset(&fi2, 0, sizeof fi2); fi2.cbStruct = sizeof fi2; fi2.pcwszFilePath = tmp2;
    WINTRUST_DATA wd2; memset(&wd2, 0, sizeof wd2); wd2.cbStruct = sizeof wd2; wd2.dwUIChoice = WTD_UI_NONE;
    wd2.fdwRevocationChecks = WTD_REVOKE_NONE; wd2.dwUnionChoice = WTD_CHOICE_FILE; wd2.pFile = &fi2; wd2.dwStateAction = WTD_STATEACTION_VERIFY;
    LONG vt2 = WinVerifyTrust(NULL, &action, &wd2);
    wd2.dwStateAction = WTD_STATEACTION_CLOSE; WinVerifyTrust(NULL, &action, &wd2);
    DeleteFileW(tmp2);
    /* own image: PE without an embedded signature -> TRUST_E_NOSIGNATURE 800b0100 */
    /* own image (argv[0]): PE without an embedded signature -> 800b0100 */
    wchar_t self[MAX_PATH]; MultiByteToWideChar(CP_ACP, 0, argv[0], -1, self, MAX_PATH);
    WINTRUST_FILE_INFO fis; memset(&fis, 0, sizeof fis); fis.cbStruct = sizeof fis; fis.pcwszFilePath = self;
    WINTRUST_DATA wds; memset(&wds, 0, sizeof wds); wds.cbStruct = sizeof wds; wds.dwUIChoice = WTD_UI_NONE;
    wds.fdwRevocationChecks = WTD_REVOKE_NONE; wds.dwUnionChoice = WTD_CHOICE_FILE; wds.pFile = &fis; wds.dwStateAction = WTD_STATEACTION_VERIFY;
    LONG vts = WinVerifyTrust(NULL, &action, &wds);
    wds.dwStateAction = WTD_STATEACTION_CLOSE; WinVerifyTrust(NULL, &action, &wds);
    printf("wintrust=%08lx notpe=%08lx\n", (unsigned long)vts, (unsigned long)vt2);
    OSVERSIONINFOW vi; memset(&vi, 0, sizeof vi); vi.dwOSVersionInfoSize = sizeof vi;
    BOOL gv = GetVersionExW(&vi);
    printf("version=%lu.%lu.%lu ok=%d\n", (unsigned long)vi.dwMajorVersion, (unsigned long)vi.dwMinorVersion, (unsigned long)vi.dwBuildNumber, gv);
    SYSTEM_INFO si; GetSystemInfo(&si);
    MEMORYSTATUSEX ms; memset(&ms, 0, sizeof ms); ms.dwLength = sizeof ms; GlobalMemoryStatusEx(&ms);
    wchar_t cn[64]; DWORD cnlen = 64; memset(cn, 0, sizeof cn); BOOL gcn = GetComputerNameExW(ComputerNameNetBIOS, cn, &cnlen);
    USHORT pm = 0, nm = 0; BOOL w64 = IsWow64Process2(GetCurrentProcess(), &pm, &nm);
    printf("sysinfo arch=%u procs=%lu mem=%lluMB computername_ok=%d wow64=%d native=%u\n", si.wProcessorArchitecture,
           (unsigned long)si.dwNumberOfProcessors, (unsigned long long)(ms.ullTotalPhys >> 20), gcn, w64, (unsigned)nm);
    wchar_t dllpath[MAX_PATH]; GetTempPathW(MAX_PATH, dllpath);
    DLL_DIRECTORY_COOKIE ck = AddDllDirectory(dllpath);
    printf("dll_directory_ok=%d\n", ck != NULL);
    STARTUPINFOW su; memset(&su, 0, sizeof su); su.cb = sizeof su;
    PROCESS_INFORMATION pi; memset(&pi, 0, sizeof pi);
    wchar_t cmd[512] = L""; if (argc > 1) MultiByteToWideChar(CP_ACP, 0, argv[1], -1, cmd, 512);
    BOOL cp = cmd[0] ? CreateProcessW(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &su, &pi) : FALSE;
    DWORD ec = 0;
    if (cp) { WaitForSingleObject(pi.hProcess, 5000); GetExitCodeProcess(pi.hProcess, &ec); CloseHandle(pi.hProcess); CloseHandle(pi.hThread); }
    printf("child created=%d exit=%lu\n", cp, (unsigned long)ec);
    return 0;
}
