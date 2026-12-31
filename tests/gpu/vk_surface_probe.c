/* P6.2 VK_KHR_win32_surface software WSI probe: creates a Win32 window, a
 * Vulkan instance, a Win32 surface, a swap chain on it, acquires an image
 * and presents.  The windulator-rt frame buffer (WINDULATOR_FRAMEBUFFER PPM)
 * must contain the colour the app painted into the window client area. */
#include <stdio.h>
#include <string.h>
#include <stdint.h>
#include <windows.h>

typedef uint32_t VkFlags;
typedef struct VkInstance_T *VkInstance;
typedef struct VkPhysicalDevice_T *VkPhysicalDevice;
typedef struct VkDevice_T *VkDevice;
typedef struct VkQueue_T *VkQueue;
typedef void (*PFN_vkVoidFunction)(void);

typedef struct { uint32_t sType; const void *pNext; VkFlags flags; const void *pApplicationInfo; uint32_t enabledLayerCount; const char *const *ppEnabledLayerNames; uint32_t enabledExtensionCount; const char *const *ppEnabledExtensionNames; } VkInstanceCreateInfo;
typedef struct { uint32_t sType; const void *pNext; VkFlags flags; uint32_t queueFamilyIndex; uint32_t queueCount; const float *pQueuePriorities; } VkDeviceQueueCreateInfo;
typedef struct { uint32_t sType; const void *pNext; VkFlags flags; uint32_t queueCreateInfoCount; const VkDeviceQueueCreateInfo *pQueueCreateInfos; uint32_t enabledLayerCount; const char *const *ppEnabledLayerNames; uint32_t enabledExtensionCount; const char *const *ppEnabledExtensionNames; const void *pEnabledFeatures; } VkDeviceCreateInfo;
typedef struct { uint32_t sType; uint32_t _pad; uint64_t pNext; uint32_t flags; uint32_t _pad2; uint64_t hinstance; uint64_t hwnd; } VkWin32SurfaceCreateInfoKHR;
typedef struct { uint32_t minImageCount, maxImageCount, currentExtentW, currentExtentH, minImageExtentW, minImageExtentH, maxImageExtentW, maxImageExtentH, maxImageArrayLayers, supportedTransforms, currentTransform, supportedCompositeAlpha, supportedUsageFlags; } VkSurfaceCapabilitiesKHR;
typedef struct { uint32_t format, colorSpace; } VkSurfaceFormatKHR;
typedef struct { uint32_t sType, _pad; uint64_t pNext; uint32_t flags, _pad2; uint64_t surface; uint32_t minImageCount, imageFormat, imageColorSpace, imageExtentW, imageExtentH, imageArrayLayers, imageUsage, imageSharingMode, queueFamilyIndexCount, _pad3; uint64_t queueFamilyIndices; uint32_t preTransform, compositeAlpha, presentMode, clipped, _pad4; uint64_t oldSwapchain; } VkSwapchainCreateInfoKHR;
typedef struct { uint32_t sType, _pad; uint32_t waitSemaphoreCount, _pad2; uint64_t waitSemaphores; uint32_t swapchainCount, _pad3; uint64_t swapchains, imageIndices, results; } VkPresentInfoKHR;

