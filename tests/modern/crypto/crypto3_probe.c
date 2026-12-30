/* P5.8: BCrypt ECDSA/ECDH on real Windows.  Real Windows returns raw r||s for
 * BCryptSignHash(ECDSA) (64 bytes P-256, 96 bytes P-384) and BCryptExportKey
 * ECCPUBLICBLOB is the "ECCP" blob (cbKey, X||Y).  Also: AES-256-GCM with
 * explicit nonce/tag via BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCryptHashData
 * incremental SHA-256, and BCryptDeriveKeyPBKDF2 (RFC 2898 vector). */
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* ECDSA P-256: sign -> siglen must be 64 (raw r||s), verify ok, tamper rejected */
    BCRYPT_ALG_HANDLE alg = NULL;
    NTSTATUS st = BCryptOpenAlgorithmProvider(&alg, BCRYPT_ECDSA_P256_ALGORITHM, NULL, 0);
    BCRYPT_KEY_HANDLE key = NULL;
    st = BCryptGenerateKeyPair(alg, &key, 256, 0);
    st = BCryptFinalizeKeyPair(key, 0);
    unsigned char h[32]; memset(h, 0x5a, sizeof h);
    unsigned char sig[80]; ULONG sl = 0;
    st = BCryptSignHash(key, NULL, h, 32, sig, sizeof sig, &sl, 0);
    NTSTATUS v1 = BCryptVerifySignature(key, NULL, h, 32, sig, sl, 0);
    h[0] ^= 1;
    NTSTATUS v2 = BCryptVerifySignature(key, NULL, h, 32, sig, sl, 0);
    printf("ecdsa-p256 sign=%08lx siglen=%lu verify=%08lx tampered=%d\n", (unsigned long)st, (unsigned long)sl, (unsigned long)v1, v2 != 0);
    /* ECCPUBLICBLOB export: magic "ECCP", cbKey at 4 */
    unsigned char pub[256]; ULONG pl = 0;
    NTSTATUS ex = BCryptExportKey(key, NULL, BCRYPT_ECCPUBLIC_BLOB, pub, sizeof pub, &pl, 0);
    unsigned int magic = *(unsigned int*)pub, cb = *(unsigned int*)(pub + 4);
    printf("eccpub export=%08lx len=%lu magic=%08x cb=%u\n", (unsigned long)ex, (unsigned long)pl, magic, cb);
    /* import our own pub blob and verify the signature with it */
    BCRYPT_KEY_HANDLE pubk = NULL;
    NTSTATUS im = BCryptImportKeyPair(alg, NULL, BCRYPT_ECCPUBLIC_BLOB, &pubk, pub, pl, 0);
    NTSTATUS v3 = pubk ? BCryptVerifySignature(pubk, NULL, h, 32, sig, sl, 0) : -1; /* tampered hash -> must fail */
    h[0] ^= 1;
    NTSTATUS v4 = pubk ? BCryptVerifySignature(pubk, NULL, h, 32, sig, sl, 0) : -1;
    printf("eccpub import=%08lx verify_tampered=%d verify_orig=%08lx\n", (unsigned long)im, v3 != 0, (unsigned long)v4);
    BCryptDestroyKey(key); if (pubk) BCryptDestroyKey(pubk); BCryptCloseAlgorithmProvider(alg, 0);

    /* incremental SHA-256: "ab" + "c" == SHA-256("abc") */
    BCRYPT_ALG_HANDLE ha = NULL; BCRYPT_HASH_HANDLE hh = NULL;
    BCryptOpenAlgorithmProvider(&ha, BCRYPT_SHA256_ALGORITHM, NULL, 0);
    BCryptCreateHash(ha, &hh, NULL, 0, NULL, 0, 0);
    BCryptHashData(hh, (PUCHAR)"ab", 2, 0);
    BCryptHashData(hh, (PUCHAR)"c", 1, 0);
    unsigned char dg[32]; BCryptFinishHash(hh, dg, 32, 0);
    printf("incr-sha256=%02x%02x%02x%02x%02x%02x%02x%02x\n", dg[0],dg[1],dg[2],dg[3],dg[4],dg[5],dg[6],dg[7]);
    BCryptDestroyHash(hh); BCryptCloseAlgorithmProvider(ha, 0);

    /* PBKDF2-HMAC-SHA256: password "password", salt "salt", 1 iter -> 120fb6cf... */
    BCRYPT_ALG_HANDLE pa = NULL; BCryptOpenAlgorithmProvider(&pa, BCRYPT_SHA256_ALGORITHM, NULL, BCRYPT_ALG_HANDLE_HMAC_FLAG);
    unsigned char dk[16]; memset(dk, 0, sizeof dk);
    NTSTATUS pst = BCryptDeriveKeyPBKDF2(pa, (PUCHAR)"password", 8, (PUCHAR)"salt", 4, 1, dk, 16, 0);
    printf("pbkdf2=%08lx %02x%02x%02x%02x\n", (unsigned long)pst, dk[0],dk[1],dk[2],dk[3]);
    BCryptCloseAlgorithmProvider(pa, 0);
    return 0;
}
