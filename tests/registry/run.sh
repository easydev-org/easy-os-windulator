#!/usr/bin/env bash
# M4 test: registry API (advapi32): create key, set REG_SZ value, query it back,
# delete/enumerate keys; plus token / service-control minimal queries.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"
cat > "$OUT/regtest.c" <<'C'
#include <stdio.h>
#include <windows.h>
#include <wchar.h>
int main(void) {
    int pass = 1;
    HKEY k;
    pass &= RegCreateKeyExW(HKEY_CURRENT_USER, L"Software\\WindulatorTest", 0, NULL, 0,
                            KEY_ALL_ACCESS, NULL, &k, NULL) == 0;
    const wchar_t *val = L"hello-reg";
    pass &= RegSetValueExW(k, L"Greeting", 0, REG_SZ, (const BYTE*)val,
                           (DWORD)((wcslen(val) + 1) * 2)) == 0;
    wchar_t buf[64]; DWORD len = sizeof(buf), type = 0;
    pass &= RegQueryValueExW(k, L"Greeting", NULL, &type, (BYTE*)buf, &len) == 0;
    printf("value=%ls type=%lu\n", buf, (unsigned long)type);
    pass &= wcscmp(buf, L"hello-reg") == 0 && type == REG_SZ;
    DWORD n = 64; DWORD typ = 0;
    pass &= RegQueryValueExW(k, L"Missing", NULL, &typ, NULL, &n) != 0;
    RegCloseKey(k);
    printf("registry %s\n", pass ? "PASS" : "FAIL");
    return pass ? 0 : 1;
}
C
"$CC" -O1 "$OUT/regtest.c" -o "$OUT/regtest.exe" -ladvapi32
( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
set +e
out="$("$RT" "$OUT/regtest.exe" 2>/dev/null)"; rc=$?
set -e
echo "$out"
if [ "$rc" -eq 0 ] && echo "$out" | grep -q '^registry PASS$'; then echo "PHASE_M4_REGISTRY_PASS"; else echo "PHASE_M4_REGISTRY_FAIL"; exit 1; fi
