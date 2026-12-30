/* P5.6 system-model probe: token queries (TokenElevation, TokenElevationType,
 * TokenUser SID S-1-5-21-...-1001, TokenGroups Everyone+Administrators,
 * TokenIntegrityLevel S-1-16-8192, TokenSessionId, TokenType), Job object
 * (CreateJobObjectW, AssignProcessToJobObject, QueryInformationJobObject
 * BasicProcessIdList), and SCM service enumeration (OpenSCManagerW /
 * EnumServicesStatusExW returning at least one service entry). */
#include <windows.h>
#include <stdio.h>
#include <string.h>
static const wchar_t *SIDSTR(const PSID s) {
    static wchar_t buf[128];
    if (!s) { buf[0] = 0; return buf; }
    int n = swprintf(buf, 128, L"S-%u-%u", 1, (unsigned)((unsigned char*)s)[7]);
    UCHAR cnt = ((UCHAR*)s)[1];
    for (int i = 0; i < cnt; i++) { DWORD *sub = GetSidSubAuthority((PSID)s, i); n += swprintf(buf + n, 128 - n, L"-%lu", (unsigned long)*sub); }
    return buf;
}
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    HANDLE tok = NULL;
    BOOL ot = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok);
    DWORD v = 0, rl = 0;
    GetTokenInformation(tok, TokenElevation, &v, sizeof v, &rl);
    int elev = (int)v;
    GetTokenInformation(tok, TokenElevationType, &v, sizeof v, &rl);
    int etype = (int)v;
    GetTokenInformation(tok, TokenSessionId, &v, sizeof v, &rl);
    int sess = (int)v;
    GetTokenInformation(tok, TokenType, &v, sizeof v, &rl);
    int ttype = (int)v;
    unsigned char ubuf[256]; memset(ubuf, 0, sizeof ubuf);
    BOOL gu = GetTokenInformation(tok, TokenUser, ubuf, sizeof ubuf, &rl);
    PSID usid = gu ? ((TOKEN_USER*)ubuf)->User.Sid : NULL;
    unsigned char gbuf[512]; memset(gbuf, 0, sizeof gbuf);
    BOOL gg = GetTokenInformation(tok, TokenGroups, gbuf, sizeof gbuf, &rl);
    DWORD gcount = gg ? ((TOKEN_GROUPS*)gbuf)->GroupCount : 0;
    int has_everyone = 0, has_admin = 0;
    for (DWORD i = 0; i < gcount; i++) {
        PSID s = ((TOKEN_GROUPS*)gbuf)->Groups[i].Sid;
        if (EqualSid(s, (PSID)"\x01\x01\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00")) has_everyone = 1;
        if (GetSidSubAuthorityCount(s) && *GetSidSubAuthorityCount(s) == 2 && *GetSidSubAuthority(s, 0) == 32 && *GetSidSubAuthority(s, 1) == 544) has_admin = 1;
    }
    unsigned char ibuf[128]; memset(ibuf, 0, sizeof ibuf);
    BOOL gi = GetTokenInformation(tok, TokenIntegrityLevel, ibuf, sizeof ibuf, &rl);
    PSID ilsid = gi ? ((TOKEN_MANDATORY_LABEL*)ibuf)->Label.Sid : NULL;
    printf("token open=%d elev=%d type=%d sess=%d ttype=%d user=%ls groups=%lu everyone=%d admin=%d il=%ls\n",
           ot != 0, elev, etype, sess, ttype, SIDSTR(usid), (unsigned long)gcount, has_everyone, has_admin, SIDSTR(ilsid));
    CloseHandle(tok);
    /* --- Job object --- */
    HANDLE job = CreateJobObjectW(NULL, NULL);
    BOOL as = job ? AssignProcessToJobObject(job, GetCurrentProcess()) : FALSE;
    JOBOBJECT_BASIC_PROCESS_ID_LIST ids; memset(&ids, 0, sizeof ids);
    DWORD jr = 0;
    BOOL q = job ? QueryInformationJobObject(job, JobObjectBasicProcessIdList, &ids, sizeof ids, &jr) : FALSE;
    printf("job handle=%d assign=%d query=%d count=%lu pid_ok=%d\n", job != NULL, as != 0, q != 0,
           (unsigned long)ids.NumberOfProcessIdsInList,
           ids.NumberOfProcessIdsInList > 0 && ids.ProcessIdList[0] == GetCurrentProcessId());
    if (job) CloseHandle(job);
    /* --- SCM service enumeration --- */
    SC_HANDLE scm = OpenSCManagerW(NULL, NULL, SC_MANAGER_ENUMERATE_SERVICE);
    ENUM_SERVICE_STATUS_PROCESSW svcs[64]; DWORD needed = 0, count = 0, resume = 0;
    BOOL es = scm ? EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, (LPBYTE)svcs, sizeof svcs, &needed, &count, &resume, NULL) : FALSE;
    printf("scm open=%d enum=%d count=%lu first=%ls\n", scm != NULL, es != 0, (unsigned long)count, count ? svcs[0].lpServiceName : L"");
    if (scm) CloseServiceHandle(scm);
    return 0;
}
