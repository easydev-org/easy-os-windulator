#!/usr/bin/env python3
"""Generate tools/abi/win32_arity.json from the official Win32 metadata.

Source: Microsoft.Windows.SDK.Win32Metadata NuGet package (Windows.Win32.winmd).
This script parses `monodis --method` output for the `*.Apis` classes and
records the arity (parameter count) of every Win32 API named in the metadata,
restricted to the names exported by windulator-rt.  Regenerate with:

  unzip -p Microsoft.Windows.SDK.Win32Metadata.nupkg Windows.Win32.winmd > Windows.Win32.winmd
  monodis --method Windows.Win32.winmd > win32md_methods.txt
  ./target/release/windulator-rt --dump-exports > exports.txt
  python3 tools/abi/gen_win32_arity.py win32md_methods.txt exports.txt tools/abi/win32_arity.json
"""
import json, re, sys

def parse_methods(path):
    arity = {}
    sec = None
    pat_sec = re.compile(r'^########## (\S+)')
    pat_m = re.compile(r'^\d+:\s+(?:instance\s+)?default\s+(?:.*?)\s+(\w+)\s*\((.*)\)\s+\(param:')
    for line in open(path, errors='replace'):
        line = line.rstrip('\n')
        m = pat_sec.match(line)
        if m:
            sec = m.group(1); continue
        if not sec or '.Apis' not in sec:
            continue
        m = pat_m.match(line)
        if not m:
            continue
        name, params = m.group(1), m.group(2).strip()
        if params in ('', 'void'):
            n = 0
        else:
            depth = 0; n = 1
            for ch in params:
                if ch in '(<[': depth += 1
                elif ch in ')>]': depth -= 1
                elif ch == ',' and depth == 0: n += 1
        arity.setdefault(name, set()).add(n)
    return arity

def main():
    methods, exports_path, out_path = sys.argv[1], sys.argv[2], sys.argv[3]
    arity = parse_methods(methods)
    exported = set()
    for line in open(exports_path):
        p = line.split()
        if len(p) == 2:
            exported.add(p[1])
    # One entry per exported API name from the metadata `*.Apis` classes: the
    # complete set is kept (superset of current exports) so the snapshot is a
    # stable metadata contract rather than tracking the export table.  A
    # handful of names are overloaded with different arities (e.g. GetDeviceID).
    data = {name: sorted(v) for name, v in sorted(arity.items())}
    print(f"gen_win32_arity: {len(data)} Win32 metadata APIs, "
          f"{sum(1 for n in exported if n in arity)} currently exported")
    with open(out_path, 'w') as f:
        json.dump(data, f, indent=1, sort_keys=True)
        f.write('\n')
    print(f'gen_win32_arity: wrote {len(data)} metadata API arities -> {out_path}')

if __name__ == '__main__':
    main()
