#!/usr/bin/env python3
"""windulator API symbol gate (darwulator-style).

Compiles Win32 probe translation units against the real mingw-w64 Windows SDK
import libraries (x86_64) and compares their undefined imports against the
export tables reported by `windulator-rt --dump-exports`.  Imports we do not
implement yet are recorded in `gap_baseline.json`; the gate fails on:

  * any *new* gap not in the baseline (a regression or an unimplemented API
    newly pulled in by a probe),
  * any symbol listed in `required.json` (the compatibility contract).

The corpus has two tiers:
  * SDK probes (tests/abi/corpus/*.c[cpp]) for the Win32/CRT/network/UI surface
  * L2 binaries (real prebuilt apps such as curl.exe) when available.
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile
from collections import defaultdict

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RT = os.path.join(ROOT, "target", "release", "windulator-rt")
BASELINE = os.path.join(ROOT, "tests", "abi", "gap_baseline.json")
REQUIRED = os.path.join(ROOT, "tests", "abi", "required.json")
CORPUS = os.path.join(ROOT, "tests", "abi", "corpus")

# API-set contract prefixes -> the DLL that implements them today.  Mirrors
# windulator-rt's API_SET_MAP.
DLL_ALIASES = {
    "api-ms-win-core": "kernel32.dll",
    "api-ms-win-crt": "ucrtbase.dll",
    "api-set-ms-win-core": "kernel32.dll",
    "api-set-ms-win-crt": "ucrtbase.dll",
    "api-ms-win-security": "advapi32.dll",
    "api-ms-win-service": "advapi32.dll",
    "api-ms-win-shcore": "shcore.dll",
    "api-ms-win-rtcore": "ntdll.dll",
}

# C/C++ runtime DLLs are not our compatibility target as static import
# libraries: mingw C++ binaries that link libstdc++/libgcc dynamically are L2
# programs, and those must be self-contained/static or ship their runtime.
# We still track them separately so they do not obscure Win32 gaps.
RUNTIME_ONLY = {"libstdc++-6.dll", "libgcc_s_seh-1.dll", "libwinpthread-1.dll"}


def map_dll(dll):
    d = dll.lower()
    if d in RUNTIME_ONLY:
        return "rt:" + d
    for prefix, target in DLL_ALIASES.items():
        if d.startswith(prefix):
            return target
    return d


def run(cmd):
    return subprocess.run(cmd, capture_output=True, text=True)


def load_exports():
    r = run([RT, "--dump-exports"])
    if r.returncode != 0:
        sys.exit(f"symbol_gate: cannot run {RT} --dump-exports: {r.stderr.strip()}")
    exports = defaultdict(set)
    for line in r.stdout.splitlines():
        parts = line.split()
        if len(parts) == 2:
            exports[parts[0].lower()].add(parts[1])
    return exports


def pe_imports(path):
    r = run(["llvm-readobj", "--coff-imports", path])
    if r.returncode != 0:
        return {}
    out = defaultdict(set)
    cur = None
    for line in r.stdout.splitlines():
        s = line.strip()
        if s.startswith("Name:"):
            cur = s.split(":", 1)[1].strip().lower()
        elif s.startswith("Symbol:") and cur:
            out[cur].add(s.split("Symbol:", 1)[1].strip().split(" ")[0])
    return out


def compile_probe(src, out_exe, cc):
    is_cpp = src.endswith(".cpp")
    obj = out_exe + ".o"
    cmd = [cc, "-O0", "-c", src, "-o", obj, "-std=c++17" if is_cpp else "-std=c11"]
    r = run(cmd)
    if r.returncode != 0:
        return r.stderr
    if is_cpp:
        # C++ probes link statically so the import table only shows Win32/CRT.
        link = [cc, obj, "-o", out_exe, "-static-libgcc", "-static-libstdc++",
                "-lkernel32", "-luser32", "-lgdi32", "-ladvapi32", "-lws2_32",
                "-lbcrypt", "-lcrypt32", "-lwinhttp", "-lole32", "-lshell32"]
    else:
        libs = ["-lkernel32", "-luser32", "-lgdi32", "-lws2_32", "-lbcrypt",
                "-lcrypt32", "-ladvapi32", "-lshell32", "-lshlwapi", "-lole32",
                "-loleaut32", "-lversion", "-lpsapi", "-lwinhttp", "-lwininet",
                "-liphlpapi", "-lsecur32", "-lnormaliz", "-lcomctl32", "-lcomdlg32",
                "-luuid"]
        link = [cc, obj, "-o", out_exe] + libs
    r = run(link)
    if r.returncode != 0:
        return r.stderr
    return None


def collect_source_imports():
    imports = defaultdict(set)
    errors = []
    if not os.path.isdir(CORPUS):
        return imports, errors
    cc = os.environ.get("CC", "x86_64-w64-mingw32-gcc")
    cxx = os.environ.get("CXX", "x86_64-w64-mingw32-g++")
    with tempfile.TemporaryDirectory(prefix="windulator_abi_") as td:
        for fn in sorted(os.listdir(CORPUS)):
            if not fn.endswith((".c", ".cpp")):
                continue
            src = os.path.join(CORPUS, fn)
            out = os.path.join(td, fn.rsplit(".", 1)[0] + ".exe")
            err = compile_probe(src, out, cxx if fn.endswith(".cpp") else cc)
            if err is not None:
                first = [l for l in err.splitlines() if "error" in l][:2]
                errors.append(f"{fn}: {'; '.join(first) if first else 'compile failed'}")
                continue
            for dll, syms in pe_imports(out).items():
                imports[map_dll(dll)].update(syms)
    return imports, errors


def collect_l2_imports():
    imports = defaultdict(set)
    l2 = [p for p in os.environ.get("WINDULATOR_L2_BINARIES", "").split(os.pathsep)
          if p and os.path.isfile(p)]
    default_curl = "/tmp/curl/curl-8.24.0_4-win64-mingw/bin/curl.exe"
    if os.path.isfile(default_curl) and default_curl not in l2:
        l2.append(default_curl)
    for p in l2:
        for dll, syms in pe_imports(p).items():
            imports[map_dll(dll)].update(syms)
    return imports


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--update-baseline", action="store_true")
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    exports = load_exports()
    imports, probe_errors = collect_source_imports()
    l2 = collect_l2_imports()
    if args.update_baseline:
        os.makedirs(CORPUS, exist_ok=True)

    baseline = json.load(open(BASELINE)) if os.path.isfile(BASELINE) else {}
    required = json.load(open(REQUIRED)) if os.path.isfile(REQUIRED) else {}

    def classify(imp):
        """Split imports into (win32_gaps, runtime_gaps) per DLL."""
        win, rt = {}, {}
        for dll, syms in sorted(imp.items()):
            if dll.startswith("rt:"):
                rt[dll[3:]] = sorted(syms)
                continue
            have = exports.get(dll, set())
            gaps = sorted(s for s in syms if s not in have)
            if gaps:
                win[dll] = gaps
        return win, rt

    win_gaps, rt_gaps = classify(imports)
    win_l2, _ = classify(l2)

    old = {d: set(v) for d, v in baseline.get("win32", {}).items()}
    new_gaps = {}
    for dll, syms in win_gaps.items():
        extra = [s for s in syms if s not in old.get(dll, set())]
        if extra:
            new_gaps[dll] = extra
    # A gap that disappeared from the corpus is fine; the baseline may shrink
    # on --update-baseline.
    missing_required = []
    for dll, syms in required.items():
        for s in syms:
            if s not in exports.get(dll.lower(), set()):
                missing_required.append(f"{dll}!{s}")

    def counts(imp):
        total = sum(len(v) for v in imp.values())
        gap = sum(len(v) for v in classify(imp)[0].values())
        return total, total - gap

    sdk_total, sdk_cov = counts(imports)
    l2_total, l2_cov = counts(l2)

    summary = {
        "sdk_probe_imports": sdk_total,
        "sdk_probe_covered": sdk_cov,
        "l2_imports": l2_total,
        "l2_covered": l2_cov,
        "probe_errors": probe_errors,
        "gaps": win_gaps,
        "runtime_gaps": rt_gaps,
        "new_gaps": new_gaps,
        "l2_gaps": win_l2,
        "missing_required": missing_required,
    }
    if args.json:
        print(json.dumps(summary, indent=2, sort_keys=True))
    else:
        print(f"symbol gate: SDK probes {sdk_cov}/{sdk_total} Win32/CRT imports covered, "
              f"L2 binary imports {l2_cov}/{l2_total} covered")
        for e in probe_errors:
            print(f"  PROBE ERROR: {e}")
        for dll, syms in sorted(win_gaps.items()):
            if dll in new_gaps:
                print(f"  NEW GAP {dll}: {len(syms)} (new: {' '.join(new_gaps[dll][:8])})")
        for dll, syms in sorted(win_l2.items()):
            print(f"  L2 GAP {dll}: {len(syms)}: {' '.join(syms[:8])}")
        for m in missing_required:
            print(f"  MISSING REQUIRED: {m}")

    if args.update_baseline:
        baseline = {"win32": win_gaps, "l2": win_l2}
        json.dump(baseline, open(BASELINE, "w"), indent=2, sort_keys=True)
        print(f"symbol gate: baseline updated "
              f"({sum(len(v) for v in win_gaps.values())} Win32 gaps, "
              f"{sum(len(v) for v in win_l2.values())} L2 gaps)")

    if probe_errors or new_gaps or missing_required:
        sys.exit(1)
    print("SYMBOL_GATE_PASS")


if __name__ == "__main__":
    main()
