#!/usr/bin/env bash
# P6.0 differential oracle: run the SAME probe exe on the live Windows 11 guest
# (easyvm-windows ghcr disk under QEMU/KVM, driven through $HOME/winvm/g.py)
# and on windulator-rt, normalize volatile fields and diff the output.
#
# Any drift fails the gate.  Probes that cannot be compared meaningfully
# because the agent session differs from a normal interactive desktop session
# (SYSTEM token, no local test servers) are listed in SKIP with the reason and
# reported as explicit SKIP lines (see docs/REAL_WINDOWS_DIFFS.md).
#
# Skips cleanly when the VM/agent is not running, so it is safe in the default
# matrix (tests/run_all.sh).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
WINVM="${WINVM_DIR:-$HOME/winvm}"
G="$WINVM/g.py"
CC="${CC:-x86_64-w64-mingw32-gcc}"
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
if [ ! -f "$G" ] || ! command -v python3 >/dev/null 2>&1; then
  echo "SKIP oracle_diff_real (winvm agent tools not present)"; exit 0
fi
if ! timeout 10 python3 "$G" exec "cmd /c echo ping" >/dev/null 2>&1; then
  echo "SKIP oracle_diff_real (Windows 11 VM/agent not running; run $WINVM/startvm.sh)"; exit 0
fi
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP oracle_diff_real (mingw compiler not present)"; exit 0; fi

OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$ROOT/tests/modern/sys/sys_probe.c"     -o "$OUT/sys_probe.exe"     -lwintrust -luser32 -ladvapi32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/winrt/winrt_probe.c" -o "$OUT/winrt_probe.exe"  -lole32 -luser32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/crypto/crypto_probe.c"  -o "$OUT/crypto_probe.exe"  -lbcrypt -lcrypt32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/crypto/crypto2_probe.c" -o "$OUT/crypto2_probe.exe" -lbcrypt 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/crypto/crypto3_probe.c" -o "$OUT/crypto3_probe.exe" -lbcrypt 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/com/com_probe.c"        -o "$OUT/com_probe.exe"    -lole32 -luuid -luser32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/d3d11/d3d11_probe2.c"   -o "$OUT/d3d11_probe2.exe" -ld3d11 -ldxgi -luser32 -ldxguid -luuid 2>/dev/null

python3 - "$OUT" "$G" "$RT" "$WTMP" <<'PYE'
import sys, os, subprocess, re, tempfile, shutil, difflib
OUT, G, RT, WTMP = sys.argv[1:5]

PROBES = ["sys_probe.exe", "winrt_probe.exe", "crypto_probe.exe", "crypto2_probe.exe",
          "crypto3_probe.exe", "com_probe.exe", "d3d11_probe2.exe"]

# Probes not compared here, with the reason (environment-only difference; the
# probe still has its own windulator gate in tests/modern/*):
SKIP = {
    "sys3_probe.exe": "agent runs as SYSTEM (elev=1, S-1-5-18, 27 services) vs windulator standard user",
    "net_probe.exe": "needs host-local test servers (guest cannot reach host 127.0.0.1)",
    "net2_probe.exe": "needs host-local test servers",
    "net3_probe.exe": "needs host-local test servers",
    "ipc_probe.exe": "windulator-specific pipe dir / in-process server",
    "rpc2_probe.exe": "windulator-specific pipe dir / in-process server",
    "fs_probe.exe": "host path mapping and cwd differ",
    "async_probe.exe": "IOCP readiness timing (ran=N)",
    "abi_probe.exe": "crashes on the real guest in its UCRT section",
}

def norm(s):
    out = []
    for l in s.replace("\r", "").split("\n"):
        if not l.strip():
            continue
        l = re.sub(r"\bran=\d+", "ran=X", l)
        l = re.sub(r"\bmem=\d+MB", "mem=XMB", l)
        l = re.sub(r"\bprocs=\d+", "procs=X", l)
        l = re.sub(r"\b\d+(\.\d+)?\s*ms\b", "X ms", l)
        out.append(l)
    return out

def win_run(name):
    win = "C:\\Users\\user\\AppData\\Local\\Temp\\" + name
    subprocess.run([sys.executable, G, "put", os.path.join(OUT, name), win], capture_output=True, timeout=180)
    r = subprocess.run([sys.executable, G, "exec", "cmd /c " + win], capture_output=True, text=True, timeout=300)
    return r.stdout

def wind_run(name):
    d = tempfile.mkdtemp(dir=WTMP)
    try:
        r = subprocess.run([RT, os.path.join(OUT, name)], capture_output=True, text=True, timeout=60,
                           cwd=d, env={**os.environ, "WINDULATOR_ROOT": d})
        return r.stdout
    finally:
        shutil.rmtree(d, ignore_errors=True)

ok = True
for name in PROBES:
    a, b = norm(win_run(name)), norm(wind_run(name))
    if a == b:
        print(f"OK   {name}: {len(a)} lines match (real Win11 == windulator)")
    else:
        ok = False
        print(f"DIFF {name}: win11={len(a)} windulator={len(b)}")
        for line in list(difflib.unified_diff(b, a, "windulator", "win11", lineterm="", n=0))[:40]:
            if line.startswith(("---", "+++", "@@")):
                continue
            print("   ", line[:200])
for name, why in SKIP.items():
    print(f"SKIP {name}: {why}")
print("ORACLE_DIFF_REAL_PASS" if ok else "ORACLE_DIFF_REAL_FAIL")
sys.exit(0 if ok else 1)
PYE
