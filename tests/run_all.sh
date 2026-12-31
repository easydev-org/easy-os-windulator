#!/usr/bin/env bash
# Run every windulator host E2E test.
#
# External assets (L2 binaries, .NET host DLLs, Notepad4, PuTTY, 7-Zip) are
# described in tests/assets/manifest.json.  When they are present under
# $WINDULATOR_ASSETS (default $HOME/assets) this script exports the matching
# environment variables itself, so `tests/run_all.sh` alone runs the full
# suite; `tests/assets/run.sh` verifies their sha256.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
ASSET_ROOT="${WINDULATOR_ASSETS:-$HOME/assets}"
if [ -d "$ASSET_ROOT" ] && [ -f "$ROOT/tests/assets/manifest.json" ]; then
  # shellcheck disable=SC1090
  eval "$(WINDULATOR_ASSETS="$ASSET_ROOT" python3 "$ROOT/tools/abi/assets.py" --sh 2>/dev/null)"
  L2_LIST="$(WINDULATOR_ASSETS="$ASSET_ROOT" python3 "$ROOT/tools/abi/assets.py" --l2-list 2>/dev/null)"
  DN_LIST="$(WINDULATOR_ASSETS="$ASSET_ROOT" python3 "$ROOT/tools/abi/assets.py" --dotnet-list 2>/dev/null)"
  [ -n "$L2_LIST" ] && export WINDULATOR_L2_BINARIES="$L2_LIST"
  [ -n "$DN_LIST" ] && export WINDULATOR_DOTNET_BINARIES="$DN_LIST"
  # The xwin SDK (MSVC headers/libs for cpp_msvc) lives next to the assets root
  # in the reference environment; honour it when present.
  if [ -z "${XWIN_SDK:-}" ] && [ -d "$(dirname "$ASSET_ROOT")/xwin-sdk" ]; then
    export XWIN_SDK="$(dirname "$ASSET_ROOT")/xwin-sdk"
  fi
fi
pass=0; fail=0; skip=0
for t in assets/run.sh hello/run.sh thin/run.sh abi/run.sh crt/run.sh cpp/run.sh seh/run.sh dll/run.sh gui/run.sh registry/run.sh desktop/run.sh services/run.sh proc/run.sh handles/run.sh exceptions/run.sh rsrc_tls/run.sh mapping/run.sh ntdll/run.sh ucrt/run.sh gdi/run.sh gui_app/run.sh shell/run.sh winhttp/run.sh com/run.sh easyos/run.sh easyos/run_windinserver.sh l2/run.sh dotnet/run.sh cpp_msvc/run.sh autostub/run.sh ../tools/abi/autostub_gate.py oracle/run.sh oracle/diff_real.sh toolchain/run.sh ../tools/abi/host_gate.py dialog/run.sh interaction/run.sh modern/abi/run.sh modern/wm/run.sh modern/d3d11/run.sh gpu/run.sh dcomp/run.sh apps_matrix/run.sh modern/stl/run.sh modern/ipc/run.sh modern/winrt/run.sh modern/apps/run.sh easyos/run_backend.sh modern/fs/run.sh modern/imaging/run.sh modern/d2d11/run.sh modern/theming/run.sh modern/shell/run.sh modern/dpi/run.sh modern/input/run.sh modern/async/run.sh modern/net/run.sh modern/crypto/run.sh modern/com/run.sh modern/sys/run.sh d2d/run.sh dwrite/run.sh gui_controls/run.sh notepad4/run.sh matepath/run.sh 7zg/run.sh putty/run.sh framework/run.sh fuzz/run.sh leak/run.sh stress/run.sh perf/run.sh; do
  out="$("$HERE/$t" 2>/dev/null | tail -1)"
  printf '%-24s %s\n' "$t" "$out"
  case "$out" in
    *_PASS|*_PASS\ *) pass=$((pass+1));;
    SKIP*)  skip=$((skip+1));;
    *)      fail=$((fail+1));;
  esac
done
echo "summary: $pass passed, $skip skipped, $fail failed"
[ "$fail" -eq 0 ]
