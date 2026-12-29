#!/usr/bin/env python3
"""Resolve and verify the external test assets described in
tests/assets/manifest.json.

Usage:
  assets.py --sh            print `export KEY=value` lines for every asset env
                            var whose file exists (for `eval`)
  assets.py --check         verify sha256 of every listed asset; exit 1 if any
                            is missing or has the wrong digest
  assets.py --l2-list       print the L2 binary paths (existing ones only)
  assets.py --dotnet-list   print the .NET host DLL paths (existing ones only)
  assets.py --missing       print missing asset paths, exit 1 if any

The assets root is $WINDULATOR_ASSETS, else $HOME/assets.
"""
import hashlib
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
MANIFEST = os.path.join(ROOT, "tests", "assets", "manifest.json")


def load():
    with open(MANIFEST) as f:
        return json.load(f)


def root():
    return os.environ.get("WINDULATOR_ASSETS") or os.path.join(
        os.path.expanduser("~"), "assets")


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def resolve(rel):
    return os.path.join(root(), rel)


def main():
    m = load()
    args = sys.argv[1:]
    if not args:
        print(__doc__)
        return 2
    if "--sh" in args:
        for k, rel in m.get("env", {}).items():
            p = resolve(rel)
            if os.path.exists(p):
                print(f"export {k}={p!r}")
        return 0
    if "--l2-list" in args:
        print(os.pathsep.join(resolve(p) for p in m.get("l2_binaries", []) if os.path.isfile(resolve(p))))
        return 0
    if "--dotnet-list" in args:
        print(os.pathsep.join(resolve(p) for p in m.get("dotnet_binaries", []) if os.path.isfile(resolve(p))))
        return 0
    if "--missing" in args or "--check" in args:
        missing = []
        bad = []
        for rel, want in sorted(m.get("sha256", {}).items()):
            p = resolve(rel)
            if not os.path.isfile(p):
                missing.append(rel)
                continue
            if "--check" in args:
                got = sha256(p)
                if got != want:
                    bad.append(f"{rel}: sha256 {got[:16]}... != {want[:16]}...")
        for x in missing:
            print(f"MISSING {x}")
        for x in bad:
            print(f"BAD {x}")
        total = len(m.get("sha256", {}))
        present = total - len(missing)
        if missing or bad:
            print(f"assets: {len(missing)} missing, {len(bad)} bad, {present}/{total} present (root={root()})")
            return 1 if present > 0 else 3   # 3 = no assets at all (caller may SKIP)
        print(f"assets: {total} files OK (root={root()})")
        return 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())
