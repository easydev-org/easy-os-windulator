#!/usr/bin/env bash
# M6 easyos matrix: run the ring-3 windesktop guest on the easyos microkernel
# (QEMU/KVM) and compare its serial output byte-for-byte with the host
# `windesktop manifest` + `windesktop summary` output.  Skipped when the easyos
# kernel tree/toolchain is not available.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
EASY_KERNEL="${EASY_KERNEL:-/root/work/easy-os-kernel}"
KERNEL="${KERNEL:-$EASY_KERNEL/build/kernel.elf}"
RUSTC="${RUSTC:-/root/.rustup/toolchains/1.99.1-x86_64-unknown-linux-gnu/bin/rustc}"
[ -x "$RUSTC" ] || RUSTC="$(command -v rustc || true)"
WD="$ROOT/target/release/windesktop"
if [ ! -f "$KERNEL" ] || [ ! -d "$EASY_KERNEL/easyrt/src" ] || [ -z "$RUSTC" ]; then
  echo "SKIP (easyos kernel/toolchain not present)"; exit 0
fi
if [ ! -x "$WD" ]; then echo "windesktop not built"; exit 1; fi

OUT="$HERE/out"; mkdir -p "$OUT"
TGT=x86_64-unknown-none
CFLAGS="-C panic=abort -C relocation-model=pic -C opt-level=2 -C debuginfo=0 -C link-arg=-nostdlib -C link-arg=-static -C link-arg=-no-pie -C link-arg=--image-base=0x8000000000 -C link-arg=--build-id=none"

"$RUSTC" --edition 2021 --target "$TGT" -C panic=abort -C relocation-model=pic --crate-type rlib \
  --crate-name easy_abi -o "$OUT/libeasy_abi.rlib" "$EASY_KERNEL/abi/src/lib.rs" 2>/dev/null
"$RUSTC" --edition 2021 --target "$TGT" -C panic=abort -C relocation-model=pic --crate-type rlib \
  --crate-name easyrt --extern easy_abi="$OUT/libeasy_abi.rlib" -o "$OUT/libeasyrt.rlib" \
  "$EASY_KERNEL/easyrt/src/lib.rs" 2>/dev/null
"$RUSTC" --edition 2021 --target "$TGT" $CFLAGS --extern easyrt="$OUT/libeasyrt.rlib" \
  -L dependency="$OUT" -o "$OUT/windesktop_guest" "$HERE/windesktop_guest.rs" 2>&1 | grep -E '^error' -A8 | head -30 || true
[ -x "$OUT/windesktop_guest" ] || { echo "guest build failed"; exit 1; }

LOG="$OUT/serial.log"
timeout "${TIMEOUT:-40}" qemu-system-x86_64 -machine microvm,accel=kvm -cpu host -smp 2 -m 512M \
  -nographic -no-reboot -global virtio-mmio.force-legacy=false \
  -kernel "$KERNEL" -initrd "$OUT/windesktop_guest" > "$LOG" 2>&1 || true

# Extract manifest and summary blocks from the guest serial log.
guest_manifest="$(tr -d '\000\r' < "$LOG" | sed -n '/^WINDESKTOP_MANIFEST_BEGIN$/,/^WINDESKTOP_MANIFEST_END$/p' | sed '1d;$d')"
guest_summary="$(tr -d '\000\r' < "$LOG" | sed -n '/^WINDESKTOP_SUMMARY_BEGIN$/,/^WINDESKTOP_SUMMARY_END$/p')"
host_manifest="$("$WD" manifest)"
host_summary="$("$WD" summary)"
echo "guest manifest lines: $(printf '%s\n' "$guest_manifest" | wc -l), host: $(printf '%s\n' "$host_manifest" | wc -l)"
echo "guest summary: $(printf '%s' "$guest_summary" | tr '\n' ' ')"
if tr -d '\000\r' < "$LOG" | grep -q '^WINDESKTOP_GUEST_OK\|\[tag\] 57440001'; then :; fi
if [ "$guest_manifest" = "$host_manifest" ] && [ "$guest_summary" = "$host_summary" ] && tr -d '\000\r' < "$LOG" | grep -q 'WINDESKTOP_SUMMARY_END'; then
  echo "EASYOS_WINDESKTOP_MATRIX_PASS"
else
  echo "--- guest manifest ---"; printf '%s\n' "$guest_manifest" | head -5
  echo "--- host manifest ---"; printf '%s\n' "$host_manifest" | head -5
  echo "EASYOS_WINDESKTOP_MATRIX_FAIL"; exit 1
fi
