#!/usr/bin/env bash
# ABI contract gates: symbol gate + x64 struct-layout gate.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
cd "$ROOT"
python3 tools/abi/symbol_gate.py >/tmp/windulator_symbol_gate.log
grep -q SYMBOL_GATE_PASS /tmp/windulator_symbol_gate.log
python3 tools/abi/layout_gate.py >/tmp/windulator_layout_gate.log
python3 tools/abi/surface_gate.py >/tmp/windulator_surface_gate.log
grep -q SURFACE_GATE_PASS /tmp/windulator_surface_gate.log
grep -q LAYOUT_GATE_PASS /tmp/windulator_layout_gate.log
echo "PHASE_ABI_GATES_PASS"
