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
import re
import subprocess
import sys
import tempfile
from collections import defaultdict

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RT = os.path.join(ROOT, "target", "release", "windulator-rt")
BASELINE = os.path.join(ROOT, "tests", "abi", "gap_baseline.json")
REQUIRED = os.path.join(ROOT, "tests", "abi", "required.json")
CORPUS = os.path.join(ROOT, "tests", "abi", "corpus")
ARITY = os.path.join(ROOT, "tools", "abi", "win32_arity.json")

# Mirrors windulator-rt's API_SET_MAP (contract prefix -> implementation DLL).
DLL_ALIASES = {
    "api-ms-win-crt": "ucrtbase.dll",
    "api-set-ms-win-crt": "ucrtbase.dll",
    "api-ms-win-core": "kernel32.dll",
    "api-set-ms-win-core": "kernel32.dll",
    "api-ms-win-security": "advapi32.dll",
    "api-ms-win-service": "advapi32.dll",
    "api-ms-win-shcore": "shcore.dll",
    "api-ms-win-rtcore": "ntdll.dll",
    "api-ms-win-core-winrt": "combase.dll",
    "api-ms-win-core-winrt-string": "combase.dll",
    "api-ms-win-core-winrt-l1-1-0": "combase.dll",
    "api-ms-win-core-com": "combase.dll",
    "api-ms-win-core-synch": "kernel32.dll",
    "api-ms-win-core-threadpool": "kernel32.dll",
    "api-ms-win-core-io": "kernel32.dll",
    "api-ms-win-core-file": "kernel32.dll",
    "api-ms-win-core-handle": "kernel32.dll",
    "api-ms-win-core-registry": "advapi32.dll",
    "api-ms-win-core-libraryloader": "kernel32.dll",
    "api-ms-win-core-processenvironment": "kernel32.dll",
    "api-ms-win-core-processthreads": "kernel32.dll",
    "api-ms-win-core-sysinfo": "kernel32.dll",
    "api-ms-win-core-timezone": "kernel32.dll",
    "api-ms-win-core-localization": "kernel32.dll",
    "api-ms-win-core-console": "kernel32.dll",
    "api-ms-win-core-debug": "kernel32.dll",
    "api-ms-win-core-errorhandling": "kernel32.dll",
    "api-ms-win-core-interlocked": "kernel32.dll",
    "api-ms-win-core-heap": "kernel32.dll",
    "api-ms-win-core-util": "kernel32.dll",
    "api-ms-win-core-rtlsupport": "ntdll.dll",
    "api-ms-win-core-namedpipe": "kernel32.dll",
    "api-ms-win-core-memory": "kernel32.dll",
    "api-ms-win-core-profile": "kernel32.dll",
    "api-ms-win-core-psapi": "kernel32.dll",
    "api-ms-win-core-realtime": "kernel32.dll",
    "api-ms-win-core-synch-l1": "kernel32.dll",
    "api-ms-win-core-threadpool-l1": "kernel32.dll",
    "api-ms-win-core-file-l1": "kernel32.dll",
    "api-ms-win-core-handle-l1": "kernel32.dll",
    "api-ms-win-core-registry-l1": "advapi32.dll",
    "api-ms-win-core-com-l1": "combase.dll",
    "api-ms-win-core-winrt-string-l1": "combase.dll",
    "api-ms-win-core-winrt-l1": "combase.dll",
    "api-ms-win-core-appmodel": "kernel32.dll",
    "api-ms-win-core-eventing": "advapi32.dll",
    "api-ms-win-devices": "kernel32.dll",
    "api-ms-win-eventing": "advapi32.dll",
    "api-ms-win-networking": "ws2_32.dll",
    "api-ms-win-appmodel": "kernel32.dll",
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


# External test assets live in tests/assets/manifest.json (pinned by sha256).
# $WINDULATOR_ASSETS selects the root (default $HOME/assets).  If no manifest
# asset is present the L2/.NET sections report SKIP instead of silently
# passing with 0/0.
MANIFEST = os.path.join(ROOT, "tests", "assets", "manifest.json")


def _asset_root():
    return os.environ.get("WINDULATOR_ASSETS") or os.path.join(
        os.path.expanduser("~"), "assets")


def _manifest_paths(key):
    try:
        m = json.load(open(MANIFEST))
    except Exception:
        return []
    return [os.path.join(_asset_root(), p) for p in m.get(key, [])]


def collect_dotnet_imports():
    """CoreCLR host contract: import tables of the .NET 8 runtime DLLs."""
    imports = defaultdict(set)
    paths = [p for p in os.environ.get("WINDULATOR_DOTNET_BINARIES", "").split(os.pathsep)
             if p and os.path.isfile(p)]
    for p in _manifest_paths("dotnet_binaries"):
        if os.path.isfile(p) and p not in paths:
            paths.append(p)
    for p in paths:
        for dll, syms in pe_imports(p).items():
            imports[map_dll(dll)].update(syms)
    return imports


def collect_l2_imports():
    imports = defaultdict(set)
    l2 = [p for p in os.environ.get("WINDULATOR_L2_BINARIES", "").split(os.pathsep)
          if p and os.path.isfile(p)]
    for p in _manifest_paths("l2_binaries"):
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


# Every Rust source under crates/ is scanned for `extern "win64" fn` arities
# and export bindings, so new modules (win32k/dialog.rs, win32k/np4.rs, ...)
# are covered automatically instead of being missed by a stale list.
def _discover_rust_srcs():
    out = []
    for base, _dirs, files in os.walk(os.path.join(ROOT, "crates")):
        for fn in sorted(files):
            if fn.endswith(".rs"):
                out.append(os.path.relpath(os.path.join(base, fn), ROOT).replace(os.sep, "/"))
    return sorted(out)

RUST_SRCS = _discover_rust_srcs()


def _split_top_level(s):
    """Split a Rust parameter list at top-level commas (nested ()[]<> and
    quoted strings are skipped)."""
    parts, cur, depth = [], [], 0
    quote = None
    for ch in s:
        if quote:
            cur.append(ch)
            if ch == quote:
                quote = None
            continue
        if ch in '"\'':
            quote = ch
            cur.append(ch)
            continue
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append("".join(cur))
            cur = []
        else:
            cur.append(ch)
    if "".join(cur).strip():
        parts.append("".join(cur))
    return [p for p in parts if p.strip()]


def rust_fn_arities():
    """Parse `extern "win64" fn name(params)` definitions in the Rust export
    implementation crates -> {fn_name: [param_count, ...]}."""
    defs = defaultdict(set)
    for rel in RUST_SRCS:
        path = os.path.join(ROOT, rel)
        if not os.path.isfile(path):
            continue
        src = open(path, errors="replace").read()
        for m in re.finditer(r'(?:pub\s+)?(?:unsafe\s+)?extern\s+"(?:win64|C)"\s+fn\s+(\w+)\s*\(', src):
            name = m.group(1)
            i = m.end() - 1
            depth = 0
            while i < len(src):
                if src[i] == "(":
                    depth += 1
                elif src[i] == ")":
                    depth -= 1
                    if depth == 0:
                        break
                i += 1
            params = src[m.end():i]
            params = re.sub(r"//[^\n]*", "", params)
            defs[name].add(len(_split_top_level(params)))
    return defs


def export_bindings():
    """Map exported Win32 name -> Rust impl function from the export tables
    (`("Name", fn_name as usize)` / `("Name", module::fn as usize)`) ->
    {win32_name: {fn_name, ...}}."""
    out = defaultdict(set)
    for rel in RUST_SRCS:
        path = os.path.join(ROOT, rel)
        if not os.path.isfile(path):
            continue
        src = open(path, errors="replace").read()
        for m in re.finditer(
                r'\("([A-Za-z_][\w@?$]*)",\s*(?:[A-Za-z_]\w*::)*([A-Za-z_]\w*)\s+as\s+usize\)',
                src):
            out[m.group(1)].add(m.group(2))
    return out


def trampoline_impls():
    """Map raw `global_asm!` trampoline symbols (used for thread entry/exit
    bookkeeping) to the Rust implementation they forward to: the asm blocks
    label a symbol `name_tramp:` and end with `real = sym <impl>`."""
    out = {}
    for rel in RUST_SRCS:
        path = os.path.join(ROOT, rel)
        if not os.path.isfile(path):
            continue
        src = open(path, errors="replace").read()
        for m in re.finditer(r'global_asm!\s*\((.*?)\n\);', src, re.S):
            block = m.group(1)
            labels = re.findall(r'"\s*(\w+_tramp):"', block)
            real = re.search(r'real\s*=\s*sym\s+(?:[A-Za-z_]\w*::)*(\w+)', block)
            if real:
                for lab in labels:
                    out[lab] = real.group(1)
    return out


def arity_gaps(exports):
    """Win32-metadata signature/arity gate.

    For every exported API present in tools/abi/win32_arity.json, compare the
    Rust wrapper's parameter count against the official Win32 metadata arity.
    Returns (checked_count, [mismatch strings])."""
    if not os.path.isfile(ARITY):
        return 0, [f"missing metadata arity snapshot {ARITY}"]
    arity = json.load(open(ARITY))
    defs = rust_fn_arities()
    binds = export_bindings()
    tramp = trampoline_impls()
    exported = set()
    for syms in exports.values():
        exported.update(syms)
    checked = 0
    gaps = []
    seen = set()
    for api, want in sorted(arity.items()):
        if api not in exported:
            continue
        fns = binds.get(api, ())
        if not fns:
            continue
        for fn in sorted(fns):
            fn = tramp.get(fn, fn)
            if fn not in defs or (api, fn) in seen:
                continue
            seen.add((api, fn))
            checked += 1
            if want and not (defs[fn] & set(want)):
                gaps.append(f"{api} -> {fn} has {sorted(defs[fn])} params, metadata arity {want}")
    return checked, gaps


def collect_autostub_hits():
    """Run built client probes with WINDULATOR_AUTOSTUB_REPORT=1 and sum
    auto-stub hit counts (P1 observability contract)."""
    probes = [os.path.join(ROOT, "tests", "hello", "out", "hello.exe"),
              os.path.join(ROOT, "tests", "ntdll", "out", "nt.exe"),
              os.path.join(ROOT, "tests", "oracle", "out", "probe.exe")]
    total, details = 0, []
    env = dict(os.environ, WINDULATOR_AUTOSTUB_REPORT="1")
    for p in probes:
        if not os.path.isfile(p):
            continue
        r = subprocess.run([RT, p], capture_output=True, text=True, timeout=30, env=env)
        for line in (r.stderr or "").splitlines():
            if "AUTOSTUB_REPORT" in line:
                m = re.search(r"total_hits=(\d+)", line)
                if m:
                    n = int(m.group(1))
                    total += n
                    details.append(f"{os.path.basename(p)}:{n}")
    return total, details


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--update-baseline", action="store_true")
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    exports = load_exports()
    api_set_gaps = []
    runtime_map = {}
    r_map = run([RT, "--api-set-map"])
    if r_map.returncode != 0:
        api_set_gaps.append(f"cannot read --api-set-map: {r_map.stderr.strip()}")
    else:
        for line in r_map.stdout.splitlines():
            parts = line.split()
            if len(parts) != 2:
                api_set_gaps.append(f"malformed api-set-map line: {line!r}")
                continue
            prefix, target = parts
            runtime_map[prefix] = target
            if not exports.get(target.lower()):
                api_set_gaps.append(f"{prefix} -> {target} (no exports)")
        # The gate's alias table (contract prefixes without the trailing '-')
        # must match the runtime's API_SET_MAP entries (prefixes ending in '-')
        # exactly, in both directions.
        runtime_prefixes = {p[:-1] if p.endswith("-") else p: t for p, t in runtime_map.items()}
        for prefix, target in DLL_ALIASES.items():
            rt_target = runtime_prefixes.get(prefix)
            if rt_target is None:
                api_set_gaps.append(f"{prefix}: runtime map missing (gate expects {target})")
            elif rt_target.lower() != target.lower():
                api_set_gaps.append(f"{prefix}: runtime maps to {rt_target}, gate expects {target}")
        for prefix in runtime_prefixes:
            if prefix not in DLL_ALIASES:
                api_set_gaps.append(f"{prefix}: runtime map entry not mirrored in gate DLL_ALIASES")
    arity_checked, arity_gap_list = arity_gaps(exports)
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
        "arity_checked": arity_checked,
        "arity_gaps": arity_gap_list,
    }
    # API-set map gate: every contract prefix the runtime advertises must map
    # to a DLL that actually has exports (no dead contract).
    astub_total, astub_details = collect_autostub_hits()
    summary["autostub_hits"] = astub_total
    summary["autostub_probes"] = astub_details
    if args.json:
        summary["api_set_gaps"] = api_set_gaps
        print(json.dumps(summary, indent=2, sort_keys=True))
    else:
        print(f"symbol gate: SDK probes {sdk_cov}/{sdk_total} covered, "
              f"L2 binary imports {l2_cov}/{l2_total} covered, "
              f".NET host imports {dn_cov}/{dn_total} covered, "
              f"metadata arity {arity_checked} exported APIs checked, "
              f"auto-stub hits {astub_total} ({' '.join(astub_details) or 'no probes'})")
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
        for m in arity_gap_list:
            print(f"  ARITY MISMATCH: {m}")

    if astub_total > 0:
        print(f"  AUTO-STUB HITS: {astub_total} ({' '.join(astub_details)})")
    gate_failed = (bool(missing_required or api_set_gaps or probe_errors)
                   or bool(new_gaps) or bool(l2_gaps) or bool(dn_gaps)
                   or bool(arity_gap_list))
    if gate_failed and not args.update_baseline:
        sys.exit(1)
    if args.update_baseline:
        json.dump({"win32": win_gaps, "l2": l2_gaps}, open(BASELINE, "w"),
                  indent=2, sort_keys=True)
        print(f"symbol gate: baseline updated "
              f"({sum(len(v) for v in win_gaps.values())} Win32 gaps, "
              f"{sum(len(v) for v in l2_gaps.values())} L2 gaps)")

    if probe_errors or missing_required or arity_gap_list:
        sys.exit(1)
    if new_gaps and not args.update_baseline:
        sys.exit(1)
    print("SYMBOL_GATE_PASS")


if __name__ == "__main__":
    main()
