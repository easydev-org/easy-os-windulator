#!/usr/bin/env python3
"""windulator API symbol gate (darwulator-style).

Compiles Win32 probe translation units against the real mingw-w64 Windows SDK
import libraries (x86_64) and compares their undefined imports against the
export tables reported by `windulator-rt --dump-exports`.  Imports not yet
implemented are recorded in `gap_baseline.json`; the gate fails on:

  * a probe that no longer compiles (corpus drift),
  * a *new* gap not in the baseline (an unimplemented API newly referenced),
  * a symbol listed in `required.json` (the compatibility contract).

Two tiers are checked:
  * SDK probes (tests/abi/corpus/*.c[cpp]) for the Win32/CRT/network/UI surface
  * L2 binaries (real prebuilt apps such as curl.exe) when present.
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

# Mirrors windulator-rt's API_SET_MAP (contract prefix -> implementation DLL).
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

# Static mingw C++ runtime DLLs are not Win32 surface: track separately so
# they do not obscure Win32 gaps.  L2 binaries must be self-contained.
RUNTIME_ONLY = {"libstdc++-6.dll", "libgcc_s_seh-1.dll", "libwinpthread-1.dll"}

PROBE_LIBS = ["-lkernel32", "-luser32", "-lgdi32", "-lcomctl32", "-lcomdlg32",
              "-lws2_32", "-lbcrypt", "-lcrypt32", "-ladvapi32", "-lshell32",
              "-lshlwapi", "-lole32", "-loleaut32", "-lversion", "-lpsapi",
              "-lwinhttp", "-lwininet", "-liphlpapi", "-lsecur32", "-lnormaliz",
              "-luuid"]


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
            sym = s.split("Symbol:", 1)[1].strip().split(" ")[0]
            # Ordinal imports are printed as "(N)" by llvm-readobj; our export
            # tables use "#N".
            if sym.startswith("(") and sym.endswith(")") and sym[1:-1].isdigit():
                sym = "#" + sym[1:-1]
            out[cur].add(sym)
    return out


def compile_probe(src, out_exe, cc):
    is_cpp = src.endswith(".cpp")
    obj = out_exe + ".o"
    r = run([cc, "-O0", "-c", src, "-o", obj, "-std=c++17" if is_cpp else "-std=c11"])
    if r.returncode != 0:
        return r.stderr
    link = [cc, obj, "-o", out_exe]
    if is_cpp:
        link += ["-static-libgcc", "-static-libstdc++"]
    link += PROBE_LIBS
    r = run(link)
    return r.stderr if r.returncode != 0 else None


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


def collect_dotnet_imports():
    """CoreCLR host contract: import tables of the .NET 8 runtime DLLs."""
    imports = defaultdict(set)
    paths = [
        "/tmp/dnapp/out/coreclr.dll",
        "/tmp/dnapp/out/hostfxr.dll",
        "/tmp/dnapp/out/hostpolicy.dll",
    ]
    for p in paths:
        if os.path.isfile(p):
            for dll, syms in pe_imports(p).items():
                imports[map_dll(dll)].update(syms)
    return imports


def collect_l2_imports():
    imports = defaultdict(set)
    l2 = [p for p in os.environ.get("WINDULATOR_L2_BINARIES", "").split(os.pathsep)
          if p and os.path.isfile(p)]
    for p in [
        "/tmp/curl/curl-8.24.0_4-win64-mingw/bin/curl.exe",
        "/tmp/curl/curl-8.24.0_4-win64-mingw/bin/trurl.exe",
        "/tmp/jq.exe",
        "/tmp/busybox64.exe",
        "/tmp/x64ex/7z.exe",
    ]:
        if os.path.isfile(p) and p not in l2:
            l2.append(p)
    for p in l2:
        for dll, syms in pe_imports(p).items():
            imports[map_dll(dll)].update(syms)
    return imports


def split_gaps(imp, exports):
    """Return (win32_gaps, runtime_gaps): per-DLL sorted lists of missing imports."""
    win, rt = {}, {}
    for dll, syms in sorted(imp.items()):
        if dll.startswith("rt:"):
            rt[dll[3:]] = sorted(syms)
            continue
        have = exports.get(dll, set())
        missing = sorted(s for s in syms if s not in have)
        if missing:
            win[dll] = missing
    return win, rt


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--update-baseline", action="store_true")
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    exports = load_exports()
    api_set_gaps = []
    r_map = run([RT, "--api-set-map"])
    if r_map.returncode == 0:
        for line in r_map.stdout.splitlines():
            parts = line.split()
            if len(parts) == 2 and not exports.get(parts[1].lower()):
                api_set_gaps.append(f"{parts[0]} -> {parts[1]} (no exports)")
    imports, probe_errors = collect_source_imports()
    l2 = collect_l2_imports()
    dn = collect_dotnet_imports()

    baseline = json.load(open(BASELINE)) if os.path.isfile(BASELINE) else {}
    required = json.load(open(REQUIRED)) if os.path.isfile(REQUIRED) else {}
    old = {d: set(v) for d, v in baseline.get("win32", {}).items()}

    win_gaps, rt_gaps = split_gaps(imports, exports)
    l2_gaps, l2_rt_gaps = split_gaps(l2, exports)
    dn_gaps, dn_rt_gaps = split_gaps(dn, exports)
    new_gaps = {}
    for dll, syms in win_gaps.items():
        extra = [s for s in syms if s not in old.get(dll, set())]
        if extra:
            new_gaps[dll] = extra
    missing_required = [f"{dll}!{s}"
                        for dll, syms in required.items()
                        for s in syms
                        if s not in exports.get(dll.lower(), set())]

    def counts(imp, gaps):
        total = sum(len(v) for v in imp.values())
        gap = sum(len(v) for v in gaps.values())
        return total, total - gap

    sdk_total, sdk_cov = counts(imports, win_gaps)
    l2_total, l2_cov = counts(l2, l2_gaps)
    dn_total, dn_cov = counts(dn, dn_gaps)

    summary = {
        "sdk_probe_imports": sdk_total,
        "sdk_probe_covered": sdk_cov,
        "l2_imports": l2_total,
        "l2_covered": l2_cov,
        "probe_errors": probe_errors,
        "gaps": win_gaps,
        "runtime_gaps": rt_gaps,
        "new_gaps": new_gaps,
        "l2_gaps": l2_gaps,
        "dotnet_imports": dn_total,
        "dotnet_covered": dn_cov,
        "missing_required": missing_required,
    }
    # API-set map gate: every contract prefix the runtime advertises must map
    # to a DLL that actually has exports (no dead contract).
    if args.json:
        summary["api_set_gaps"] = api_set_gaps
        print(json.dumps(summary, indent=2, sort_keys=True))
    else:
        print(f"symbol gate: SDK probes {sdk_cov}/{sdk_total} covered, "
              f"L2 binary imports {l2_cov}/{l2_total} covered, "
              f".NET host imports {dn_cov}/{dn_total} covered")
        for e in probe_errors:
            print(f"  PROBE ERROR: {e}")
        for dll, syms in sorted(win_gaps.items()):
            tag = "NEW" if dll in new_gaps else "baseline"
            extra = f" (new: {' '.join(new_gaps[dll][:8])})" if dll in new_gaps else ""
            print(f"  gap [{tag}] {dll}: {len(syms)}{extra}")
        for dll, syms in sorted(l2_gaps.items()):
            print(f"  L2 GAP {dll}: {len(syms)}: {' '.join(syms[:8])}")
        for dll, syms in sorted(dn_gaps.items()):
            print(f"  DOTNET GAP {dll}: {len(syms)}: {' '.join(syms[:8])}")
        for dll, syms in sorted(rt_gaps.items()):
            print(f"  runtime-only {dll}: {len(syms)}")
        for m in missing_required:
            print(f"  MISSING REQUIRED: {m}")
        for m in api_set_gaps:
            print(f"  API-SET GAP: {m}")

    gate_failed = bool(missing_required or api_set_gaps or probe_errors) or bool(new_gaps) or bool(l2_gaps) or bool(dn_gaps)
    if gate_failed and not args.update_baseline:
        sys.exit(1)
    if args.update_baseline:
        json.dump({"win32": win_gaps, "l2": l2_gaps}, open(BASELINE, "w"),
                  indent=2, sort_keys=True)
        print(f"symbol gate: baseline updated "
              f"({sum(len(v) for v in win_gaps.values())} Win32 gaps, "
              f"{sum(len(v) for v in l2_gaps.values())} L2 gaps)")

    if probe_errors or missing_required:
        sys.exit(1)
    if new_gaps and not args.update_baseline:
        sys.exit(1)
    print("SYMBOL_GATE_PASS")


if __name__ == "__main__":
    main()
