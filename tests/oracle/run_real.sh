#!/usr/bin/env bash
# Real Windows 11 oracle: run the oracle probes on the live Windows 11 guest
# (easyvm-windows ghcr disk booted under QEMU/KVM, driven through the
# easyvm-agent reverse channel in $HOME/winvm) and compare the normalized
# output with tests/oracle/golden/*.txt.  Skips cleanly when the VM/agent is
# not running, so it is safe in the default test matrix.
#
# Prerequisites (see REAL_WINDOWS.md):
#   $HOME/winvm/startvm.sh    boots QEMU with the windows-11.raw disk + agent
#   $HOME/winvm/agentserver.py + g.py  host-side agent control channel
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
OUT="$HERE/out"; mkdir -p "$OUT"
WINVM="${WINVM_DIR:-$HOME/winvm}"
CC="${CC:-x86_64-w64-mingw32-gcc}"
G="$WINVM/g.py"
if [ ! -f "$G" ] || ! command -v python3 >/dev/null 2>&1; then
  echo "SKIP real_windows_oracle (winvm agent tools not present)"; exit 0
fi
if ! timeout 10 python3 "$G" exec "cmd /c echo ping" >/dev/null 2>&1; then
  echo "SKIP real_windows_oracle (Windows 11 VM/agent not running; run $WINVM/startvm.sh)"
  exit 0
fi
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP real_windows_oracle (mingw compiler not present)"; exit 0; fi
"$CC" -O1 "$HERE/probe.c" -o "$OUT/probe.exe" 2>/dev/null
"$CC" -O1 "$HERE/probe2.c" -o "$OUT/probe2.exe" 2>/dev/null
"$CC" -O1 "$HERE/probe3.c" -o "$OUT/probe3.exe" -lshlwapi -lgdi32 2>/dev/null
"$CC" -O1 "$HERE/probe_gui.c" -o "$OUT/probe_gui.exe" -luser32 -lgdi32 -lcomctl32 2>/dev/null
"$CC" -O1 "$HERE/probe4.c" -o "$OUT/probe4.exe" -lole32 -luser32 -lgdi32 2>/dev/null
# upload all probes to C:\Users\user\AppData\Local\Temp
for e in probe.exe probe2.exe probe3.exe probe_gui.exe probe4.exe; do
  python3 "$G" put "$OUT/$e" "C:\\Users\\user\\AppData\\Local\\Temp\\$e" >/dev/null
done
# P6.0: also upload the P3-P5 probes and capture/compare them against the
# committed win11_<probe>.txt golden files (same normalization as diff_real.sh).
for e in sys_probe.exe winrt_probe.exe crypto_probe.exe crypto2_probe.exe crypto3_probe.exe com_probe.exe d3d11_probe2.exe; do
  [ -f "$ROOT/tests/modern/${e%%_probe*}/$e" ] || true
done
"$CC" -O1 "$ROOT/tests/modern/sys/sys_probe.c"     -o "$OUT/sys_probe.exe"     -lwintrust -luser32 -ladvapi32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/winrt/winrt_probe.c" -o "$OUT/winrt_probe.exe"  -lole32 -luser32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/crypto/crypto_probe.c"  -o "$OUT/crypto_probe.exe"  -lbcrypt -lcrypt32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/crypto/crypto2_probe.c" -o "$OUT/crypto2_probe.exe" -lbcrypt 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/crypto/crypto3_probe.c" -o "$OUT/crypto3_probe.exe" -lbcrypt 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/com/com_probe.c"        -o "$OUT/com_probe.exe"    -lole32 -luuid -luser32 2>/dev/null
"$CC" -O1 "$ROOT/tests/modern/d3d11/d3d11_probe2.c"   -o "$OUT/d3d11_probe2.exe" -ld3d11 -ldxgi -luser32 -ldxguid -luuid 2>/dev/null
for e in sys_probe.exe winrt_probe.exe crypto_probe.exe crypto2_probe.exe crypto3_probe.exe com_probe.exe d3d11_probe2.exe; do
  python3 "$G" put "$OUT/$e" "C:\\Users\\user\\AppData\\Local\\Temp\\$e" >/dev/null
done
python3 - "$HERE" "$G" <<'PYE'
import sys, os, subprocess, re, difflib
HERE, G = sys.argv[1], sys.argv[2]
def run(name, args=""):
    cmd = "cmd /c C:\\Users\\user\\AppData\\Local\\Temp\\" + name + ((" " + args) if args else "")
    r = subprocess.run([sys.executable, G, "exec", cmd], capture_output=True, text=True, timeout=300)
    return r.stdout.replace("\r", ""), r.stderr
def norm1(s):
    out = []
    for l in s.split("\n"):
        if not l: continue
        if re.match(r"^tmpname\.ok=\d+", l): l = "tmpname.ok=X"
        elif l.startswith("path.full="): l = "path.full=X"
        elif l.startswith("path.cwd_nonempty="): l = "path.cwd_nonempty=X"
        elif l == "console.writefile": continue
        out.append(l)
    return sorted(out)
def norm2(s): return [re.sub(r"^tmpname\.ok=\d+", "tmpname.ok=X", l) for l in s.split("\n") if l]
def norm3(s): return [re.sub(r"^path\.long\.self=1 len=\d+", "path.long.self=1 len=X", l) for l in s.split("\n") if l]
def norm4(s): return [l for l in s.split("\n") if l]
def norm_gui(s): return [l for l in s.split("\n") if l and not re.match(r"^gdi (text|unicode) ", l)]
def normp(s):
    out = []
    for l in s.split("\n"):
        if not l.strip(): continue
        l = re.sub(r"\bran=\d+", "ran=X", l)
        l = re.sub(r"\bmem=\d+MB", "mem=XMB", l)
        l = re.sub(r"\bprocs=\d+", "procs=X", l)
        l = re.sub(r"\b\d+(\.\d+)?\s*ms\b", "X ms", l)
        out.append(l)
    return out
jobs = [("probe.exe", "arg1", "win11_probe.txt", norm1), ("probe2.exe", "", "win11_probe2.txt", norm2),
        ("probe3.exe", "", "win11_probe3.txt", norm3), ("probe_gui.exe", "", "win11_gui.txt", norm_gui),
        ("probe4.exe", "", "win11_probe4.txt", norm4),
        ("sys_probe.exe", "", "win11_sys_probe.txt", normp), ("winrt_probe.exe", "", "win11_winrt_probe.txt", normp),
        ("crypto_probe.exe", "", "win11_crypto_probe.txt", normp), ("crypto2_probe.exe", "", "win11_crypto2_probe.txt", normp),
        ("crypto3_probe.exe", "", "win11_crypto3_probe.txt", normp), ("com_probe.exe", "", "win11_com_probe.txt", normp),
        ("d3d11_probe2.exe", "", "win11_d3d11_probe2.txt", normp)]
ok = True
for exe, args, golden, norm in jobs:
    ours, err = run(exe, args)
    gold = open(os.path.join(HERE, "golden", golden), errors="replace").read()
    a, b = norm(ours), norm(gold)
    if a == b:
        print(f"real-windows {golden}: {len(a)} lines match")
    else:
        ok = False
        print(f"real-windows {golden}: DIFF ours={len(a)} golden={len(b)}")
        for line in list(difflib.unified_diff(b, a, "golden", "windows11", lineterm=""))[:30]:
            print("   ", line)
print("REAL_WINDOWS_ORACLE_PASS" if ok else "REAL_WINDOWS_ORACLE_FAIL")
sys.exit(0 if ok else 1)
PYE
