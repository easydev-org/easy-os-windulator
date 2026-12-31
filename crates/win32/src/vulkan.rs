//! P6.2 real Vulkan (vulkan-1.dll) backed by the host `libvulkan.so.1`.
//! GENERATED from /usr/include/vulkan/vulkan_core.h (Vulkan 1.4 headers).
//! Every export is a Win64 trampoline that forwards its raw argument slots
//! to the host SysV function; the host returns the same bits in rax (or xmm0).
#![allow(non_snake_case)]

use core::ffi::c_void;
use std::sync::{Mutex, OnceLock};

pub const VK_SUCCESS: i32 = 0;
pub const VK_ERROR_EXTENSION_NOT_PRESENT: i32 = -7;
pub const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;
pub const VK_ERROR_INCOMPATIBLE_DRIVER: i32 = -9;

static HOST: OnceLock<usize> = OnceLock::new();
fn host_lib() -> usize { *HOST.get_or_init(|| windulator_sys::host_dlopen_flags("libvulkan.so.1", 2).unwrap_or(0)) }
fn host_sym(name: &str) -> Option<usize> { let h = host_lib(); if h == 0 { return None; } windulator_sys::host_dlsym(h, name) }

core::arch::global_asm!(
    ".intel_syntax noprefix",
    ".globl windulator_vk_tramp",
    "windulator_vk_tramp:",
    // r11 = target host function (set by the per-export stub).
    // Win64: arg1..4 = rcx,rdx,r8,r9 ; arg5.. at [rsp+0x28] (entry) = [rbp+0x30].
    // SysV:  arg1..6 = rdi,rsi,rdx,rcx,r8,r9 ; arg7.. at [rsp+0].
    // Win64 callee-saved registers that SysV uses as argument registers
    // (rdi, rsi) must be preserved across the host call.  rbp is our own
    // frame pointer.  We push three registers, so after "mov rbp, rsp" the
    // entry rsp is rbp + 24; Win64 arg5 is at entry rsp + 0x28 = [rbp+0x40].
    "push rdi",
    "push rsi",
    "push rbp",
    "mov rbp, rsp",
    // xmm6-xmm15 are callee-saved in Win64 but caller-saved in SysV.
    "sub rsp, 0xa0",
    "movdqu [rsp+0x00], xmm6",
    "movdqu [rsp+0x10], xmm7",
    "movdqu [rsp+0x20], xmm8",
    "movdqu [rsp+0x30], xmm9",
    "movdqu [rsp+0x40], xmm10",
    "movdqu [rsp+0x50], xmm11",
    "movdqu [rsp+0x60], xmm12",
    "movdqu [rsp+0x70], xmm13",
    "movdqu [rsp+0x80], xmm14",
    "movdqu [rsp+0x90], xmm15",
    "sub rsp, 0x90",
    "and rsp, -16",
    // SysV stack args (arg7..) from Win64 stack args (arg7 at [rbp+0x50]).
    "mov rax, [rbp+0x50]",
    "mov [rsp+0x00], rax",
    "mov rax, [rbp+0x58]",
    "mov [rsp+0x08], rax",
    "mov rax, [rbp+0x60]",
    "mov [rsp+0x10], rax",
    "mov rax, [rbp+0x68]",
    "mov [rsp+0x18], rax",
    "mov rax, [rbp+0x70]",
    "mov [rsp+0x20], rax",
    "mov rax, [rbp+0x78]",
    "mov [rsp+0x28], rax",
    "mov rax, [rbp+0x80]",
    "mov [rsp+0x30], rax",
    "mov rax, [rbp+0x88]",
    "mov [rsp+0x38], rax",
    "mov rax, [rbp+0x90]",
    "mov [rsp+0x40], rax",
    "mov rax, [rbp+0x98]",
    "mov [rsp+0x48], rax",
    // Win64 -> SysV registers: arg1 rcx->rdi, arg2 rdx->rsi, arg3 r8->rdx,
    // arg4 r9->rcx, arg5 [rbp+0x40]->r8, arg6 [rbp+0x48]->r9.
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rdx, r8",
    "mov rcx, r9",
    "mov r8, [rbp+0x40]",
    "mov r9, [rbp+0x48]",
    "call r11",
    "mov rsp, rbp",
    "sub rsp, 0xa0",
    "movdqu xmm6, [rsp+0x00]",
    "movdqu xmm7, [rsp+0x10]",
    "movdqu xmm8, [rsp+0x20]",
    "movdqu xmm9, [rsp+0x30]",
    "movdqu xmm10, [rsp+0x40]",
    "movdqu xmm11, [rsp+0x50]",
    "movdqu xmm12, [rsp+0x60]",
    "movdqu xmm13, [rsp+0x70]",
    "movdqu xmm14, [rsp+0x80]",
    "movdqu xmm15, [rsp+0x90]",
    "mov rsp, rbp",
    "pop rbp",
    "pop rsi",
    "pop rdi",
    "ret",
);

static STUB_PAGE: OnceLock<usize> = OnceLock::new();
static STUB_INDEX: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn stub_page() -> usize {
    *STUB_PAGE.get_or_init(|| {
        let p = unsafe { windulator_sys::libc::mmap(core::ptr::null_mut(), 0x80000, 7, 0x22, -1, 0) };
        if p as usize == usize::MAX { 0 } else { p as usize }
    })
}
/// Build (or reuse) a stub that forwards to `target` (host function address).
fn make_stub(target: usize) -> usize {
    let page = stub_page();
    if page == 0 || target == 0 { return 0; }
    let mut idx = STUB_INDEX.lock().unwrap();
    // 64 bytes per stub (only ~35 used).  The first 13 bytes bump a per-stub
    // call counter in page+0x10000 without touching rsp or any Win64 argument
    // register (r10 is volatile and unused by the trampoline).
    let i = idx.len();
    let code = (page + i * 64) as *mut u8;
    let counter = (page + 0x10000 + i * 8) as *mut u64;
    let tramp = crate::vk_tramp_addr();
    unsafe {
        // mov r10, counter ; inc qword [r10]
        *code.add(0) = 0x49; *code.add(1) = 0xba;
        core::ptr::write_unaligned(code.add(2) as *mut u64, counter as u64);
        *code.add(10) = 0x49; *code.add(11) = 0xff; *code.add(12) = 0x02;
        // mov r11, target ; mov rax, tramp ; jmp rax
        *code.add(13) = 0x49; *code.add(14) = 0xbb;
        core::ptr::write_unaligned(code.add(15) as *mut u64, target as u64);
        *code.add(23) = 0x48; *code.add(24) = 0xb8;
        core::ptr::write_unaligned(code.add(25) as *mut u64, tramp as u64);
        *code.add(33) = 0xff; *code.add(34) = 0xe0;
    }
    idx.push(format!("{target:x}"));
    code as usize
}
static STUB_NAMES: OnceLock<Mutex<std::collections::HashMap<usize, String>>> = OnceLock::new();
fn stub_names() -> &'static Mutex<std::collections::HashMap<usize, String>> { STUB_NAMES.get_or_init(|| Mutex::new(std::collections::HashMap::new())) }
fn note_stub(p: usize, name: &str) { if p != 0 { stub_names().lock().unwrap().insert(p, name.to_string()); } }
/// Dump per-entry-point call counters when WINDULATOR_VK_TRACE is set.
pub fn dump_trace() {
    if std::env::var_os("WINDULATOR_VK_TRACE").is_none() { return; }
    let page = *STUB_PAGE.get().unwrap_or(&0);
    if page == 0 { return; }
    let names = stub_names().lock().unwrap().clone();
    let mut out: Vec<(String, u64)> = Vec::new();
    for (&addr, n) in names.iter() {
        let i = (addr - page) / 64;
        let c = unsafe { *((page + 0x10000 + i * 8) as *const u64) };
        if c > 0 { out.push((n.clone(), c)); }
    }
    out.sort();
    for (n, c) in out { eprintln!("[vk] {n} {c}"); }
}
static CACHE: OnceLock<Mutex<std::collections::HashMap<String, usize>>> = OnceLock::new();
fn cache() -> &'static Mutex<std::collections::HashMap<String, usize>> { CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new())) }
fn proc_for(name: &str) -> usize {
    let key = name.to_string();
    if let Some(&p) = cache().lock().unwrap().get(&key) { return p; }
    let host = host_sym(name).unwrap_or(0);
    let p = if host != 0 { make_stub(host) } else { 0 };
    note_stub(p, &key);
    cache().lock().unwrap().insert(key, p);
    p
}

