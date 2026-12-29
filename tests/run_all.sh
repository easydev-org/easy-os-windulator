#!/usr/bin/env bash
# Run every windulator host E2E test.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
pass=0; fail=0; skip=0
for t in hello/run.sh thin/run.sh abi/run.sh crt/run.sh cpp/run.sh seh/run.sh dll/run.sh gui/run.sh registry/run.sh desktop/run.sh services/run.sh proc/run.sh handles/run.sh exceptions/run.sh rsrc_tls/run.sh mapping/run.sh ntdll/run.sh ucrt/run.sh gdi/run.sh gui_app/run.sh shell/run.sh winhttp/run.sh com/run.sh easyos/run.sh easyos/run_windinserver.sh l2/run.sh dotnet/run.sh cpp_msvc/run.sh autostub/run.sh ../tools/abi/autostub_gate.py oracle/run.sh dialog/run.sh gui_controls/run.sh notepad4/run.sh putty/run.sh framework/run.sh fuzz/run.sh leak/run.sh perf/run.sh; do
  out="$("$HERE/$t" 2>/dev/null | tail -1)"
  printf '%-24s %s\n' "$t" "$out"
  case "$out" in
    *_PASS) pass=$((pass+1));;
    SKIP*)  skip=$((skip+1));;
    *)      fail=$((fail+1));;
  esac
done
echo "summary: $pass passed, $skip skipped, $fail failed"
[ "$fail" -eq 0 ]
