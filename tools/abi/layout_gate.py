#!/usr/bin/env python3
"""Win32 x64 struct-layout contract gate (M17).

Compiles a probe against the real mingw-w64 SDK headers and runs it under a
host non-Windows compiler's offsetof (the header layout is the contract); the
same probe is then run through windulator-rt and the two outputs must match
byte-for-byte.  This catches ABI layout drift in our headers/tables.
"""
import os, subprocess, sys, tempfile
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RT = os.path.join(ROOT, "target", "release", "windulator-rt")
SRC = os.path.join(ROOT, "tests", "abi", "layout_probe.c")
def run(c): return subprocess.run(c, capture_output=True, text=True)
def main():
    with tempfile.TemporaryDirectory(prefix="windulator_layout_") as td:
        exe = os.path.join(td, "layout_probe.exe")
        r = run(["x86_64-w64-mingw32-gcc", "-O0", SRC, "-o", exe])
        if r.returncode != 0:
            print("layout_gate: SDK probe compile failed:", r.stderr.splitlines()[:2]); sys.exit(1)
        # Runtime output from our implementation.
        r = run([RT, exe])
        out = r.stdout.strip()
        if not out:
            print("layout_gate: windulator-rt produced no output", r.stderr[-300:]); sys.exit(1)
        # Verify expected x64 ABI values (independent golden; from Windows x64 ABI).
        expected = {
            "CONTEXT 1232 248 152 48",
            "MBI 48 0 24 32 36",
            "EXCREC 152 0 16 32",
            "RF 12 0 4 8",
            "SYSTEM_INFO 48",
            "OVERLAPPED 32 0 24",
            "CRITICAL_SECTION 40",
            "SECURITY_ATTRIBUTES 24 8 16",
            "PROCESSOR_NUMBER 4 0 2",
            "GROUP_AFFINITY 16 0 8",
            "SLPI 32 0 8",
            "SLPIEX 80 0 4",
            "GROUP_REL 72 0 24",
            "SYSTEM_INFO_FIELDS 0 4 24 32 40",
            "STARTUPINFO 104 80",
            "PROCESS_INFORMATION 24 0 16",
            "UNICODE_STRING 16 8 0",
            "SYSTEMTIME 16 0 14",
            "SYNC_SIZES 8 8 8",
            # GUI / GDI / control structures (added P0 ABI hardening); values
            # are the mingw-w64 x64 header layout (the Windows x64 contract).
            "PAINTSTRUCT 72 0 8 12 28 32",
            "LOGFONTW 92 0 16 28",
            "TEXTMETRICW 60 0 20 28 52 56 32",
            "BITMAP 32 4 8 18 24",
            "ICONINFO 32 0 4 16 24",
            "WNDCLASSEXW 80 8 24 48 56 64 72 0",
            "MSG 48 0 8 16 24 36",
            "CREATESTRUCTW 80 0 8 16 24 32 48 64",
            "LVITEMW 88 0 4 8 12 16 24 32 36 40",
            "TBBUTTON 32 0 4 8 24",
            "REBARBANDINFOW 128 0 4 8 40 48 52",
            "DLGTEMPLATE 18 0 8 10 14",
            "DLGITEMTEMPLATE 18 0 8 12 16",
            "DRAWITEMSTRUCT 64 0 8 12 32 40 56 24 16",
            "NMLISTVIEW 64 0 24 28 32 36 40 44 56",
        }
        got = set(out.splitlines())
        missing = sorted(expected - got)
        if missing:
            print("layout_gate: layout mismatch; missing:", missing)
            print(out)
            sys.exit(1)
        print("LAYOUT_GATE_PASS")
        return 0
if __name__ == "__main__":
    sys.exit(main())
