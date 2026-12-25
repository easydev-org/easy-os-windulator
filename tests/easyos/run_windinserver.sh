#!/usr/bin/env bash
# M6 easyos windinserver E2E: a ring-3 easyos task loads a real Win64 PE64
# guest (hello.exe), maps it into a fresh VSpace, resolves its imports to
# Win64 stub code, runs it under a new TCB and captures its stdout.
# Compares the guest output with the host windulator-rt run byte-for-byte.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
EASY_KERNEL="${EASY_KERNEL:-/root/work/easy-os-kernel}"
KERNEL="${KERNEL:-$EASY_KERNEL/build/kernel.elf}"
RUSTC="${RUSTC:-/root/.rustup/toolchains/1.99.1-x86_64-unknown-linux-gnu/bin/rustc}"
[ -x "$RUSTC" ] || RUSTC="$(command -v rustc || true)"
RT="$ROOT/target/release/windulator-rt"
if [ ! -f "$KERNEL" ] || [ ! -d "$EASY_KERNEL/easyrt/src" ] || [ -z "$RUSTC" ]; then
  echo "SKIP (easyos kernel/toolchain not present)"; exit 0
fi
[ -x "$RT" ] || { echo "windulator-rt not built"; exit 1; }
OUT="$HERE/out"; mkdir -p "$OUT"
TGT=x86_64-unknown-none
CFLAGS="-C panic=abort -C relocation-model=pic -C opt-level=2 -C debuginfo=0 -C link-arg=-nostdlib -C link-arg=-static -C link-arg=-no-pie -C link-arg=--image-base=0x8000000000 -C link-arg=--build-id=none"
"$RUSTC" --edition 2021 --target "$TGT" -C panic=abort -C relocation-model=pic --crate-type rlib --crate-name easy_abi -o "$OUT/libeasy_abi.rlib" "$EASY_KERNEL/abi/src/lib.rs" 2>/dev/null
"$RUSTC" --edition 2021 --target "$TGT" -C panic=abort -C relocation-model=pic --crate-type rlib --crate-name easyrt --extern easy_abi="$OUT/libeasy_abi.rlib" -o "$OUT/libeasyrt.rlib" "$EASY_KERNEL/easyrt/src/lib.rs" 2>/dev/null
"$RUSTC" --edition 2021 --target "$TGT" $CFLAGS --extern easyrt="$OUT/libeasyrt.rlib" -L dependency="$OUT" -o "$OUT/windinserver" "$HERE/windinserver.rs" 2>&1 | grep -E '^error' -A8 | head -40 || true
[ -x "$OUT/windinserver" ] || { echo "windinserver build failed"; exit 1; }
LOG="$OUT/windinserver_serial.log"
: > "$LOG"
qemu-system-x86_64 -machine microvm,accel=kvm -cpu host -smp 2 -m 512M -nographic -no-reboot -global virtio-mmio.force-legacy=false -kernel "$KERNEL" -initrd "$OUT/windinserver" > "$LOG" 2>&1 &
qp=$!
limit="${TIMEOUT:-20}"
t0=$(date +%s)
while kill -0 "$qp" 2>/dev/null; do
  if grep -aqE "EASYOS_WINDINSERVER_|WINDINS_OUT_END|DebugHalt|#GP" "$LOG" 2>/dev/null; then break; fi
  if [ $(( $(date +%s) - t0 )) -ge "$limit" ]; then break; fi
  sleep 0.1
done
kill -9 "$qp" 2>/dev/null || true
wait "$qp" 2>/dev/null || true
guest_out="$(tr -d '\000\r' < "$LOG" | sed -n '/^WINDINS_OUT_BEGIN$/,/^WINDINS_OUT_END$/p' | sed '1d;$d')"
host_out="$("$RT" "$HERE/out/hello.exe" 2>/dev/null || true)"
[ -n "$host_out" ] || host_out="$("$RT" "$ROOT/tests/hello/out/hello.exe" 2>/dev/null || true)"
echo "winins log: $(tr -d '\000\r' < "$LOG" | grep -E '^\[windins\]|^EASYOS_' | tail -5 | tr '\n' ' ')"
echo "guest: [$guest_out] host: [$host_out]"
if tr -d '\000\r' < "$LOG" | grep -q '^EASYOS_WINDINSERVER_GUEST_RAN$' && [ "$guest_out" = "$host_out" ] && [ -n "$host_out" ]; then
  echo "EASYOS_WINDINSERVER_PASS"; exit 0
else
  echo "--- serial tail ---"; tr -d '\000\r' < "$LOG" | grep -vE 'untyped\[' | tail -15
  echo "EASYOS_WINDINSERVER_FAIL"; exit 1
fi
