/* P3.9 depth probe: BCrypt SHA1/SHA384/SHA512/MD5 + HMAC-SHA256 vectors,
 * BCryptHash one-shot, AES-128/192/256-CBC roundtrip (PKCS#7), AES-256-GCM
 * roundtrip with tag + tamper rejection, RSA-2048 PSS sign/verify,
 * RSA-2048 OAEP encrypt/decrypt. */
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

static void hex(const unsigned char *b, int n, char *out) {
    static const char *H = "0123456789abcdef";
    for (int i = 0; i < n; i++) { out[i*2] = H[b[i] >> 4]; out[i*2+1] = H[b[i] & 15]; }
    out[n*2] = 0;
}
static void digest(const wchar_t *alg, const void *data, ULONG len, unsigned char *out, ULONG outlen) {
    BCRYPT_ALG_HANDLE a = NULL; BCRYPT_HASH_HANDLE h = NULL;
    BCryptOpenAlgorithmProvider(&a, alg, NULL, 0);
    BCryptCreateHash(a, &h, NULL, 0, NULL, 0, 0);
    BCryptHashData(h, (PUCHAR)data, len, 0);
    BCryptFinishHash(h, out, outlen, 0);
    BCryptDestroyHash(h); BCryptCloseAlgorithmProvider(a, 0);
}
static void hmac_sha256(const void *key, ULONG klen, const void *data, ULONG dlen, unsigned char *out) {
    BCRYPT_ALG_HANDLE a = NULL; BCRYPT_HASH_HANDLE h = NULL;
    BCryptOpenAlgorithmProvider(&a, BCRYPT_SHA256_ALGORITHM, NULL, BCRYPT_ALG_HANDLE_HMAC_FLAG);
    BCryptCreateHash(a, &h, NULL, 0, (PUCHAR)key, klen, 0);
    BCryptHashData(h, (PUCHAR)data, dlen, 0);
    BCryptFinishHash(h, out, 32, 0);
    BCryptDestroyHash(h); BCryptCloseAlgorithmProvider(a, 0);
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    unsigned char d[64]; char hx[129];
    /* SHA1("abc") = a9993e364706816aba3e25717850c26c9cd0d89d */
    digest(BCRYPT_SHA1_ALGORITHM, "abc", 3, d, 20); hex(d, 20, hx);
    printf("sha1=%s\n", hx);
    /* SHA384("abc") = cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7 */
    digest(BCRYPT_SHA384_ALGORITHM, "abc", 3, d, 48); hex(d, 48, hx);
    printf("sha384=%s\n", hx);
    /* SHA512("abc") = ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f */
    digest(BCRYPT_SHA512_ALGORITHM, "abc", 3, d, 64); hex(d, 64, hx);
    printf("sha512=%s\n", hx);
    /* MD5("abc") = 900150983cd24fb0d6963f7d28e17f72 */
    digest(BCRYPT_MD5_ALGORITHM, "abc", 3, d, 16); hex(d, 16, hx);
    printf("md5=%s\n", hx);
    /* HMAC-SHA256(key="key", "The quick brown fox jumps over the lazy dog") = f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8 */
    hmac_sha256("key", 3, "The quick brown fox jumps over the lazy dog", 43, d); hex(d, 32, hx);
    printf("hmac=%s\n", hx);
    /* BCryptHash one-shot SHA256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad */
    { BCRYPT_ALG_HANDLE a = NULL; BCryptOpenAlgorithmProvider(&a, BCRYPT_SHA256_ALGORITHM, NULL, 0);
      memset(d, 0, sizeof d); BCryptHash(a, NULL, 0, (PUCHAR)"abc", 3, d, 32); hex(d, 32, hx);
      printf("oneshot=%s\n", hx); BCryptCloseAlgorithmProvider(a, 0); }
    /* AES-CBC roundtrip for 128/192/256 */
    int ok[3] = {0,0,0};
    int klen[3] = {16, 24, 32};
    for (int k = 0; k < 3; k++) {
        BCRYPT_ALG_HANDLE a = NULL; BCRYPT_KEY_HANDLE key = NULL;
        BCryptOpenAlgorithmProvider(&a, BCRYPT_AES_ALGORITHM, NULL, 0);
        BCryptSetProperty(a, BCRYPT_CHAINING_MODE, (PUCHAR)BCRYPT_CHAIN_MODE_CBC, sizeof(BCRYPT_CHAIN_MODE_CBC), 0);
        unsigned char secret[32]; for (int i = 0; i < 32; i++) secret[i] = (unsigned char)(i * 7 + k);
        BCryptGenerateSymmetricKey(a, &key, NULL, 0, secret, klen[k], 0);
        unsigned char iv[16]; for (int i = 0; i < 16; i++) iv[i] = (unsigned char)(i + 1);
        const char *pt = "The quick brown fox jumps over the lazy dog!";
        unsigned char ct[64]; ULONG ctlen = 0; unsigned char rt[64]; ULONG rtlen = 0;
        NTSTATUS s1 = BCryptEncrypt(key, (PUCHAR)pt, 44, NULL, iv, 16, ct, sizeof ct, &ctlen, BCRYPT_BLOCK_PADDING);
        /* real Windows updates pbIV in place to the next IV; restore it for decrypt */
        for (int i = 0; i < 16; i++) iv[i] = (unsigned char)(i + 1);
        NTSTATUS s2 = BCryptDecrypt(key, ct, ctlen, NULL, iv, 16, rt, sizeof rt, &rtlen, BCRYPT_BLOCK_PADDING);
        ok[k] = (s1 == 0 && s2 == 0 && ctlen == 48 && rtlen == 44 && memcmp(pt, rt, 44) == 0);
        BCryptDestroyKey(key); BCryptCloseAlgorithmProvider(a, 0);
    }
    printf("aes-cbc 128=%d 192=%d 256=%d\n", ok[0], ok[1], ok[2]);
    /* AES-256-GCM roundtrip + tamper */
    { BCRYPT_ALG_HANDLE a = NULL; BCRYPT_KEY_HANDLE key = NULL;
      BCryptOpenAlgorithmProvider(&a, BCRYPT_AES_ALGORITHM, NULL, 0);
      BCryptSetProperty(a, BCRYPT_CHAINING_MODE, (PUCHAR)BCRYPT_CHAIN_MODE_GCM, sizeof(BCRYPT_CHAIN_MODE_GCM), 0);
      unsigned char secret[32]; for (int i = 0; i < 32; i++) secret[i] = (unsigned char)(i * 3 + 1);
      BCryptGenerateSymmetricKey(a, &key, NULL, 0, secret, 32, 0);
      unsigned char nonce[12]; for (int i = 0; i < 12; i++) nonce[i] = (unsigned char)(i + 5);
      const char *aad = "header";
      const char *pt = "gcm-secret-message";
      unsigned char ct[64], tag[16]; ULONG ctlen = 0, rtlen = 0;
      BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO ai; BCRYPT_INIT_AUTH_MODE_INFO(ai);
      ai.pbNonce = nonce; ai.cbNonce = 12; ai.pbAuthData = (PUCHAR)aad; ai.cbAuthData = 6;
      ai.pbTag = tag; ai.cbTag = 16;
      NTSTATUS s1 = BCryptEncrypt(key, (PUCHAR)pt, 19, &ai, NULL, 0, ct, sizeof ct, &ctlen, 0);
      unsigned char rt[64]; NTSTATUS s2 = BCryptDecrypt(key, ct, ctlen, &ai, NULL, 0, rt, sizeof rt, &rtlen, 0);
      int good = (s1 == 0 && s2 == 0 && ctlen == 19 && rtlen == 19 && memcmp(pt, rt, 19) == 0);
      tag[0] ^= 1; unsigned char bad[64]; NTSTATUS s3 = BCryptDecrypt(key, ct, ctlen, &ai, NULL, 0, bad, sizeof bad, &rtlen, 0);
      printf("aes-gcm ok=%d tamper=%08lx\n", good, (unsigned long)s3);
      BCryptDestroyKey(key); BCryptCloseAlgorithmProvider(a, 0); }
    /* RSA-PSS + OAEP */
    { BCRYPT_ALG_HANDLE a = NULL; BCryptOpenAlgorithmProvider(&a, BCRYPT_RSA_ALGORITHM, NULL, 0);
      BCRYPT_KEY_HANDLE key = NULL; BCryptGenerateKeyPair(a, &key, 2048, 0); BCryptFinalizeKeyPair(key, 0);
      unsigned char hash[32]; digest(BCRYPT_SHA256_ALGORITHM, "pss message", 11, hash, 32);
      BCRYPT_PSS_PADDING_INFO pss; pss.pszAlgId = BCRYPT_SHA256_ALGORITHM; pss.cbSalt = 32;
      unsigned char sig[256]; ULONG siglen = 0;
      NTSTATUS s1 = BCryptSignHash(key, &pss, hash, 32, sig, sizeof sig, &siglen, BCRYPT_PAD_PSS);
      NTSTATUS s2 = BCryptVerifySignature(key, &pss, hash, 32, sig, siglen, BCRYPT_PAD_PSS);
      hash[0] ^= 1; NTSTATUS s3 = BCryptVerifySignature(key, &pss, hash, 32, sig, siglen, BCRYPT_PAD_PSS);
      printf("rsa-pss sign=%08lx verify=%08lx tampered_rejected=%d siglen=%lu\n", (unsigned long)s1, (unsigned long)s2, s3 != 0, (unsigned long)siglen);
      BCRYPT_OAEP_PADDING_INFO oaep; oaep.pszAlgId = BCRYPT_SHA256_ALGORITHM; oaep.pbLabel = NULL; oaep.cbLabel = 0;
      unsigned char enc[256], dec[256]; ULONG enclen = 0, declen = 0;
      const char *msg = "oaep-secret";
      NTSTATUS e1 = BCryptEncrypt(key, (PUCHAR)msg, 11, &oaep, NULL, 0, enc, sizeof enc, &enclen, BCRYPT_PAD_OAEP);
      NTSTATUS e2 = BCryptDecrypt(key, enc, enclen, &oaep, NULL, 0, dec, sizeof dec, &declen, BCRYPT_PAD_OAEP);
      printf("rsa-oaep enc=%08lx dec=%08lx roundtrip=%d\n", (unsigned long)e1, (unsigned long)e2, (e1 == 0 && e2 == 0 && declen == 11 && memcmp(msg, dec, 11) == 0));
      BCryptDestroyKey(key); BCryptCloseAlgorithmProvider(a, 0); }
    /* P5.5: ECDH P-256 + P-384 key exchange and ECDSA P-384 sign/verify. */
    {
      BCRYPT_ALG_HANDLE a = NULL; BCryptOpenAlgorithmProvider(&a, BCRYPT_ECDH_P256_ALGORITHM, NULL, 0);
      BCRYPT_KEY_HANDLE k1 = NULL, k2 = NULL;
      BCryptGenerateKeyPair(a, &k1, 256, 0); BCryptFinalizeKeyPair(k1, 0);
      BCryptGenerateKeyPair(a, &k2, 256, 0); BCryptFinalizeKeyPair(k2, 0);
      unsigned char pub1[256], pub2[256]; ULONG l1 = 0, l2 = 0;
      BCryptExportKey(k1, NULL, BCRYPT_ECCPUBLIC_BLOB, pub1, sizeof pub1, &l1, 0);
      BCryptExportKey(k2, NULL, BCRYPT_ECCPUBLIC_BLOB, pub2, sizeof pub2, &l2, 0);
      BCRYPT_ALG_HANDLE a2 = NULL; BCryptOpenAlgorithmProvider(&a2, BCRYPT_ECDH_P256_ALGORITHM, NULL, 0);
      BCRYPT_KEY_HANDLE p1 = NULL, p2 = NULL;
      BCryptImportKeyPair(a2, NULL, BCRYPT_ECCPUBLIC_BLOB, &p1, pub2, l2, 0);
      BCryptImportKeyPair(a2, NULL, BCRYPT_ECCPUBLIC_BLOB, &p2, pub1, l1, 0);
      BCRYPT_SECRET_HANDLE s1 = NULL, s2 = NULL;
      /* Real Windows: BCryptSecretAgreement takes the private KEY handle and
         the peer public KEY handle; BCryptDeriveKey(sec, NULL, ...) fails with
         STATUS_INVALID_PARAMETER and the raw shared secret is obtained with
         BCRYPT_KDF_RAW_SECRET (32 bytes for P-256). */
      NTSTATUS sa1 = BCryptSecretAgreement(k1, p1, &s1, 0), sa2 = BCryptSecretAgreement(k2, p2, &s2, 0);
      unsigned char d1[32], d2[32]; ULONG n1 = 0, n2 = 0;
      NTSTATUS r1 = s1 ? BCryptDeriveKey(s1, BCRYPT_KDF_RAW_SECRET, NULL, d1, sizeof d1, &n1, 0) : (NTSTATUS)0xc000000d;
      NTSTATUS r2 = s2 ? BCryptDeriveKey(s2, BCRYPT_KDF_RAW_SECRET, NULL, d2, sizeof d2, &n2, 0) : (NTSTATUS)0xc000000d;
      printf("ecdh-p256 sa=%08lx/%08lx derive=%08lx/%08lx len=%lu/%lu match=%d\n", (unsigned long)sa1, (unsigned long)sa2, (unsigned long)r1, (unsigned long)r2, (unsigned long)n1, (unsigned long)n2, n1 == 32 && n1 == n2 && memcmp(d1, d2, 32) == 0);
      BCryptDestroySecret(s1); BCryptDestroySecret(s2); BCryptDestroyKey(k1); BCryptDestroyKey(k2); BCryptDestroyKey(p1); BCryptDestroyKey(p2);
      BCryptCloseAlgorithmProvider(a, 0); BCryptCloseAlgorithmProvider(a2, 0);
      /* P-384 ECDSA */
      BCRYPT_ALG_HANDLE a3 = NULL; BCryptOpenAlgorithmProvider(&a3, BCRYPT_ECDSA_P384_ALGORITHM, NULL, 0);
      BCRYPT_KEY_HANDLE k3 = NULL; BCryptGenerateKeyPair(a3, &k3, 384, 0); BCryptFinalizeKeyPair(k3, 0);
      unsigned char h3[48]; digest(BCRYPT_SHA384_ALGORITHM, "p384 message", 12, h3, 48);
      unsigned char sig3[128]; ULONG sl3 = 0;
      NTSTATUS p1r = BCryptSignHash(k3, NULL, h3, 48, sig3, sizeof sig3, &sl3, 0);
      NTSTATUS p2r = BCryptVerifySignature(k3, NULL, h3, 48, sig3, sl3, 0);
      h3[0] ^= 1; NTSTATUS p3r = BCryptVerifySignature(k3, NULL, h3, 48, sig3, sl3, 0);
      printf("ecdsa-p384 sign=%08lx verify=%08lx tampered_rejected=%d siglen=%lu\n", (unsigned long)p1r, (unsigned long)p2r, p3r != 0, (unsigned long)sl3);
      BCryptDestroyKey(k3); BCryptCloseAlgorithmProvider(a3, 0);
    }
    return 0;
}