/// Names of every Vulkan entry point exported by vulkan-1.dll (from vulkan_core.h).
pub static VK_FUNCTIONS: &[&str] = &[
    "vkAcquireDrmDisplayEXT",
    "vkAcquireNextImage2KHR",
    "vkAcquireNextImageKHR",
    "vkAcquirePerformanceConfigurationINTEL",
    "vkAcquireProfilingLockKHR",
    "vkAllocateCommandBuffers",
    "vkAllocateDescriptorSets",
    "vkAllocateMemory",
    "vkAntiLagUpdateAMD",
    "vkBeginCommandBuffer",
    "vkBindAccelerationStructureMemoryNV",
    "vkBindBufferMemory",
    "vkBindBufferMemory2",
    "vkBindBufferMemory2KHR",
    "vkBindDataGraphPipelineSessionMemoryARM",
    "vkBindImageMemory",
    "vkBindImageMemory2",
    "vkBindImageMemory2KHR",
    "vkBindOpticalFlowSessionImageNV",
    "vkBindTensorMemoryARM",
    "vkBindVideoSessionMemoryKHR",
    "vkBuildAccelerationStructuresKHR",
    "vkBuildMicromapsEXT",
    "vkCmdBeginConditionalRenderingEXT",
    "vkCmdBeginCustomResolveEXT",
    "vkCmdBeginDebugUtilsLabelEXT",
    "vkCmdBeginPerTileExecutionQCOM",
    "vkCmdBeginQuery",
    "vkCmdBeginQueryIndexedEXT",
    "vkCmdBeginRenderPass",
    "vkCmdBeginRenderPass2",
    "vkCmdBeginRenderPass2KHR",
    "vkCmdBeginRendering",
    "vkCmdBeginRenderingKHR",
    "vkCmdBeginTransformFeedbackEXT",
    "vkCmdBeginVideoCodingKHR",
    "vkCmdBindDescriptorBufferEmbeddedSamplers2EXT",
    "vkCmdBindDescriptorBufferEmbeddedSamplersEXT",
    "vkCmdBindDescriptorBuffersEXT",
    "vkCmdBindDescriptorSets",
    "vkCmdBindDescriptorSets2",
    "vkCmdBindDescriptorSets2KHR",
    "vkCmdBindIndexBuffer",
    "vkCmdBindIndexBuffer2",
    "vkCmdBindIndexBuffer2KHR",
    "vkCmdBindInvocationMaskHUAWEI",
    "vkCmdBindPipeline",
    "vkCmdBindPipelineShaderGroupNV",
    "vkCmdBindResourceHeapEXT",
    "vkCmdBindSamplerHeapEXT",
    "vkCmdBindShadersEXT",
    "vkCmdBindShadingRateImageNV",
    "vkCmdBindTileMemoryQCOM",
    "vkCmdBindTransformFeedbackBuffersEXT",
    "vkCmdBindVertexBuffers",
    "vkCmdBindVertexBuffers2",
    "vkCmdBindVertexBuffers2EXT",
    "vkCmdBlitImage",
    "vkCmdBlitImage2",
    "vkCmdBlitImage2KHR",
    "vkCmdBuildAccelerationStructureNV",
    "vkCmdBuildAccelerationStructuresIndirectKHR",
    "vkCmdBuildAccelerationStructuresKHR",
    "vkCmdBuildClusterAccelerationStructureIndirectNV",
    "vkCmdBuildMicromapsEXT",
    "vkCmdBuildPartitionedAccelerationStructuresNV",
    "vkCmdClearAttachments",
    "vkCmdClearColorImage",
    "vkCmdClearDepthStencilImage",
    "vkCmdControlVideoCodingKHR",
    "vkCmdConvertCooperativeVectorMatrixNV",
    "vkCmdCopyAccelerationStructureKHR",
    "vkCmdCopyAccelerationStructureNV",
    "vkCmdCopyAccelerationStructureToMemoryKHR",
    "vkCmdCopyBuffer",
    "vkCmdCopyBuffer2",
    "vkCmdCopyBuffer2KHR",
    "vkCmdCopyBufferToImage",
    "vkCmdCopyBufferToImage2",
    "vkCmdCopyBufferToImage2KHR",
    "vkCmdCopyImage",
    "vkCmdCopyImage2",
    "vkCmdCopyImage2KHR",
    "vkCmdCopyImageToBuffer",
    "vkCmdCopyImageToBuffer2",
    "vkCmdCopyImageToBuffer2KHR",
    "vkCmdCopyMemoryIndirectKHR",
    "vkCmdCopyMemoryIndirectNV",
    "vkCmdCopyMemoryToAccelerationStructureKHR",
    "vkCmdCopyMemoryToImageIndirectKHR",
    "vkCmdCopyMemoryToImageIndirectNV",
    "vkCmdCopyMemoryToMicromapEXT",
    "vkCmdCopyMicromapEXT",
    "vkCmdCopyMicromapToMemoryEXT",
    "vkCmdCopyQueryPoolResults",
    "vkCmdCopyTensorARM",
    "vkCmdCuLaunchKernelNVX",
    "vkCmdDebugMarkerBeginEXT",
    "vkCmdDebugMarkerEndEXT",
    "vkCmdDebugMarkerInsertEXT",
    "vkCmdDecodeVideoKHR",
    "vkCmdDecompressMemoryEXT",
    "vkCmdDecompressMemoryIndirectCountEXT",
    "vkCmdDecompressMemoryIndirectCountNV",
    "vkCmdDecompressMemoryNV",
    "vkCmdDispatch",
    "vkCmdDispatchBase",
    "vkCmdDispatchBaseKHR",
    "vkCmdDispatchDataGraphARM",
    "vkCmdDispatchIndirect",
    "vkCmdDispatchTileQCOM",
    "vkCmdDraw",
    "vkCmdDrawClusterHUAWEI",
    "vkCmdDrawClusterIndirectHUAWEI",
    "vkCmdDrawIndexed",
    "vkCmdDrawIndexedIndirect",
    "vkCmdDrawIndexedIndirectCount",
    "vkCmdDrawIndexedIndirectCountAMD",
    "vkCmdDrawIndexedIndirectCountKHR",
    "vkCmdDrawIndirect",
    "vkCmdDrawIndirectByteCountEXT",
    "vkCmdDrawIndirectCount",
    "vkCmdDrawIndirectCountAMD",
    "vkCmdDrawIndirectCountKHR",
    "vkCmdDrawMeshTasksEXT",
    "vkCmdDrawMeshTasksIndirectCountEXT",
    "vkCmdDrawMeshTasksIndirectCountNV",
    "vkCmdDrawMeshTasksIndirectEXT",
    "vkCmdDrawMeshTasksIndirectNV",
    "vkCmdDrawMeshTasksNV",
    "vkCmdDrawMultiEXT",
    "vkCmdDrawMultiIndexedEXT",
    "vkCmdEncodeVideoKHR",
    "vkCmdEndConditionalRenderingEXT",
    "vkCmdEndDebugUtilsLabelEXT",
    "vkCmdEndPerTileExecutionQCOM",
    "vkCmdEndQuery",
    "vkCmdEndQueryIndexedEXT",
    "vkCmdEndRenderPass",
    "vkCmdEndRenderPass2",
    "vkCmdEndRenderPass2KHR",
    "vkCmdEndRendering",
    "vkCmdEndRendering2EXT",
    "vkCmdEndRendering2KHR",
    "vkCmdEndRenderingKHR",
    "vkCmdEndTransformFeedbackEXT",
    "vkCmdEndVideoCodingKHR",
    "vkCmdExecuteCommands",
    "vkCmdExecuteGeneratedCommandsEXT",
    "vkCmdExecuteGeneratedCommandsNV",
    "vkCmdFillBuffer",
    "vkCmdInsertDebugUtilsLabelEXT",
    "vkCmdNextSubpass",
    "vkCmdNextSubpass2",
    "vkCmdNextSubpass2KHR",
    "vkCmdOpticalFlowExecuteNV",
    "vkCmdPipelineBarrier",
    "vkCmdPipelineBarrier2",
    "vkCmdPipelineBarrier2KHR",
    "vkCmdPreprocessGeneratedCommandsEXT",
    "vkCmdPreprocessGeneratedCommandsNV",
    "vkCmdPushConstants",
    "vkCmdPushConstants2",
    "vkCmdPushConstants2KHR",
    "vkCmdPushDataEXT",
    "vkCmdPushDescriptorSet",
    "vkCmdPushDescriptorSet2",
    "vkCmdPushDescriptorSet2KHR",
    "vkCmdPushDescriptorSetKHR",
    "vkCmdPushDescriptorSetWithTemplate",
    "vkCmdPushDescriptorSetWithTemplate2",
    "vkCmdPushDescriptorSetWithTemplate2KHR",
    "vkCmdPushDescriptorSetWithTemplateKHR",
    "vkCmdResetEvent",
    "vkCmdResetEvent2",
    "vkCmdResetEvent2KHR",
    "vkCmdResetQueryPool",
    "vkCmdResolveImage",
    "vkCmdResolveImage2",
    "vkCmdResolveImage2KHR",
    "vkCmdSetAlphaToCoverageEnableEXT",
    "vkCmdSetAlphaToOneEnableEXT",
    "vkCmdSetAttachmentFeedbackLoopEnableEXT",
    "vkCmdSetBlendConstants",
    "vkCmdSetCheckpointNV",
    "vkCmdSetCoarseSampleOrderNV",
    "vkCmdSetColorBlendAdvancedEXT",
    "vkCmdSetColorBlendEnableEXT",
    "vkCmdSetColorBlendEquationEXT",
    "vkCmdSetColorWriteEnableEXT",
    "vkCmdSetColorWriteMaskEXT",
    "vkCmdSetComputeOccupancyPriorityNV",
    "vkCmdSetConservativeRasterizationModeEXT",
    "vkCmdSetCoverageModulationModeNV",
    "vkCmdSetCoverageModulationTableEnableNV",
    "vkCmdSetCoverageModulationTableNV",
    "vkCmdSetCoverageReductionModeNV",
    "vkCmdSetCoverageToColorEnableNV",
    "vkCmdSetCoverageToColorLocationNV",
    "vkCmdSetCullMode",
    "vkCmdSetCullModeEXT",
    "vkCmdSetDepthBias",
    "vkCmdSetDepthBias2EXT",
    "vkCmdSetDepthBiasEnable",
    "vkCmdSetDepthBiasEnableEXT",
    "vkCmdSetDepthBounds",
    "vkCmdSetDepthBoundsTestEnable",
    "vkCmdSetDepthBoundsTestEnableEXT",
    "vkCmdSetDepthClampEnableEXT",
    "vkCmdSetDepthClampRangeEXT",
    "vkCmdSetDepthClipEnableEXT",
    "vkCmdSetDepthClipNegativeOneToOneEXT",
    "vkCmdSetDepthCompareOp",
    "vkCmdSetDepthCompareOpEXT",
    "vkCmdSetDepthTestEnable",
    "vkCmdSetDepthTestEnableEXT",
    "vkCmdSetDepthWriteEnable",
    "vkCmdSetDepthWriteEnableEXT",
    "vkCmdSetDescriptorBufferOffsets2EXT",
    "vkCmdSetDescriptorBufferOffsetsEXT",
    "vkCmdSetDeviceMask",
    "vkCmdSetDeviceMaskKHR",
    "vkCmdSetDiscardRectangleEXT",
    "vkCmdSetDiscardRectangleEnableEXT",
    "vkCmdSetDiscardRectangleModeEXT",
    "vkCmdSetEvent",
    "vkCmdSetEvent2",
    "vkCmdSetEvent2KHR",
    "vkCmdSetExclusiveScissorEnableNV",
    "vkCmdSetExclusiveScissorNV",
    "vkCmdSetExtraPrimitiveOverestimationSizeEXT",
    "vkCmdSetFragmentShadingRateEnumNV",
    "vkCmdSetFragmentShadingRateKHR",
    "vkCmdSetFrontFace",
    "vkCmdSetFrontFaceEXT",
    "vkCmdSetLineRasterizationModeEXT",
    "vkCmdSetLineStipple",
    "vkCmdSetLineStippleEXT",
    "vkCmdSetLineStippleEnableEXT",
    "vkCmdSetLineStippleKHR",
    "vkCmdSetLineWidth",
    "vkCmdSetLogicOpEXT",
    "vkCmdSetLogicOpEnableEXT",
    "vkCmdSetPatchControlPointsEXT",
    "vkCmdSetPerformanceMarkerINTEL",
    "vkCmdSetPerformanceOverrideINTEL",
    "vkCmdSetPerformanceStreamMarkerINTEL",
    "vkCmdSetPolygonModeEXT",
    "vkCmdSetPrimitiveRestartEnable",
    "vkCmdSetPrimitiveRestartEnableEXT",
    "vkCmdSetPrimitiveTopology",
    "vkCmdSetPrimitiveTopologyEXT",
    "vkCmdSetProvokingVertexModeEXT",
    "vkCmdSetRasterizationSamplesEXT",
    "vkCmdSetRasterizationStreamEXT",
    "vkCmdSetRasterizerDiscardEnable",
    "vkCmdSetRasterizerDiscardEnableEXT",
    "vkCmdSetRayTracingPipelineStackSizeKHR",
    "vkCmdSetRenderingAttachmentLocations",
    "vkCmdSetRenderingAttachmentLocationsKHR",
    "vkCmdSetRenderingInputAttachmentIndices",
    "vkCmdSetRenderingInputAttachmentIndicesKHR",
    "vkCmdSetRepresentativeFragmentTestEnableNV",
    "vkCmdSetSampleLocationsEXT",
    "vkCmdSetSampleLocationsEnableEXT",
    "vkCmdSetSampleMaskEXT",
    "vkCmdSetScissor",
    "vkCmdSetScissorWithCount",
    "vkCmdSetScissorWithCountEXT",
    "vkCmdSetShadingRateImageEnableNV",
    "vkCmdSetStencilCompareMask",
    "vkCmdSetStencilOp",
    "vkCmdSetStencilOpEXT",
    "vkCmdSetStencilReference",
    "vkCmdSetStencilTestEnable",
    "vkCmdSetStencilTestEnableEXT",
    "vkCmdSetStencilWriteMask",
    "vkCmdSetTessellationDomainOriginEXT",
    "vkCmdSetVertexInputEXT",
    "vkCmdSetViewport",
    "vkCmdSetViewportShadingRatePaletteNV",
    "vkCmdSetViewportSwizzleNV",
    "vkCmdSetViewportWScalingEnableNV",
    "vkCmdSetViewportWScalingNV",
    "vkCmdSetViewportWithCount",
    "vkCmdSetViewportWithCountEXT",
    "vkCmdSubpassShadingHUAWEI",
    "vkCmdTraceRaysIndirect2KHR",
    "vkCmdTraceRaysIndirectKHR",
    "vkCmdTraceRaysKHR",
    "vkCmdTraceRaysNV",
    "vkCmdUpdateBuffer",
    "vkCmdUpdatePipelineIndirectBufferNV",
    "vkCmdWaitEvents",
    "vkCmdWaitEvents2",
    "vkCmdWaitEvents2KHR",
    "vkCmdWriteAccelerationStructuresPropertiesKHR",
    "vkCmdWriteAccelerationStructuresPropertiesNV",
    "vkCmdWriteBufferMarker2AMD",
    "vkCmdWriteBufferMarkerAMD",
    "vkCmdWriteMicromapsPropertiesEXT",
    "vkCmdWriteTimestamp",
    "vkCmdWriteTimestamp2",
    "vkCmdWriteTimestamp2KHR",
    "vkCompileDeferredNV",
    "vkConvertCooperativeVectorMatrixNV",
    "vkCopyAccelerationStructureKHR",
    "vkCopyAccelerationStructureToMemoryKHR",
    "vkCopyImageToImage",
    "vkCopyImageToImageEXT",
    "vkCopyImageToMemory",
    "vkCopyImageToMemoryEXT",
    "vkCopyMemoryToAccelerationStructureKHR",
    "vkCopyMemoryToImage",
    "vkCopyMemoryToImageEXT",
    "vkCopyMemoryToMicromapEXT",
    "vkCopyMicromapEXT",
    "vkCopyMicromapToMemoryEXT",
    "vkCreateAccelerationStructureKHR",
    "vkCreateAccelerationStructureNV",
    "vkCreateBuffer",
    "vkCreateBufferView",
    "vkCreateCommandPool",
    "vkCreateComputePipelines",
    "vkCreateCuFunctionNVX",
    "vkCreateCuModuleNVX",
    "vkCreateDataGraphPipelineSessionARM",
    "vkCreateDataGraphPipelinesARM",
    "vkCreateDebugReportCallbackEXT",
    "vkCreateDebugUtilsMessengerEXT",
    "vkCreateDeferredOperationKHR",
    "vkCreateDescriptorPool",
    "vkCreateDescriptorSetLayout",
    "vkCreateDescriptorUpdateTemplate",
    "vkCreateDescriptorUpdateTemplateKHR",
    "vkCreateDevice",
    "vkCreateDisplayModeKHR",
    "vkCreateDisplayPlaneSurfaceKHR",
    "vkCreateEvent",
    "vkCreateExternalComputeQueueNV",
    "vkCreateFence",
    "vkCreateFramebuffer",
    "vkCreateGraphicsPipelines",
    "vkCreateHeadlessSurfaceEXT",
    "vkCreateImage",
    "vkCreateImageView",
    "vkCreateIndirectCommandsLayoutEXT",
    "vkCreateIndirectCommandsLayoutNV",
    "vkCreateIndirectExecutionSetEXT",
    "vkCreateInstance",
    "vkCreateMicromapEXT",
    "vkCreateOpticalFlowSessionNV",
    "vkCreatePipelineBinariesKHR",
    "vkCreatePipelineCache",
    "vkCreatePipelineLayout",
    "vkCreatePrivateDataSlot",
    "vkCreatePrivateDataSlotEXT",
    "vkCreateQueryPool",
    "vkCreateRayTracingPipelinesKHR",
    "vkCreateRayTracingPipelinesNV",
    "vkCreateRenderPass",
    "vkCreateRenderPass2",
    "vkCreateRenderPass2KHR",
    "vkCreateSampler",
    "vkCreateSamplerYcbcrConversion",
    "vkCreateSamplerYcbcrConversionKHR",
    "vkCreateSemaphore",
    "vkCreateShaderModule",
    "vkCreateShadersEXT",
    "vkCreateSharedSwapchainsKHR",
    "vkCreateSwapchainKHR",
    "vkCreateTensorARM",
    "vkCreateTensorViewARM",
    "vkCreateValidationCacheEXT",
    "vkCreateVideoSessionKHR",
    "vkCreateVideoSessionParametersKHR",
    "vkDebugMarkerSetObjectNameEXT",
    "vkDebugMarkerSetObjectTagEXT",
    "vkDebugReportMessageEXT",
    "vkDeferredOperationJoinKHR",
    "vkDestroyAccelerationStructureKHR",
    "vkDestroyAccelerationStructureNV",
    "vkDestroyBuffer",
    "vkDestroyBufferView",
    "vkDestroyCommandPool",
    "vkDestroyCuFunctionNVX",
    "vkDestroyCuModuleNVX",
    "vkDestroyDataGraphPipelineSessionARM",
    "vkDestroyDebugReportCallbackEXT",
    "vkDestroyDebugUtilsMessengerEXT",
    "vkDestroyDeferredOperationKHR",
    "vkDestroyDescriptorPool",
    "vkDestroyDescriptorSetLayout",
    "vkDestroyDescriptorUpdateTemplate",
    "vkDestroyDescriptorUpdateTemplateKHR",
    "vkDestroyDevice",
    "vkDestroyEvent",
    "vkDestroyExternalComputeQueueNV",
    "vkDestroyFence",
    "vkDestroyFramebuffer",
    "vkDestroyImage",
    "vkDestroyImageView",
    "vkDestroyIndirectCommandsLayoutEXT",
    "vkDestroyIndirectCommandsLayoutNV",
    "vkDestroyIndirectExecutionSetEXT",
    "vkDestroyInstance",
    "vkDestroyMicromapEXT",
    "vkDestroyOpticalFlowSessionNV",
    "vkDestroyPipeline",
    "vkDestroyPipelineBinaryKHR",
    "vkDestroyPipelineCache",
    "vkDestroyPipelineLayout",
    "vkDestroyPrivateDataSlot",
    "vkDestroyPrivateDataSlotEXT",
    "vkDestroyQueryPool",
    "vkDestroyRenderPass",
    "vkDestroySampler",
    "vkDestroySamplerYcbcrConversion",
    "vkDestroySamplerYcbcrConversionKHR",
    "vkDestroySemaphore",
    "vkDestroyShaderEXT",
    "vkDestroyShaderModule",
    "vkDestroySurfaceKHR",
    "vkDestroySwapchainKHR",
    "vkDestroyTensorARM",
    "vkDestroyTensorViewARM",
    "vkDestroyValidationCacheEXT",
    "vkDestroyVideoSessionKHR",
    "vkDestroyVideoSessionParametersKHR",
    "vkDeviceWaitIdle",
    "vkDisplayPowerControlEXT",
    "vkEndCommandBuffer",
    "vkEnumerateDeviceExtensionProperties",
    "vkEnumerateDeviceLayerProperties",
    "vkEnumerateInstanceExtensionProperties",
    "vkEnumerateInstanceLayerProperties",
    "vkEnumerateInstanceVersion",
    "vkEnumeratePhysicalDeviceGroups",
    "vkEnumeratePhysicalDeviceGroupsKHR",
    "vkEnumeratePhysicalDeviceQueueFamilyPerformanceCountersByRegionARM",
    "vkEnumeratePhysicalDeviceQueueFamilyPerformanceQueryCountersKHR",
    "vkEnumeratePhysicalDevices",
    "vkFlushMappedMemoryRanges",
    "vkFreeCommandBuffers",
    "vkFreeDescriptorSets",
    "vkFreeMemory",
    "vkGetAccelerationStructureBuildSizesKHR",
    "vkGetAccelerationStructureDeviceAddressKHR",
    "vkGetAccelerationStructureHandleNV",
    "vkGetAccelerationStructureMemoryRequirementsNV",
    "vkGetAccelerationStructureOpaqueCaptureDescriptorDataEXT",
    "vkGetBufferDeviceAddress",
    "vkGetBufferDeviceAddressEXT",
    "vkGetBufferDeviceAddressKHR",
    "vkGetBufferMemoryRequirements",
    "vkGetBufferMemoryRequirements2",
    "vkGetBufferMemoryRequirements2KHR",
    "vkGetBufferOpaqueCaptureAddress",
    "vkGetBufferOpaqueCaptureAddressKHR",
    "vkGetBufferOpaqueCaptureDescriptorDataEXT",
    "vkGetCalibratedTimestampsEXT",
    "vkGetCalibratedTimestampsKHR",
    "vkGetClusterAccelerationStructureBuildSizesNV",
    "vkGetDataGraphPipelineAvailablePropertiesARM",
    "vkGetDataGraphPipelinePropertiesARM",
    "vkGetDataGraphPipelineSessionBindPointRequirementsARM",
    "vkGetDataGraphPipelineSessionMemoryRequirementsARM",
    "vkGetDeferredOperationMaxConcurrencyKHR",
    "vkGetDeferredOperationResultKHR",
    "vkGetDescriptorEXT",
    "vkGetDescriptorSetHostMappingVALVE",
    "vkGetDescriptorSetLayoutBindingOffsetEXT",
    "vkGetDescriptorSetLayoutHostMappingInfoVALVE",
    "vkGetDescriptorSetLayoutSizeEXT",
    "vkGetDescriptorSetLayoutSupport",
    "vkGetDescriptorSetLayoutSupportKHR",
    "vkGetDeviceAccelerationStructureCompatibilityKHR",
    "vkGetDeviceBufferMemoryRequirements",
    "vkGetDeviceBufferMemoryRequirementsKHR",
    "vkGetDeviceCombinedImageSamplerIndexNVX",
    "vkGetDeviceFaultInfoEXT",
    "vkGetDeviceGroupPeerMemoryFeatures",
    "vkGetDeviceGroupPeerMemoryFeaturesKHR",
    "vkGetDeviceGroupPresentCapabilitiesKHR",
    "vkGetDeviceGroupSurfacePresentModesKHR",
    "vkGetDeviceImageMemoryRequirements",
    "vkGetDeviceImageMemoryRequirementsKHR",
    "vkGetDeviceImageSparseMemoryRequirements",
    "vkGetDeviceImageSparseMemoryRequirementsKHR",
    "vkGetDeviceImageSubresourceLayout",
    "vkGetDeviceImageSubresourceLayoutKHR",
    "vkGetDeviceMemoryCommitment",
    "vkGetDeviceMemoryOpaqueCaptureAddress",
    "vkGetDeviceMemoryOpaqueCaptureAddressKHR",
    "vkGetDeviceMicromapCompatibilityEXT",
    "vkGetDeviceProcAddr",
    "vkGetDeviceQueue",
    "vkGetDeviceQueue2",
    "vkGetDeviceSubpassShadingMaxWorkgroupSizeHUAWEI",
    "vkGetDeviceTensorMemoryRequirementsARM",
    "vkGetDisplayModeProperties2KHR",
    "vkGetDisplayModePropertiesKHR",
    "vkGetDisplayPlaneCapabilities2KHR",
    "vkGetDisplayPlaneCapabilitiesKHR",
    "vkGetDisplayPlaneSupportedDisplaysKHR",
    "vkGetDrmDisplayEXT",
    "vkGetDynamicRenderingTilePropertiesQCOM",
    "vkGetEncodedVideoSessionParametersKHR",
    "vkGetEventStatus",
    "vkGetExternalComputeQueueDataNV",
    "vkGetFenceFdKHR",
    "vkGetFenceStatus",
    "vkGetFramebufferTilePropertiesQCOM",
    "vkGetGeneratedCommandsMemoryRequirementsEXT",
    "vkGetGeneratedCommandsMemoryRequirementsNV",
    "vkGetImageDrmFormatModifierPropertiesEXT",
    "vkGetImageMemoryRequirements",
    "vkGetImageMemoryRequirements2",
    "vkGetImageMemoryRequirements2KHR",
    "vkGetImageOpaqueCaptureDataEXT",
    "vkGetImageOpaqueCaptureDescriptorDataEXT",
    "vkGetImageSparseMemoryRequirements",
    "vkGetImageSparseMemoryRequirements2",
    "vkGetImageSparseMemoryRequirements2KHR",
    "vkGetImageSubresourceLayout",
    "vkGetImageSubresourceLayout2",
    "vkGetImageSubresourceLayout2EXT",
    "vkGetImageSubresourceLayout2KHR",
    "vkGetImageViewAddressNVX",
    "vkGetImageViewHandle64NVX",
    "vkGetImageViewHandleNVX",
    "vkGetImageViewOpaqueCaptureDescriptorDataEXT",
    "vkGetInstanceProcAddr",
    "vkGetLatencyTimingsNV",
    "vkGetMemoryFdKHR",
    "vkGetMemoryFdPropertiesKHR",
    "vkGetMemoryHostPointerPropertiesEXT",
    "vkGetMemoryRemoteAddressNV",
    "vkGetMicromapBuildSizesEXT",
    "vkGetPartitionedAccelerationStructuresBuildSizesNV",
    "vkGetPastPresentationTimingEXT",
    "vkGetPastPresentationTimingGOOGLE",
    "vkGetPerformanceParameterINTEL",
    "vkGetPhysicalDeviceCalibrateableTimeDomainsEXT",
    "vkGetPhysicalDeviceCalibrateableTimeDomainsKHR",
    "vkGetPhysicalDeviceCooperativeMatrixFlexibleDimensionsPropertiesNV",
    "vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR",
    "vkGetPhysicalDeviceCooperativeMatrixPropertiesNV",
    "vkGetPhysicalDeviceCooperativeVectorPropertiesNV",
    "vkGetPhysicalDeviceDescriptorSizeEXT",
    "vkGetPhysicalDeviceDisplayPlaneProperties2KHR",
    "vkGetPhysicalDeviceDisplayPlanePropertiesKHR",
    "vkGetPhysicalDeviceDisplayProperties2KHR",
    "vkGetPhysicalDeviceDisplayPropertiesKHR",
    "vkGetPhysicalDeviceExternalBufferProperties",
    "vkGetPhysicalDeviceExternalBufferPropertiesKHR",
    "vkGetPhysicalDeviceExternalFenceProperties",
    "vkGetPhysicalDeviceExternalFencePropertiesKHR",
    "vkGetPhysicalDeviceExternalImageFormatPropertiesNV",
    "vkGetPhysicalDeviceExternalSemaphoreProperties",
    "vkGetPhysicalDeviceExternalSemaphorePropertiesKHR",
    "vkGetPhysicalDeviceExternalTensorPropertiesARM",
    "vkGetPhysicalDeviceFeatures",
    "vkGetPhysicalDeviceFeatures2",
    "vkGetPhysicalDeviceFeatures2KHR",
    "vkGetPhysicalDeviceFormatProperties",
    "vkGetPhysicalDeviceFormatProperties2",
    "vkGetPhysicalDeviceFormatProperties2KHR",
    "vkGetPhysicalDeviceFragmentShadingRatesKHR",
    "vkGetPhysicalDeviceImageFormatProperties",
    "vkGetPhysicalDeviceImageFormatProperties2",
    "vkGetPhysicalDeviceImageFormatProperties2KHR",
    "vkGetPhysicalDeviceMemoryProperties",
    "vkGetPhysicalDeviceMemoryProperties2",
    "vkGetPhysicalDeviceMemoryProperties2KHR",
    "vkGetPhysicalDeviceMultisamplePropertiesEXT",
    "vkGetPhysicalDeviceOpticalFlowImageFormatsNV",
    "vkGetPhysicalDevicePresentRectanglesKHR",
    "vkGetPhysicalDeviceProperties",
    "vkGetPhysicalDeviceProperties2",
    "vkGetPhysicalDeviceProperties2KHR",
    "vkGetPhysicalDeviceQueueFamilyDataGraphProcessingEnginePropertiesARM",
    "vkGetPhysicalDeviceQueueFamilyDataGraphPropertiesARM",
    "vkGetPhysicalDeviceQueueFamilyPerformanceQueryPassesKHR",
    "vkGetPhysicalDeviceQueueFamilyProperties",
    "vkGetPhysicalDeviceQueueFamilyProperties2",
    "vkGetPhysicalDeviceQueueFamilyProperties2KHR",
    "vkGetPhysicalDeviceSparseImageFormatProperties",
    "vkGetPhysicalDeviceSparseImageFormatProperties2",
    "vkGetPhysicalDeviceSparseImageFormatProperties2KHR",
    "vkGetPhysicalDeviceSupportedFramebufferMixedSamplesCombinationsNV",
    "vkGetPhysicalDeviceSurfaceCapabilities2EXT",
    "vkGetPhysicalDeviceSurfaceCapabilities2KHR",
    "vkGetPhysicalDeviceSurfaceCapabilitiesKHR",
    "vkGetPhysicalDeviceSurfaceFormats2KHR",
    "vkGetPhysicalDeviceSurfaceFormatsKHR",
    "vkGetPhysicalDeviceSurfacePresentModesKHR",
    "vkGetPhysicalDeviceSurfaceSupportKHR",
    "vkGetPhysicalDeviceToolProperties",
    "vkGetPhysicalDeviceToolPropertiesEXT",
    "vkGetPhysicalDeviceVideoCapabilitiesKHR",
    "vkGetPhysicalDeviceVideoEncodeQualityLevelPropertiesKHR",
    "vkGetPhysicalDeviceVideoFormatPropertiesKHR",
    "vkGetPipelineBinaryDataKHR",
    "vkGetPipelineCacheData",
    "vkGetPipelineExecutableInternalRepresentationsKHR",
    "vkGetPipelineExecutablePropertiesKHR",
    "vkGetPipelineExecutableStatisticsKHR",
    "vkGetPipelineIndirectDeviceAddressNV",
    "vkGetPipelineIndirectMemoryRequirementsNV",
    "vkGetPipelineKeyKHR",
    "vkGetPipelinePropertiesEXT",
    "vkGetPrivateData",
    "vkGetPrivateDataEXT",
    "vkGetQueryPoolResults",
    "vkGetQueueCheckpointData2NV",
    "vkGetQueueCheckpointDataNV",
    "vkGetRayTracingCaptureReplayShaderGroupHandlesKHR",
    "vkGetRayTracingShaderGroupHandlesKHR",
    "vkGetRayTracingShaderGroupHandlesNV",
    "vkGetRayTracingShaderGroupStackSizeKHR",
    "vkGetRefreshCycleDurationGOOGLE",
    "vkGetRenderAreaGranularity",
    "vkGetRenderingAreaGranularity",
    "vkGetRenderingAreaGranularityKHR",
    "vkGetSamplerOpaqueCaptureDescriptorDataEXT",
    "vkGetSemaphoreCounterValue",
    "vkGetSemaphoreCounterValueKHR",
    "vkGetSemaphoreFdKHR",
    "vkGetShaderBinaryDataEXT",
    "vkGetShaderInfoAMD",
    "vkGetShaderModuleCreateInfoIdentifierEXT",
    "vkGetShaderModuleIdentifierEXT",
    "vkGetSwapchainCounterEXT",
    "vkGetSwapchainImagesKHR",
    "vkGetSwapchainStatusKHR",
    "vkGetSwapchainTimeDomainPropertiesEXT",
    "vkGetSwapchainTimingPropertiesEXT",
    "vkGetTensorMemoryRequirementsARM",
    "vkGetTensorOpaqueCaptureDataARM",
    "vkGetTensorOpaqueCaptureDescriptorDataARM",
    "vkGetTensorViewOpaqueCaptureDescriptorDataARM",
    "vkGetValidationCacheDataEXT",
    "vkGetVideoSessionMemoryRequirementsKHR",
    "vkImportFenceFdKHR",
    "vkImportSemaphoreFdKHR",
    "vkInitializePerformanceApiINTEL",
    "vkInvalidateMappedMemoryRanges",
    "vkLatencySleepNV",
    "vkMapMemory",
    "vkMapMemory2",
    "vkMapMemory2KHR",
    "vkMergePipelineCaches",
    "vkMergeValidationCachesEXT",
    "vkQueueBeginDebugUtilsLabelEXT",
    "vkQueueBindSparse",
    "vkQueueEndDebugUtilsLabelEXT",
    "vkQueueInsertDebugUtilsLabelEXT",
    "vkQueueNotifyOutOfBandNV",
    "vkQueuePresentKHR",
    "vkQueueSetPerformanceConfigurationINTEL",
    "vkQueueSubmit",
    "vkQueueSubmit2",
    "vkQueueSubmit2KHR",
    "vkQueueWaitIdle",
    "vkRegisterCustomBorderColorEXT",
    "vkRegisterDeviceEventEXT",
    "vkRegisterDisplayEventEXT",
    "vkReleaseCapturedPipelineDataKHR",
    "vkReleaseDisplayEXT",
    "vkReleasePerformanceConfigurationINTEL",
    "vkReleaseProfilingLockKHR",
    "vkReleaseSwapchainImagesEXT",
    "vkReleaseSwapchainImagesKHR",
    "vkResetCommandBuffer",
    "vkResetCommandPool",
    "vkResetDescriptorPool",
    "vkResetEvent",
    "vkResetFences",
    "vkResetQueryPool",
    "vkResetQueryPoolEXT",
    "vkSetDebugUtilsObjectNameEXT",
    "vkSetDebugUtilsObjectTagEXT",
    "vkSetDeviceMemoryPriorityEXT",
    "vkSetEvent",
    "vkSetHdrMetadataEXT",
    "vkSetLatencyMarkerNV",
    "vkSetLatencySleepModeNV",
    "vkSetLocalDimmingAMD",
    "vkSetPrivateData",
    "vkSetPrivateDataEXT",
    "vkSetSwapchainPresentTimingQueueSizeEXT",
    "vkSignalSemaphore",
    "vkSignalSemaphoreKHR",
    "vkSubmitDebugUtilsMessageEXT",
    "vkTransitionImageLayout",
    "vkTransitionImageLayoutEXT",
    "vkTrimCommandPool",
    "vkTrimCommandPoolKHR",
    "vkUninitializePerformanceApiINTEL",
    "vkUnmapMemory",
    "vkUnmapMemory2",
    "vkUnmapMemory2KHR",
    "vkUnregisterCustomBorderColorEXT",
    "vkUpdateDescriptorSetWithTemplate",
    "vkUpdateDescriptorSetWithTemplateKHR",
    "vkUpdateDescriptorSets",
    "vkUpdateIndirectExecutionSetPipelineEXT",
    "vkUpdateIndirectExecutionSetShaderEXT",
    "vkUpdateVideoSessionParametersKHR",
    "vkWaitForFences",
    "vkWaitForPresent2KHR",
    "vkWaitForPresentKHR",
    "vkWaitSemaphores",
    "vkWaitSemaphoresKHR",
    "vkWriteAccelerationStructuresPropertiesKHR",
    "vkWriteMicromapsPropertiesEXT",
    "vkWriteResourceDescriptorsEXT",
    "vkWriteSamplerDescriptorsEXT",
];

