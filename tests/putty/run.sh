#!/usr/bin/env bash
# P13 L2 PuTTY CLI gate: plink/pscp (Release 0.85, clang-cl/MSVC) run their
# --version path on windulator without any auto-stub hits.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
PLINK="${PLINK_EXE:-$WTMP/putty/PLINK.EXE}"
PSCP="${PSCP_EXE:-$WTMP/putty/PSCP.EXE}"
PSFTP="${PSFTP_EXE:-$WTMP/putty/PSFTP.EXE}"
[ -f "$PLINK" ] || { echo "SKIP putty (PLINK.EXE not present)"; exit 0; }
ok=1
for exe in "$PLINK" "$PSCP" "$PSFTP"; do
  [ -f "$exe" ] || continue
  out="$(WINDULATOR_VERBOSE=1 WINDULATOR_AUTOSTUB_REPORT=1 timeout 10 "$RT" "$exe" --version 2>&1 | tr -d '\r' || true)"
  echo "$out" | grep -q 'Release 0\.85' || { echo "$(basename "$exe"): version line missing"; ok=0; }
  echo "$out" | grep -q '64-bit x86 Windows' || ok=0
  if echo "$out" | grep -q 'AUTO-STUB'; then echo "$(basename "$exe"): auto-stub hit"; ok=0; fi
done
if [ "$ok" -eq 1 ]; then echo "PHASE_P13_PUTTY_PASS"; else echo "PHASE_P13_PUTTY_FAIL"; exit 1; fi
