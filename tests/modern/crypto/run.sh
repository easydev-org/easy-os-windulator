#!/usr/bin/env bash
# P3.9 crypto/cert gate: BCrypt RSA-2048 generate/finalize/export/import +
# sign/verify (tampered rejected), ECDSA P-256 sign/verify, PBKDF2-HMAC-SHA256
# vector; Crypt32 X.509 decode (subject/issuer) + system store enumeration
# of a certs dir.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_crypto (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/crypto_probe.c" -o "$OUT/crypto_probe.exe" -lbcrypt -lcrypt32 2>/dev/null
"$CC" -O1 "$HERE/cert_probe.c" -o "$OUT/cert_probe.exe" -lcrypt32 -luser32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_crypto.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 30 "$RT" "$OUT/crypto_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
ok=1
[ "$rc" -eq 0 ] || { echo "crypto exit $rc"; ok=0; }
echo "$out" | grep -qx 'rsa open=00000000 ok=1' || { echo "RSA provider failed"; ok=0; }
echo "$out" | grep -qx 'rsa genpair=00000000' || { echo "RSA genpair failed"; ok=0; }
echo "$out" | grep -qx 'rsa finalize=00000000' || { echo "RSA finalize failed"; ok=0; }
echo "$out" | grep -qE '^rsa export=00000000 len=[0-9]+ bits=2048$' || { echo "RSA export failed"; ok=0; }
echo "$out" | grep -qx 'rsa import-pub=00000000 ok=1' || { echo "RSA import pub failed"; ok=0; }
echo "$out" | grep -qE '^rsa sign=00000000 siglen=256$' || { echo "RSA sign failed"; ok=0; }
echo "$out" | grep -qx 'rsa verify ok=1' || { echo "RSA verify failed"; ok=0; }
echo "$out" | grep -qx 'rsa tampered rejected=1' || { echo "RSA tampered not rejected"; ok=0; }
echo "$out" | grep -qE '^ecdsa sign ok=1 siglen=[0-9]+$' || { echo "ECDSA sign failed"; ok=0; }
echo "$out" | grep -qx 'ecdsa verify ok=1' || { echo "ECDSA verify failed"; ok=0; }
echo "$out" | grep -qx 'pbkdf2=120fb6cffcf8b32c43e7225256c4f837' || { echo "PBKDF2 vector mismatch"; ok=0; }
# P3.9 depth: SHA1/SHA384/SHA512/MD5/HMAC, BCryptHash, AES-CBC 128/192/256,
# AES-GCM, RSA-PSS, RSA-OAEP.
"$CC" -O1 "$HERE/crypto2_probe.c" -o "$OUT/crypto2_probe.exe" -lbcrypt 2>/dev/null
set +e
out2="$(WINDULATOR_ROOT="$WROOT" timeout 40 "$RT" "$OUT/crypto2_probe.exe" 2>/dev/null | tr -d '\r')"
rc2=$?
set -e
echo "$out2"
[ "$rc2" -eq 0 ] || { echo "crypto2 exit $rc2"; ok=0; }
echo "$out2" | grep -qx 'sha1=a9993e364706816aba3e25717850c26c9cd0d89d' || { echo "SHA1 failed"; ok=0; }
echo "$out2" | grep -qx 'sha384=cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7' || { echo "SHA384 failed"; ok=0; }
echo "$out2" | grep -qx 'sha512=ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f' || { echo "SHA512 failed"; ok=0; }
echo "$out2" | grep -qx 'md5=900150983cd24fb0d6963f7d28e17f72' || { echo "MD5 failed"; ok=0; }
echo "$out2" | grep -qx 'hmac=f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8' || { echo "HMAC-SHA256 failed"; ok=0; }
echo "$out2" | grep -qx 'oneshot=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad' || { echo "BCryptHash failed"; ok=0; }
echo "$out2" | grep -qx 'aes-cbc 128=1 192=1 256=1' || { echo "AES-CBC failed"; ok=0; }
echo "$out2" | grep -qx 'aes-gcm ok=1 tamper=c000a002' || { echo "AES-GCM failed"; ok=0; }
echo "$out2" | grep -qx 'rsa-pss sign=00000000 verify=00000000 tampered_rejected=1 siglen=256' || { echo "RSA-PSS failed"; ok=0; }
echo "$out2" | grep -qx 'rsa-oaep enc=00000000 dec=00000000 roundtrip=1' || { echo "RSA-OAEP failed"; ok=0; }
# Certificates
if command -v openssl >/dev/null 2>&1; then
  CERTDIR="$WROOT/certs"; mkdir -p "$CERTDIR"
  openssl req -x509 -newkey rsa:2048 -nodes -keyout "$WROOT/k.pem" -out "$CERTDIR/c.pem" -days 2 -subj "/CN=windulator-test" >/dev/null 2>&1
  cout="$(WINDULATOR_CERTS_DIR="$CERTDIR" WINDULATOR_ROOT="$WROOT" timeout 15 "$RT" "$OUT/cert_probe.exe" "$CERTDIR/c.pem" 2>/dev/null | tr -d '\r')"
  echo "$cout"
  echo "$cout" | grep -qx 'cert decode ok=1 len=[0-9]*' || { echo "cert decode failed"; ok=0; }
  echo "$cout" | grep -qx 'cert subject=windulator-test issuer=windulator-test' || { echo "cert names failed"; ok=0; }
  echo "$cout" | grep -qx 'store first=windulator-test' || { echo "cert store first failed"; ok=0; }
  echo "$cout" | grep -qx 'store certs=1' || { echo "cert store count failed"; ok=0; }
  # P3.9 depth: chain verify (CA-signed leaf OK, unknown-CA leaf
  # CERT_E_UNTRUSTEDROOT 800b0109), CertFindCertificateInStore subject+hash,
  # PFXImportCertStore/PFXVerifyPassword, CryptDecodeObjectEx.
  CW="$WROOT/chain"; mkdir -p "$CW/store"
  openssl req -x509 -newkey rsa:2048 -nodes -keyout "$CW/ca.key" -out "$CW/ca.pem" -days 2 -subj "/CN=Windulator Test CA" >/dev/null 2>&1
  openssl req -newkey rsa:2048 -nodes -keyout "$CW/leaf.key" -out "$CW/leaf.csr" -subj "/CN=windulator-leaf" >/dev/null 2>&1
  openssl x509 -req -in "$CW/leaf.csr" -CA "$CW/ca.pem" -CAkey "$CW/ca.key" -CAcreateserial -out "$CW/leaf.pem" -days 2 >/dev/null 2>&1
  openssl req -x509 -newkey rsa:2048 -nodes -keyout "$CW/other.key" -out "$CW/other.pem" -days 2 -subj "/CN=Other CA" >/dev/null 2>&1
  openssl req -newkey rsa:2048 -nodes -keyout "$CW/bad.key" -out "$CW/bad.csr" -subj "/CN=bad-leaf" >/dev/null 2>&1
  openssl x509 -req -in "$CW/bad.csr" -CA "$CW/other.pem" -CAkey "$CW/other.key" -CAcreateserial -out "$CW/bad.pem" -days 2 >/dev/null 2>&1
  openssl pkcs12 -export -out "$CW/bundle.pfx" -inkey "$CW/leaf.key" -in "$CW/leaf.pem" -certfile "$CW/ca.pem" -passout pass:secret123 >/dev/null 2>&1
  cp "$CW/ca.pem" "$CW/store/"
  "$CC" -O1 "$HERE/cert2_probe.c" -o "$OUT/cert2_probe.exe" -lcrypt32 -ladvapi32 2>/dev/null
  c2="$(WINDULATOR_CERTS_DIR="$CW/store" WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/cert2_probe.exe" "$CW/leaf.pem" "$CW/bad.pem" "$CW/bundle.pfx" secret123 2>/dev/null | tr -d '\r')"
  echo "$c2"
  echo "$c2" | grep -qx 'chain leaf get=1 policy=1 err=00000000' || { echo "valid chain failed"; ok=0; }
  echo "$c2" | grep -qx 'chain bad get=1 policy=1 err=800b0109' || { echo "untrusted chain not rejected"; ok=0; }
  echo "$c2" | grep -qx 'find subject=1 hash=1 same=1' || { echo "CertFindCertificateInStore failed"; ok=0; }
  echo "$c2" | grep -qx 'pfx import=1 certs=1 verifypw=1 badpw=0' || { echo "PFXImportCertStore failed"; ok=0; }
  echo "$c2" | grep -qE '^decode=1 len=[0-9]+ match=1$' || { echo "CryptDecodeObjectEx failed"; ok=0; }
