/* P3.9 cert probe: read a DER/PEM certificate generated at test time, decode
 * with CertCreateCertificateContext, extract subject/issuer (CertGetNameStringW
 * simple display), and check CertOpenSystemStoreW + CertEnumCertificatesInStore
 * over WINDULATOR_CERTS_DIR. */
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) { printf("usage: cert_probe <cert.pem>\n"); return 2; }
    FILE *f = fopen(argv[1], "rb");
    if (!f) { printf("no cert file\n"); return 2; }
    unsigned char buf[8192]; size_t n = fread(buf, 1, sizeof buf, f); fclose(f);
    PCCERT_CONTEXT ctx = CertCreateCertificateContext(X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, buf, (DWORD)n);
    printf("cert decode ok=%d len=%lu\n", ctx != NULL, (unsigned long)(ctx ? ctx->cbCertEncoded : 0));
    if (ctx) {
        wchar_t subj[256] = L"", iss[256] = L"";
        CertGetNameStringW(ctx, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, NULL, subj, 256);
        CertGetNameStringW(ctx, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_NAME_ISSUER_FLAG, NULL, iss, 256);
        printf("cert subject=%ls issuer=%ls\n", subj, iss);
        CertFreeCertificateContext(ctx);
    }
    HCERTSTORE st = CertOpenSystemStoreW(0, L"ROOT");
    int count = 0;
    if (st) {
        PCCERT_CONTEXT c = NULL;
        while ((c = CertEnumCertificatesInStore(st, c)) != NULL) {
            wchar_t s[256] = L"";
            CertGetNameStringW(c, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, NULL, s, 256);
            if (count == 0) printf("store first=%ls\n", s);
            count++;
        }
        CertCloseStore(st, 0);
    }
    printf("store certs=%d\n", count);
    return 0;
}