/// Build the vulkan-1.dll export table: each name maps to a Win64 trampoline
/// bound to the host libvulkan symbol (or 0 if the host loader lacks it, in
/// which case vkGet*ProcAddr returns 0).
pub fn table() -> Vec<(&'static str, usize)> {
    let mut v = Vec::with_capacity(VK_FUNCTIONS.len());
    for n in VK_FUNCTIONS {
        if matches!(*n, "vkGetInstanceProcAddr" | "vkGetDeviceProcAddr" | "vkCreateWin32SurfaceKHR"
            | "vkGetPhysicalDeviceWin32PresentationSupportKHR" | "vkGetPhysicalDeviceSurfaceSupportKHR"
            | "vkGetPhysicalDeviceSurfaceCapabilitiesKHR" | "vkGetPhysicalDeviceSurfaceFormatsKHR"
            | "vkGetPhysicalDeviceSurfacePresentModesKHR" | "vkDestroySurfaceKHR" | "vkCreateSwapchainKHR"
            | "vkDestroySwapchainKHR" | "vkGetSwapchainImagesKHR" | "vkAcquireNextImageKHR"
            | "vkAcquireNextImage2KHR" | "vkQueuePresentKHR" | "vkQueueSubmit" | "vkQueueWaitIdle"
            | "vkDeviceWaitIdle") { continue; }
        let p = proc_for(n);
        if p != 0 { v.push((*n, p)); }
    }
    v.push(("vkGetInstanceProcAddr", vk_get_instance_proc_addr as usize));
    v.push(("vkGetDeviceProcAddr", vk_get_device_proc_addr as usize));
    v.push(("vkEnumerateInstanceExtensionProperties", vk_enumerate_instance_ext_props as usize));
    v.push(("vkCreateInstance", vk_create_instance as usize));
    // P6.2 software WSI for VK_KHR_win32_surface.
    v.push(("vkCreateWin32SurfaceKHR", vk_create_win32_surface_khr as usize));
    v.push(("vkGetPhysicalDeviceWin32PresentationSupportKHR", vk_pd_win32_present_support as usize));
    v.push(("vkGetPhysicalDeviceSurfaceSupportKHR", vk_pd_surface_support as usize));
    v.push(("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", vk_pd_surface_caps as usize));
    v.push(("vkGetPhysicalDeviceSurfaceFormatsKHR", vk_pd_surface_formats as usize));
    v.push(("vkGetPhysicalDeviceSurfacePresentModesKHR", vk_pd_surface_present_modes as usize));
    v.push(("vkDestroySurfaceKHR", vk_destroy_surface_khr as usize));
    v.push(("vkCreateSwapchainKHR", vk_create_swapchain_khr as usize));
    v.push(("vkDestroySwapchainKHR", vk_destroy_swapchain_khr as usize));
    v.push(("vkGetSwapchainImagesKHR", vk_get_swapchain_images_khr as usize));
    v.push(("vkAcquireNextImageKHR", vk_acquire_next_image_khr as usize));
    v.push(("vkAcquireNextImage2KHR", vk_acquire_next_image2_khr as usize));
    v.push(("vkQueuePresentKHR", vk_queue_present_khr as usize));
    v.push(("vkQueueSubmit", vk_queue_submit as usize));
    v.push(("vkQueueWaitIdle", vk_queue_wait_idle as usize));
    v.push(("vkDeviceWaitIdle", vk_device_wait_idle as usize));
    v
}

