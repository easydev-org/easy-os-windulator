#!/usr/bin/env bash
# P3 multithreaded stress gate: several guest threads hammer the APIs whose
# shared state was moved off `static mut` (kernel32 sync/file/find handles,
# msvcrt rand/errno/find, autostub thunk allocator, LoadLibrary/GetProcAddress,
# heap, INI files).  The probe must finish with all workers OK and consistent
# counters; it is run 3 times to shake out races.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP stress (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/stress.c" -o "$OUT/stress.exe" -lshlwapi 2>/dev/null
for i in 1 2 3; do
  WTMP="$(mktemp -d "${TMPDIR:-/tmp}/stress.XXXXXX")" || WTMP="${TMPDIR:-/tmp}"
  out="$( (cd "$WTMP" && "$RT" "$OUT/stress.exe" 2>/dev/null) || true )"
  echo "$out"
  echo "$out" | grep -q '^stress threads=8 ok=8 counters=[0-9]* tls=1 find=1 api=1$' || { echo "STRESS_GATE_FAIL (run $i)"; rm -rf "$WTMP"; exit 1; }
  rm -rf "$WTMP"
done
echo "STRESS_GATE_PASS"
