#!/usr/bin/env bash
# Run every windulator host E2E test.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
pass=0; fail=0
for t in hello/run.sh crt/run.sh; do
  out="$("$HERE/$t" 2>/dev/null | tail -1)"
  printf '%-24s %s\n' "$t" "$out"
  case "$out" in *_PASS) pass=$((pass+1));; *) fail=$((fail+1));; esac
done
echo "summary: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