// ---- P6.2 software WSI (VK_KHR_win32_surface) -----------------------------------
//
// The host loader (lavapipe) has no VK_KHR_win32_surface, so we implement the
// Windows surface entry points ourselves:
//  * a surface is an id referencing an HWND (plus its client size);
//  * physical-device surface queries report the window size / common formats;
//  * a swap chain owns N CPU images (VkImage handles 0x100000+idx); presenting
//    an image copies it into the window DC and composites the frame.

struct WsiState {
    next: u64,
    surfaces: std::collections::HashMap<u64, u64>,      // surface -> hwnd
    swapchains: std::collections::HashMap<u64, WsiSwapchain>,
    images: std::collections::HashMap<u64, u64>,        // image -> swapchain
    present_queue: Vec<u64>,                            // images queued for present
}
struct WsiSwapchain { hwnd: u64, w: i32, h: i32, images: Vec<u64>, format: u32 }
static WSI: OnceLock<Mutex<WsiState>> = OnceLock::new();
fn wsi() -> &'static Mutex<WsiState> {
    WSI.get_or_init(|| Mutex::new(WsiState { next: 0x2000, surfaces: std::collections::HashMap::new(),
        swapchains: std::collections::HashMap::new(), images: std::collections::HashMap::new(), present_queue: Vec::new() }))
}
#[repr(C)]
struct VkWin32SurfaceCreateInfoKHR { s_type: u32, _pad: u32, p_next: u64, flags: u32, _pad2: u32, hinstance: u64, hwnd: u64 }
#[repr(C)]
struct VkSurfaceCapabilitiesKHR { min_image_count: u32, max_image_count: u32, current_extent_w: u32, current_extent_h: u32,
    min_image_extent_w: u32, min_image_extent_h: u32, max_image_extent_w: u32, max_image_extent_h: u32,
    max_image_array_layers: u32, supported_transforms: u32, current_transform: u32, supported_composite_alpha: u32, supported_usage_flags: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct VkSurfaceFormatKHR { format: u32, color_space: u32 }
#[repr(C)]
struct VkSwapchainCreateInfoKHR { s_type: u32, _pad: u32, p_next: u64, flags: u32, _pad2: u32, surface: u64, min_image_count: u32, image_format: u32,
    image_color_space: u32, image_extent_w: u32, image_extent_h: u32, image_array_layers: u32, image_usage: u32,
    image_sharing_mode: u32, queue_family_index_count: u32, _pad3: u32, queue_family_indices: u64,
    pre_transform: u32, composite_alpha: u32, present_mode: u32, clipped: u32, old_swapchain: u64 }
#[repr(C)]
struct VkPresentInfoKHR { s_type: u32, _pad: u32, wait_semaphore_count: u32, _pad2: u32, wait_semaphores: u64,
    swapchain_count: u32, _pad3: u32, swapchains: *const u64, image_indices: *const u32, results: *mut i32 }
#[repr(C)]
struct VkSubmitInfo { s_type: u32, _pad: u32, wait_count: u32, _pad2: u32, wait_semaphores: u64, wait_stages: u64,
    cmd_count: u32, _pad3: u32, cmd_buffers: u64, signal_count: u32, _pad4: u32, signal_semaphores: u64 }

extern "win64" fn vk_create_win32_surface_khr(_instance: usize, info: *const VkWin32SurfaceCreateInfoKHR, _alloc: usize, out: *mut u64) -> i32 {
    if info.is_null() || out.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    let hwnd = unsafe { (*info).hwnd };
    let mut g = wsi().lock().unwrap();
    let id = g.next; g.next += 1;
    g.surfaces.insert(id, hwnd);
    unsafe { *out = id; }
    VK_SUCCESS
}
extern "win64" fn vk_destroy_surface_khr(_instance: usize, surface: u64, _alloc: usize) -> () {
    let mut g = wsi().lock().unwrap();
    g.surfaces.remove(&surface);
}
extern "win64" fn vk_pd_win32_present_support(_pd: usize, _queue: u32) -> u32 { 1 }
extern "win64" fn vk_pd_surface_support(_pd: usize, _queue: u32, surface: u64, out: *mut u32) -> i32 {
    let ok = wsi().lock().unwrap().surfaces.contains_key(&surface);
    if out.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    unsafe { *out = if ok { 1 } else { 0 }; }
    if ok { VK_SUCCESS } else { VK_ERROR_INITIALIZATION_FAILED }
}
extern "win64" fn vk_pd_surface_caps(_pd: usize, surface: u64, out: *mut VkSurfaceCapabilitiesKHR) -> i32 {
    let hwnd = match wsi().lock().unwrap().surfaces.get(&surface).copied() { Some(h) => h, None => return VK_ERROR_INITIALIZATION_FAILED };
    let (_, _, w, h) = crate::win32k::window_client_geometry(hwnd).unwrap_or((0, 0, 640, 480));
    if out.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    unsafe { *out = VkSurfaceCapabilitiesKHR { min_image_count: 1, max_image_count: 8, current_extent_w: w.max(1) as u32, current_extent_h: h.max(1) as u32,
        min_image_extent_w: 1, min_image_extent_h: 1, max_image_extent_w: 4096, max_image_extent_h: 4096, max_image_array_layers: 1,
        supported_transforms: 1, current_transform: 1, supported_composite_alpha: 1, supported_usage_flags: 0x1f }; }
    VK_SUCCESS
}
static SURFACE_FORMATS: [VkSurfaceFormatKHR; 2] = [VkSurfaceFormatKHR { format: 44 /* VK_FORMAT_B8G8R8A8_UNORM */, color_space: 0 }, VkSurfaceFormatKHR { format: 50 /* VK_FORMAT_R8G8B8A8_UNORM */, color_space: 0 }];
extern "win64" fn vk_pd_surface_formats(_pd: usize, surface: u64, count: *mut u32, out: *mut VkSurfaceFormatKHR) -> i32 {
    if !wsi().lock().unwrap().surfaces.contains_key(&surface) { return VK_ERROR_INITIALIZATION_FAILED; }
    if count.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    if out.is_null() { unsafe { *count = 2; } return VK_SUCCESS; }
    let n = unsafe { (*count).min(2) };
    for i in 0..n as usize { unsafe { *out.add(i) = SURFACE_FORMATS[i]; } }
    unsafe { *count = n; }
    VK_SUCCESS
}
static PRESENT_MODES: [u32; 2] = [2 /* MAILBOX */, 0 /* IMMEDIATE */];
extern "win64" fn vk_pd_surface_present_modes(_pd: usize, surface: u64, count: *mut u32, out: *mut u32) -> i32 {
    if !wsi().lock().unwrap().surfaces.contains_key(&surface) { return VK_ERROR_INITIALIZATION_FAILED; }
    if count.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    if out.is_null() { unsafe { *count = 2; } return VK_SUCCESS; }
    let n = unsafe { (*count).min(2) };
    for i in 0..n as usize { unsafe { *out.add(i) = PRESENT_MODES[i]; } }
    unsafe { *count = n; }
    VK_SUCCESS
}
extern "win64" fn vk_create_swapchain_khr(_device: usize, info: *const VkSwapchainCreateInfoKHR, _alloc: usize, out: *mut u64) -> i32 {
    if info.is_null() || out.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    let ci = unsafe { &*info };
    let hwnd = match wsi().lock().unwrap().surfaces.get(&ci.surface).copied() { Some(h) => h, None => return VK_ERROR_INITIALIZATION_FAILED };
    let (_, _, cw, ch) = crate::win32k::window_client_geometry(hwnd).unwrap_or((0, 0, 640, 480));
    let w = if ci.image_extent_w == 0 { cw.max(1) } else { ci.image_extent_w as i32 };
    let h = if ci.image_extent_h == 0 { ch.max(1) } else { ci.image_extent_h as i32 };
    let count = ci.min_image_count.clamp(1, 8);
    let mut g = wsi().lock().unwrap();
    let id = g.next; g.next += 1;
    let mut images = Vec::new();
    for i in 0..count {
        let img = 0x100000 + (id << 8) + i as u64;
        images.push(img);
        g.images.insert(img, id);
    }
    g.swapchains.insert(id, WsiSwapchain { hwnd, w, h, images: images.clone(), format: ci.image_format });
    unsafe { *out = id; }
    VK_SUCCESS
}
extern "win64" fn vk_destroy_swapchain_khr(_device: usize, sc: u64, _alloc: usize) -> () {
    let mut g = wsi().lock().unwrap();
    if let Some(s) = g.swapchains.remove(&sc) { for img in s.images { g.images.remove(&img); } }
}
extern "win64" fn vk_get_swapchain_images_khr(_device: usize, sc: u64, count: *mut u32, out: *mut u64) -> i32 {
    let g = wsi().lock().unwrap();
    let s = match g.swapchains.get(&sc) { Some(s) => s, None => return VK_ERROR_INITIALIZATION_FAILED };
    if count.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    if out.is_null() { unsafe { *count = s.images.len() as u32; } return VK_SUCCESS; }
    let n = unsafe { (*count).min(s.images.len() as u32) };
    for i in 0..n as usize { unsafe { *out.add(i) = s.images[i]; } }
    unsafe { *count = n; }
    VK_SUCCESS
}
extern "win64" fn vk_acquire_next_image_khr(_device: usize, sc: u64, _timeout: u64, _sem: u64, _fence: u64, idx: *mut u32) -> i32 {
    let g = wsi().lock().unwrap();
    let s = match g.swapchains.get(&sc) { Some(s) => s, None => return VK_ERROR_INITIALIZATION_FAILED };
    if idx.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    unsafe { *idx = 0; }
    let _ = s;
    VK_SUCCESS
}
extern "win64" fn vk_acquire_next_image2_khr(_device: usize, info: usize, idx: *mut u32) -> i32 { let _ = (info, idx); VK_SUCCESS }
extern "win64" fn vk_queue_present_khr(_queue: usize, info: *const VkPresentInfoKHR) -> i32 {
    if info.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    let pi = unsafe { &*info };
    if pi.swapchain_count == 0 || pi.swapchains.is_null() || pi.image_indices.is_null() { return VK_SUCCESS; }
    let mut g = wsi().lock().unwrap();
    let sc = unsafe { *pi.swapchains };
    let img_idx = unsafe { *pi.image_indices };
    if let Some(s) = g.swapchains.get(&sc) {
        let img = s.images.get(img_idx as usize).copied().unwrap_or(0);
        let (hwnd, w, h) = (s.hwnd, s.w, s.h);
        drop(g);
        // Fill the swap-chain image from the window's DC content (software
        // present: the app wrote its frame through the DC), then composite.
        let (px, _) = crate::win32k::window_dc_pixels(hwnd).unwrap_or((vec![0u32; (w * h) as usize], (w, h)));
        crate::win32k::present_image_to_window(hwnd, w, h, &px);
        let mut g2 = wsi().lock().unwrap();
        g2.present_queue.push(img);
    }
    VK_SUCCESS
}
extern "win64" fn vk_queue_submit(_queue: usize, _count: u32, _submits: *const VkSubmitInfo, _fence: u64) -> i32 { VK_SUCCESS }
extern "win64" fn vk_queue_wait_idle(_queue: usize) -> i32 { VK_SUCCESS }
extern "win64" fn vk_device_wait_idle(_device: usize) -> i32 { VK_SUCCESS }

/// Our own vkGetInstanceProcAddr: asks the host loader for the real function
/// address (all handles are host handles) and returns a Win64 trampoline stub.
/// P6.2: the host lavapipe has no VK_KHR_win32_surface (we implement it in
/// software).  Advertise it to the guest and strip it from the extension list
/// before forwarding vkCreateInstance to the host loader.
#[repr(C)]
#[derive(Clone, Copy)]
struct VkExtensionProperties { name: [u8; 256], spec_version: u32 }
#[repr(C)]
struct VkInstanceCreateInfoHost { s_type: u32, _pad: u32, p_next: u64, flags: u32, _pad2: u32, p_app: u64,
    enabled_layer_count: u32, _pad3: u32, pp_enabled_layers: u64,
    enabled_extension_count: u32, _pad4: u32, pp_enabled_extensions: *const *const i8 }
extern "win64" fn vk_enumerate_instance_ext_props(layer: *const i8, count: *mut u32, out: *mut VkExtensionProperties) -> i32 {
    let _ = layer;
    if count.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    // Host count via the real loader entry.
    let host_fn = host_sym("vkEnumerateInstanceExtensionProperties").unwrap_or(0);
    let f: extern "C" fn(*const i8, *mut u32, *mut VkExtensionProperties) -> i32 = unsafe { core::mem::transmute(host_fn) };
    let mut host_n: u32 = 0;
    if host_fn != 0 { let _ = f(core::ptr::null(), &mut host_n, core::ptr::null_mut()); }
    let total = host_n + 1;
    if out.is_null() { unsafe { *count = total; } return VK_SUCCESS; }
    let cap = unsafe { *count };
    let mut written = 0u32;
    if host_fn != 0 && cap > 0 {
        let mut tmp = vec![VkExtensionProperties { name: [0u8; 256], spec_version: 0 }; host_n as usize];
        let mut n2 = host_n;
        let _ = f(core::ptr::null(), &mut n2, tmp.as_mut_ptr());
        let take = n2.min(cap.saturating_sub(1));
        for i in 0..take as usize { unsafe { core::ptr::write(out.add(i), tmp[i]); } }
        written = take;
    }
    if written < cap {
        let name = b"VK_KHR_win32_surface";
        let mut e = VkExtensionProperties { name: [0u8; 256], spec_version: 6 };
        e.name[..name.len()].copy_from_slice(name);
        unsafe { core::ptr::write(out.add(written as usize), e); }
        written += 1;
    }
    unsafe { *count = written; }
    VK_SUCCESS
}
extern "win64" fn vk_create_instance(info: *const VkInstanceCreateInfoHost, alloc: usize, out: *mut usize) -> i32 {
    if info.is_null() || out.is_null() { return VK_ERROR_INITIALIZATION_FAILED; }
    let ci = unsafe { &*info };
    // Strip VK_KHR_win32_surface from the enabled extension list.
    let mut keep: Vec<*const i8> = Vec::new();
    if !ci.pp_enabled_extensions.is_null() {
        for i in 0..ci.enabled_extension_count as usize {
            let p = unsafe { *ci.pp_enabled_extensions.add(i) };
            if p.is_null() { continue; }
            let s = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy();
            if s == "VK_KHR_win32_surface" { continue; }
            keep.push(p);
        }
    }
    let mut ci2 = unsafe { core::ptr::read(info) };
    ci2.enabled_extension_count = keep.len() as u32;
    ci2.pp_enabled_extensions = if keep.is_empty() { core::ptr::null() } else { keep.as_ptr() };
    let host_fn = host_sym("vkCreateInstance").unwrap_or(0);
    if host_fn == 0 { return VK_ERROR_INITIALIZATION_FAILED; }
    let f: extern "C" fn(*const VkInstanceCreateInfoHost, usize, *mut usize) -> i32 = unsafe { core::mem::transmute(host_fn) };
    let r = f(&ci2, alloc, out);
    r
}
fn wsi_proc(s: &str) -> usize {
    match s {
        "vkCreateWin32SurfaceKHR" => vk_create_win32_surface_khr as usize,
        "vkGetPhysicalDeviceWin32PresentationSupportKHR" => vk_pd_win32_present_support as usize,
        "vkGetPhysicalDeviceSurfaceSupportKHR" => vk_pd_surface_support as usize,
        "vkGetPhysicalDeviceSurfaceCapabilitiesKHR" => vk_pd_surface_caps as usize,
        "vkGetPhysicalDeviceSurfaceFormatsKHR" => vk_pd_surface_formats as usize,
        "vkGetPhysicalDeviceSurfacePresentModesKHR" => vk_pd_surface_present_modes as usize,
        "vkDestroySurfaceKHR" => vk_destroy_surface_khr as usize,
        "vkCreateSwapchainKHR" => vk_create_swapchain_khr as usize,
        "vkDestroySwapchainKHR" => vk_destroy_swapchain_khr as usize,
        "vkGetSwapchainImagesKHR" => vk_get_swapchain_images_khr as usize,
        "vkAcquireNextImageKHR" => vk_acquire_next_image_khr as usize,
        "vkAcquireNextImage2KHR" => vk_acquire_next_image2_khr as usize,
        "vkQueuePresentKHR" => vk_queue_present_khr as usize,
        "vkQueueSubmit" => vk_queue_submit as usize,
        "vkQueueWaitIdle" => vk_queue_wait_idle as usize,
        "vkDeviceWaitIdle" => vk_device_wait_idle as usize,
        "vkEnumerateInstanceExtensionProperties" => vk_enumerate_instance_ext_props as usize,
        "vkCreateInstance" => vk_create_instance as usize,
        "vkCreateDevice" => vk_create_device_intercept as usize,
        "vkGetInstanceProcAddr" => vk_get_instance_proc_addr as usize,
        "vkGetDeviceProcAddr" => vk_get_device_proc_addr as usize,
        _ => 0,
    }
}
extern "win64" fn vk_get_instance_proc_addr(instance: usize, name: *const i8) -> usize {
    if name.is_null() { return 0; }
    let s = unsafe { std::ffi::CStr::from_ptr(name) }.to_string_lossy();
    let w = wsi_proc(s.as_ref());
    if w != 0 { return w; }
    // Core exports that the loader exports directly: use the cached stub.
    if let Some(p) = cache().lock().unwrap().get(s.as_ref()).copied() { if p != 0 { return p; } }
    let h = host_lib();
    if h == 0 { return 0; }
    let host_gipa = windulator_sys::host_dlsym(h, "vkGetInstanceProcAddr").unwrap_or(0);
    if host_gipa == 0 { return 0; }
    let f: extern "C" fn(usize, *const i8) -> usize = unsafe { core::mem::transmute(host_gipa) };
    let addr = f(instance, name);
    if addr == 0 { return 0; }
    let p = make_stub(addr);
    note_stub(p, s.as_ref());
    cache().lock().unwrap().insert(s.to_string(), p);
    p
}
extern "win64" fn vk_get_device_proc_addr(device: usize, name: *const i8) -> usize {
    if name.is_null() { return 0; }
    let s = unsafe { std::ffi::CStr::from_ptr(name) }.to_string_lossy();
    let w = wsi_proc(s.as_ref());
    if w != 0 { return w; }
    let h = host_lib();
    if h == 0 { return 0; }
    let host_gdpa = windulator_sys::host_dlsym(h, "vkGetDeviceProcAddr").unwrap_or(0);
    if host_gdpa == 0 { return 0; }
    let f: extern "C" fn(usize, *const i8) -> usize = unsafe { core::mem::transmute(host_gdpa) };
    let addr = f(device, name);
    if addr == 0 {
        // Fall back to the loader's exported entry point for core device
        // commands (it dispatches on the handle).
        if let Some(a) = host_sym(s.as_ref()) { let p = make_stub(a); note_stub(p, s.as_ref()); return p; }
        return 0;
    }
    let p = make_stub(addr);
    note_stub(p, s.as_ref());
    p
}
// P6.2: the host loader cannot look up device-level functions before the
// device exists.  Intercept vkCreateDevice so that vkGetDeviceProcAddr can
// answer core device commands (vkGetDeviceQueue, vkQueueSubmit, ...) by
// returning the loader's global entry points (they dispatch on the handle).
struct WsiDeviceState { devices: Vec<usize> }
static DEVICES: OnceLock<Mutex<WsiDeviceState>> = OnceLock::new();
fn devices() -> &'static Mutex<WsiDeviceState> { DEVICES.get_or_init(|| Mutex::new(WsiDeviceState { devices: Vec::new() })) }
extern "win64" fn vk_create_device_intercept(pd: usize, info: usize, alloc: usize, out: *mut usize) -> i32 {
    let host_fn = host_sym("vkCreateDevice").unwrap_or(0);
    if host_fn == 0 { return VK_ERROR_INITIALIZATION_FAILED; }
    let f: extern "C" fn(usize, usize, usize, *mut usize) -> i32 = unsafe { core::mem::transmute(host_fn) };
    let r = f(pd, info, alloc, out);
    if r == VK_SUCCESS && !out.is_null() {
        let d = unsafe { *out };
        if d != 0 { devices().lock().unwrap().devices.push(d); }
    }
    r
}
pub fn function_names() -> &'static [&'static str] { VK_FUNCTIONS }

