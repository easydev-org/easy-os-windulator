#!/usr/bin/env bash
# P4.7 easyos backend gate (host-verifiable): the ring-3 easyos loader backend
# (`crates/loader/src/easyos.rs`: no_std EasyHost over the EasySpace kernel
# trait — retype frame, dual-map into server scratch + guest VSpace) is
# exercised on the host through a simulated microkernel (separate guest VSpace
# table, scratch-only host writes, no std in the backend itself).  Verifies
# header/section copying through the scratch view, import binding, page
# protection recording, and base relocation when the preferred base is taken.
# A real easyos kernel (tests/easyos/run.sh / run_windinserver.sh) remains the
# end-to-end gate when the kernel tree is available.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP easyos_backend (mingw compiler not present)"; exit 0; fi
SIM="$ROOT/target/release/examples/easyos_sim"
if [ ! -x "$SIM" ]; then
  ( cd "$ROOT" && cargo build --release --offline -p windulator-loader --example easyos_sim >/dev/null 2>&1 ) || true
fi
[ -x "$SIM" ] || { echo "easyos_sim example build failed"; exit 1; }
WROOT="$(mktemp -d "$WTMP/windulator_easyos_backend.XXXXXX")"
"$CC" -O1 "$ROOT/tests/hello/hello.c" -o "$WROOT/hello.exe" -lkernel32 2>/dev/null
cat > "$WROOT/multi.c" <<'C'
#include <windows.h>
void __main(void) {}
int main(void) {
    HANDLE h = GetStdHandle(STD_OUTPUT_HANDLE);
    const char msg[] = "multi-import guest\n";
    DWORD w = 0;
    WriteFile(h, msg, (DWORD)(sizeof(msg) - 1), &w, 0);
    ExitProcess(3);
    return 0;
}
C
"$CC" -O1 "$WROOT/multi.c" -o "$WROOT/multi.exe" -lkernel32 2>/dev/null
ok=1
for exe in hello.exe multi.exe; do
  out="$("$SIM" < "$WROOT/$exe" 2>&1 | tr -d '\r')"
  echo "$out"
  echo "$out" | grep -qE '^sim base_ok=true entry_ok=true guest_pages=[0-9]+/[0-9]+ covered=true bytes_ok=true imports_ok=[0-9]+ imports_bad=0 protect=[0-9]+ entry_code=true$' || { echo "easyos backend sim failed for $exe"; ok=0; }
  echo "$out" | grep -qE '^reloc base=0x[0-9a-f]+ \(image_base=0x[0-9a-f]+\) imports_ok=[0-9]+ bad=0 reloc_ok=[0-9]+ reloc_bad=0$' || { echo "easyos relocation path failed for $exe"; ok=0; }
  echo "$out" | grep -qx 'EASYOS_BACKEND_SIM_PASS' || { echo "sim did not report PASS for $exe"; ok=0; }
done
rm -rf "$WROOT"
if [ "$ok" -eq 1 ]; then echo "P4_EASYOS_BACKEND_PASS"; else echo "P4_EASYOS_BACKEND_FAIL"; exit 1; fi
