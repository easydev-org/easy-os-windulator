#!/usr/bin/env bash
# P5 performance baseline gate: startup time of a minimal PE64 and a real CLI.
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
HELLO="$ROOT/tests/hello/out/hello.exe"
if [ ! -f "$HELLO" ]; then echo "SKIP perf (hello.exe not built)"; exit 0; fi
python3 - "$RT" "$HELLO" <<'PY' > $WTMP/windulator_perf.txt
import subprocess, sys, time
rt, exe = sys.argv[1], sys.argv[2]
def t(args):
    t0 = time.monotonic(); n = 5
    for _ in range(n):
        subprocess.run([rt] + args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
    return (time.monotonic() - t0) / n * 1000.0
print(f"{t([exe]):.1f}")
PY
hms="$(cat $WTMP/windulator_perf.txt)"
echo "perf hello startup_ms=$hms (budget < 1500)"
python3 - "$hms" <<'PY'
import sys
v = float(sys.argv[1]); assert v < 1500.0, f"hello startup too slow: {v}ms"
PY
if [ -f $WTMP/jq.exe ]; then
  python3 - "$RT" <<'PY' > $WTMP/windulator_perf_jq.txt
import subprocess, sys, time
rt = sys.argv[1]
t0 = time.monotonic(); n = 5
for _ in range(n):
    subprocess.run([rt, "$WTMP/jq.exe", "-n", "1"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
print(f"{(time.monotonic() - t0) / n * 1000.0:.1f}")
PY
  jms="$(cat $WTMP/windulator_perf_jq.txt)"
  echo "perf jq -n startup_ms=$jms (budget < 2500)"
  python3 - "$jms" <<'PY'
import sys
v = float(sys.argv[1]); assert v < 2500.0, f"jq startup too slow: {v}ms"
PY
fi
echo "PERF_GATE_PASS"
