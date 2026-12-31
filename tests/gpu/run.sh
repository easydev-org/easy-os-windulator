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

# ---- VK_KHR_win32_surface software WSI ------------------------------------
"$CC" -O1 "$HERE/vk_surface_probe.c" -o "$OUT/vk_surface_probe.exe" -lgdi32 2>/dev/null
WROOT="$(mktemp -d "${TMPDIR:-/tmp}/windulator_gpu_wsi.XXXXXX")"
PPM="$WROOT/frame.ppm"
INP=$(printf 'timer\ntimer\nquit\n')
so="$(VK_ICD_FILENAMES="$ICD" WINDULATOR_INPUT="$INP" WINDULATOR_ROOT="$WROOT" WINDULATOR_FRAMEBUFFER="$PPM" timeout 60 "$RT" "$OUT/vk_surface_probe.exe" 2>/dev/null | tr -d '\r')"
echo "$so"
ok2=1
echo "$so" | grep -qx 'window=1' || { echo "window creation failed"; ok2=0; }
echo "$so" | grep -qx 'gipa=1 create=1 enumpd=1 createSurface=1' || { echo "win32 surface entry points missing"; ok2=0; }
echo "$so" | grep -qx 'createSurface=0 surf=1' || { echo "vkCreateWin32SurfaceKHR failed"; ok2=0; }
echo "$so" | grep -qx 'surfaceSupport r=0 sup=1' || { echo "surface support query failed"; ok2=0; }
echo "$so" | grep -qE '^caps r=0 extent=[0-9]+x[0-9]+ minImages=1' || { echo "surface capabilities failed"; ok2=0; }
echo "$so" | grep -qx 'formats r=0 n=2' || { echo "surface formats failed"; ok2=0; }
echo "$so" | grep -qx 'createSwapchain r=0 sc=1' || { echo "vkCreateSwapchainKHR failed"; ok2=0; }
echo "$so" | grep -qE '^swapImages n=[1-8]' || { echo "vkGetSwapchainImagesKHR failed"; ok2=0; }
echo "$so" | grep -qE '^acquire r=0 idx=0' || { echo "vkAcquireNextImageKHR failed"; ok2=0; }
echo "$so" | grep -qx 'present r=0' || { echo "vkQueuePresentKHR failed"; ok2=0; }
echo "$so" | grep -qx 'vk-surface-probe-done' || { echo "surface probe did not finish"; ok2=0; }
python3 - "$PPM" <<'PYE'
import sys
try: d = open(sys.argv[1], 'rb').read()
except OSError: sys.exit(1)
i = d.index(b'255\n') + 4
W = 1024
o = i + (100 * W + 100) * 3
sys.exit(0 if (d[o], d[o+1], d[o+2]) == (255, 0, 0) else 1)
PYE
[ $? -eq 0 ] || { echo "Present to window frame failed"; ok2=0; }
rm -rf "$WROOT"
if [ "$ok2" -eq 1 ]; then echo "GPU_VK_SURFACE_PASS"; else echo "GPU_VK_SURFACE_FAIL"; exit 1; fi
