/* P4: Windows Cryptography API breadth - BCrypt hash/AES-CBC, Crypt32 base64
   conversions, CNG RNG, advapi32 registry & security, shell path helpers,
   COM GUID/task memory. */
#include <windows.h>
#include <bcrypt.h>
#include <wincrypt.h>
#include <shlwapi.h>
#include <shlobj.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>

static void tohex(const unsigned char *b, int n, char *out) {
    for (int i = 0; i < n; i++) sprintf(out + i * 2, "%02x", b[i]);
    out[n * 2] = 0;
}

static void t_bcrypt(void) {
    unsigned char a[32], b[32];
    memset(a, 0, sizeof a); memset(b, 0, sizeof b);
    BCRYPT_ALG_HANDLE hAlg = NULL;
    NTSTATUS st = BCryptOpenAlgorithmProvider(&hAlg, BCRYPT_AES_ALGORITHM, NULL, 0);
    printf("bcrypt.aes_open=%d\n", st == 0 && hAlg != NULL);
    BCRYPT_ALG_HANDLE hHash = NULL;
    st = BCryptOpenAlgorithmProvider(&hHash, BCRYPT_SHA256_ALGORITHM, NULL, 0);
    BCRYPT_HASH_HANDLE hH = NULL;
    st = BCryptCreateHash(hHash, &hH, NULL, 0, NULL, 0, 0);
    BCryptHashData(hH, (PUCHAR)"abc", 3, 0);
    BCryptFinishHash(hH, a, 32, 0);
    char hex[70]; tohex(a, 32, hex);
    printf("bcrypt.sha256_abc=%s\n", hex);
    // HMAC-SHA256 with key "key"
    BCRYPT_ALG_HANDLE hMac = NULL;
    BCryptOpenAlgorithmProvider(&hMac, BCRYPT_SHA256_ALGORITHM, NULL, BCRYPT_ALG_HANDLE_HMAC_FLAG);
    BCRYPT_HASH_HANDLE hM = NULL;
    BCryptCreateHash(hMac, &hM, NULL, 0, (PUCHAR)"key", 3, 0);
    BCryptHashData(hM, (PUCHAR)"data", 4, 0);
    BCryptFinishHash(hM, b, 32, 0);
    tohex(b, 32, hex);
    printf("bcrypt.hmac_key_data=%s\n", hex);
    unsigned char rnd[16]; memset(rnd, 0, sizeof rnd);
    st = BCryptGenRandom(NULL, rnd, 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    int nz = 0; for (int i = 0; i < 16; i++) nz |= rnd[i];
    printf("bcrypt.rand_ok=%d nz=%d\n", st == 0, nz != 0);
    // AES-CBC roundtrip (zero IV)
    BCRYPT_KEY_HANDLE hKey = NULL;
    unsigned char key[32]; memset(key, 0x42, 32);
    unsigned char iv[16]; memset(iv, 0x11, 16);
    BCryptSetProperty(hAlg, BCRYPT_CHAINING_MODE, (PUCHAR)BCRYPT_CHAIN_MODE_CBC,
        sizeof(BCRYPT_CHAIN_MODE_CBC), 0);
    st = BCryptGenerateSymmetricKey(hAlg, &hKey, NULL, 0, key, 32, 0);
    printf("bcrypt.aes_key=%d\n", st == 0 && hKey != NULL);
    const char *pt = "0123456789abcdef0123456789abcdef"; // 32 bytes = 2 blocks
    unsigned char ct[32], pt2[32];
    ULONG done = 0, done2 = 0;
    st = BCryptEncrypt(hKey, (PUCHAR)pt, 32, NULL, iv, 16, ct, 32, &done, 0);
    printf("bcrypt.aes_enc=%d n=%lu\n", st == 0, (unsigned long)done);
    st = BCryptDecrypt(hKey, ct, done, NULL, iv, 16, pt2, 32, &done2, 0);
    printf("bcrypt.aes_dec=%d match=%d\n", st == 0 && done2 == 32, memcmp(pt, pt2, 32) == 0);
    BCryptDestroyKey(hKey);
    BCryptDestroyHash(hH); BCryptDestroyHash(hM);
    BCryptCloseAlgorithmProvider(hAlg, 0); BCryptCloseAlgorithmProvider(hHash, 0); BCryptCloseAlgorithmProvider(hMac, 0);
}

static void t_crypt32(void) {
    const unsigned char data[] = {0xde, 0xad, 0xbe, 0xef};
    DWORD sz = 0;
    CryptBinaryToStringA(data, 4, CRYPT_STRING_BASE64, NULL, &sz);
    char b64[64] = {0};
    CryptBinaryToStringA(data, 4, CRYPT_STRING_BASE64, b64, &sz);
    printf("crypt32.b64=%s\n", b64);
    BYTE out[16]; DWORD outn = sizeof out;
    BOOL ok = CryptStringToBinaryA(b64, 0, CRYPT_STRING_BASE64, out, &outn, NULL, NULL);
    printf("crypt32.unb64=%d len=%lu match=%d\n", ok, (unsigned long)outn, outn == 4 && memcmp(out, data, 4) == 0);
    DWORD hsz = 0;
    CryptBinaryToStringA(data, 4, CRYPT_STRING_HEX, NULL, &hsz);
    char hx[64] = {0};
    CryptBinaryToStringA(data, 4, CRYPT_STRING_HEX, hx, &hsz);
    printf("crypt32.hex=%s\n", hx);
}

static void t_advapi(void) {
    HKEY k = NULL;
    LONG r = RegCreateKeyExA(HKEY_CURRENT_USER, "Software\\WindP4", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, NULL);
    DWORD d = 0x12345678;
    r = RegSetValueExA(k, "Dw", 0, REG_DWORD, (const BYTE *)&d, 4);
    DWORD ty = 0, out = 0, outsz = sizeof out;
    r = RegQueryValueExA(k, "Dw", NULL, &ty, (LPBYTE)&out, &outsz);
    printf("advapi.reg_dword=%lu type=%lu\n", (unsigned long)out, (unsigned long)ty);
    RegCloseKey(k);
    RegDeleteKeyA(HKEY_CURRENT_USER, "Software\\WindP4");
    char user[128] = {0}; DWORD usz = sizeof user;
    BOOL gu = GetUserNameA(user, &usz);
    printf("advapi.username_ok=%d\n", gu && user[0] != 0);
    HCRYPTPROV prov = 0;
    BOOL acq = CryptAcquireContextA(&prov, NULL, NULL, PROV_RSA_FULL, CRYPT_VERIFYCONTEXT);
    printf("advapi.acquire=%d\n", acq != 0);
    if (acq) {
        unsigned char rb[8] = {0};
        BOOL gr = CryptGenRandom(prov, 8, rb);
        int nz = 0; for (int i = 0; i < 8; i++) nz |= rb[i];
        printf("advapi.random=%d nz=%d\n", gr != 0, nz != 0);
        CryptReleaseContext(prov, 0);
    }
}

static void t_shell_com(void) {
    char buf[MAX_PATH] = {0};
    PathCombineA(buf, "C:\\Users\\user", "Documents\\a.txt");
    printf("shlwapi.combine=%s\n", buf);
    BOOL ex1 = PathFileExistsA("C:\\Windows");
    printf("shlwapi.exists_win=%d\n", ex1 != 0);
    printf("shlwapi.exists_nope=%d\n", PathFileExistsA("C:\\NoSuchThing_xyz") != 0);
    char strip[MAX_PATH]; strcpy(strip, "C:\\dir\\file.txt");
    PathRemoveFileSpecA(strip);
    printf("shlwapi.remove_spec=%s\n", strip);
    GUID g; memset(&g, 0, sizeof g);
    HRESULT hr = CoCreateGuid(&g);
    printf("com.guid_ok=%d variant_ok=%d\n", hr == 0, (g.Data4[0] & 0xC0) == 0x80);
    wchar_t gs[64];
    int gl = StringFromGUID2(&g, gs, 64);
    printf("com.guid_str_len=%d brace=%d\n", gl, gs[0] == L'{');
    void *mem = CoTaskMemAlloc(64);
    printf("com.taskmem_ok=%d\n", mem != NULL);
    CoTaskMemFree(mem);
}

int main(void) {
    t_bcrypt();
    t_crypt32();
    t_advapi();
    t_shell_com();
    return 0;
}
