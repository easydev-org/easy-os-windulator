#!/usr/bin/env bash
# P3.7 async gate: threadpool work runs on another thread; threadpool timer,
# TrySubmitThreadpoolCallback, QueueUserWorkItem, RegisterWaitForSingleObject,
# timer queue timer; overlapped ReadFile on an IOCP-associated file ->
# GetQueuedCompletionStatus packet (key 0x42, 11 bytes, our OVERLAPPED),
# GetOverlappedResult xfer=11, data "hello-async".
set -eu
WTMP="${WTMP:-${TMPDIR:-/tmp}}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP modern_async (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/async_probe.c" -o "$OUT/async_probe.exe" -luser32 -lkernel32 2>/dev/null
WROOT="$(mktemp -d "$WTMP/windulator_modern_async.XXXXXX")"
set +e
out="$(WINDULATOR_ROOT="$WROOT" timeout 25 "$RT" "$OUT/async_probe.exe" 2>/dev/null | tr -d '\r')"
rc=$?
set -e
echo "$out"
rm -rf "$WROOT"
ok=1
[ "$rc" -eq 0 ] || { echo "exit $rc"; ok=0; }
echo "$out" | grep -qx 'work ran=1 other_thread=1' || { echo "threadpool work failed"; ok=0; }
echo "$out" | grep -qx 'timer ran=1' || { echo "threadpool timer failed"; ok=0; }
echo "$out" | grep -qx 'callbacks cb=1 qwi=1' || { echo "callback/QueueUserWorkItem failed"; ok=0; }
echo "$out" | grep -qx 'wait ran=1' || { echo "RegisterWaitForSingleObject failed"; ok=0; }
echo "$out" | grep -qx 'timerqueue ran=1' || { echo "timer queue failed"; ok=0; }
echo "$out" | grep -qx 'iocp port=1 read=1 last=0 gq=1 key=66 bytes=11 pov=1 gr=1 xfer=11 data=hello-async' || { echo "IOCP overlapped read failed"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "P3_MODERN_ASYNC_PASS"; else echo "P3_MODERN_ASYNC_FAIL"; exit 1; fi
