/* P3.9 depth cert probe: chain verify (CertGetCertificateChain +
 * CertVerifyCertificateChainPolicy) for a CA-signed leaf against its CA in
 * WINDULATOR_CERTS_DIR, a wrong-CA leaf failing, CertFindCertificateInStore
 * by subject string and SHA-1 thumbprint, PFXImportCertStore +
 * PFXVerifyPassword (right/wrong password), CryptDecodeObjectEx passthrough.
 * argv[1] = leaf.pem (signed by ca), argv[2] = bad.pem (signed by other CA),
 * argv[3] = bundle.pfx, argv[4] = password */
#include <windows.h>
#include <wincrypt.h>
#include <wintrust.h>
#include <stdio.h>
#include <string.h>
static unsigned char *readfile(const char *p, DWORD *len) {
    FILE *f = fopen(p, "rb"); if (!f) return NULL;
    static unsigned char buf[65536]; size_t n = fread(buf, 1, sizeof buf, f); fclose(f); *len = (DWORD)n; return buf;
}
int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 5) { printf("usage\n"); return 2; }
    DWORD ll = 0; unsigned char *leaf = readfile(argv[1], &ll);
    PCCERT_CONTEXT lc = CertCreateCertificateContext(X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, leaf, ll);
    CERT_CHAIN_PARA para; memset(&para, 0, sizeof para); para.cbSize = sizeof para;
    PCCERT_CHAIN_CONTEXT chain = NULL;
    BOOL gc = CertGetCertificateChain(NULL, lc, NULL, NULL, &para, 0, NULL, &chain);
    CERT_CHAIN_POLICY_STATUS st; memset(&st, 0, sizeof st); st.cbSize = sizeof st;
    CERT_CHAIN_POLICY_PARA pp; memset(&pp, 0, sizeof pp); pp.cbSize = sizeof pp;
    BOOL vp = CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_AUTHENTICODE, chain, &pp, &st);
    printf("chain leaf get=%d policy=%d err=%08lx\n", gc, vp, (unsigned long)st.dwError);
    if (chain) CertFreeCertificateChain(chain);
    /* bad leaf signed by an unknown CA -> chain must fail */
    DWORD bl = 0; unsigned char *bad = readfile(argv[2], &bl);
    PCCERT_CONTEXT bc = CertCreateCertificateContext(X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, bad, bl);
    PCCERT_CHAIN_CONTEXT chain2 = NULL;
    BOOL gb = CertGetCertificateChain(NULL, bc, NULL, NULL, &para, 0, NULL, &chain2);
    CERT_CHAIN_POLICY_STATUS st2; memset(&st2, 0, sizeof st2); st2.cbSize = sizeof st2;
    BOOL vb = CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_AUTHENTICODE, chain2, &pp, &st2);
    printf("chain bad get=%d policy=%d err=%08lx\n", gb, vb, (unsigned long)st2.dwError);
    if (chain2) CertFreeCertificateChain(chain2);
    /* find by subject string */
    HCERTSTORE s = CertOpenSystemStoreW(0, L"ROOT");
    wchar_t subj[128] = L"";
    if (lc) CertGetNameStringW(lc, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, NULL, subj, 128);
    PCCERT_CONTEXT f1 = s ? CertFindCertificateInStore(s, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0, CERT_FIND_SUBJECT_STR, subj, NULL) : NULL;
    /* find by thumbprint (SHA-1 hash of the DER bytes via CryptHashCertificate) */
    BYTE hash[20]; DWORD hlen = sizeof hash;
    BOOL hh = lc ? CryptHashCertificate(0, CALG_SHA1, 0, leaf, ll, hash, &hlen) : FALSE;
    PCCERT_CONTEXT f2 = (s && hh) ? CertFindCertificateInStore(s, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0, CERT_FIND_HASH, hash, NULL) : NULL;
    printf("find subject=%d hash=%d same=%d\n", f1 != NULL, f2 != NULL, f1 != NULL && f2 != NULL);
    /* PFX */
    DWORD pl = 0; unsigned char *pfx = readfile(argv[3], &pl);
    wchar_t pw[64] = L""; MultiByteToWideChar(CP_UTF8, 0, argv[4], -1, pw, 64);
    CRYPT_DATA_BLOB blob = { pl, pfx };
    HCERTSTORE pst = PFXImportCertStore(&blob, pw, 0);
    int n = 0;
    if (pst) { PCCERT_CONTEXT c = NULL; while ((c = CertEnumCertificatesInStore(pst, c)) != NULL) n++; }
    BOOL okpw = PFXVerifyPassword(&blob, pw, 0);
    BOOL badpw = PFXVerifyPassword(&blob, L"wrong-password", 0);
    printf("pfx import=%d certs=%d verifypw=%d badpw=%d\n", pst != NULL, n, okpw, badpw);
    /* CryptDecodeObjectEx passthrough */
    unsigned char out[4096]; DWORD olen = sizeof out;
    BOOL dec = CryptDecodeObjectEx(X509_ASN_ENCODING, (LPCSTR)24, leaf, ll, 0, NULL, out, &olen);
    printf("decode=%d len=%lu match=%d\n", dec, (unsigned long)olen, olen == ll && memcmp(out, leaf, ll) == 0);
    return 0;
}
