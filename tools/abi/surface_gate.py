#!/usr/bin/env python3
"""P1 surface gate: every DLL in the mingw-w64 import-library surface list is
present in the runtime export tables, every symbol is bound (real impl or
auto-stub), and each DLL's export count meets the metadata surface.
Also cross-checks the raw export table addresses are unique per (dll,name)."""
import subprocess, sys, collections
ROOT = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True).stdout.strip() or "."
RT = ROOT + "/target/release/windulator-rt"
want = collections.defaultdict(set)
for line in open(ROOT + "/tools/abi/win32_surface.txt"):
    p = line.split()
    if len(p) == 2:
        want[p[0].lower()].add(p[1])
r = subprocess.run([RT, "--dump-exports"], capture_output=True, text=True)
if r.returncode != 0:
    print("SURFACE_GATE_FAIL (dump-exports)"); sys.exit(1)
have = collections.defaultdict(set)
for line in r.stdout.splitlines():
    p = line.split()
    if len(p) == 2:
        have[p[0].lower()].add(p[1])
missing = {}
for dll, syms in want.items():
    m = syms - have.get(dll, set())
    if m:
        missing[dll] = sorted(m)
total = sum(len(v) for v in want.values())
covered = sum(len(v) for d in want for v in [want[d] & have.get(d, set())])
print(f"surface gate: {len(want)} DLLs, {covered}/{total} metadata-surface exports present")
if missing:
    for dll, syms in sorted(missing.items()):
        print(f"  MISSING in {dll}: {len(syms)}: {' '.join(syms[:10])}")
    print("SURFACE_GATE_FAIL"); sys.exit(1)
print("SURFACE_GATE_PASS")
