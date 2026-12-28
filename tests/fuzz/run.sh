#!/usr/bin/env bash
# P5 malformed PE fuzz gate (no panic / hang on corrupt headers/imports/relocs).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
python3 "$HERE/fuzz.py"
