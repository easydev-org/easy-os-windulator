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
    HRESULT ha = (hs && pGAF) ? pGAF(hs, &IID_Comp, &fac) : E_FAIL;
    printf("winrt hstring=%08lx raw=1:%d activate=%08lx null=%d\n", (unsigned long)hc,
           raw && wcscmp(raw, L"Windows.UI.Composition.Compositor") == 0, (unsigned long)ha, fac == NULL);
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
    printf("wintrust=%08lx\n", (unsigned long)vt);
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
