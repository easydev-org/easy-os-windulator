#!/usr/bin/env bash
# Asset integrity gate: the external test binaries in tests/assets/manifest.json
# must exist under $WINDULATOR_ASSETS (default $HOME/assets) and match their
# pinned sha256.  Without assets the L2/.NET/real-app gates would silently
# skip, so this gate makes that visible (SKIP when the asset root is absent,
# FAIL when a file is missing or modified).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
ROOTDIR="${WINDULATOR_ASSETS:-$HOME/assets}"
if [ ! -d "$ROOTDIR" ]; then
  echo "SKIP assets (asset root $ROOTDIR not present)"
  exit 0
fi
set +e
python3 "$ROOT/tools/abi/assets.py" --check
rc=$?
set -e
case "$rc" in
  0) echo "ASSETS_GATE_PASS";;
  3) echo "SKIP assets (no manifest files under $ROOTDIR)";;
  *) echo "ASSETS_GATE_FAIL"; exit 1;;
esac