else
  echo "SKIP certs (openssl not present)"
fi
rm -rf "$WROOT"
echo "$out2" | grep -qx 'ecdh-p256 sa=00000000/00000000 derive=00000000/00000000 len=32/32 match=1' || { echo "ECDH P-256 failed"; ok=0; }
echo "$out2" | grep -qE '^ecdsa-p384 sign=00000000 verify=00000000 tampered_rejected=1 siglen=96$' || { echo "ECDSA P-384 failed"; ok=0; }
# P5.8: real-Windows BCrypt layout checks (ECDSA raw r||s 64 bytes, ECCPUBLICBLOB
# "ECCP" magic/cbKey, incremental SHA-256, PBKDF2 HMAC-flag vector).
"$CC" -O1 "$HERE/crypto3_probe.c" -o "$OUT/crypto3_probe.exe" -lbcrypt 2>/dev/null
out3="$(WINDULATOR_ROOT="$WROOT" timeout 20 "$RT" "$OUT/crypto3_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$out3"
echo "$out3" | grep -qx 'ecdsa-p256 sign=00000000 siglen=64 verify=00000000 tampered=1' || { echo "ECDSA P-256 raw sig failed"; ok=0; }
echo "$out3" | grep -qx 'eccpub export=00000000 len=72 magic=31534345 cb=32' || { echo "ECCPUBLICBLOB layout failed"; ok=0; }
echo "$out3" | grep -qx 'eccpub import=00000000 verify_tampered=1 verify_orig=00000000' || { echo "ECCPUBLICBLOB import/verify failed"; ok=0; }
echo "$out3" | grep -qx 'incr-sha256=ba7816bf8f01cfea' || { echo "incremental SHA-256 failed"; ok=0; }
echo "$out3" | grep -qx 'pbkdf2=00000000 120fb6cf' || { echo "PBKDF2 HMAC-flag failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_CRYPTO_PASS"; else echo "P3_MODERN_CRYPTO_FAIL"; exit 1; fi
