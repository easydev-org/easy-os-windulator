#!/usr/bin/env python3
"""Auto-stub allowlist check for the real-app gate.

Usage: stub_check.py <allowlist> <app> <output-file>
Reads AUTOSTUB_REPORT from the output; fails (exit 1) when a stub hit is not
listed for <app> in the allowlist, exit 2 when no report was found."""
import sys, re

def main():
    allow = {}
    try:
        for line in open(sys.argv[1]):
            line = line.strip()
            if not line or line.startswith('#'):
                continue
            if ':' not in line:
                allow[line] = set()
                continue
            app, names = line.split(':', 1)
            allow[app.strip()] = set(n.strip() for n in names.split(',') if n.strip())
    except FileNotFoundError:
        pass
    app = sys.argv[2]
    out = open(sys.argv[3], errors='replace').read()
    m = re.search(r'AUTOSTUB_REPORT total_hits=(\d+) distinct=(\d+) names=(.*)', out)
    if not m:
        print(f"{app}: no AUTOSTUB_REPORT in output")
        return 2
    names = [n for n in m.group(3).strip().split(',') if n]
    bad = [n for n in names if n not in allow.get(app, set())]
    if bad:
        print(f"{app}: auto-stub hits not in allowlist: {','.join(bad)}")
        return 1
    return 0

if __name__ == '__main__':
    sys.exit(main())
