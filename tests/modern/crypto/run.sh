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
else
  echo "SKIP certs (openssl not present)"
fi
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_CRYPTO_PASS"; else echo "P3_MODERN_CRYPTO_FAIL"; exit 1; fi
