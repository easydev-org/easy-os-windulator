#!/usr/bin/env bash
# P6.2 Vulkan gate: vulkan-1.dll is a real forwarding layer to the host
# libvulkan.so.1.  The probe creates an instance, enumerates the physical
# devices, creates a logical device with a queue and allocates device memory.
# lavapipe (Mesa llvmpipe) is selected as the ICD so the gate is deterministic
# in this pod (no NVIDIA driver assumptions).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
RT="$ROOT/target/release/windulator-rt"
[ -x "$RT" ] || { echo "windulator-rt build failed"; exit 1; }
CC="${CC:-x86_64-w64-mingw32-gcc}"
if ! command -v "$CC" >/dev/null 2>&1; then echo "SKIP gpu_vulkan (mingw compiler not present)"; exit 0; fi
OUT="$HERE/out"; mkdir -p "$OUT"
"$CC" -O1 "$HERE/vulkan_probe.c" -o "$OUT/vulkan_probe.exe" 2>/dev/null
ICD="${VK_ICD:-/usr/share/vulkan/icd.d/lvp_icd.json}"
if [ ! -f "$ICD" ]; then echo "SKIP gpu_vulkan (no lavapipe ICD)"; exit 0; fi
out="$(VK_ICD_FILENAMES="$ICD" timeout 60 "$RT" "$OUT/vulkan_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$out"
ok=1
echo "$out" | grep -q '^vulkan load=1 gipa=1 create=1 enum=1' || { echo "vulkan-1.dll exports missing"; ok=0; }
echo "$out" | grep -q '^createInstance=0 inst=1' || { echo "vkCreateInstance failed"; ok=0; }
echo "$out" | grep -qE '^enumerate r=0 n=[1-9]' || { echo "vkEnumeratePhysicalDevices failed"; ok=0; }
echo "$out" | grep -qE '^device r=0 .*name=llvmpipe' || { echo "physical device properties wrong"; ok=0; }
echo "$out" | grep -q '^createDevice=0 dev=1' || { echo "vkCreateDevice failed"; ok=0; }
echo "$out" | grep -q '^getQueue=1' || { echo "vkGetDeviceQueue failed"; ok=0; }
echo "$out" | grep -q '^allocMemory=0 mem=1' || { echo "vkAllocateMemory failed"; ok=0; }
echo "$out" | grep -q '^vulkan-probe-done' || { echo "probe did not finish"; ok=0; }
if [ "$ok" -eq 1 ]; then echo "GPU_VULKAN_PASS"; else echo "GPU_VULKAN_FAIL"; exit 1; fi
