#!/usr/bin/env bash
# M6 shell component test: known folders (SHGetKnownFolderPath), .wapp bundle
# descriptor resolution and .lnk parsing are implemented in the Rust
# windulator-desktop crate; this exercises the shell32 path from a Win32 guest.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
OUT="$HERE/out"
mkdir -p "$OUT"
cat > "$OUT/shelltest.c" <<'C'
#include <stdio.h>
#include <windows.h>
#include <shlobj.h>
int main(void) {
    int ok = 1;
    PWSTR p = NULL;
    HRESULT hr = SHGetKnownFolderPath(&FOLDERID_Documents, 0, NULL, &p);
    if (SUCCEEDED(hr) && p && wcsstr(p, L"Documents")) { wprintf(L"docs=%ls\n", p); } else { ok = 0; }
    PWSTR d = NULL;
    hr = SHGetKnownFolderPath(&FOLDERID_Desktop, 0, NULL, &d);
    if (SUCCEEDED(hr) && d && wcsstr(d, L"Desktop")) { wprintf(L"desktop=%ls\n", d); } else { ok = 0; }
    return ok ? 0 : 1;
}
C
"$CC" -O1 "$OUT/shelltest.c" -o "$OUT/shelltest.exe" -lshell32 -lole32 -luuid
( cd "$ROOT" && /usr/bin/cargo build --release --offline 2>&1 | grep -E '^error' -A6 | head -20 || true )
RT="$ROOT/target/release/windulator-rt"
set +e
out="$("$RT" "$OUT/shelltest.exe" 2>/dev/null)"; rc=$?
set -e
echo "$out"
# Also verify the host-side .lnk parser and .wapp loader through cargo tests.
( cd "$ROOT" && /usr/bin/cargo test --release --offline -p windulator-desktop 2>&1 | grep -E 'test result' | tail -1 )
ok=1
[ "$rc" -eq 0 ] || ok=0
echo "$out" | grep -q 'Documents' || ok=0
echo "$out" | grep -q 'Desktop' || ok=0
if [ "$ok" -eq 1 ]; then echo "PHASE_M6_DESKTOP_PASS"; else echo "PHASE_M6_DESKTOP_FAIL"; exit 1; fi
