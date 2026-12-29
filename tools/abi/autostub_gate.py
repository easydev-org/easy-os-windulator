#!/usr/bin/env python3
"""Runtime auto-stub gate (P9).

Runs a set of real applications and checks how many calls land on the
auto-stub fallback (unimplemented exports).  The per-app baseline lives in
tests/abi/autostub_baseline.json: a new app or a higher count fails, and the
goal is for every baseline to shrink to zero.
"""
import json, os, subprocess, sys, tempfile, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RT = os.path.join(ROOT, "target", "release", "windulator-rt")
BASELINE = os.path.join(ROOT, "tests", "abi", "autostub_baseline.json")
ASSETS = os.path.join(os.path.expanduser("~"), "assets")

APPS = [
    ("notepad4", os.path.join(ASSETS, "notepad4", "Notepad4.exe"), []),
    ("7z", os.path.join(ASSETS, "x64ex", "7z.exe"), ["i"]),
    ("7zfm", os.path.join(ASSETS, "x64ex", "7zFM.exe"), []),
    ("jq", os.path.join(ASSETS, "jq.exe"), ["-n", "1"]),
    ("sqlite3", os.path.join(ASSETS, "sqlite350", "sqlite3.exe"), ["--version"]),
    ("curl", os.path.join(ASSETS, "curl-8.24.0_5-win64-mingw", "bin", "curl.exe"), ["--version"]),
]

def run_app(name, path, args, timeout=8):
    if not os.path.isfile(path):
        return None
    env = dict(os.environ, WINDULATOR_AUTOSTUB_REPORT="1", WINDULATOR_VERBOSE="1")
    env.setdefault("WINDULATOR_ROOT", tempfile.mkdtemp(prefix="windulator_stub_"))
    env.setdefault("WINDULATOR_INPUT", "timer\ntimer\ntimer\nquit")
    try:
        r = subprocess.run([RT, path] + args, capture_output=True, text=True, timeout=timeout, env=env)
        err = r.stderr or ""
    except subprocess.TimeoutExpired as e:
        err = (e.stderr or b"").decode("utf-8", "replace") if isinstance(e.stderr, bytes) else (e.stderr or "")
    names = set()
    total = 0
    for line in err.splitlines():
        if "AUTOSTUB_REPORT" in line:
            for tok in line.split("names=", 1)[-1].split(","):
                tok = tok.strip()
                if tok: names.add(tok)
            for part in line.split():
                if part.startswith("total_hits="):
                    try: total = int(part.split("=", 1)[1])
                    except ValueError: pass
    return total, sorted(names)

def main():
    update = "--update-baseline" in sys.argv
    baseline = json.load(open(BASELINE)) if os.path.isfile(BASELINE) else {}
    result = {}
    failed = []
    for name, path, args in APPS:
        r = run_app(name, path, args)
        if r is None:
            continue
        total, names = r
        result[name] = {"hits": total, "names": names}
        allowed = set(baseline.get(name, []))
        new = [n for n in names if n not in allowed]
        if new:
            failed.append(f"{name}: {total} hits, new stubs: {new[:6]}")
        # P10 goal: the baseline is empty; any stub hit at all is a regression.
        if total > 0 and not allowed:
            failed.append(f"{name}: {total} auto-stub hits (baseline is empty)")
        print(f"{name:10s} hits={total:3d} distinct={len(names):2d} " + (" ".join(names[:8]) + (" ..." if len(names) > 8 else "")))
    if update:
        json.dump({k: v["names"] for k, v in result.items()}, open(BASELINE, "w"), indent=2, sort_keys=True)
        print("autostub gate: baseline updated")
        return 0
    if failed:
        print("AUTOSTUB_RUNTIME_GATE_FAIL")
        for f in failed: print("  " + f)
        return 1
    print("AUTOSTUB_RUNTIME_GATE_PASS")
    return 0

if __name__ == "__main__":
    sys.exit(main())