static LRESULT CALLBACK wp(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_PAINT) { PAINTSTRUCT ps; HDC dc = BeginPaint(h, &ps); RECT r; GetClientRect(h, &r); HBRUSH b = CreateSolidBrush(RGB(255,0,0)); FillRect(dc, &r, b); DeleteObject(b); EndPaint(h, &ps); return 0; }
    if (m == WM_DESTROY) { PostQuitMessage(0); return 0; }
    return DefWindowProcA(h, m, w, l);
}
int main(void) {
    WNDCLASSA wc; memset(&wc, 0, sizeof(wc)); wc.lpfnWndProc = wp; wc.hInstance = GetModuleHandleA(0); wc.lpszClassName = "vksurf";
    RegisterClassA(&wc);
    HWND hwnd = CreateWindowExA(0, "vksurf", "vksurf", WS_OVERLAPPEDWINDOW|WS_VISIBLE, 40, 40, 160, 120, 0, 0, wc.hInstance, 0);
    if (!hwnd) { printf("window=0\n"); return 1; }
    ShowWindow(hwnd, SW_SHOW); UpdateWindow(hwnd);
    printf("window=%d\n", hwnd != 0);
    HMODULE mod = LoadLibraryA("vulkan-1.dll");
    PFN_vkVoidFunction (*gipa)(VkInstance, const char *) = (PFN_vkVoidFunction (*)(VkInstance, const char *))GetProcAddress(mod, "vkGetInstanceProcAddr");
    int (*create)(const VkInstanceCreateInfo *, const void *, VkInstance *) = (int (*)(const VkInstanceCreateInfo *, const void *, VkInstance *))gipa(0, "vkCreateInstance");
    int (*enumpd)(VkInstance, uint32_t *, VkPhysicalDevice *) = (int (*)(VkInstance, uint32_t *, VkPhysicalDevice *))gipa(0, "vkEnumeratePhysicalDevices");
    int (*createSurf)(VkInstance, const VkWin32SurfaceCreateInfoKHR *, const void *, uint64_t *) = (int (*)(VkInstance, const VkWin32SurfaceCreateInfoKHR *, const void *, uint64_t *))gipa(0, "vkCreateWin32SurfaceKHR");
    printf("gipa=%d create=%d enumpd=%d createSurface=%d\n", gipa != 0, create != 0, enumpd != 0, createSurf != 0);
    VkInstanceCreateInfo ci; memset(&ci, 0, sizeof(ci)); ci.sType = 1;
    VkInstance inst = 0;
    if (create(&ci, 0, &inst) != 0) { printf("createInstance failed\n"); return 1; }
    uint32_t n = 1; VkPhysicalDevice pd = 0;
    enumpd(inst, &n, &pd);
    uint64_t surf = 0;
    VkWin32SurfaceCreateInfoKHR si; memset(&si, 0, sizeof(si)); si.sType = 0; si.hwnd = (uint64_t)(uintptr_t)hwnd;
    int sr = createSurf(inst, &si, 0, &surf);
    printf("createSurface=%d surf=%d\n", sr, surf != 0);
    if (sr != 0) return 1;
    int (*pdsup)(VkPhysicalDevice, uint32_t, uint64_t, uint32_t *) = (int (*)(VkPhysicalDevice, uint32_t, uint64_t, uint32_t *))gipa(inst, "vkGetPhysicalDeviceSurfaceSupportKHR");
    uint32_t sup = 0; int r = pdsup(pd, 0, surf, &sup);
    printf("surfaceSupport r=%d sup=%u\n", r, sup);
    int (*pdcaps)(VkPhysicalDevice, uint64_t, VkSurfaceCapabilitiesKHR *) = (int (*)(VkPhysicalDevice, uint64_t, VkSurfaceCapabilitiesKHR *))gipa(inst, "vkGetPhysicalDeviceSurfaceCapabilitiesKHR");
    VkSurfaceCapabilitiesKHR caps; memset(&caps, 0, sizeof(caps));
    r = pdcaps(pd, surf, &caps);
    printf("caps r=%d extent=%ux%u minImages=%u\n", r, caps.currentExtentW, caps.currentExtentH, caps.minImageCount);
    int (*pdformats)(VkPhysicalDevice, uint64_t, uint32_t *, VkSurfaceFormatKHR *) = (int (*)(VkPhysicalDevice, uint64_t, uint32_t *, VkSurfaceFormatKHR *))gipa(inst, "vkGetPhysicalDeviceSurfaceFormatsKHR");
    uint32_t nf = 0; r = pdformats(pd, surf, &nf, 0);
    printf("formats r=%d n=%u\n", r, nf);
    float prio = 1.0f;
    VkDeviceQueueCreateInfo qci; memset(&qci, 0, sizeof(qci)); qci.sType = 2; qci.queueFamilyIndex = 0; qci.queueCount = 1; qci.pQueuePriorities = &prio;
    VkDeviceCreateInfo dci; memset(&dci, 0, sizeof(dci)); dci.sType = 3; dci.queueCreateInfoCount = 1; dci.pQueueCreateInfos = &qci;
    VkDevice dev = 0;
    int (*createDev)(VkPhysicalDevice, const VkDeviceCreateInfo *, const void *, VkDevice *) = (int (*)(VkPhysicalDevice, const VkDeviceCreateInfo *, const void *, VkDevice *))gipa(inst, "vkCreateDevice");
    if (createDev(pd, &dci, 0, &dev) != 0) { printf("createDevice failed\n"); return 1; }
    VkQueue q = 0;
    void (*getq)(VkDevice, uint32_t, uint32_t, VkQueue *) = (void (*)(VkDevice, uint32_t, uint32_t, VkQueue *))gipa(inst, "vkGetDeviceQueue");
    getq(dev, 0, 0, &q);
    int (*createSC)(VkDevice, const VkSwapchainCreateInfoKHR *, const void *, uint64_t *) = (int (*)(VkDevice, const VkSwapchainCreateInfoKHR *, const void *, uint64_t *))gipa(inst, "vkCreateSwapchainKHR");
    VkSwapchainCreateInfoKHR sci; memset(&sci, 0, sizeof(sci)); sci.sType = 0; sci.surface = surf; sci.minImageCount = 2; sci.imageFormat = 44; sci.imageColorSpace = 0; sci.imageExtentW = caps.currentExtentW; sci.imageExtentH = caps.currentExtentH; sci.imageArrayLayers = 1; sci.imageUsage = 1; sci.imageSharingMode = 0; sci.preTransform = 1; sci.compositeAlpha = 1; sci.presentMode = 0; sci.clipped = 1;
    uint64_t sc = 0; r = createSC(dev, &sci, 0, &sc);
    printf("createSwapchain r=%d sc=%d\n", r, sc != 0);
    if (r != 0) return 1;
    int (*getImgs)(VkDevice, uint64_t, uint32_t *, uint64_t *) = (int (*)(VkDevice, uint64_t, uint32_t *, uint64_t *))gipa(inst, "vkGetSwapchainImagesKHR");
    uint32_t ni = 0; getImgs(dev, sc, &ni, 0); printf("swapImages n=%u\n", ni);
    int (*acq)(VkDevice, uint64_t, uint64_t, uint64_t, uint64_t, uint32_t *) = (int (*)(VkDevice, uint64_t, uint64_t, uint64_t, uint64_t, uint32_t *))gipa(inst, "vkAcquireNextImageKHR");
    uint32_t idx = 99; r = acq(dev, sc, 0xffffffffffffffffull, 0, 0, &idx);
    printf("acquire r=%d idx=%u\n", r, idx);
    int (*present)(VkQueue, const VkPresentInfoKHR *) = (int (*)(VkQueue, const VkPresentInfoKHR *))gipa(inst, "vkQueuePresentKHR");
    uint64_t scs[1] = { sc }; uint32_t idxs[1] = { idx }; int res = 0;
    VkPresentInfoKHR pi; memset(&pi, 0, sizeof(pi)); pi.sType = 0; pi.swapchainCount = 1; pi.swapchains = (uint64_t)(uintptr_t)scs; pi.imageIndices = (uint64_t)(uintptr_t)idxs; pi.results = (uint64_t)(uintptr_t)&res;
    r = present(q, &pi);
    printf("present r=%d\n", r);
    /* pump a couple of messages so WM_PAINT runs and the window is composited */
    MSG msg; while (PeekMessageA(&msg, 0, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageA(&msg); }
    InvalidateRect(hwnd, 0, TRUE); UpdateWindow(hwnd);
    while (PeekMessageA(&msg, 0, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageA(&msg); }
    printf("vk-surface-probe-done\n");
    return 0;
}
