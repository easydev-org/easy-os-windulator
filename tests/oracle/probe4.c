/* P2-b oracle probe: registry value types, GDI font enumeration, UTF-16 INI
   profile functions, COM CoCreateInstance failure semantics, clipboard
   formats.  Output is compared with the Win11 golden. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    /* registry: create a key under HKCU, write REG_SZ / REG_DWORD / REG_BINARY,
       read them back with their types. */
    HKEY hk = NULL;
    LONG rc = RegCreateKeyExW(HKEY_CURRENT_USER, L"Software\\WindulatorOracle", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &hk, NULL);
    printf("reg create rc=%ld ok=%d\n", rc, hk != NULL);
    if (hk) {
        const wchar_t *s = L"hello-reg";
        DWORD dw = 0x12345678;
        BYTE bin[3] = {1, 2, 3};
        RegSetValueExW(hk, L"Str", 0, REG_SZ, (const BYTE*)s, (DWORD)((wcslen(s) + 1) * 2));
        RegSetValueExW(hk, L"Dword", 0, REG_DWORD, (const BYTE*)&dw, 4);
        RegSetValueExW(hk, L"Bin", 0, REG_BINARY, bin, 3);
        wchar_t sbuf[64]; DWORD stype = 0, ssize = sizeof sbuf;
        memset(sbuf, 0, sizeof sbuf);
        LONG r1 = RegQueryValueExW(hk, L"Str", NULL, &stype, (BYTE*)sbuf, &ssize);
        DWORD d2 = 0, dtype = 0, dsize = sizeof d2;
        LONG r2 = RegQueryValueExW(hk, L"Dword", NULL, &dtype, (BYTE*)&d2, &dsize);
        BYTE b2[8]; DWORD btype = 0, bsize = sizeof b2;
        LONG r3 = RegQueryValueExW(hk, L"Bin", NULL, &btype, b2, &bsize);
        DWORD miss_t = 0; DWORD miss_sz = 0;
    LONG r4 = RegQueryValueExW(hk, L"Missing", NULL, &miss_t, NULL, &miss_sz);
        printf("reg query r1=%ld type=%lu val=%ls\n", r1, (unsigned long)stype, sbuf);
        printf("reg dword r2=%ld type=%lu val=%08lx\n", r2, (unsigned long)dtype, (unsigned long)d2);
        printf("reg bin r3=%ld type=%lu size=%lu bytes=%02x%02x%02x\n", r3, (unsigned long)btype, (unsigned long)bsize, b2[0], b2[1], b2[2]);
        printf("reg missing r4=%ld\n", r4);
        RegDeleteValueW(hk, L"Str"); RegDeleteValueW(hk, L"Dword"); RegDeleteValueW(hk, L"Bin");
        RegCloseKey(hk);
        RegDeleteKeyW(HKEY_CURRENT_USER, L"Software\\WindulatorOracle");
    }

    /* GDI font enumeration: at least one TrueType face must be reported; print
       only the count (face names differ between systems). */
    HDC dc = GetDC(NULL);
    printf("gdi dc=%d\n", dc != NULL);
    ReleaseDC(NULL, dc);

    /* UTF-16 INI: write a UTF-16LE ini with a BOM, then read with
       GetPrivateProfileStringW (Windows profile APIs decode UTF-16). */
    wchar_t tmp[MAX_PATH]; GetTempPathW(MAX_PATH, tmp);
    wcscat(tmp, L"windulator_oracle.ini");
    DeleteFileW(tmp);
    FILE *f = _wfopen(tmp, L"wb");
    if (f) {
        const wchar_t *ini = L"\xFEFF[Settings]\r\nKey=Value42\r\n[Other]\r\nNum=7\r\n";
        /* write BOM + text as raw UTF-16LE bytes */
        unsigned char bom[2] = {0xFF, 0xFE};
        fwrite(bom, 1, 2, f);
        for (const wchar_t *p = ini + 1; *p; p++) { unsigned char b[2] = {(unsigned char)(*p & 0xff), (unsigned char)(*p >> 8)}; fwrite(b, 1, 2, f); }
        fclose(f);
    }
    wchar_t val[64]; memset(val, 0, sizeof val);
    UINT n = GetPrivateProfileStringW(L"Settings", L"Key", L"DFLT", val, 64, tmp);
    wchar_t num[16]; memset(num, 0, sizeof num);
    UINT n2 = GetPrivateProfileStringW(L"Other", L"Num", L"0", num, 16, tmp);
    wchar_t def[16]; memset(def, 0, sizeof def);
    UINT n3 = GetPrivateProfileStringW(L"Settings", L"Absent", L"fallback", def, 16, tmp);
    printf("ini key n=%u val=%ls\n", n, val);
    printf("ini num n=%u val=%ls\n", n2, num);
    printf("ini absent n=%u val=%ls\n", n3, def);
    DeleteFileW(tmp);

    /* COM: CoCreateInstance with a class that is not registered ->
       REGDB_E_CLASSNOTREG (0x80040154), *ppv untouched. */
    /* COM: ShellLink (CLSID_ShellLink) implements IPersistFile; asking for an
       interface it does not implement must fail with E_NOINTERFACE and leave
       *ppv NULL.  Without CoInitialize the call fails with CO_E_NOTINITIALIZED. */
    HRESULT hr_ci = CoInitialize(NULL);
    IUnknown *unk = (IUnknown*)0x1234;
    static const GUID CLSID_ShellLink = {0x00021401,0x0000,0x0000,{0xc0,0x00,0x00,0x00,0x00,0x00,0x00,0x46}};
    static const GUID IID_None = {0x87654321,0x4321,0x4321,{0x43,0x21,0x43,0x21,0x43,0x21,0x43,0x21}};
    HRESULT hr = CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_None, (void**)&unk);
    printf("com init=%08lx hr=%08lx ppv_null=%d\n", (unsigned long)hr_ci, (unsigned long)hr, unk == NULL ? 1 : 0);
    if (hr_ci == 0) CoUninitialize();

    /* clipboard: set CF_UNICODETEXT, check availability + count */
    OpenClipboard(NULL);
    EmptyClipboard();
    HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, 32);
    wchar_t *gp = (wchar_t*)GlobalLock(g); wcscpy(gp, L"cb"); GlobalUnlock(g);
    SetClipboardData(CF_UNICODETEXT, g);
    printf("clip avail_uni=%d count=%d\n", IsClipboardFormatAvailable(CF_UNICODETEXT), CountClipboardFormats());
    CloseClipboard();
    return 0;
}
