/* P5.7 AppContainer probe: token AppContainer state (TokenIsAppContainer,
   TokenAppContainerSid, TokenCapabilities), CreateRestrictedToken,
   CreateAppContainerProfile / DeriveAppContainerSidFromAppContainerSid. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef BOOL (WINAPI *PFN_GetTokenInformation)(HANDLE, int, void*, DWORD, DWORD*);
typedef BOOL (WINAPI *PFN_CreateRestrictedToken)(HANDLE, DWORD, DWORD, void*, DWORD, void*, DWORD, void*, HANDLE*);
typedef HRESULT (WINAPI *PFN_CreateAppContainerProfile)(LPCWSTR, LPCWSTR, LPCWSTR, void*, DWORD, void**);
typedef HRESULT (WINAPI *PFN_DeriveAppContainerSid)(void*, DWORD, void*, void**);

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HMODULE adv = LoadLibraryA("advapi32.dll");
    PFN_GetTokenInformation gti = (PFN_GetTokenInformation)GetProcAddress(adv, "GetTokenInformation");
    PFN_CreateRestrictedToken crt = (PFN_CreateRestrictedToken)GetProcAddress(adv, "CreateRestrictedToken");
    PFN_CreateAppContainerProfile cap = (PFN_CreateAppContainerProfile)GetProcAddress(adv, "CreateAppContainerProfile");
    PFN_DeriveAppContainerSid dsi = (PFN_DeriveAppContainerSid)GetProcAddress(adv, "DeriveAppContainerSidFromAppContainerSid");
    printf("advapi proc=%d/%d/%d/%d\n", gti != 0, crt != 0, cap != 0, dsi != 0);
    HANDLE tok = NULL;
    BOOL ot = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok);
    printf("open-token ok=%d\n", ot && tok != NULL);
    if (!tok) return 1;
    DWORD len = 0;
    DWORD isac = 0xdeadbeef;
    BOOL g1 = gti(tok, 29 /* TokenIsAppContainer */, &isac, 4, &len);
    printf("is-appcontainer ok=%d val=%lu\n", g1, (unsigned long)isac);
    unsigned char sidbuf[64]; memset(sidbuf, 0, sizeof sidbuf); len = 0;
    BOOL g2 = gti(tok, 31 /* TokenAppContainerSid */, sidbuf, sizeof sidbuf, &len);
    void *sid = *(void**)sidbuf;
    int sid_valid = 0;
    if (sid) { unsigned char *s = (unsigned char*)sid; sid_valid = (s[0] == 1 && s[1] >= 2); }
    printf("appcontainer-sid ok=%d valid=%d len=%lu\n", g2, sid_valid, (unsigned long)len);
    len = 0;
    BOOL g3 = gti(tok, 30 /* TokenCapabilities */, sidbuf, sizeof sidbuf, &len);
    printf("capabilities ok=%d len=%lu\n", g3, (unsigned long)len);
    HANDLE newtok = NULL;
    BOOL r = crt(tok, 0, 0, NULL, 0, NULL, 0, NULL, &newtok);
    printf("create-restricted-token ok=%d tok=%d\n", r, newtok != NULL);
    void *psid = NULL;
    HRESULT h1 = cap(L"Windulator.Test", L"Windulator Test", L"test profile", NULL, 0, &psid);
    printf("create-profile hr=%08lx sid=%d\n", (unsigned long)h1, psid != NULL);
    void *dsid = NULL;
    HRESULT h2 = psid ? dsi(psid, 0, NULL, &dsid) : E_FAIL;
    printf("derive-sid hr=%08lx sid=%d\n", (unsigned long)h2, dsid != NULL);
    return 0;
}
