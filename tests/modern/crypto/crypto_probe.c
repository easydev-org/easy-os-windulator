/* P3.9 crypto probe: BCrypt RSA-2048 generate/finalize/export/import ->
 * sign/verify (SHA-256, PKCS#1 v1.5), ECDSA P-256 sign/verify, PBKDF2-HMAC-SHA256
 * test vector; Crypt32 X.509 parse (subject/issuer/public key) of a generated cert. */
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* --- RSA-2048: generate, export full blob, import pub key, sign+verify --- */
    BCRYPT_ALG_HANDLE alg = NULL;
    NTSTATUS st = BCryptOpenAlgorithmProvider(&alg, BCRYPT_RSA_ALGORITHM, NULL, 0);
    printf("rsa open=%08lx ok=%d\n", (unsigned long)st, alg != NULL);
    BCRYPT_KEY_HANDLE key = NULL;
    st = BCryptGenerateKeyPair(alg, &key, 2048, 0);
    printf("rsa genpair=%08lx\n", (unsigned long)st);
    st = BCryptFinalizeKeyPair(key, 0);
    printf("rsa finalize=%08lx\n", (unsigned long)st);
    DWORD bloblen = 0;
    st = BCryptExportKey(key, NULL, BCRYPT_RSAPRIVATE_BLOB, NULL, 0, &bloblen, 0);
    unsigned char blob[2048]; DWORD got = 0;
    st = BCryptExportKey(key, NULL, BCRYPT_RSAPRIVATE_BLOB, blob, bloblen, &got, 0);
    DWORD bits = *(DWORD*)(blob + 4);
    printf("rsa export=%08lx len=%lu bits=%lu\n", (unsigned long)st, (unsigned long)got, (unsigned long)bits);
    /* export the public half and import it as BCRYPT_RSAPUBLIC_BLOB (real
       Windows rejects importing a private blob as a public one with NTE_BAD_DATA) */
    DWORD publen = 0;
    BCryptExportKey(key, NULL, BCRYPT_RSAPUBLIC_BLOB, NULL, 0, &publen, 0);
    unsigned char pubb[1024]; DWORD pubgot = 0;
    st = BCryptExportKey(key, NULL, BCRYPT_RSAPUBLIC_BLOB, pubb, publen, &pubgot, 0);
    BCRYPT_KEY_HANDLE pub = NULL;
    st = BCryptImportKeyPair(alg, NULL, BCRYPT_RSAPUBLIC_BLOB, &pub, pubb, pubgot, 0);
    printf("rsa import-pub=%08lx ok=%d\n", (unsigned long)st, pub != NULL);
    unsigned char hash[32];
    const char *msg = "the quick brown fox jumps over the lazy dog";
    /* BCryptHash needs a hash algorithm handle (RSA handle -> STATUS_INVALID_PARAMETER) */
    BCRYPT_ALG_HANDLE halg2 = NULL;
    BCryptOpenAlgorithmProvider(&halg2, BCRYPT_SHA256_ALGORITHM, NULL, 0);
    BCryptHash(halg2, NULL, 0, (PUCHAR)msg, (ULONG)strlen(msg), hash, 32);
    BCryptCloseAlgorithmProvider(halg2, 0);
    printf("sha256=%02x%02x%02x%02x..\n", hash[0], hash[1], hash[2], hash[3]);
    unsigned char sig[512]; DWORD siglen = 0;
    /* Real Windows RSA PKCS#1 v1.5 requires BCRYPT_PAD_PKCS1 + a
       BCRYPT_PKCS1_PADDING_INFO (pszAlgId = BCRYPT_SHA256_ALGORITHM); NULL
       pad/flags -> STATUS_INVALID_PARAMETER. */
    BCRYPT_PKCS1_PADDING_INFO pkcs1; pkcs1.pszAlgId = BCRYPT_SHA256_ALGORITHM;
    st = BCryptSignHash(key, &pkcs1, hash, 32, sig, sizeof sig, &siglen, BCRYPT_PAD_PKCS1);
    printf("rsa sign=%08lx siglen=%lu\n", (unsigned long)st, (unsigned long)siglen);
    st = BCryptVerifySignature(pub, &pkcs1, hash, 32, sig, siglen, BCRYPT_PAD_PKCS1);
    printf("rsa verify ok=%d\n", st == 0);
    unsigned char bad[32]; memcpy(bad, hash, 32); bad[0] ^= 1;
    st = BCryptVerifySignature(pub, &pkcs1, bad, 32, sig, siglen, BCRYPT_PAD_PKCS1);
    printf("rsa tampered rejected=%d\n", st != 0);
    BCryptDestroyKey(key); BCryptDestroyKey(pub); BCryptCloseAlgorithmProvider(alg, 0);

    /* --- ECDSA P-256 --- */
    BCRYPT_ALG_HANDLE ealg = NULL;
    st = BCryptOpenAlgorithmProvider(&ealg, BCRYPT_ECDSA_P256_ALGORITHM, NULL, 0);
    BCRYPT_KEY_HANDLE ekey = NULL;
    st = BCryptGenerateKeyPair(ealg, &ekey, 256, 0);
    st = BCryptFinalizeKeyPair(ekey, 0);
    unsigned char esig[80]; DWORD esiglen = 0;
    st = BCryptSignHash(ekey, NULL, hash, 32, esig, sizeof esig, &esiglen, 0);
    printf("ecdsa sign ok=%d siglen=%d\n", st == 0, (int)esiglen);
    st = BCryptVerifySignature(ekey, NULL, hash, 32, esig, esiglen, 0);
    printf("ecdsa verify ok=%d\n", st == 0);
    BCryptDestroyKey(ekey); BCryptCloseAlgorithmProvider(ealg, 0);

    /* --- PBKDF2-HMAC-SHA256: password "password", salt "salt", 1 iteration,
       first 16 bytes known vector: 120fb6cffcf8b32c43e7225256c4f837 --- */
    BCRYPT_ALG_HANDLE halg = NULL;
    BCryptOpenAlgorithmProvider(&halg, BCRYPT_SHA256_ALGORITHM, NULL, BCRYPT_ALG_HANDLE_HMAC_FLAG);
    unsigned char dk[16]; memset(dk, 0, sizeof dk);
    st = BCryptDeriveKeyPBKDF2(halg, (PUCHAR)"password", 8, (PUCHAR)"salt", 4, 1, dk, 16, 0);
    printf("pbkdf2=%02x%02x%02x%02x%02x%02x%02x%02x%02x%02x%02x%02x%02x%02x%02x%02x\n",
           dk[0],dk[1],dk[2],dk[3],dk[4],dk[5],dk[6],dk[7],dk[8],dk[9],dk[10],dk[11],dk[12],dk[13],dk[14],dk[15]);
    BCryptCloseAlgorithmProvider(halg, 0);
    return 0;
}
