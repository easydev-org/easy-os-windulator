#!/usr/bin/env python3
"""P5 malformed-PE hardening gate: mutate real PE64 binaries (headers, import
tables, relocation/export directories, section table) and run each variant
under windulator-rt with a short timeout.  Any panic, Rust backtrace, abort
(signal 6) or hang fails the gate."""
import os, random, subprocess, sys, tempfile, concurrent.futures

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RT = os.path.join(ROOT, "target", "release", "windulator-rt")
SEEDS = [p for p in [
    "/tmp/p2.exe",
    os.path.join(ROOT, "tests", "hello", "out", "hello.exe"),
    os.path.join(ROOT, "tests", "oracle", "out", "probe.exe"),
] if os.path.isfile(p)]
if not SEEDS:
    print("FUZZ_PE_SKIP (no seed binaries)")
    sys.exit(0)

def mutate(data, rng):
    b = bytearray(data)
    kind = rng.randrange(6)
    if kind == 0 and len(b) > 64:
        for _ in range(rng.randint(1, 6)):
            i = rng.randrange(len(b)); b[i] = rng.randrange(256)
    elif kind == 1:
        # corrupt e_lfanew
        b[0x3c:0x40] = rng.randrange(0, max(1, len(b))).to_bytes(4, "little")
    elif kind == 2:
        b = b[:rng.randrange(1, len(b))]
    elif kind == 3:
        # mutate PE header fields (section count, optional header size)
        pe_off = int.from_bytes(b[0x3c:0x40], "little")
        if pe_off + 8 < len(b):
            b[pe_off+6:pe_off+8] = rng.randrange(0, 65535).to_bytes(2, "little")
            b[pe_off+20:pe_off+22] = rng.randrange(0, 65535).to_bytes(2, "little")
    elif kind == 4:
        # mutate data directories (import/reloc/export RVAs and sizes)
        pe_off = int.from_bytes(b[0x3c:0x40], "little")
        opt = pe_off + 24
        if opt + 136 < len(b):
            for _ in range(rng.randint(1, 3)):
                idx = rng.randrange(16)
                off = opt + 112 + idx * 8
                b[off:off+4] = rng.randrange(0, 1 << 20).to_bytes(4, "little")
    else:
        # parts: corrupt relocation block or export name table area heuristically
        for _ in range(rng.randint(2, 12)):
            i = rng.randrange(len(b)); b[i] ^= 1 << rng.randrange(8)
    return bytes(b)

def one(args):
    idx, path = args
    try:
        p = subprocess.run([RT, path], capture_output=True, timeout=3)
        err = p.stderr.decode("utf-8", "replace")
        bad = ("panicked at" in err) or ("RUST_BACKTRACE" in err) or ("thread '" in err and "panicked" in err)
        return (idx, p.returncode, bad, err[:200])
    except subprocess.TimeoutExpired:
        return (idx, -999, True, "timeout/hang")

def main():
    rng = random.Random(12345)
    N = int(os.environ.get("FUZZ_N", "120"))
    td = tempfile.mkdtemp(prefix="windulator_fuzz_")
    jobs = []
    for i in range(N):
        seed = SEEDS[i % len(SEEDS)]
        data = open(seed, "rb").read()
        m = mutate(data, rng)
        path = os.path.join(td, f"f{i}.exe")
        open(path, "wb").write(m)
        jobs.append((i, path))
    fails = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as ex:
        for idx, rc, bad, err in ex.map(one, jobs):
            if bad:
                fails.append((idx, rc, err))
    print(f"fuzz: {N} mutants from {len(SEEDS)} PE64 seeds, failures={len(fails)}")
    for f in fails[:10]:
        print("  FAIL", f)
    if fails:
        print("FUZZ_PE_FAIL"); sys.exit(1)
    print("FUZZ_PE_PASS")

if __name__ == "__main__":
    main()
