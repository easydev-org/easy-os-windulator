/* P6.2 Vulkan probe: vulkan-1.dll forwarding to the host libvulkan.so.1
 * (lavapipe software GPU in this pod).  Creates an instance, enumerates the
 * physical devices, prints their names, creates a logical device with one
 * queue and allocates device memory. */
#include <stdio.h>
#include <string.h>
#include <stdint.h>
#include <windows.h>

typedef uint32_t VkFlags;
typedef int32_t VkResult;
typedef struct VkInstance_T *VkInstance;
typedef struct VkPhysicalDevice_T *VkPhysicalDevice;
typedef struct VkDevice_T *VkDevice;
typedef struct VkQueue_T *VkQueue;
typedef void (*PFN_vkVoidFunction)(void);

typedef struct {
    uint32_t sType; const void *pNext; VkFlags flags; const void *pApplicationInfo;
    uint32_t enabledLayerCount; const char *const *ppEnabledLayerNames;
    uint32_t enabledExtensionCount; const char *const *ppEnabledExtensionNames;
} VkInstanceCreateInfo;

typedef struct {
    uint32_t apiVersion, driverVersion, vendorID, deviceID, deviceType;
    char deviceName[256];
    uint8_t pipelineCacheUUID[16];
    /* limits + sparseProperties follow; we allocate a full-size buffer */
    uint8_t rest[2048];
} VkPhysicalDeviceProperties_core;

typedef struct {
    uint32_t sType; const void *pNext; VkFlags flags; uint32_t queueFamilyIndex; uint32_t queueCount;
    const float *pQueuePriorities;
} VkDeviceQueueCreateInfo;

typedef struct {
    uint32_t sType; const void *pNext; VkFlags flags; uint32_t queueCreateInfoCount;
    const VkDeviceQueueCreateInfo *pQueueCreateInfos; uint32_t enabledLayerCount;
    const char *const *ppEnabledLayerNames; uint32_t enabledExtensionCount;
    const char *const *ppEnabledExtensionNames; const void *pEnabledFeatures;
} VkDeviceCreateInfo;

typedef struct { uint32_t sType; const void *pNext; VkFlags flags; VkFlags memoryTypeBits; uint64_t allocationSize; } VkMemoryAllocateInfo;
typedef struct { uint32_t memoryTypeCount; struct { VkFlags propertyFlags; uint32_t heapIndex; } memoryTypes[32]; uint32_t memoryHeapCount; struct { uint64_t size; VkFlags flags; } memoryHeaps[16]; } VkPhysicalDeviceMemoryProperties;
typedef int (*PFN_vkCreateInstance_t)(const VkInstanceCreateInfo *, const void *, VkInstance *);
typedef int (*PFN_vkEnumeratePhysicalDevices_t)(VkInstance, uint32_t *, VkPhysicalDevice *);
typedef void (*PFN_vkGetPhysicalDeviceProperties_t)(VkPhysicalDevice, VkPhysicalDeviceProperties_core *);
typedef int (*PFN_vkCreateDevice_t)(VkPhysicalDevice, const VkDeviceCreateInfo *, const void *, VkDevice *);
typedef void (*PFN_vkGetDeviceQueue_t)(VkDevice, uint32_t, uint32_t, VkQueue *);
typedef int (*PFN_vkAllocateMemory_t)(VkDevice, const VkMemoryAllocateInfo *, const void *, uint64_t *);
typedef void (*PFN_vkDestroyDevice_t)(VkDevice, const void *);
typedef void (*PFN_vkDestroyInstance_t)(VkInstance, const void *);

