#!/usr/bin/env bash
# P4 system framework breadth gate: BCrypt SHA-256/HMAC/AES-CBC/RNG, Crypt32
# base64/hex conversions, Advapi32 registry/username/CryptoAPI, Shlwapi path
# helpers, Shell32 known folders, COM GUID/task memory.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP framework (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/crypto.c" -o "$OUT/crypto.exe" -lbcrypt -lcrypt32 -ladvapi32 -lshlwapi -lshell32 -lole32 2>/dev/null
WINDULATOR_ROOT="$(mktemp -d "$WTMP/windulator_fw_root.XXXXXX")"
export WINDULATOR_ROOT
"$ROOT/target/release/windesktop" layout >/dev/null 2>&1 || true
out="$(WINDULATOR_REGISTRY="$OUT/registry.txt" "$RT" "$OUT/crypto.exe" 2>/dev/null | tr -d '\r')"
echo "$out"
ok=1
echo "$out" | grep -q '^bcrypt.sha256_abc=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad$' || ok=0
echo "$out" | grep -q '^bcrypt.hmac_key_data=5031fe3d989c6d1537a013fa6e739da23463fdaec3b70137d828e36ace221bd0$' || ok=0
echo "$out" | grep -q '^bcrypt.rand_ok=1 nz=1$' || ok=0
echo "$out" | grep -q '^bcrypt.aes_key=1$' || ok=0
echo "$out" | grep -q '^bcrypt.aes_enc=1 n=32$' || ok=0
echo "$out" | grep -q '^bcrypt.aes_dec=1 match=1$' || ok=0
echo "$out" | grep -q '^crypt32.b64=3q2+7w==$' || ok=0
echo "$out" | grep -q '^crypt32.unb64=1 len=4 match=1$' || ok=0
echo "$out" | grep -q '^advapi.reg_dword=305419896 type=1$' || ok=0
echo "$out" | grep -q '^advapi.username_ok=1$' || ok=0
echo "$out" | grep -q '^advapi.random=1 nz=1$' || ok=0
echo "$out" | grep -q '^shlwapi.combine=C:\\Users\\user\\Documents\\a.txt$' || ok=0
echo "$out" | grep -q '^shlwapi.exists_win=1$' || ok=0
echo "$out" | grep -q '^shlwapi.remove_spec=C:\\dir$' || ok=0
echo "$out" | grep -q '^com.guid_ok=1 variant_ok=1$' || ok=0
echo "$out" | grep -q '^com.taskmem_ok=1$' || ok=0
rm -rf "$WINDULATOR_ROOT"
if [ "$ok" -eq 1 ]; then echo "PHASE_FRAMEWORK_PASS"; else echo "PHASE_FRAMEWORK_FAIL"; exit 1; fi