int main(void) {
    HMODULE mod = LoadLibraryA("vulkan-1.dll");
    if (!mod) { printf("vulkan load=0\n"); return 1; }
    PFN_vkVoidFunction (*gipa)(VkInstance, const char *) = (PFN_vkVoidFunction (*)(VkInstance, const char *))GetProcAddress(mod, "vkGetInstanceProcAddr");
    if (!gipa) { printf("vulkan gipa=0\n"); return 1; }
    PFN_vkCreateInstance_t create = (PFN_vkCreateInstance_t)gipa(0, "vkCreateInstance");
    PFN_vkEnumeratePhysicalDevices_t enumpd = (PFN_vkEnumeratePhysicalDevices_t)gipa(0, "vkEnumeratePhysicalDevices");
    printf("vulkan load=1 gipa=1 create=%d enum=%d\n", create != 0, enumpd != 0);
    if (!create || !enumpd) return 1;
    VkInstanceCreateInfo ci; memset(&ci, 0, sizeof(ci)); ci.sType = 1;
    VkInstance inst = 0;
    VkResult r = create(&ci, 0, &inst);
    printf("createInstance=%d inst=%d\n", r, inst != 0);
    if (r != 0 || !inst) return 1;
    uint32_t n = 0;
    r = enumpd(inst, &n, 0);
    printf("enumerate r=%d n=%u\n", r, n);
    if (r != 0 || n == 0) return 1;
    VkPhysicalDevice pd[8];
    if (n > 8) n = 8;
    r = enumpd(inst, &n, pd);
    PFN_vkGetPhysicalDeviceProperties_t gpp = (PFN_vkGetPhysicalDeviceProperties_t)gipa(inst, "vkGetPhysicalDeviceProperties");
    VkPhysicalDeviceProperties_core props; memset(&props, 0, sizeof(props));
    gpp(pd[0], &props);
    printf("device r=%d n=%u name=%s type=%u\n", r, n, props.deviceName, props.deviceType);
    PFN_vkVoidFunction (*gmp)(VkPhysicalDevice, VkPhysicalDeviceMemoryProperties *) = (PFN_vkVoidFunction (*)(VkPhysicalDevice, VkPhysicalDeviceMemoryProperties *))gipa(inst, "vkGetPhysicalDeviceMemoryProperties");
    VkPhysicalDeviceMemoryProperties mp; memset(&mp, 0, sizeof(mp));
    gmp(pd[0], &mp);
    uint32_t host_idx = 0xffffffffu;
    for (uint32_t i = 0; i < mp.memoryTypeCount; i++) {
        if ((mp.memoryTypes[i].propertyFlags & 0x6) == 0x6 && (mp.memoryTypes[i].propertyFlags & 0x1) == 0) { host_idx = i; break; }
    }
    printf("memTypes=%u heaps=%u hostIdx=%u\n", mp.memoryTypeCount, mp.memoryHeapCount, host_idx);
    PFN_vkCreateDevice_t createDev = (PFN_vkCreateDevice_t)gipa(inst, "vkCreateDevice");
    PFN_vkGetDeviceQueue_t getq = (PFN_vkGetDeviceQueue_t)gipa(inst, "vkGetDeviceQueue");
    PFN_vkAllocateMemory_t allocmem = (PFN_vkAllocateMemory_t)gipa(inst, "vkAllocateMemory");
    float prio = 1.0f;
    VkDeviceQueueCreateInfo qci; memset(&qci, 0, sizeof(qci)); qci.sType = 2; qci.queueFamilyIndex = 0; qci.queueCount = 1; qci.pQueuePriorities = &prio;
    VkDeviceCreateInfo dci; memset(&dci, 0, sizeof(dci)); dci.sType = 3; dci.queueCreateInfoCount = 1; dci.pQueueCreateInfos = &qci;
    VkDevice dev = 0;
    r = createDev(pd[0], &dci, 0, &dev);
    printf("createDevice=%d dev=%d\n", r, dev != 0);
    if (r != 0 || !dev) return 1;
    VkQueue q = 0; getq(dev, 0, 0, &q);
    printf("getQueue=%d\n", q != 0);
    /* VkMemoryAllocateInfo.memoryTypeBits: bitmask over memory types; host
     * visible types are not necessarily type 0.  Use a bitmask of all host
     * visible types we found (first host-visible type). */
    VkMemoryAllocateInfo mi; memset(&mi, 0, sizeof(mi)); mi.sType = 5; mi.allocationSize = 4096;
    mi.memoryTypeBits = (host_idx < 32) ? (1u << host_idx) : 0;
    uint64_t mem = 0;
    r = allocmem(dev, &mi, 0, &mem);
    printf("allocMemory=%d mem=%d\n", r, mem != 0);
    PFN_vkDestroyDevice_t destroyDev = (PFN_vkDestroyDevice_t)gipa(inst, "vkDestroyDevice");
    if (destroyDev) destroyDev(dev, 0);
    PFN_vkDestroyInstance_t destroyInst = (PFN_vkDestroyInstance_t)gipa(inst, "vkDestroyInstance");
    if (destroyInst) destroyInst(inst, 0);
    printf("vulkan-probe-done\n");
    return 0;
}
