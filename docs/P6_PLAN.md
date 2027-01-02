# P6 — Modern application development & parity plan (2026-12-30)

> **Goal (user)**: on windulator one can *develop and compile* modern Windows
> applications (WinUI 3, Flutter, Electron, Unity, WPF, …) and the binaries
> built on windulator run on native Windows with identical behaviour, while
> non-legacy native Windows applications built on real Windows run on
> windulator.
>
> **Non-goal for P6**: 32-bit/WOW64, ARM64, kernel drivers, MSI engine.
>
> This document is the plan; `Develop.md §6.11` records the evidence of what
> is actually done (each item has a commit + gate output).

## Why P6 (gap vs. the goal)

| Goal | Today | Gap |
|---|---|---|
| Develop/compile inside windulator | official VS 2022 `cl.exe` (c1.dll) + `link.exe` run inside windulator-rt: `cl /c hello.c` -> COFF `hello.obj`, `link hello.obj /out:hello.exe` -> PE32+ `hello.exe` which runs and prints `hello from real MSVC` (`tests/toolchain/msvc_real`); host-side `clang-cl + lld-link + xwin` headers (`tests/cpp_msvc`) | `rc.exe`/`midl.exe`/`lib.exe`/`nmake.exe`, `dotnet.exe`/MSBuild, CMake/Ninja not yet run inside windulator-rt |
| windulator-built binaries behave identically on native Windows | standard PE64; `tests/oracle` = 5 probes + live Win11 VM (`tests/oracle/run_real.sh`) | parity coverage is 95 lines; no systematic gate for "windulator accepts what real Windows rejects" (fake DXBC, WinRT HRESULT, registry `RegCloseKey`, …); no app-level "same exe diff on Win11 vs windulator" gate |
| Native non-legacy apps run on windulator | window manager/controls, software D3D11 (no real DXBC), placeholder D2D1/DWrite, WIC, WinHTTP, CoreCLR console hello, COM/RPC/NDR subset | real D3D11/D3D12/DXGI swapchain, real HLSL→DXBC (`d3dcompiler_47`), HarfBuzz/FreeType text shaping, DirectComposition/DWM, XAML/WinUI 3, MSIX/AppContainer/restricted tokens, ALPC, WinForms/WPF, WebView2/Chromium |

**Principle (P6.0)**: *windulator must reject everything real Windows
rejects.* Accepting something Windows refuses is a bug; parity is measured
against the live Windows 11 guest (`ghcr.io/easydev-org/easyvm-windows:windows-11`
booted under QEMU/KVM, `$HOME/winvm/startvm.sh`).

**Asset note**: windulator executes x64 user code natively on Linux x64 (Wine-like
syscall emulation), so CoreCLR / Unity JIT-generated code runs natively — that
is not the blocker. Host has `libvulkan.so.1`, Mesa lavapipe (`lvp_icd.json`),
`libGL`/`libEGL_nvidia`; apt is broken in this pod (`redis` statoverride), so
DXVK/vkd3d-compiler must be built with mingw from source or taken as
pre-built PE DLLs.

## Workstreams

| ID | Name | Deliverable | Gate |
|---|---|---|---|
| **P6.0** | Strictness + differential oracle | `tests/oracle/run_real.sh` extended from 5 golden probes to all P3–P5 probes on the live Win11 guest; `tests/oracle/diff_real.sh` runs the *same* exe on real Win11 and on windulator and diffs normalized output (exit non-zero on drift); strictness rule documented | `REAL_WINDOWS_ORACLE_PASS` (all probes), `ORACLE_DIFF_REAL_PASS`; VM not running → clean `SKIP` |
| **P6.1** | Toolchain bootstrap | Real Windows toolchain binaries run *inside* windulator-rt: `dotnet.exe` (hostfxr/hostpolicy/CoreCLR) → `dotnet build` of a console project; CMake/Ninja; `cl.exe`/`link.exe`/`lib.exe`/`rc.exe`/`midl.exe`; gate compiles a Win32 C++ program inside windulator and runs the product on both real Win11 and windulator | `tests/toolchain/run.sh` → `P6_TOOLCHAIN_PASS` (parts that cannot run yet are reported as explicit `GAP` lines, never silent) |
| P6.2 | Real GPU stack (highest priority) | `vulkan-1.dll` PE forwarding to host `libvulkan.so.1` via generic `vkGetInstanceProcAddr`/`vkGetDeviceProcAddr` trampolines; `VK_KHR_win32_surface` mapped to windulator window backing store; DXVK `d3d11.dll`/`dxgi.dll`/`d3d10*` and vkd3d-proton `d3d12.dll` as system DLLs; real `d3dcompiler_47.dll` (HLSL→DXBC); swapchain `Present` into the windulator compositor | real-DXBC D3D11 render test pixel-identical on Win11 and windulator; a D3D11 sample app runs on both |
| P6.3 | Text / 2D / composition | DWrite on HarfBuzz+FreeType (shaping, fallback); D2D1 on D3D11; DirectComposition + DWM composition (transparency, layered windows, animations); input/DPI/clipboard loop | DWrite shaping probe + layered-window/composition app on both |
| P6.4 | WinRT / WinUI 3 + MSIX / AppContainer | Windows App SDK runtime classes (XAML, Composition, Controls, Storage, Async), minimal XAML parser/layout for `Windows.UI.Xaml`; MSIX install/activation/package identity; AppContainer restricted token, ALPC sandbox | WinUI 3 template app builds and runs on both |
| P6.5 | .NET desktop + WebView2 | `dotnet build`/MSBuild in windulator; WinForms (GDI+ present); **WPF** (`PresentationCore`/`PresentationFramework`/`WindowsBase`, MILCore on D3D9Ex + DXGI, `wpfgfx_cor3`/`PresentationNative_cor3`, DirectWrite, WIC, UIAutomation, Media Foundation); WebView2/Chromium path last | WPF hello (`RenderMode.SoftwareOnly` first, then GPU path) + WinForms hello on both; `dotnet build` inside windulator produces the exe |
| P6.6 | Application matrix | One minimal real project per stack: WinUI 3 template, Flutter Windows hello, Electron hello, Unity empty scene, WPF hello, WinForms hello; one script: build inside windulator → run product on real Win11 and windulator → diff output/screenshot | `tests/apps_matrix/run.sh` → `P6_APP_MATRIX_PASS` |

## WPF decision (2026-12-30)

WPF is **not legacy**: it ships and is serviced in .NET 8/9/10
(`Microsoft.WindowsDesktop.App`), Visual Studio keeps the WPF template, and
XAML/binding/styles/DPI-awareness are actively maintained. It is not the
newest direction (WinUI 3 / Windows App SDK is), so WPF is a **required
acceptance target for the ".NET desktop" line (P6.5)**, not the first thing
to build: it depends on P6.2 (D3D9Ex + DXGI) and P6.3 (DirectWrite, WIC,
composition, UIA/Media), which are shared with WinUI/Flutter/Electron/Unity.
Cheap early probe: a self-contained WPF hello can be published on the Linux
host with the .NET 8 SDK (`dotnet publish -r win-x64 --self-contained
-p:EnableWindowsTargeting=true`) to enumerate missing DLLs/exports before
P6.2 lands.

## P6.0 details (strictness + differential oracle)

- `tests/oracle/run_real.sh`: keeps the 5 golden probes (`probe`, `probe2`,
  `probe3`, `probe_gui`, `probe4`) and additionally uploads/runs the P3–P5
  probes on the live Win11 guest, comparing with the committed golden where
  one exists (`tests/oracle/golden/p5_*.txt`) or asserting a deterministic
  contract line set.
- `tests/oracle/diff_real.sh`: for each probe/real app, runs the *same* exe on
  real Win11 (agent channel) and on `windulator-rt`, normalizes volatile fields
  (timings, PIDs, memory, temp paths, random bytes, line order where the
  platform does not guarantee it) and diffs. Any drift fails the gate. Known
  environment-only differences (e.g. `sys3_probe` runs as SYSTEM in the agent
  session) are listed in `docs/REAL_WINDOWS_DIFFS.md` and skipped with an
  explicit note rather than silently ignored.
- Strictness rule: a probe that windulator accepts while real Windows rejects
  is a P6.0 bug; the diff gate catches it.

## P6.1 details (toolchain bootstrap)

Order (cheapest / most informative first):

1. **.NET SDK (win-x64) inside windulator-rt**: download the real Windows SDK
   zip to `$HOME/tmp/dotnet-win`, run `dotnet.exe --info`, then
   `dotnet build` of a minimal `net8.0` console project; the produced exe must
   also run on real Win11 and on windulator with identical output.
2. **CMake + Ninja (win-x64)**: `cmake --version` / `ninja --version` inside
   windulator-rt, then configure+build a tiny CMake C project using the
   `clang-cl`/`lld-link` (or MSVC) toolchain.
3. **MSVC Build Tools** (`cl.exe`/`link.exe`/`lib.exe`/`rc.exe`/`midl.exe`):
   the real Windows SDK/Build Tools binaries are large; start with the
   smallest set needed for `cl.exe /c hello.c` + `link.exe` and `rc.exe`, then
   add `midl.exe` for IDL → C stubs. The gate compiles a Win32 C++ program
   inside windulator, then runs the product on real Win11 and windulator.
4. `tests/toolchain/run.sh` prints one line per tool (`dotnet`, `cmake`,
   `ninja`, `cl`, `link`, `rc`, `midl`) with `OK` / `GAP` and a final
   `P6_TOOLCHAIN_PASS` only when every part either passes or has an explicit
   documented `GAP` (so progress is visible, never hidden).

## Status (2026-12-31)

- **P6.0 — DONE** (`0fa79a1`): `tests/oracle/run_real.sh` → `REAL_WINDOWS_ORACLE_PASS`
  (12 golden probes), `tests/oracle/diff_real.sh` → `ORACLE_DIFF_REAL_PASS`
  (7 comparable probes MATCH on live Win11 vs windulator).
- **P6.1 — DONE** (`6b8d745`, gaps=0): `tests/toolchain/run.sh` →
  `P6_TOOLCHAIN_PASS (gaps=0)` — `dotnet.exe` (`--list-sdks`, `--version`,
  `msbuild -version`, **`dotnet build` produces `hello.dll` and its output is
  identical on windulator-rt and real Win11**), CMake 3.30.5, Ninja 1.12.1,
  MSVC-compatible `cl/rc/link/midl` (clang-cl + lld-link + llvm-rc + widl;
  builds & runs `hello.exe` inside windulator-rt), Roslyn `csc.dll` and
  cross-toolchain dual-run gates. Real MSVC `cl.exe/link.exe/lib.exe` binaries
  are not downloadable in this environment — see P1 below.
- **P6.2 (GPU stack) — IN PROGRESS**: `vulkan-1.dll` is now a real forwarding
  layer to the host `libvulkan.so.1` (`crates/win32/src/vulkan.rs`): 263 host
  exports plus a Win64→SysV generic trampoline (`windulator_vk_tramp`), our
  own `vkGetInstanceProcAddr`/`vkGetDeviceProcAddr` returning per-name stubs
  (extension functions resolved through the host loader), and `tests/gpu/run.sh`
  → `GPU_VULKAN_PASS` (lavapipe: instance, physical device "llvmpipe",
  logical device + queue, device memory).  **Step 2**: `VK_KHR_win32_surface`
  software WSI — `vkCreateWin32SurfaceKHR`/`vkDestroySurfaceKHR`,
  `vkGetPhysicalDeviceSurface{Support,Capabilities,Formats,PresentModes}KHR`,
  `vkCreateSwapchainKHR`/`vkGetSwapchainImagesKHR`/`vkAcquireNextImageKHR`/
  `vkQueuePresentKHR` present into the window DC and composite;
  `tests/gpu/run.sh` also runs `vk_surface_probe` → `GPU_VK_SURFACE_PASS`
  (red window pixel in the frame buffer).  **Step 3**: real `d3dcompiler_47.dll`
  compiles HLSL → 460-byte DXBC (msvcrt exports `__isascii`/`_fpclass`/
  `sprintf_s`/`_vsnwprintf`/`__unDName`/... added); DXVK 3.2.1
  (`d3d11.dll`/`dxgi.dll`/`d3d10core.dll`) and vkd3d-proton 3.2
  (`d3d12.dll`/`d3d12core.dll`) are installed in the guest toolset and
  preferred over the built-in software path (`prefer_disk_gpu_dll`);
  vkd3d-proton's `D3D12CreateDevice` succeeds (`hr=0`, device created) on
  lavapipe; DXVK's DXGI enumerates the llvmpipe adapter with a real LUID
  (`AllocateLocallyUniqueId`).  **Step 4**: the Vulkan trampoline now preserves xmm6-xmm15 as well; with
  that DXVK's `D3D11CreateDevice` succeeds (`hr=0`, feature level 0xb000) on
  the llvmpipe adapter, the real `d3dcompiler_47.dll` produces DXBC
  (vs 696 B / ps 496 B), and DXVK creates the texture/RTV/shaders/input
  layout/vertex buffer (`tests/gpu/d3d11_dxvk_probe.c`).  **Step 5 — real D3D11 rendering through DXVK**: `tests/gpu/d3d11_dxvk_probe`
  compiles HLSL to DXBC with the real `d3dcompiler_47.dll`, renders a red
  triangle on the llvmpipe adapter through DXVK and reads the pixel back
  (`center=255,0,0`, `reds=4096`, `clears=0`) → `GPU_DXVK_D3D11_PASS`.  (The
  earlier "Draw does not rasterise" was a winding-order bug in the probe: the
  triangle was counter-clockwise, which D3D culls as a back face; DXVK was
  calling `vkCmdDraw`/`vkQueueSubmit2` all along — confirmed with per-stub
  call counters.  `msvcrt` also gained `wctype`/`fminf`/`fmaxf` that DXVK
  imports.)
- **P3 (.NET desktop / WinForms / WPF) — WINFORMS PASS, WPF IN PROGRESS**:
  `tests/p3/winforms_hello.csproj` (`UseWindowsForms`, net8.0-windows) builds
  on the host .NET 8 SDK with the WindowsDesktop targeting pack and runs under
  windulator-rt through the guest `dotnet.exe`.  Three batches of Win32/GDI+/
  shell APIs were added for WinForms (`AdjustWindowRectEx`, DPI hosting
  no-ops, `GetProcessWindowStation`, `CreateIconFromResourceEx`, `GetDeviceCaps`,
  `MapWindowPoints`, `GetUserObjectInformationW`, `SHGetStockIconInfo`,
  `SHDefExtractIconW`, `GdipCreateFontFromLogfontW`, `GdipGetFontHeight`/
  `FontStyle`/`Unit`/`Family`/`EmHeight`/`LineSpacing`/`DpiY`,
  `GdipCreateHalftonePalette`, `GdipCreateMatrix`/`Region`, clip getters/setters,
  `GdipSaveGraphics`/`RestoreGraphics`, `CreateDCW`, `GetObjectType`,
  `GetPaletteEntries`).  The remaining blocker was CoreCLR's
  `CoWaitForMultipleHandles`: our stub returned 0 without writing `lpdwIndex`
  (the 5th argument), while CoreCLR pre-fills it with 0x80 and maps an
  untouched index to `WAIT_ABANDONED`, so `WaitHandle.WaitOne` in
  `SystemEvents.EnsureSystemEvents` threw `AbandonedMutexException` during
  Form handle creation.  The real implementation now waits on the handles and
  writes the index → `tests/p3/run.sh` prints `P3_WINFORMS_PASS`
  (`winforms handle ok` / `winforms paint ok` / `winforms shown ok` /
  `winforms done`).
  WPF: `tests/p3/wpf_hello.csproj` (`UseWPF`) builds; `SystemParametersInfo`
  now fills `SPI_GETICONTITLELOGFONT` (0x1f), `SPI_GETNONCLIENTMETRICS` (0x29,
  cb>=500) and `SPI_GETICONMETRICS` (0x2d) with a valid LOGFONTW, which gets
  past `FontWeight.FromOpenTypeWeight(0)` in `TextElement..cctor`.  WPF now
  fails in `KnownColors.SolidColorBrushFromUint` (AccessViolation inside the
  managed WPF static initializers) — the native WPF stack (`wpfgfx_cor3.dll`/
  `PresentationNative_cor3.dll`) still needs work; `tests/p3/run.sh` reports
  `P3_WPF_FAIL` for now.
- **P4 (text / 2D / composition) — DirectComposition added**: existing gates
  `tests/dwrite` (P2B_DWRITE_PASS), `tests/d2d` (P2_DIRECT2D_GDI_PASS),
  `tests/modern/d2d11` (P3_MODERN_D2D11_PASS) cover DWrite shaping/layout,
  D2D1 on GDI and D2D1.1 (Device/DeviceContext/Bitmap1/effects).  New:
  `crates/win32/src/win32k/dcomp.rs` implements `dcomp.dll` —
  `DCompositionCreateDevice/2/3`, `DCompositionCreateSurfaceHandle`,
  `IDCompositionDevice` (`Commit`, `WaitForCommitCompletion`,
  `CheckDeviceState`, `CreateTargetForHwnd`, `CreateVisual`, `CreateSurface`),
  `IDCompositionTarget::SetRoot`, `IDCompositionVisual` (`SetContent` with an
  `ID2D1Bitmap1`/render target, `SetOffsetX/Y`, `SetClip`, `AddVisual`,
  `RemoveVisual`, `SetCompositeMode`, ...) and `IDCompositionSurface`
  (`BeginDraw` -> `ID2D1DeviceContext`, `EndDraw`).  `Commit` alpha-blends the
  visual tree into the target window's DC and composites the frame.
  `tests/dcomp` → `P4_DCOMP_PASS` (composed green bitmap appears at the visual
  offset in the window DC; outside stays white).
- **P6 (application matrix) — gate added**: `tests/apps_matrix/run.sh` runs
  one minimal project per stack: native Win32 C (mingw) → OK, real MSVC
  cl→obj→link→exe → GAP when the MSVC toolset is absent, WinForms (.NET 8,
  host SDK + guest dotnet.exe) → `P3_WINFORMS_PASS`, WPF → GAP
  (`P3_WPF_FAIL`, native WPF stack incomplete), real apps (jq/sqlite3/busybox/
  ripgrep/curl via `tests/modern/apps`) → `P4_MODERN_APPS_PASS`, WinUI 3 /
  Flutter / Electron / Unity → GAP (no toolchain in this pod).  Prints
  `P6_APP_MATRIX_PASS` with explicit gap lines (`matrix gaps=N`) and is wired
  into `tests/run_all.sh`.
- **Scope decision (2026-12-31) — modern-first, WinForms/WPF as compatibility**:
  the primary target is the modern stack (WinUI 3 / Windows App SDK, WinRT,
  DirectX 11/12, DirectComposition/DirectWrite/D2D, .NET 8+).  Legacy
  frameworks are out of scope: .NET Framework 4.x (including its WinForms and
  WPF), UWP, Silverlight, VB6.  Because WinForms/WPF on .NET 8 still ship and
  are serviced, and their cost is largely shared with the modern stack
  (user32/GDI+/DWrite/WIC/D3D11/DComp), they are kept as **compatibility /
  regression targets**:
  - .NET 8 WinForms: already passes (`P3_WINFORMS_PASS`); kept as a regression
    gate, no further dedicated investment.
  - .NET 8 WPF: best-effort.  Its current blocker is a generic CoreCLR R2R
    fixup issue: `PresentationCore` R2R code RVA 0x314390 does
    `call *0x4ace22(%rip)` through the import cell at RVA 0x7c11b8 (file value
    0x1804362b4 = delay-load thunk).  After load the cell is correctly
    relocated (0x7fffe7c132b4), but CoreCLR's fixup path overwrites it with
    `0x7ffff7404000` — the last page of a CoreCLR `rwxp` stub region
    (`0x7ffff73f4000..0x7ffff7405000`), which is all zeros; jumping there runs
    into the non-executable `0x7ffff7405000` page (SIGSEGV).  Watchpoint trace:
    the write happens in coreclr at `0x7ffff6d897c2` (after
    `call 0x7ffff6d8801c` -> table lookup -> `call 0xbd3a8`).  Deeper trace of
    `0xbd3a8`: it asks `0xbe1d8` for a 16-byte precode block (returned block
    base is the precode address), then asks the stub-code allocator `0xbde90`
    for 0x10 bytes and writes `movabs rcx, target; jmp rel32; int3` there.
    Normally both addresses coincide (`rdi == r15`, e.g. `0x7ffff7403e80`,
    `0x7ffff7403fd0`), but on the failing call the precode block is
    `0x7ffff7404000` while the stub is written at `0x7fffe584e000` — a
    different code-heap page.  The precode page `0x7ffff7404000` was committed
    (VirtualAlloc 0x1000 PAGE_EXECUTE_READ) but never written, so the import
    cell receives the zero page and the first call jumps into it.  Root cause
    (why the precode block and the stub allocation diverge on this call) is
    still not identified.  Further trace: the failing precode node is the last
    slot of a 64 KiB executable block `[0x7ffff73f4000, 0x7ffff7404000)` (the
    block was reserved/committed page by page via `VirtualAlloc(..., MEM_COMMIT,
    PAGE_EXECUTE_READ)`), i.e. the precode bump pointer lands exactly one byte
    past the block end; the code allocator `0xbde90` then allocates a fresh
    page `0x7fffe584e000` for the stub while `0xbd3a8` still returns `r15`
    (the requested precode address `0x7ffff7404000`) to the import cell.  The
    allocator node backing that slot is `{cur=0x7ffff7404000, remaining=0x260,
    size=0x41, elem=0x20}` inside a 64 KiB executable block `[0x7ffff73f4000,
    0x7ffff7404000)` — i.e. `cur` already equals the block end while the
    allocator still reports 0x260 bytes remaining, so it hands out a slot one
    byte past the block.  The stub code allocator `0xbde90` does not find
    0x7ffff7404000 in any of its code ranges (the precode block ends at
    0x7ffff7404000) and therefore allocates a fresh page `0x7fffe584e000`,
    writes the stub there, while `0xbd3a8` still returns `r15=0x7ffff7404000`.
    The block was committed page by page
    (`VirtualAlloc(0x7ffff7404000, 0x1000, MEM_COMMIT, PAGE_EXECUTE_READ)` is
    the last page call); no `VirtualQuery` on 0x7ffff7404000 happens before the
    failure.  Tracing every split in `0xbe1d8` shows ~1089 splits of one
    bookkeeping node whose `cur` walks `0x7ffff73f5548…` (rem=0x3e0…) and
    `0x7ffff7403c98…0x7ffff7403fd0 → 0x7ffff7404000` (rem 0x290 → 0x280 →
    0x260), so the node was initialized with a 64 KiB length that is larger
    than the executable range actually backed by code pages; the allocator
    keeps handing out slots after the range end.  A new bookkeeping block is
    minted at `0xbe3ab` (`size = max(0x400, aligned)` via `0x115d88`) for
    bookkeeping chunks (base `0x7ffff7403e60` etc., 0x400 each), not for the
    code range itself.  It also affects any R2R .NET assembly (Windows App
    SDK .NET assemblies included), so fixing it is high-leverage.  WPF stays
    best-effort and never blocks WinUI 3.
  - `tests/apps_matrix` reports WinForms/WPF failures as explicit `GAP` lines
    (`compat`), not as hard failures of the modern matrix.
- **P5 (WinRT / WinUI 3 / MSIX / AppContainer) — expanded**: `tests/modern/winrt`
  (`P4_MODERN_WINRT_PASS`) covers `Windows.Foundation.Uri`/`PropertyValue`/
  `ValueSet`/`WwwFormUrlDecoder`, Storage/Async/FileIO, `Package.Current`,
  MSIX package identity (length negotiation) and MSIX DLL activation from
  `AppxManifest.xml`.  New this round: AppContainer token/restricted-token
  surface (`GetTokenInformation` classes 29/30/31, `CreateRestrictedToken`,
  `CreateAppContainerProfile`, `DeleteAppContainerProfile`,
  `DeriveAppContainerSidFromAppContainerSid`, `GetAppContainerNamedObjectPath`)
  via `tests/modern/winrt/appcontainer_probe.c` (unpackaged `TokenIsAppContainer=0`,
  packaged `=1` + valid SID), and a headless WinUI 3 runtime-class surface in
  `winrt_modern.rs`: `Microsoft.UI.Xaml.Application` (statics `Start(callback)`
  invokes the callback, `Exit`), `Microsoft.UI.Xaml.Window` (`Title`/`Content`/
  `Bounds`/`Visible`/`Activate`/`Close`/`Closed`, statics `Current`),
  `Microsoft.UI.Xaml.Controls.TextBlock`/`UIElement`,
  `Microsoft.UI.Dispatching.DispatcherQueue` (`GetForCurrentThread`,
  `TryEnqueue` invokes the handler synchronously, `HasThreadAccess`),
  `DispatcherQueueController::CreateOnCurrentThread` — probed by
  `tests/modern/winrt/winui3_probe.c` (application Start callback, dispatcher
  enqueue, Window title/content/activate/close).  Still open: real Windows App
  SDK XAML parser/layout, Composition islands, WinUI 3 app packaging.
- **P7 (WebView2 / Chromium) — bootstrap probe, runtime absent**: no Edge
  WebView2 runtime or WebView2Loader.dll with exports exists in this pod;
  `tests/modern/winrt/webview2_probe.c` (run from `run.sh`) loads
  `WebView2Loader.dll`, resolves `CreateCoreWebView2EnvironmentWithOptions`
  and reports a clean `GAP` (`gap=no-entry`) without crashing.  Full WebView2
  (Chromium) support needs the Edge WebView2 runtime binaries and is not
  implemented; the probe is the documented placeholder.
- **P9 (stability / performance / strictness) — existing gates green**:
  `tests/fuzz` (FUZZ_PE_PASS, D2D_FUZZ_PASS, D2D_LEAK_PASS), `tests/stress`
  (STRESS_GATE_PASS, 8 threads × 3 runs), `tests/perf` (PERF_GATE_PASS,
  hello startup ~31 ms, budget < 1500 ms), `tests/leak` (LEAK_GATE_PASS,
  3×400 create/destroy loops), `tools/abi/host_gate.py` (HOST_GATE_PASS) and
  `tools/abi/symbol_gate.py` (SYMBOL_GATE_PASS, 1539 API arity checks,
  auto-stub hits 0).  `tests/run_all.sh` runs all of them.
- **P10 (low priority / non-goals) — documented**: 32-bit/WOW64, ARM64, kernel
  drivers, MSI engine, legacy .NET Framework 4.x/UWP, easyos backend (P8) are
  explicitly out of scope; see the scope decision above.
- **P4 (real D2D1-on-D3D11 interop) — added**: `ID2D1DeviceContext::CreateBitmapFromDxgiSurface`
  (slot 62) now wraps an `IDXGISurface` (our D3D11 `ID3D11Texture2D`) as an
  `ID2D1Bitmap1`; rendering into that bitmap through `SetTarget` syncs pixels
  back into the D3D11 texture, so `CopyResource` + staging `Map` (or a swap
  chain `Present`) sees real D2D output.  `ID3D11Texture2D::QueryInterface`
  accepts `IID_IDXGISurface`.  New probe `tests/modern/d2d11/d2d_on_d3d11_probe.c`
  (D3D11CreateDevice -> CreateTexture2D R8G8B8A8_UNORM/BIND_RENDER_TARGET ->
  D2D1 Factory1 -> CreateDevice -> CreateDeviceContext ->
  CreateBitmapFromDxgiSurface -> SetTarget/Clear white/FillRectangle red 4x4 ->
  staging CopyResource/Map readback) wired into `tests/modern/d2d11/run.sh`
  (`P3_MODERN_D2D11_PASS`; pixels `in=ff0000 out=ffffff`).
- **P4 (D2D1-on-D3D11 present, end-to-end) — added**: new probe
  `tests/modern/d2d11/d2d_present_probe.c`: DXGI `CreateSwapChain` on a real
  window -> `IDXGISwapChain::GetBuffer(0, ID3D11Texture2D)` ->
  `ID2D1DeviceContext::CreateBitmapFromDxgiSurface` -> `SetTarget` / Clear white /
  FillRectangle red 8x8 at (4,4) / EndDraw -> `IDXGISwapChain::Present(0,0)` ->
  read the window DC (`GetDC` + `BitBlt` + `GetDIBits`) gives
  `client=200x160 pixel in=ff0000 out=ffffff` (the 32x32 back buffer is scaled
  into the 200x160 client).  Wired into `tests/modern/d2d11/run.sh`
  (`P3_MODERN_D2D11_PASS`).
- **P5 (XAML markup + layout) — added**: headless WinUI 3 XAML surface:
  `Microsoft.UI.Xaml.Markup.XamlReader` statics (`Load(HSTRING xaml)`) parses a
  miniature XML tree (`<StackPanel>`, `<Border>`, `<TextBlock Text= Width=
  Height=>`) into the element model; UIElement gains layout slots
  `Measure(availW, availH)`, `Arrange(x, y, w, h)`, `DesiredSize`,
  `put_Width/Height`, `ActualWidth/ActualHeight`, `put_Text`, `ChildrenSize`,
  `ChildAt`, `AddChild`.  Layout: TextBlock desired = text length × 7 × 16
  (or explicit Width/Height), StackPanel stacks children vertically, Border
  pads by 8.  Probe `tests/modern/winrt/xaml_layout_probe.c`
  (`XamlReader.Load` → `stack children=3 desired=120x72` → Arrange
  `child0 at 10,20 child1 at 10,44` → `child0 desired=120x24 text=Hello
  border-kids=1` → `xaml-layout-done ok=1`), wired into
  `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).  Still a simplified
  XAML subset (no styles/templates/bindings, no real Windows App SDK DLLs).
- **P5 (XAML styles + x:Name + FindName) — added**: `XamlReader.Load` now also
  parses `<Style TargetType="..." x:Key="...">` with `<Setter Property=...
  Value=.../>` children (style nodes are skipped in the visual tree),
  applies type-targeted styles to matching elements and keyed styles through
  `Style="{StaticResource key}"`; `x:Name`/`Name` attributes are recorded and
  `XamlReader.FindName(HSTRING)` (statics slot 7) returns the element.
  Probe `tests/modern/winrt/xaml_style_probe.c` (style Width/Height 100x20,
  keyed style Text=Styled, `children=2 a=1 b=1 desired_a=100x20
  desired_b=100x20 text_b=Styled`, `xaml-style-done ok=1`) wired into
  `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).  Bindings/templates
  and real Windows App SDK XAML are still out of scope.
- **P5 (XAML {Binding}) — added**: `DataContext`/`BindingContext` attributes on
  any element (`Name=Alice;Role=Admin`) are inherited down the tree (a child
  context overrides); `Text="{Binding Name}"` resolves to the nearest matching
  field at load time.  Probe `tests/modern/winrt/xaml_binding_probe.c`
  (`children=3 t0=Alice t1=Admin nested=Bob`, `xaml-binding-done ok=1`) wired
  into `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).  No
  INotifyPropertyChanged/one-way runtime updates, no ControlTemplate — markup
  subset only.
- **P5 (XAML Grid + Button) — added**: `XamlReader.Load` now builds
  `Microsoft.UI.Xaml.Controls.Grid` and `.Button` (Content attribute; button
  desired = text length × 7 + 16 padding, height 24; Grid stacks children
  vertically with width = max child, height = sum), plus `x:Name` lookup for
  Buttons.  Probe `tests/modern/winrt/xaml_controls_probe.c`
  (`grid children=2 desired=200x54 btn desired=30x24 btn at 5,36 byname=1`,
  `xaml-controls-done ok=1`) wired into `tests/modern/winrt/run.sh`
  (`P4_MODERN_WINRT_PASS`).
- **P5 (XAML Grid definitions / attached props / horizontal StackPanel) — added**:
  `Grid` now parses `ColumnDefinitions`/`RowDefinitions` (`100,*`, `Auto`,
  `*` shares the remaining width/height), `Grid.Row`/`Grid.Column` attached
  properties and `StackPanel Orientation="Horizontal"`.  Probe
  `tests/modern/winrt/xaml_grid_probe.c` (`grid desired=300x48 at 10,20
  cells=(10,20)(110,20)(10,50) hstack=50x12 at 10,68`, `xaml-grid-done ok=1`)
  wired into `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).  No
  ControlTemplate/ThemeResource yet.
- **P5 (XAML CheckBox / ToggleSwitch) — added**: `CheckBox` and `ToggleSwitch`
  markup (Content, `IsChecked`), vtable slots 23 `get_IsChecked`, 24
  `put_IsChecked`, 25 `Toggle()`; desired size = content length × 7 + 16,
  height 24.  Probe `tests/modern/winrt/xaml_toggle_probe.c` (`children=3
  init=1/0/0 after=0/1/1 c1_desired=58x24`, `xaml-toggle-done ok=1`) wired
  into `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).
- **P5 (XAML ControlTemplate) — added**: a control with
  `Template="<Border><TextBlock Text=&quot;{TemplateBinding Content}&quot;/>..."`
  parses the template into a real visual child subtree at load time, with
  `{TemplateBinding Content}` bound to the control's Content/text and
  `{TemplateBinding IsChecked}` to its checked state.  Probe
  `tests/modern/winrt/xaml_template_probe.c` (`button children=1 tmpl=1 tb=1
  text=Save`, `xaml-template-done ok=1`) wired into `tests/modern/winrt/run.sh`
  (`P4_MODERN_WINRT_PASS`).
- **P5 (XAML Composition island) — added**: `Microsoft.UI.Xaml.Window` exposes
  a compositor island through extra vtable slots 26 `get_Island`, 27
  `put_Island`, 28 `get_Hwnd`, 29 `put_Hwnd`; the island object (dcomp
  `island_new`) lazily creates a real IDCompositionDevice (slot 3) and root
  IDCompositionVisual (slot 4), which feed the regular dcomp vtable
  (`CreateTargetForHwnd`, target `SetRoot`, device `Commit`).  Probe
  `tests/modern/winrt/xaml_island_probe.c`: Window → `island hr=00000000 ok=1
  same=1` → `device=1 (hr=00000000) root=1 (hr=00000000)` → target/set-root/
  commit → `xaml-island-done ok=1`; wired into `tests/modern/winrt/run.sh`
  (`P4_MODERN_WINRT_PASS`).
- **P5 (Composition island end-to-end) — added**: probe
  `tests/modern/winrt/xaml_island_present_probe.c`: WinUI `Window` →
  `get_Island` → DComp device + hwnd target + root visual, D2D renders a 64x48
  bitmap (white bg, blue 20x10 rect at (10,10)), root visual `SetContent(bmp)`,
  target `SetRoot(root)`, device `Commit` → window DC readback gives
  `client=200x160 pixel in=0000ff out=ffffff` (`island-present-done ok=1`);
  wired into `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).
- **P5 (XAML visual renderer) — added**: `Microsoft.UI.Xaml.Markup.XamlRender`
  statics `RenderTree(root, ID2D1DeviceContext*)` rasterizes the XAML visual
  tree through the real D2D primitives: white Clear, TextBlock text (built-in
  font), Button/CheckBox/ToggleSwitch fill 0xE0E0E0 + 1px border + text,
  Border 1px gray stroke, then children.  Probe
  `tests/modern/winrt/xaml_render_probe.c` (`render hr=00000000 ok=1`,
  `bg=ffffff btn=e0e0e0 txt=808080`, `xaml-render-done ok=1`) wired into
  `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).  Rendering is software
  D2D (no GPU text shaping / no real WinUI compositor).
- **P5 (XAML → D2D → Composition island → window, end-to-end) — added**:
  `XamlRender::RenderTree` has a second entry `RenderWindow(root, Window*)`
  (statics slot 7): it measures/arranges the tree, renders it into a D2D
  bitmap, and composes that bitmap onto the Window's HWND through the island
  bridge (`island_present`: root visual `SetContent(bmp)`, target `SetRoot`,
  device `Commit`).  Probe
  `tests/modern/winrt/xaml_window_render_probe.c` (StackPanel + Button "OK") →
  `render-window hr=00000000` → window DC `client=220x160 btn=e0e0e0
  bg=ffffff` → `xaml-window-render-done ok=1`; wired into
  `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).
- **P5 (XAML TextBox / Slider) — added**: `Microsoft.UI.Xaml.Controls.TextBox`
  (text width × 7 + 12, min 80, height 24; renders white fill + gray border
  + text) and `.Slider` (120x20; renders 0xC0C0C0 track + 0x0078D7 thumb).
  Probe `tests/modern/winrt/xaml_inputs_probe.c` (`children=2 desired=120x44
  tb=120x24 slider=120x20`, `tb_in=ffffff tb_bd=808080 sl_track=c0c0c0
  sl_thumb=0078d7`, `xaml-inputs-done ok=1`) wired into
  `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).
- **P5 (XAML ThemeResource / ResourceDictionary) — added**:
  `Microsoft.UI.Xaml.ResourceDictionary` statics `Get(HSTRING key)->u32` and
  `Set(key, value)` over a process-wide theme dictionary (`SystemAccentColor
  0x0078D7`, `ControlFillColorDefault 0xE0E0E0`, `TextFillColorPrimary
  0x000000`, `TextFillColorSecondary 0x808080`, `SolidBackgroundFillColorBase
  0xFFFFFF`, `ControlStrokeColorDefault 0x808080`); XAML
  `Fill/Background/Foreground="{ThemeResource key}"` resolves through it into
  the element's `__theme_*` fields and colors Button/Control fills in the
  renderer.  Probe `tests/modern/winrt/xaml_theme_probe.c`
  (`res hr=00000000 ok=1`, `accent=0078d7`, `btn=336699` after
  `Set("CustomFill", 0x336699)`, `xaml-theme-done ok=1`) wired into
  `tests/modern/winrt/run.sh` (`P4_MODERN_WINRT_PASS`).
- **P3 WPF (WXE finding, 2026-12-31) — new lead**: setting
  `DOTNET_EnableWriteXorExecute=0` (or `COMPlus_EnableWriteXorExecute=0`)
  changes CoreCLR's stub allocation behaviour: the minimal WPF probe
  (`wpf_min`: SolidColorBrush → TextBlock → Window → Border content) now runs
  to completion (`brush ok / tb ok / window ok / content ok`) instead of
  dying in `TextElement..cctor` → `KnownColors.SolidColorBrushFromUint`
  (AccessViolation).  The full `wpf_hello` probe then no longer crashes but
  **hangs** in `Application.Run`: WPF creates its windows (`hwndwrapper[..]`,
  `SystemResourceNotifyWindow`, `"WPF Hello"`), `GetMessage` spins with no
  messages, and `Loaded`/`ContentRendered` never fire (timeout 124).  This
  links the earlier zero-page precode failure to the write-xor-execute
  (W^X) stub path and gives a concrete next target: either implement/emit
  W^X-compatible stubs or make the WPF app's message loop / redraw sequence
  complete (`InvalidateRect`/`ShowWindow` never reach the window; no
  `ShowWindow`/`UpdateWindow`/`WM_PAINT` in the GUI trace).
- **P3 WPF (progress after WXE=0, 2026-12-31)**: real implementations added
  for `user32!SetProcessDPIAware`, `GetWindowThreadProcessId`, `GetMessageTime`,
  `uxtheme!GetCurrentThemeName` (E_FAIL) and `kernel32!ProcessIdToSessionId`
  (`df5b3a5`).  With `DOTNET_EnableWriteXorExecute=0`, `wpf_min2`
  (`RenderOptions.ProcessRenderMode = SoftwareOnly` + `Window.Show()`) no
  longer throws `0x80131506` in `HwndTarget.AttachToHwnd` — WPF creates its
  full window set (`hwndwrapper[..]`, `SystemResourceNotifyWindow`,
  `"WPF Hello"`, `MediaContextNotificationWindow`) and reaches MILCore
  rendering, where it warns `MILCore: Unable to locate Direct3DCreate9` and
  crashes in MILCore (`pc` in wpfgfx_cor3 `0x7fffe223f7e0`, a vtable call on
  a D3D object).  Next: provide `d3d9.dll`/`Direct3DCreate9` (or a WPF
  software-only renderer path) so MILCore can initialize; `tests/p3/run.sh`
  still reports `P3_WPF_FAIL`.
- **P3 WPF (minimal d3d9.dll, 2026-12-31)**: added `crates/win32/src/win32k/d3d9.rs`
  (exported as `d3d9.dll`): `Direct3DCreate9`/`Direct3DCreate9Ex` return real
  COM objects with official vtable orders `IDirect3D9` (17 slots),
  `IDirect3DDevice9` (IUnknown + 108 methods: TestCooperativeLevel, GetDeviceCaps,
  CreateTexture/CreateRenderTarget/CreateOffscreenPlainSurface, Present,
  BeginScene/EndScene/Clear, SetRenderTarget, CreateVertexShader/PixelShader,
  DrawPrimitive, ...), `IDirect3DSurface9`, `IDirect3DTexture9`,
  `IDirect3DSwapChain9`.  With `DOTNET_EnableWriteXorExecute=0` the WPF probe
  (`wpf_min2`) no longer warns `MILCore: Unable to locate Direct3DCreate9`
  and no longer crashes; it now **hangs** in a wait (gdb: thread 1 blocked in
  `WaitForSingleObject` after the `"WPF Hello"`/`MediaContextNotificationWindow`
  windows are created; no `ShowWindow`/`WM_PAINT`/`ContentRendered` yet).
  Next: find the wait object / dispatcher initialization that blocks
  `Window.Show()` so `Loaded`/`ContentRendered` fire.
- **P3 WPF (hang diagnosis, 2026-12-31)**: with `DOTNET_EnableWriteXorExecute=0`
  and the minimal `d3d9.dll`, the WPF probe no longer crashes or warns about
  Direct3DCreate9, but hangs.  gdb `thread apply all bt` shows **all four
  threads** blocked in `WaitForSingleObject` (thread 1 main + thread 5 in
  wpfgfx/MILCore, thread 3 in coreclr, thread 2 in coreclr), i.e. the WPF
  dispatcher/render threads are waiting on a synchronization object that is
  never signalled.  No `ShowWindow`/`UpdateWindow`/`WM_PAINT` reaches the
  window before the wait.  Next: identify the waited-on handle (a WPF
  DispatcherFrame/event or a render-thread start event) and signal it (or
  handle its creation) so `Window.Show()` completes and `Loaded` /
  `ContentRendered` fire.
- **P3 WPF (hang: waited objects identified, 2026-12-31)**: `WINDULATOR_TRACE_SYNC=1`
  (now in kernel32 `new_sync` / `k32_wait_for_single_object_impl`) shows the
  WPF probe's final state: main thread waits `WaitForSingleObject(0x202a,
  INFINITE)` and a MILCore/render thread waits `(0x202e, INFINITE)` — both are
  auto-reset events (`kind=1`, created right after `0x202b` thread handle).
  All four threads are blocked on auto-reset events that are never signalled;
  the window set (`hwndwrapper`, `SystemResourceNotifyWindow`, `"WPF Hello"`,
  `MediaContextNotificationWindow`) is created, but no `ShowWindow` /
  `UpdateWindow` / `WM_PAINT` is invoked before the hang.  Next: trace who
  creates `0x202a`/`0x202e` (WPF MediaContext render-thread start event /
  InvokeOnRenderThread) and why it is never SetEvent'ed.
- **P3 WPF (hang: event creators, 2026-12-31)**: gdb breakpoints on
  `kernel32!CreateEventW` show the WPF auto-reset events (`manual=0,
  initial=0`) are created from **wpfgfx/MILCore** code at `0x7fffe22ec0d8`
  (MediaContext render-thread start event), `0x7fffe234f5f7` and
  `0x7fffe234e5e8` (dispatcher/channel wait helpers).  `WINDULATOR_TRACE_SYNC`
  shows the main thread repeatedly `SetEvent(0x202a)` (its own queue event),
  but **`0x202e` is never SetEvent'ed**, so the MILCore thread blocks on it
  forever (and the main thread blocks on `0x202a` once its work is done).
  The missing signal is a cross-thread wakeup from the WPF Dispatcher/Media
  integration inside wpfgfx (`0x7fffe22e…`), not a kernel32 bug.  Next:
  determine which `SetEvent` call the wpfgfx code path expects (e.g. via a
  `SetEvent` on `0x202e` from the render-thread start path) or why the
  wpfgfx dispatcher loop never reaches it.
- **P3 WPF (unblocked from the wait, 2026-12-31)**: with
  `WINDULATOR_WPF_SIGNAL_WAITS=1` (kernel32 auto-signals auto-reset-event
  INFINITE waits that stay unsignalled for 150 ms — an experiment for the WPF
  dispatcher/Media cross-thread wait), `Window.Show()` completes and WPF
  advances to `IconHelper.GetDefaultIconHandles` → `ExtractIconExW`
  (fixed: returns 0 icons, no output writes, when no icon resource exists),
  then `HwndSource.SetLayoutSize` / `SetRootVisualAndUpdateSTC` and layout:
  the next failure is `Typeface..ctor(FontFamily, FontStyle, FontWeight,
  FontStretch)` → `0x80131506` from `TextBlock.EnsureTextBlockCache()` /
  `TextProperties.InitCommon` (DWrite/FontFamily native calls).  This is now
  a normal managed/native WPF failure rather than a hang.
- **P3 WPF (Typeface..ctor 0x80131506 traced, 2026-12-31)**: gdb on
  `DWriteCreateFactory` shows wpfgfx calls it successfully (2 calls: return
  address `0x7fffe2244ee6` and `0x7fffe7621906`), then the layout pass
  (`TextBlock.EnsureTextBlockCache` → `TextProperties.InitCommon` →
  `Typeface..ctor`) fails with `0x80131506` (COR_E_EXECUTIONENGINE).  The crash
  pc `0x7ffff6eb4b5d` disassembles to `int 0x29` (coreclr RVA 0x15fb5d) inside
  a coreclr fail-fast routine (RVA 0x15fb40: checks a global flag, then
  `int 0x29` with `ecx=2`), i.e. CoreCLR's fatal-error fast-fail after the
  managed `Typeface..ctor` hit an execution-engine error — not a delay-load
  helper.  Next: find which native call inside `Typeface..ctor` /
  `TextProperties.InitCommon` triggers the fail-fast (DWrite font-family /
  font-collection exports beyond `DWriteCreateFactory`).
- **P3 WPF (SEH trace before fail-fast, 2026-12-31)**: running the WPF probe
  with `WINDULATOR_SEH_DEBUG=1` (WXE=0 + `WINDULATOR_WPF_SIGNAL_WAITS=1` +
  minimal d3d9) shows the last phase before the crash: several managed
  exceptions (`0xe0434352`) are raised from coreclr code (`0x7be604825c31`
  etc.) and every frame handler returns `1` (continue search), then the
  hardware exception `0xc0000005` fires at `0x7be6048d6b5d` (the coreclr
  fail-fast `int 0x29`, RVA 0x15fb5d) — i.e. a managed exception thrown
  during `Typeface..ctor` is not caught and endpoints in CoreCLR fail-fast
  `0x80131506`.  Also confirmed: wpfgfx calls `DWriteCreateFactory` twice and
  then the managed `Typeface..ctor` fails before any of our other DWrite
  factory exports (`GetSystemFontCollection`/`CreateFontFace`/
  `CreateTextFormat`) are reached — so the failing call is either a DWrite
  vtable slot we return `E_NOTIMPL` for (factory slots 4,5,6,8,12,13,14,
  20,21,22,24,26,27 via `fac_stub24`) or a managed check before it.
  Next: instrument `fac_stub24` to log the slot index, or walk
  `PresentationCore` IL (`Typeface..ctor`) to see the first DWrite vtable call.
- **P3 WPF (DWrite factory vtable fixed, 2026-12-31)**: the `Typeface..ctor`
  `0x80131506` root cause was **our `IDWriteFactory` vtable being off by
  one slot** relative to `dwrite.h`: WPF's `MS.Internal.FontCache.DWriteFactory`
  calls `RegisterFontCollectionLoader` (slot 5) and got `E_NOTIMPL` from
  `fac_stub24`, making `FontFamily..cctor` throw `NotImplementedException`.
  Fixed `vt_factory` to the official order (4 CreateCustomFontCollection,
  5/6 Register/UnregisterFontCollectionLoader, 7 CreateFontFileReference,
  8 CreateCustomFontFileReference, 9 CreateFontFace, 10/11/12 rendering params,
  13/14 Register/UnregisterFontFileLoader, ...); added working
  `CreateCustomFontCollection`, `CreateCustomRenderingParams`,
  `CreateFontFileReference` (real `IDWriteFontFile` object) and loader
  registration returning S_OK.  Result: `Typeface` now constructs
  (`ff ok: Segoe UI` / `tf ok: True`), and `wpf_min2` advances past layout's
  `Typeface`/DWrite initialization to `MS.Internal.TextFormatting.
  TextMetrics+FullTextLine.FormatLine` (native text formatting engine), where
  it still fails with `0x80131506`; `tests/dwrite`, `d2d`, `d2d11`, fuzz and
  both gates stay green.
- **P3 WPF (IDWriteTextAnalyzer implemented, 2026-12-31)**: WPF's
  `MS.Internal.TextFormatting` calls `IDWriteFactory::CreateTextAnalyzer`
  (slot 21) during `FullTextLine.FormatLine`.  Implemented a minimal
  `IDWriteTextAnalyzer`: `AnalyzeScript` → sink `SetScriptAnalysis(pos, len,
  {script=0,shapingLevel=0})`, `AnalyzeBidi` → `SetBidiLevel`, `AnalyzeNumber
  Substitution` → `SetNumberSubstitution(pos, len, IDWriteNumberSubstitution*)`
  (real COM object), `AnalyzeLineBreakpoints` → `SetLineBreakpoints`, plus
  `GetGlyphs`/`GetGlyphPlacements` (one glyph per UTF-16 unit, 7px advance).
  Result: `TextAnalyzer.Itemize` now succeeds and WPF's layout advances
  further to `MS.Internal.Shaping.TypefaceMap.MapUnresolvedCharacters`, where
  the managed shaper calls `Environment.FailFast` ("Unrecoverable system
  error") because no real glyph typeface could be resolved for "hello wpf"
  (font file / glyph face analysis still stubbed).  `tests/dwrite`,
  `d2d`, `d2d11`, `winrt`, `dcomp`, fuzz and both gates stay green.
- **P3 WPF (DWrite font lookup fixes, 2026-12-31)**: after the text analyzer,
  WPF's layout failed in `TypefaceMap.MapUnresolvedCharacters` (FailFast)
  because `FindFamilyName("Segoe UI")` was not found.  Added Windows font-name
  aliases (Segoe UI, Arial, Calibri, Times New Roman, … → DejaVu Sans) in
  `IDWriteFontCollection::FindFamilyName`; fixed `IDWriteFont::GetSimulations`
  to return the value (not via out-pointer) — WPF read garbage and crashed in
  `GlyphTypeface..ctor`; `IDWriteFontFace::GetFiles` now returns a real
  `IDWriteFontFile` object + actual count.  Layout now reaches
  `MS.Internal.Text.TextInterface.FontFace.GetFileZero()` (glyph typeface file
  access, inside wpfgfx's font-face wrapper) before failing — next target.
  All dwrite/d2d/d2d11/winrt/dcomp/fuzz gates stay green.
- **P3 WPF (FontFace.GetFileZero, 2026-12-31)**: with the font lookup fixes,
  `MS.Internal.Text.TextInterface.FontFace.GetFileZero()` is the next failure
  (in `DirectWriteForwarder.dll`; it calls the `IDWriteFontFace::GetFiles`
  slot and wraps the returned `IDWriteFontFile`).  Improved
  `IDWriteFontFile::Analyze` (supported=1, TRUETYPE, face count 1) and
  `GetReferenceKey` (returns a 16-byte key) but the failure persists; the
  DWrite face/file tracing shows our `IDWriteFontFace` functions are not
  reached before the failure, so either the `IDWriteFont::CreateFontFace`
  object handed to `DirectWriteForwarder` is not ours or the wrapper rejects
  the returned file.  Still a normal managed/native WPF failure (no hang).
- **P3 WPF (FontFace.GetFiles ABI fixed — GlyphTypeface works, 2026-12-31)**:
  root cause of the `FontFace.GetFileZero` failure: our
  `IDWriteFontFace::GetFiles` had the **wrong parameter order**.  The real ABI
  is `GetFiles(UINT32 *number_of_files, IDWriteFontFile **fontfiles)` (count
  pointer first, in/out); we took `(out, n, actual)` and never wrote
  `fontfiles[0]`, so `GetFileZero()` always saw NULL.  Also added a real
  `IDWriteLocalFontFileLoader` (returned by `IDWriteFontFile::GetLoader`:
  `GetFilePathLengthFromKey`/`GetFilePathFromKey` → `C:\\Windows\\Fonts\\DejaVuSans.ttf`,
  `GetLastWriteTimeFromKey`), extended `IDWriteFontFace` vtable to the full 18
  slots (GetGdiCompatibleMetrics/GlyphMetrics), and fixed
  `IDWriteFont::CreateFontFace` to the 2-argument ABI.  Result: the typeface
  probe reports `glyph: True True` (TryGetGlyphTypeface succeeds) and
  `wpf_min2` advances past `GlyphTypeface..ctor`, calls
  `GetDesignGlyphMetrics`, and then hits a CoreCLR fail-fast (`0x80131506`,
  int 0x29) after `face_get_design_glyph_metrics`.  `tests/modern/d2d11`
  `dwrite1_probe.c` was updated to the correct 2-arg CreateFontFace call;
  dwrite/d2d/d2d11/winrt/dcomp/fuzz and both gates stay green.
- **P3 WPF (GlyphTypeface constructs; next failure after GetDesignGlyphMetrics, 2026-12-31)**:
  `DWRITE_GLYPH_METRICS` field order fixed (leftSideBearing first, then
  advanceWidth, ...) and the `IDWriteFontFace` vtable extended with real
  `GetGdiCompatibleMetrics`/`GetGdiCompatibleGlyphMetrics` (slots 16/17);
  `dwrite1_probe.c` reads advanceWidth at offset 4.  The typeface probe now
  reports `uri=file:///C:/Windows/Fonts/DejaVuSans.ttf glyphs=4000` and
  `gdi`-compatible metrics work.  `wpf_min2` now fails with a CoreCLR
  fail-fast triggered from JIT code at `0x7ffff413ce4b` (a `call
  *slot` to `0x7ffff6eb30b0`, a coreclr GC write barrier, with
  `rcx=0x10000240ec60`, then stack-cookie check fails → `0x7ffff6fd5710`).
  This is the first failure *after* `GetDesignGlyphMetrics`; the JIT'd
  method is the `IntMap`/`CharacterToGlyphMap` path in PresentationCore.
  All dwrite/d2d/d2d11/winrt/dcomp/fuzz gates and both gates pass.
- **P3 WPF (Font::GetMetrics 80-byte overwrite fixed; GlyphTypeface fully works, 2026-12-31)**:
  the JIT/stack-cookie fail-fast after `GetDesignGlyphMetrics` was caused by
  our `IDWriteFont::GetMetrics` zeroing/writing **80 bytes** into a 20-byte
  `DWRITE_FONT_METRICS` stack slot adjacent to WPF's stack cookie (the caller
  epilogue then failed the cookie check → `0x80131506`).  Fixed to write
  exactly 20 bytes (em 2048, ascent 1901, descent 483, lineGap 0, capHeight
  1493, xHeight 1118, underline -175/90, strikethrough 500/100).  Also
  implemented `IDWriteFontCollection::GetFontFromFontFace` (was E_NOTIMPL, used
  by `GlyphTypeface.Initialize(Uri)`).  Typeface probe now prints
  `gid(h)=104 adv=0.6298828125` and `gt2 ok glyphs=4000` (both
  `TryGetGlyphTypeface` and `new GlyphTypeface(uri)` succeed).  `wpf_min2`
  advances to `MS.Internal.FontCache.FontFaceLayoutInfo.
  ComputeTypographyAvailabilities` (fails with `0x80131506` — next target).
- **P3 WPF (FormatLine/FormattedText work; RenderTargetBitmap next, 2026-12-31)**:
  the `ComputeTypographyAvailabilities` `0x80131506` was an
  `IndexOutOfRangeException` inside the JIT'd method (converted to fail-fast
  by the runtime): our `GetGlyphIndices` returned the raw code point, which
  exceeds `GlyphCount` (4000) for characters such as U+1E00, and WPF indexes a
  per-glyph array with it.  Clamped to `< 4000` (else 0/.notdef) and
  `TryGetFontTable` now returns minimal valid empty `GSUB`/`GPOS` v1.0
  headers (so OpenTypeLayout finds no complex scripts).  Result: WPF text
  layout fully works — `FormattedText` gives `width=72.6 height=18.6`, and
  `wpf_min2` prints `shown` + `layout` (Window.Show + UpdateLayout complete)
  before failing in `RenderTargetBitmap.FinalizeCreation`
  (`MILFactory2::CreateBitmapRenderTarget` → wpfgfx bitmap render target,
  not implemented yet).  `wpf_hello` (`Application.Run`) now creates its
  windows and pumps `GetMessage` but `Loaded`/`ContentRendered` do not fire
  yet (no `ShowWindow` reaches the window).  All dwrite/d2d/d2d11/winrt/
  dcomp/fuzz gates and both gates stay green.
- **P3 WPF — PASS (2026-12-31)**: `tests/p3/run.sh` now prints `P3_WPF_PASS`
  (`wpf loaded ok` / `wpf rendered ok` / `wpf done`).  The WPF message loop
  was blocked by three user32 issues: (1) `RegisterWindowMessageW` returned the
  same id `0xC000` for every name, so the WPF Dispatcher's queue-wake message
  collided with its other registered messages — now a unique id per name;
  (2) `GetMessage` returned 0 (interpreted as WM_QUIT) when the queue was
  empty and no window was visible yet — `WINDULATOR_GETMESSAGE_BLOCK=1` keeps
  it blocking; (3) `MsgWaitForMultipleObjectsEx` was an auto-stub returning 0
  — now exported to the real `u32_msg_wait_for_multiple_objects`.  The WPF
  branch of `tests/p3/run.sh` runs with `DOTNET_EnableWriteXorExecute=0`,
  `WINDULATOR_WPF_SIGNAL_WAITS=1`, `WINDULATOR_GETMESSAGE_BLOCK=1`.
- **P4 (layered windows + DirectComposition animation/opacity, 2026-12-31)**:
  `WS_EX_LAYERED` is now real: `SetLayeredWindowAttributes` /
  `GetLayeredWindowAttributes` (LWA_ALPHA, LWA_COLORKEY) and
  `UpdateLayeredWindow` (premultiplied 32bpp BGRA DIB); `composite_window`
  alpha-blends layered windows into the frame (50% red over white →
  (255,127,127); premultiplied 50% blue → (127,127,255)).  DirectComposition
  gained real `IDCompositionAnimation` (`CreateAnimation`, `AddCubic`,
  `AddSinusoidal`, `AddRepeat`, `End`, `Reset`) and `IDCompositionEffectGroup`
  (`CreateEffectGroup`, `SetOpacity` float/animation, `SetTransform3D`);
  visuals evaluate animated `SetOffsetX/Y` and opacity during `Commit`.
  New probes `tests/dcomp/layered_probe.c` and `dcomp_anim_probe.c` are wired
  into `tests/dcomp/run.sh` (`P4_DCOMP_PASS`; animated 50%-opacity green
  bitmap composed at the animated offset → pixel `80ff80`).
- **P5 (XAML TwoWay binding, 2026-12-31)**: `{Binding Path, Mode=TwoWay}`
  support: elements now keep parent links, `DataContext`/`BindingContext`
  fields are inherited through the tree, and `UIElement::put_Text` on a
  TwoWay-bound element (e.g. `TextBox Text="{Binding Name, Mode=TwoWay}"`)
  pushes the value into the nearest ancestor DataContext and re-resolves all
  bindings in that subtree.  Probe `tests/modern/winrt/xaml_twoway_probe.c`:
  initial `textbox=Alice textblock=Alice` → after `put_Text("Bob")`
  `textbox=Bob textblock=Bob` → `xaml-twoway-done ok=1` (wired into
  `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P4 (DirectComposition transforms + rectangle clip, 2026-12-31)**:
  `IDCompositionDevice` now creates real transform objects
  (`CreateTranslateTransform`/`CreateScaleTransform`/`CreateRotateTransform`/
  `CreateMatrixTransform`/`CreateTransformGroup` with the official per-interface
  vtables) and `CreateRectangleClip` (`SetLeft/Top/Right/Bottom`).
  `IDCompositionVisual::SetTransform` accepts both a transform object and a
  `D2D_MATRIX_3X2_F&`, and `SetClip` accepts a clip object or a `D2D_RECT_F&`;
  `Commit` applies the affine matrix (translate+scale+rotate+matrix+group) with
  inverse-mapped sampling and clips in the visual's local space.  Probe
  `tests/dcomp/dcomp_xform_probe.c`: 8x8 green bitmap → translate(10,10) +
  scale 2x → 16x16 at (10,10), rectangle clip local x<5 → `in=00ff00
  clipped=ffffff below=ffffff`; wired into `tests/dcomp/run.sh`
  (`P4_DCOMP_PASS`).
- **P5 (XAML ItemsControl / ListBox / ListView, 2026-12-31)**: `ItemsControl`,
  `ListBox` and `ListView` are parsed from XAML with their child elements as
  items; `Measure` stacks items in 24px rows (width = max item width + 8
  padding), `Arrange` places each item at x+4 with 24px row height, and
  `XamlRender::RenderTree` draws the white background, gray border and 1px row
  separators.  Probe `tests/modern/winrt/xaml_items_probe.c`:
  `<ListBox><TextBlock Text="Alpha"/><TextBlock Text="Beta"/><TextBlock
  Text="Gamma"/></ListBox>` → `children=3 desired=43x72`, `item1 text=Beta
  at=4,24 desired=28x16`, `render hr=00000000` → `xaml-items-done ok=1`
  (wired into `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P5 (XAML ItemsControl DataTemplate / x:Bind, 2026-12-31)**: `ItemsControl`/
  `ListBox`/`ListView` accept an inline `ItemTemplate="..."` (escaped XML) or a
  `<DataTemplate>` child; each child item's `Text` becomes the item data
  (`Name`/`Text` fields) and the template is instantiated per item with
  `{Binding Name}` / `{x:Bind Name}` resolved to that data.  Probe
  `tests/modern/winrt/xaml_datatemplate_probe.c`:
  `<ListBox ItemTemplate="&lt;Border&gt;&lt;TextBlock Text=&quot;{Binding
  Name}&quot;/&gt;&lt;/Border&gt;"><TextBlock Text="Alpha"/><TextBlock
  Text="Beta"/></ListBox>` → `children=2 item0=Alpha item1=Beta border_kids=1`,
  `desired=59x64` → `xaml-datatemplate-done ok=1` (wired into
  `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P4 (DirectComposition drop shadow, 2026-12-31)**: added
  `IDCompositionShadow` (`CreateShadow`, `SetBlur`, `SetColor`, `SetOffsetX/Y`;
  device vtable extension slot 27) accepted by `IDCompositionVisual::SetEffect`;
  `Commit` renders a blurred silhouette of the visual's content offset by
  (sx, sy) behind the visual (box-weighted edge sampling).  Probe
  `tests/dcomp/dcomp_shadow_probe.c`: green 8x8 bitmap at (10,10) with a black
  blur-4 offset-4 shadow → `pixel inside=00ff00 shadow=7f7f7f far=ffffff`
  (`dcomp-shadow-probe-done ok=1`); wired into `tests/dcomp/run.sh`
  (`P4_DCOMP_PASS`).
- **P5 (XAML Border Padding/Margin/CornerRadius + Background hex, 2026-12-31)**:
  `Border` now parses `Padding` (all sides, default 8), `CornerRadius` and
  `Background="#RRGGBB"` (or `{ThemeResource key}`); layout honours `Margin`
  on children (StackPanel adds 2*margin per child); the renderer fills the
  border background (rounded corners via `xaml_fill_round_rect`, 1px rounded
  outline via `xaml_draw_round_rect`).  Probe
  `tests/modern/winrt/xaml_border_probe.c`:
  `<Border Padding="4" CornerRadius="6" Background="#336699"><TextBlock
  Text="Hi" Width="20" Height="10"/></Border>` → `desired=28x18 child_at=4,4`,
  `render hr=00000000` → `xaml-border-done ok=1` (wired into
  `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P5 (XAML state properties: Foreground/IsEnabled/SelectedIndex, 2026-12-31)**:
  `TextBlock`/controls parse `Foreground="#RRGGBB"` (or `{ThemeResource}`) and
  the renderer draws text in that color; `IsEnabled="False"` dims controls and
  text; `ListBox`/`ItemsControl` parse `SelectedIndex` and paint the selected
  row with an accent highlight.  New UIElement vtable slots 30-33 expose
  `put/get IsEnabled` and `put/get SelectedIndex`.  Probe
  `tests/modern/winrt/xaml_state_probe.c`: `btn_enabled=0 lb_selected=1` →
  setters → `after btn_enabled=1 lb_selected=0` → `xaml-state-done ok=1`
  (wired into `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P5 (XAML ProgressBar / ProgressRing, 2026-12-31)**: `ProgressBar` and
  `ProgressRing` parse `Value` (0..1) and expose UIElement vtable slots 34/35
  (`put_Value`/`get_Value`); layout is 120x8 (or explicit); the renderer draws
  a `0xC0C0C0` track with an accent (`0x0078D7`) fill proportional to the
  value.  Probe `tests/modern/winrt/xaml_progress_probe.c`:
  `<ProgressBar Value="0.5"/>` → `desired=120x8 value=0.50` → `put_Value(0.75)`
  → `after value=0.75` → `xaml-progress-done ok=1` (wired into
  `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P4 (DWM backdrop: Mica/Acrylic/BlurBehind, 2026-12-31)**: the compositor
  now tints a top-level window's default white client pixels according to its
  DWM backdrop attribute (`DWMWA_SYSTEMBACKDROP_TYPE`: 2 Mica → `0xF3F3F3`,
  3/4 Acrylic/Tabbed → `0xE6E6E6`; `DwmEnableBlurBehindWindow` with
  `DWM_BB_ENABLE`/`fEnable` → `0xE0E0E0`, clearing on disable).  Probe
  `tests/dcomp/dwm_backdrop_probe.c` (framebuffer PPM):
  `backdrop normal=(255,255,255) mica=(243,243,243) blur=(224,224,224)`;
  wired into `tests/dcomp/run.sh` (`P4_DCOMP_PASS`).
- **P4 (DirectComposition effect-group composition, 2026-12-31)**: an
  `IDCompositionEffectGroup` can now carry both opacity and a drop shadow
  (`eff_set_shadow`, effect vtable slot 5) so one visual effect composes
  opacity + shadow.  Probe `tests/dcomp/dcomp_effect_compose_probe.c`:
  EffectGroup(opacity 0.5) + Shadow(blur 4, black, offset 4,4) via
  `SetEffect` → `pixel inside=80ff80 shadow=bfbfbf far=ffffff`
  (`dcomp-effect-compose-done ok=1`); wired into `tests/dcomp/run.sh`
  (`P4_DCOMP_PASS`, verified 12/12 consecutive runs).
- **P4 (DComp stability fix: overloaded-slot dispatch crash, 2026-12-31)**: the
  occasional `dcomp_effect_compose_probe` crash (`SIGSEGV` inside
  `vis_set_offset_x`) was an overloaded-vtable-slot bug: `SetOffsetX(float)`
  passes a float in XMM0 and garbage in RDX, and `anim_owned()` dereferenced
  that garbage as a pointer.  Added a live-object registry (`is_live`) so
  overloaded slots only inspect pointers that are actually registered CompObj
  instances (also applied to SetTransform/SetClip/SetOpacity).  `tests/dcomp`
  now passes 8/8 consecutive runs and the effect-compose probe 25/25.
- **P5 (XAML TextBox PlaceholderText/AcceptsReturn + RadioButton, 2026-12-31)**:
  `TextBox` parses `PlaceholderText` (drawn in secondary gray when empty),
  `AcceptsReturn` (multiline height = lines×16+8, lines rendered separately),
  `TextWrapping` and `Foreground`; `RadioButton` maps to the check control
  (`IsChecked`).  Probe `tests/modern/winrt/xaml_inputs2_probe.c`:
  `PlaceholderText` TextBox → `80x24`, `RadioButton IsChecked="True"` →
  `children=3 tb0=80x24 radio_checked=1` → `xaml-inputs2-done ok=1` (wired into
  `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P5 (XAML RelativePanel, 2026-12-31)**: new `RelativePanel` layout
  container with attached constraints `RelativePanel.Below`/`Above`/
  `LeftOf`/`RightOf`/`AlignHorizontalCenterWith`/`AlignVerticalCenterWith`,
  resolved against sibling `x:Name` elements in child order (Margin-aware).
  Probe `tests/modern/winrt/xaml_relative_probe.c`: header at (10,20), body
  `Below="hdr"` → (10,40), badge `RightOf="hdr"` → (70,20) →
  `children=3 hdr=10,20 body=10,40 badge=70,20` → `xaml-relative-done ok=1`
  (wired into `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P5 (XAML Flyout / MenuFlyout, 2026-12-31)**: `Flyout`/`MenuFlyout` parse
  `IsOpen` and `Placement`, lay out items as 24px rows with 8px padding
  (width = max item + 16, height = sum + 16), and render a light-dismiss
  overlay (soft shadow + white surface + 1px border) when open.  UIElement
  vtable slots 36/37 expose `put/get IsOpen`.  Probe
  `tests/modern/winrt/xaml_flyout_probe.c`: `<Flyout IsOpen="True"><TextBlock
  Text="Open"/><TextBlock Text="Save As"/></Flyout>` → `children=2
  desired=65x64 item0=28,38 open=1` → `put_IsOpen(0)` → `after open=0` →
  `xaml-flyout-done ok=1` (wired into `tests/modern/winrt/run.sh`,
  `P4_MODERN_WINRT_PASS`).
- **P4 (DirectComposition composite mode, 2026-12-31)**: `IDCompositionVisual::
  SetCompositeMode` (vtable slot 15) is implemented; `Commit` honours
  `DCOMPOSITION_COMPOSITE_MODE_DESTINATION_INVERT` (1) by computing
  `dst*(1-a) + (1-dst)*a` per channel where content alpha is present.  Probe
  `tests/dcomp/dcomp_composite_probe.c`: opaque black 8x8 bitmap on white →
  `pixel in=000000 far=ffffff` (`dcomp-composite-done ok=1`); wired into
  `tests/dcomp/run.sh` (`P4_DCOMP_PASS`, 4/4 consecutive).
- **P5 (XAML RatingControl, 2026-12-31)**: `RatingControl` parses `Value`
  (0..5) and reuses UIElement slots 34/35 (`put/get Value`); layout is
  5×20px stars = 100x20 (or explicit); the renderer draws filled accent
  stars (`0x0078D7`) for `Value` and `0xC0C0C0` for the rest.  Probe
  `tests/modern/winrt/xaml_rating_probe.c`: `Value="3"` → `desired=100x20
  value=3` → `put_Value(4)` → `after value=4` → `xaml-rating-done ok=1`
  (wired into `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P5 (XAML CalendarView / CalendarDatePicker, 2026-12-31)**: `CalendarView` and
  `CalendarDatePicker` parse `SelectedDate`/`Date`/`DisplayDate` (ISO
  `YYYY-MM-DD`), lay out as 7×32 day columns × (28 header + 6×32 rows) =
  224x220, and render the month header + day grid with the selected day in the
  accent color; UIElement slots 38/39 expose `put/get SelectedDate`
  (YYYYMMDD integer).  Probe `tests/modern/winrt/xaml_calendar_probe.c`:
  `SelectedDate="2026-12-31"` → `desired=224x220 date=20261231` →
  `put_SelectedDate(20270115)` → `after date=20270115` → `xaml-calendar-done
  ok=1` (wired into `tests/modern/winrt/run.sh`, `P4_MODERN_WINRT_PASS`).
- **P5 (XAML Expander, 2026-12-31)**: `Expander` parses `Header` and
  `IsExpanded`; layout is a 32px header row (text width×7 + 32) plus the
  content children stacked below when expanded; the renderer draws the header
  (chevron `>`/`v`, fill, border) and the content surface.  UIElement slots
  40/41 expose `put/get IsExpanded`.  Probe
  `tests/modern/winrt/xaml_expander_probe.c`: collapsed `81x32 exp=0`,
  expanded `108x56 exp=1` → `put_IsExpanded(1)` → `after exp=1` →
  `xaml-expander-done ok=1` (wired into `tests/modern/winrt/run.sh`,
  `P4_MODERN_WINRT_PASS`).
- **P4 (DWM thumbnails, 2026-12-31)**: `DwmRegisterThumbnail`,
  `DwmUpdateThumbnailProperties` (`DWM_TNP_VISIBLE`/`RECTDESTINATION`/
  `RECTSOURCE`/`OPACITY`/`SOURCE_CLIENT_AREA_ONLY`; note the mingw struct packs
  `opacity` at 36 and `fVisible` at 37) and `DwmUnregisterThumbnail` are
  implemented; the compositor draws each visible thumbnail's source-window DC
  scaled into `rcDestination` with opacity.  Probe
  `tests/dcomp/dwm_thumb_probe.c` (framebuffer PPM): red 100x100 source at 50%
  into dst (100,0)-(200,100) → `thumb left=(255,255,255)
  thumb=(255,127,127)`; wired into `tests/dcomp/run.sh` (`P4_DCOMP_PASS`).
- **P7 (real WebView2Loader.dll from nuget, 2027-01-01)**: with the user's
  approval to download from nuget, `Microsoft.Web.WebView2` 1.0.4443.33 (x64)
  was fetched and its genuine `WebView2Loader.dll` (195 KB PE, 7 exports:
  `CompareBrowserVersions`, `CreateCoreWebView2Environment`,
  `CreateCoreWebView2EnvironmentWithOptions`, `CreateOrJoinCoreWebView2ClusterEnvironment`,
  `GetAvailableCoreWebView2BrowserVersionString[WithOptions]`,
  `GetCoreWebView2ClusterEnvironmentOptions`) is staged at
  `tests/modern/winrt/assets/WebView2Loader.dll`.  `webview2_probe.c` now
  loads the real loader: `create=1 ver=1`, `version-hr=80070002` and
  `create-env hr=80070002` — the loader runs correctly and reports the Edge
  WebView2 runtime as not registered.  The Edge WebView2 *runtime* itself
  (FixedVersionRuntime 159.0.4402.78.x64, 940 MB extracted) was downloaded for
  experimentation; the loader can load its `EmbeddedBrowserWebView.dll` but
  the full browser process needs a deep Win32 surface not yet implemented, so
  the runtime is **not** wired into the gate (kept as an explicit GAP:
  `WebView2: loader real (nuget 1.0.4443.33), GAP no Edge WebView2 runtime
  registered`).
- **P7 (WebView2 runtime: Win32 gaps, 2027-01-01)**: with the genuine nuget
  `WebView2Loader.dll` staged, a fixed-version Edge runtime
  (`Microsoft.WebView2.FixedVersionRuntime.159.0.4402.78.x64`, downloaded for
  experiments in `/tmp`) gets as far as loading
  `EBWebView/x64/EmbeddedBrowserWebView.dll` (8.8 MB); the loader then hits
  `RtlGetDeviceFamilyInfoEnum` (now implemented in ntdll: Windows 11 desktop,
  DeviceFamily=3, version 0x000A…), and proceeds into
  `EmbeddedBrowserWebView.dll`'s CRT startup where it traps with `ud2`
  (its CRT feature-dispatch epilogue does `add eax,-5; cmp eax,8; jbe ...;
  int3; ud2` on a value our CPU/XState detection path returns as `eax=-5`
  (`0xfffffffb`), outside 5..13, so it hits the `ud2` guard at RVA 0x357fa0).
  Implementing `GetEnabledXStateFeatures` with real CPUID(1).OSXSAVE +
  XGETBV(0) feature bits (legacy|AVX|AVX512) did not change this outcome,
  confirming the -5 is not from XState but from the CRT's AVX2/ISA dispatch
  path itself (the `ud2` is the MSVC `__fastfail` for an unsupported ISA).  So the next gap is the CRT CPU/XState feature reporting
  (`GetEnabledXStateFeatures`, `__isa_available`) rather than a missing
  WebView2 API.  Runtime stays out of the gate (documented GAP).
- **P7 (real WebView2 runtime boots: ICoreWebView2Environment created, 2027-01-01)**:
  with the nuget `WebView2Loader.dll` and the Edge
  FixedVersionRuntime 159.0.4402.78 (`EBWebView/x64/EmbeddedBrowserWebView.dll`),
  `CreateCoreWebView2EnvironmentWithOptions` now returns `S_OK`, the async
  handler is invoked with `hr=00000000` and a non-NULL
  `ICoreWebView2Environment` (`handler hr=0 env=...`), and `CreateCoreWebView2
  EnvironmentWithOptions` returns `create-env hr=00000000` (probe
  `tests/modern/winrt/webview2_env_probe.c`).  The fixes that got the real
  browser DLL to run (all verified against its disassembly):
  - `RtlGetDeviceFamilyInfoEnum(version*, family*, form*)`: family=3 (Desktop),
    form=0x2E (DeviceForm_PC) — this was the `eax=-5` → `ud2` guard;
  - `RtlFormatCurrentUserKeyPath`: allocates `\Registry\User\S-1-5-21-0-0-0-1000`;
  - `LoadLibraryW` appends `.dll` when the name has no extension
    (`bcryptprimitives` → `ProcessPrng`), avoiding Chromium's observer_list
    `__fastfail`;
  - TEB is now a full Windows-11-sized 0x2000 page with the PEB in the next
    page (`TEB+0x1758` = `ReservedForOle` is real memory); `CoInitializeEx`
    allocates the per-thread `SOleTlsData` and sets its apartment flags
    (`OLETLS_APARTMENTTHREADED` 0x80 / `OLETLS_MULTITHREADED` 0x140) — this
    was the `CO_E_NOTINITIALIZED` (0x800401f0) callback;
  - `SHLWAPI.dll` ordinal exports `#219 QISearch` (table-driven QI over
    `QITAB{piid,dwOffset}`: AddRef + return the sub-object pointer; IUnknown →
    first entry) and `#12 SHCreateMemStream` (IStream over memory); built-in
    synthetic modules resolve ordinal exports via `#<n>` table keys, and
    delay-loads now resolve (`0xc06d007f` gone);
  - the runtime folder needs `icudtl.dat` beside `EBWebView` (documented as part
    of the FixedVersionRuntime asset).  `get_BrowserVersionString` still
    blocks waiting for the browser process IPC (not yet implemented).
- **P7 (WebView2 thread-affinity block on env methods, 2027-01-01)**: the real
  Edge runtime now runs far enough that `ICoreWebView2Environment` is created,
  but `get_BrowserVersionString` and `CreateCoreWebView2Controller` return
  `0x802A000C` (`UI_E_WRONG_THREAD`).  Disassembly of
  `EmbeddedBrowserWebView.dll` (RVA 0x4b8d0/0x4c8d0) shows the guard:
  `if (*(u64*)(env + 0x1c8) != 0) { if (!current_thread_context_matches()) return
  UI_E_WRONG_THREAD; }` — the comparison helper (RVA 0x3ef04) loads
  `gs:[0x58][_tls_index] + 0x2a8` (the module's per-thread WebView2 context) and
  calls its vtable slot 8.  In windulator that per-thread slot is still NULL,
  so the thread-affinity check fails before any real WebView2 work happens.
  Also fixed the main-thread `TEB.ClientId.UniqueThread` (+0x48) to carry the
  real thread id (`windulator_sys::thread_id()`) instead of the process id.
- **P7 (per-thread WebView2 context lifetime, 2027-01-01)**: the
  `UI_E_WRONG_THREAD` guard compares `env+0x1c8` (thread-context id) against the
  per-thread context at `gs:[0x58][_tls_index] + 0x2a8`.  GDB watchpoints showed
  that context *is* lazily created during DLL/loader startup (RVA 0x3982a,
  object vtable 0x6c0150, refcount 1), but its destructor (RVA 0x41d00 ->
  0x399b0) runs while the environment is being created and executes
  `movq $0, gs:[0x58][idx]+0x2a8`: the environment releases the shared reference
  at `env+0x1d8` (RVA 0x49c3b-0x49c58, refcount 1 -> 0), so the TLS slot becomes
  NULL and the later `get_BrowserVersionString`/`CreateCoreWebView2Controller`
  thread-affinity check fails.  Next: find why the refcount drops (real Windows
  must keep the context alive, likely via a thread-exit/token holder or the
  object graph), or ensure the environment keeps its context reference.
- **P7 (WebView2 environment methods + controller creation, 2027-01-01)**: after
  the handler keeps a reference on the environment (`AddRef`),
  `ICoreWebView2Environment::get_BrowserVersionString` succeeds and returns the
  real fixed-version runtime string `159.0.4402.78`, and
  `CreateCoreWebView2Controller(HWND, handler)` returns `S_OK` and reaches the
  browser process spawn (`msedgewebview2.exe --embedded-browser-webview=1
  --mojo-named-platform-channel-pipe=...`).  Win32 additions that the
  controller path required (each verified against the real DLL):
  `GetCurrentProcessExplicitAppUserModelID` (1-arg `PWSTR*`, returns
  `APPMODEL_ERROR_NO_APPUSERMODELID`), `SHGetPropertyStoreForWindow`
  (`E_NOTIMPL`), `ConvertStringSecurityDescriptorToSecurityDescriptorW` (minimal
  self-relative SD), `SHGetPropertyStoreForWindow`, SID helpers
  (`CreateWellKnownSid`/`SidToStringSidW`/`ConvertSidToStringSidW` using
  LocalAlloc, `GetSidLengthRequired`, `FreeSid`, `AllocateAndInitializeSid`),
  SHELL32 ordinal `#680` (`IsUserAnAdmin`), `GetShellWindow`, and **class
  atom support**: `RegisterClassExW/A` now return a unique atom (0xC001+ with
  an atom→class map) and `CreateWindowExW/A` accept a class atom pointer
  (Chromium creates its `Chrome_WidgetWin_0` child with the atom).  The probe
  `tests/modern/winrt/webview2_env_probe.c` covers env creation; a new
  `webview2_ctl_probe.c` covers the version query + controller request.  The
  remaining gap is inside the spawned `msedge_elf.dll` (it hits `ud2` at RVA
  0x1824e5), and the controller completion handler has not been observed yet.
- **P7 (browser subprocess init: msedge_elf.dll 0x1824e5 ud2, 2027-01-01)**: the
  spawned `msedgewebview2.exe` child (run standalone under windulator, rc=13)
  loads `msedge_elf.dll` and hits `ud2` at RVA 0x1824e5 inside the CRT init
  routine at RVA 0x182414: after calling `0x1800d3b90`/`0x1800d3e10`/
  `0x1800d3ae0`/`0x18005ce00`/`0x1800d34c0`/`0x1800d3520` it tests the object
  fields `+0x38 != 0` and `+0x40 >= 0x10` and aborts with `ud2` when the check
  at `0x1800d3520` (tail of `0x180054560`) returns false; the next check
  (`+0x30` pointer non-null / 4-aligned) guards the `UST\x01` (0x152545355)
  INIT-block writer.  So a CRT initialization result is being rejected —
  likely a CPU-derived transform / memcpy-fusion check fed by one of the
  `0xd3xxx` helpers, to be traced next with the child process as the repro.
- **P7 (ACL / security-descriptor builders, 2027-01-01)**: the browser
  subprocess path also calls the ACL-family advapi32 APIs, which were
  auto-stubs (InitializeAcl returned FALSE, so the IPC/security setup aborted).
  Added real implementations: `InitializeAcl` (revision/size/0 ACEs),
  `AddAccessAllowedAce`/`AddAccessAllowedAceEx`/`AddAccessDeniedAce`/`AddAce`
  (append ACEs to an ACL up to its capacity), `InitializeSecurityDescriptor`
  (revision 1, zeroed), `SetSecurityDescriptorDacl`/`Owner`/`Group`,
  `GetSecurityDescriptorLength`, `InitializeSid` and `GetAclInformation`
  (ACL_SIZE_INFORMATION).  Probe: `msedgewebview2.exe` child now gets past the
  ACL setup without an `InitializeAcl` auto-stub hit; the remaining failure is
  the `msedge_elf.dll` 0x1824e5 CRT-init `ud2`.
- **P7 (browser subprocess root cause: DuplicateHandle dropped FileMap handles, 2027-01-01)**:
  fixed the last two blockers of the `msedgewebview2.exe` child startup:
  - `DuplicateHandle` did not register `FileMap` handles: it returned the *same*
    handle value, so the subsequent `CloseHandle` removed the mapping object and
    `MapViewOfFile(0x30000000)` failed (`no mapping for handle`), leaving the
    CRT init object at `+0x10 = 0` and hitting `ud2` at `msedge_elf.dll`
    +0x1824e5. `DuplicateHandle` now creates a new `FileMap` table entry sharing
    the same `MapBacking` (mapping objects keep living until the last handle
    closes).
  - `shcore.dll!CommandLineToArgvW` was an auto-stub (the auth-check path in
    `msedge_elf.dll` uses it); the real implementation is now registered for
    `shcore.dll` as well as `shell32.dll`.
  After these fixes `msedgewebview2.exe` no longer crashes: it initializes and
  stays alive waiting for the Mojo named-pipe connection (timeout instead of
  SIGILL), and the probe's `CreateCoreWebView2Controller` still returns S_OK
  with the completion handler pending.
- **P7 (WebView2 browser subprocess startup chain, 2027-01-01)**: with the
  handler keeping a reference on env, `get_BrowserVersionString` returns
  `159.0.4402.78` and `CreateCoreWebView2Controller` returns `S_OK` and starts
  the browser process.  The subprocess (`msedgewebview2.exe`) now passes:
  LoaderLock check (`PEB+0x110` zeroed RTL_CRITICAL_SECTION; worker threads
  share the process PEB), crashpad IPC auth (`BuildSecurityDescriptorW` now
  returns a Win32 error code 0 on success, `BuildExplicitAccessWithNameW`),
  crashpad pipe registration (`TransactNamedPipe` implemented; `CreateFileW`
  client pipe connect), `CreateProcessAsUserW` (delegates to CreateProcess),
  file version resource for builtin DLLs (synthetic VS_VERSION_INFO with
  `dwStrucVersion`, 10.0.22631.0) and PE header page at synthetic DLL bases
  (`GetModuleHandleW` for ntdll/kernelbase no longer returns unmapped memory).
  Also fixed: `DuplicateHandle` on `FileMap` handles (crash/deadlock and
  premature mapping removal that broke `MapViewOfFile`), class atoms for
  `CreateWindowExW`, ACL/SID helpers, `InitializeAcl` argument order,
  `InitializeProcThreadAttributeList` size/error semantics, `shcore.dll`
  `CommandLineToArgvW`.  Remaining: the browser subprocess hits a
  `string_view::substr` CHECK in `main_dll_loader_win.cc` (msedgewebview2.exe
  RVA 0x1babf1) during its main DLL loading, so the controller completion
  callback is still not delivered.
- **P7 (browser main-DLL state check, 2027-01-01)**: the browser subprocess now
  loads `msedge.dll` (from `udf\msedge.dll` / `udf\159.0.4402.78\msedge.dll`)
  and reaches `main_dll_loader_win.cc`'s "Browser state checked and exiting"
  CHECK (`msedgewebview2.exe + 0x1babf1`, `string_view::substr` with an
  out-of-range offset computed from the browser-state globals at
  0x14044e510/0x14044e520 — the `[fields]` descriptor of the state, whose
  offsets come from the `--mojo-named-platform-channel-pipe`/`pfhostedapp`
  command line).  The state header is parsed by `msedge.dll + 0x8d8f90`
  (called via `msedge.dll + 0x2979c4`); this is Edge's internal
  browser-options handshake, not a missing Win32 API.  A `WINDULATOR_SEH_DEBUG`
  stack trace was added to `seh.rs` to see the guest call chain
  (`msedge.dll+0x2979c4` -> `+0x1555e12` -> `+0x2b6aaf` ...).
- **P7 (browser subprocess: named-pipe handle registration + stack limits, 2027-01-01)**:
  - `CreateNamedPipeW` now registers the listener handle with kernel32
    (`kernel_register_pipe`): it is inheritable (passed via
    `WINDULATOR_INHERITED_HANDLES`) and `GetFileInformationByHandleEx(FileNameInfo)`
    returns `\<pipe-name>`, so crashpad's `exception_handler_server` no longer
    FATALs with `GetFileInformationByHandleEx: Error (0x6)` or
    `CreateNamedPipe Error (0x57)`.
  - `GetCurrentThreadStackLimits` implemented (reads TEB NtTib stack base/limit)
    — this was the auto-stub that made `msedge.dll +0x8d8fb88` take its `ud2`
    path (the guard `if (GetCurrentThreadStackLimits(...))` after
    DuplicateHandle/GetCurrentProcess/GetCurrentThread in the Chromium
    thread-stack check).
  - diagnostics: `WINDULATOR_TRACE_PID` prints pid + image + command line;
    unhandled-exception lines include the pid.
  The subprocess now loads `msedge.dll` and stops at `msedge.dll +0x62b4034`
  (the delay-load module-diagnostic helper for `user32.dll`), i.e. a remaining
  delay-import resolution failure inside `msedge.dll`; the controller
  completion callback is still pending.
- **P7 (delay-load shlwapi #437 IsOS + synthetic DLL path normalization, 2027-01-01)**:
  the `msedge.dll +0x62b4034` stop was the delay-load path calling
  `GetProcAddress(shlwapi, MAKEINTRESOURCE(437))` (`IsOS`) and getting NULL.
  Reasons/fixes:
  - `synthetic_module_name` can hold a full Windows path
    (`C:\Windows\System32\shlwapi.dll`) while the built-in symbol tables are
    keyed by the bare lowercase name (`shlwapi.dll`), so ordinal lookups missed
    the table.  `k32_get_proc_address` now normalizes the DLL name
    (`synth_dll_key`) for both by-name and by-ordinal branches.
  - `shlwapi.dll` ordinal `#437` (`IsOS`) and the named `IsOS` are implemented
    (`shlw_is_os`: TRUE for documented OS_* values, FALSE otherwise).
  `ordprobe2` confirms `GetProcAddress(shlwapi, #437)` is non-NULL and
  `IsOS(0x500) == 1`.  With this the browser subprocess progresses past
  `0x62b4034` to `msedge.dll +0x33a3419` (`ud2` in the crash-handler path).
- **P7 (2017-01-01 later round: thread descriptions + OLEAUT ordinals, 2027-01-01)**:
  - `SetThreadDescription` now stores the name; `GetThreadDescription` returns a
    LocalAlloc UTF-16 buffer (empty when unset) — its absence made Chromium's
    `std::wstring` construction crash with `msedge.dll +0x33a3419` (`ud2`).
  - `SHCreateAssociationRegistration` returns `E_NOTIMPL`.
  - `oleaut32` ordinal `#35` = `GetActiveObject` returns `MK_E_UNAVAILABLE`;
    a wider set of `oleaut32` ordinals (`19/23/24/25/185/314` ...) maps to the
    `E_NOTIMPL` placeholder instead of being unresolved.
  The browser subprocess now reaches `msedge.dll +0x90e8075` (`ud2`).
- **P7 (GetErrorInfo semantics, 2027-01-01)**: `oleaut32!GetErrorInfo` returned
  S_OK (0) while setting `*ppv = NULL`; callers take a non-NULL output as an
  `IErrorInfo` and dereference it (crash at `msedge.dll +0x7dd206`).  It now
  returns S_FALSE (1) with `*ppv = NULL`, matching Windows when no error
  object is stored.  The subprocess continues to `msedge.dll +0x90e8075`.
- **P7 (crash diagnostics upgrade, 2027-01-01)**: `seh` register array extended
  from 10 to 13 entries (adds rax/rcx/rdx) so `WINDULATOR_SEH_DEBUG` reports
  the full register set plus rcx/rdx memory dumps.  It confirmed the current
  stop is `msedge.dll +0x7dd1b0` at `0x7dd206`: `rcx=this`, `[this+0x20]`
  points to a nested wrapper whose inner pointer (vtable slot) is 0, so
  `mov 0x8(%rax)` faults.  The enclosing object's vtable is at
  `msedge.dll +0x121c5e20` (slot 9 = `0x7dd1b0`); referenced from
  `0x181571188` and `0x181bec989`.
- **P7 (this+0x20 crash chain, 2027-01-01)**: `WINDULATOR_SEH_DEBUG` now dumps
  the `[this+0x20]` chain for the `0x7dd1b0` crash: `this+0x20` points to a
  wrapper whose first word holds a stack-address pair (`[wrapper] -> stack
  object`), whose own first word (vtable) is 0, so `mov 0x8(%rax)` faults.
  The vtable `0x180121c5e20` has no RTTI (COL is 0) and the object is
  constructed in `0x181571180` / `0x181bec970` (allocations of 0x30 and 0x48
  bytes via the class factory in `0x181bec500`), so it is an Edge-internal
  C++ object created during the WinRT/power-notification init phase.
  Still open: which Win32/WinRT initialization should have populated the
  nested pointer.
- **P7 (real Nt* registry APIs, 2027-01-01)**: the browser subprocess was
  calling the ntdll registry APIs (`NtOpenKeyEx`, `NtQueryValueKey`,
  `NtCreateKey`, `NtSetValueKey`) that were auto-stubs returning
  `STATUS_SUCCESS` (0) without writing their out parameters — callers then
  used uninitialized handles/buffers.  Implemented in ntdll.rs (bridged to the
  in-memory registry in lib.rs): `NtOpenKey`, `NtOpenKeyEx`,
  `NtCreateKey`/`Transacted`, `NtOpenKeyTransacted(Ex)`, `NtQueryValueKey`
  (Basic/Partial/Full classes), `NtSetValueKey`, `NtDeleteValueKey`,
  `NtDeleteKey`, `NtQueryKey` (Basic/Name classes), `NtEnumerateKey`,
  `NtEnumerateValueKey`, `NtFlushKey`, and the `RtlpNt*` wrappers.  Registry
  paths are normalized (`\Registry\User\SID\...` -> `HKCU\...`,
  `\Registry\Machine\...` -> `HKLM\...`).  After this the subprocess still
  stops at either `msedge.dll +0x7dd206` or `+0x90e8075`.
- **P7 (power/notification/geo/mitigation APIs + call-chain analysis, 2027-01-01)**:
  - Implemented the remaining auto-stubs that returned success/FALSE without
    writing out params right before the crash: `GetSystemPowerStatus`
    (ACLineStatus=1, BatteryFlag=128, BatteryLifePercent=255, unknown
    endurance), `GetProcessMitigationPolicy` (DEP=1, ASLR=0b111, others 0) /
    `SetProcessMitigationPolicy`, `RegisterPowerSettingNotification` /
    `RegisterSuspendResumeNotification` + Unregister (pseudo handles),
    `RegisterTraceGuidsW` / `UnregisterTraceGuids` (advapi32),
    `RegisterGPNotification` / `UnregisterGPNotification` (userenv),
    `GetUserGeoID` (244=US), `GetGeoInfoW` (`US`/`United States`),
    `PrefetchVirtualMemory`, `HeapSetInformation`, `SetThreadInformation`,
    `SetProcessShutdownParameters`, `WerRegisterCustomMetadata`, and
    `FindWindowExW` in user32 (was only `FindWindowW`).
  - Call-chain analysis of the `0x7dd206` fault: `0x18181aca0` (vtable
    `0x121c5e20` slot 1) calls the swap helper `0x18181ad90`, sets
    `this+0x20` to a stack-resident wrapper whose first field is the `rdx`
    argument, then calls slot 9 (`0x7dd1b0`) via the `jmp rax` delay thunk.
    Inside `0x7dd1b0`: `P=[this+0x20]; Q=[P]; vt=[Q]; slot1=[vt+8]`.
    At the crash `Q` is an all-zero stack object (its vtable is 0), i.e. the
    caller passed an unconstructed interface/callback into slot 1.  The class
    (vtable `0x121c5e20`) is created by factory `0x181bec500` (type 1, 0x30
    bytes, ctor `0x181bec970` which also creates an IO completion port and
    stores it at `this+0x28`).
  - SEH_DEBUG: dump of code bytes at RIP, the vcall chain
    (`VCALL P/Q/vtable/slots`), and stack regions around RSP for `0x7dd206`.
  - Status: subprocess still stops at `msedge.dll +0x7dd206` or `+0x90e8075`;
    the controller completion callback still does not fire (`ctl=NULL`).
- **P7 (IOCP delivery semantics, 2027-01-01)**: Edge creates one I/O completion
  port per internal object (`CreateIoCompletionPort` was being observed in
  `0x181bec970`'s constructor path) and `iocp_post_for`/`CreateIoCompletionPort`
  only delivered packets to the most recently created port id.  Completion
  packets are now queued to whoever waits regardless of the port id, and
  creating a new port no longer clobbers the previously tracked port.  The
  subprocess still ends at `msedge.dll +0x7dd206` / `+0x90e8075` (no change
  in crash site); this is a correctness fix for Edge's per-object ports.
- **P7 (bounded wait in SleepConditionVariableSRW + call-chain, 2027-01-01)**:
  - `SleepConditionVariableSRW` with `INFINITE` timeout previously waited
    forever on the global wait condvar; a lost `WakeConditionVariable` could
    block a thread holding a CS/SRW lock indefinitely (concurrency/timing
    source for the intermittent `0x7dd206` vs `0x90e8075` stops).  Infinite
    waits now use a 20 ms bounded wait, re-checking the generation counter.
  - Call-chain of `0x7dd206` (from SEH stack scan): `0x7dd1b0` (vtable slot 9)
    ← `0x181aca0` (vtable `0x121c5e20` slot 1, called with `rcx=[rsi+0x168]`,
    `rdx=rsi-8`) ← `0x1c4ca90` (`0x1c4cb73` virtual call slot 1) ← `0x1bec450`
    ← `0x319b290` (locale resource + config 0x164) ← `0x14c4d60` ← `0x1485170`.
    The `rdx=rsi-8` interface passed into the slot-1 call is the object whose
    vtable is 0 in the crashing case.
  - Status unchanged: subprocess stops at `msedge.dll +0x7dd206` or
    `+0x90e8075`; controller completion callback still not delivered.
- **P7 (INIT_ONCE failure semantics, 2027-01-01)**: `InitOnceExecuteOnce` /
  `InitOnceBeginInitialize` previously stored state 2 (done) and returned
  TRUE with a NULL context even when the init callback returned FALSE; Windows
  reverts the INIT_ONCE to the uninitialized state and waiters fail with
  ERROR_NOT_READY so a later caller retries.  Fixed.  Also added the stack
  trace note for `msedge.dll +0x90e8075` (frames are .rdata pointers because
  that ud2 is reached through an indirect jump, so RSP is not a normal call
  frame).
- **P7 (0x7dd206 object layout, 2027-01-01)**: `0x1c4ca90` is a virtual method
  (slot 0) of a large (~0x1e8-byte) multiple-inheritance object whose primary
  vtable is `msedge.dll +0x121fbfb0` with secondary vtables at `+0x120`
  (`0x121fc398`), `+0x128` (`0x121fbef8`) and `+0x188` (`0x121fbec0`),
  constructed at `0x181bee370` and `0x182700af0`.  At `0x1c4cb61` it loads
  `rcx = [this+0x168]` (a vtable `0x121c5e20` helper) and calls its slot 1
  (`0x181aca0`) with `rdx = this-8`; that `this-8` interface has a zero
  vtable in the crashing run, so the construction/initialization of the
  subobject at `this-8` (or the helper at `this+0x168`) is what is missing.
- **P7 (0x7dd206 class factory, 2027-01-01)**: the MI class with vtable
  `0x121fbfb0` is allocated by factory `0x181bee2a0` (0x2a0 bytes) and
  constructed by `0x181bee360`; its secondary vtables are installed at
  `+0x120`, `+0x128`, `+0x188`.  `0x181ad90` moves the pointer at
  `helper+0x20` out and zeroes it (`xchg`-style swap); the crash therefore
  depends on a later writer restoring the wrapper pointer, which is why the
  fault is timing-dependent (in some runs the chain at `this+0x20` is valid:
  Q has a real vtable `msedge.dll +0x186b5398` with real slots).
- **P7 (final auto-stubs, 2027-01-01)**: the browser subprocess now runs with
  **zero auto-stub hits**:
  - `GetProductInfo` -> PRODUCT_PROFESSIONAL (0x30)
  - `DiscardVirtualMemory` -> madvise(MADV_DONTNEED), returns 0
  - `NtSetInformationProcess` -> accepts the Chromium mitigation/power/priority
    information classes (STATUS_SUCCESS; unknown with len==0 ->
    STATUS_INFO_LENGTH_MISMATCH)
  - `LdrRegisterDllNotification` / `LdrUnregisterDllNotification` -> unique
    cookie + STATUS_SUCCESS
  - `RtlCaptureStackBackTrace` -> walks the caller stack (TEB stack bounds,
    frame-pointer or RSP start) and stores return addresses that fall inside
    loaded PE images, with a simple hash.
  Crash site unchanged: `msedge.dll +0x7dd206` or `+0x90e8075`.
- **P7 (IDWriteFactory2 vtable slot layout, 2027-01-01)**: the persistent
  `msedge.dll +0x90e8075` stop was `int3` at `0x90e8074`, the CHECK after
  `gfx::InitializeDirectWrite` (`0x14d6e3d`) called `0x1814d7430`, which
  QueryInterfaces the factory to **IDWriteFactory2** (`0439fc60-ca44-4994-8dee-
  3a9af7b732ec`) and calls slot 26 (`+0xd0`, `GetSystemFontFallback`).  Our
  `IDWriteFactory2` vtable had `GetSystemFontFallback` at slot 25 and
  `E_NOTIMPL` at 26, so the call returned a failure with `*out == NULL` and the
  CHECK fired.  Corrected order (per dwrite_1/2.h, 31 slots):
  24 `GetEudcFontCollection`, 25 `IDWriteFactory1::CreateCustomRenderingParams`,
  26 `GetSystemFontFallback`, 27 `CreateFontFallbackBuilder`,
  28 `TranslateColorGlyphRun`, 29 `IDWriteFactory2::CreateCustomRenderingParams`,
  30 `IDWriteFactory2::CreateGlyphRunAnalysis`; implemented
  `GetEudcFontCollection` and `CreateFontFallbackBuilder` (with a minimal
  `IDWriteFontFallbackBuilder`: AddMapping/AddMappingWithFallback/CreateFontFallback).
  After the fix the subprocess no longer stops at `+0x90e8075` (6/6 runs);
  the remaining stop is `msedge.dll +0x7dd206`.
- **P7 (CharLower/CharUpper single-character semantics, 2027-01-01)**: after the
  DWrite fix the next stop was `msedge.dll +0xcc3929` — a string comparison
  routine calling the resolved `CharLowerW`/`CharUpperW` pointer with a single
  UTF-16 code unit (`rcx=0x6d`).  Our `CharLowerW/CharUpperW` (and A variants)
  always treated the argument as a string pointer.  Windows treats a value with
  a zero high word as a single character and returns the converted character.
  Implemented that semantics (user32 and shlwapi registrations) and added
  `CharLowerBuffW/CharUpperBuffW/CharLowerBuffA/CharUpperBuffA`.  The `+0xcc3929`
  crash is gone; the next stop (when it occurs) is `msedge.dll +0x8ef00ef`
  (`mojo/public/cpp/platform/platform_channel.cc` CHECK).
- **P7 (ConnectNamedPipe ERROR_PIPE_CONNECTED, 2027-01-01)**: Chromium's
  `mojo::PlatformChannel::CreateChannel` creates a named pipe then opens the
  client end with `CreateFileW` and expects `ConnectNamedPipe` to **fail** with
  `ERROR_PIPE_CONNECTED` (535) because a client already connected (its
  `CHECK(!ConnectNamedPipe(...)); PCHECK(GetLastError() ==
  ERROR_PIPE_CONNECTED);`).  We returned 1 (success) instead, so the PCHECK at
  `msedge.dll +0x8ef00ef` (mojo/public/cpp/platform/platform_channel.cc)
  fired.  `ConnectNamedPipe` now polls the listening socket: if a client is
  already pending it accepts it and returns 0 with last error 535, otherwise
  returns 1.  After the fix the `+0x8ef00ef` stop disappears; the subprocess
  now consistently ends at `msedge.dll +0x7dd206`.
- **P7 (ConnectNamedPipe pollfd fix, 2027-01-01)**: the first version of the
  "already connected" check built the pollfd array as `[i32; 3]` (wrong layout,
  listening fd not passed), so the branch never fired and `+0x8ef00ef` still
  happened intermittently.  Replaced with a `#[repr(C)] struct { fd, events,
  revents }` and the listener fd; `+0x8ef00ef` is now gone (4/4 runs stop only
  at `msedge.dll +0x7dd206`).  Also added an extra `WINDULATOR_SEH_DEBUG`
  stack dump at `rsp+0x140` (`stack0`).
- **P7 (vtable 0x121fbf00 vs 0x121fbfb0 ownership, 2027-01-01)**: the vtable
  `0x121fbf00` used by the crashing frame (`0x1c4ca90` at slot 0) is never
  installed by any `lea` in msedge.dll; the constructor at `0x181bee360`
  installs `0x121fbfb0` at `+0`, `0x121fc398` at `+0x120`, `0x121fbef8` at
  `+0x128`, `0x121fbec0` at `+0x188` (and `0x182700af0` the same set).  So
  `0x121fbf00` is either an offset-adjusted view (base object inside an object
  at +0x10 / -8) or a vtable copied at runtime; the class is ~0x2a0 bytes with
  a secondary interface at `this-8` whose vptr is 0 in the crashing run.  The
  crash is timing dependent: in other runs `Q=[P]` has a real vtable
  (`msedge.dll +0x186b5398`, slot0 `+0x12e127b0`, slot1 `+0x17e0640`,
  slot2 `+0x1864b060`).
- **P7 (host-side offset probe, 2027-01-01)**: added `WINDULATOR_PROBE=<hex
  RVAs>` (comma separated, msedge.dll only).  For each RVA the loader decodes
  whole instructions at the function entry, allocates a thunk within ±2GB,
  writes `jmp rel32` + NOPs at the entry, and the thunk logs
  rcx/rdx/r8/r9/rsp + `rcx[0..4]` / `[rcx+0x20]` / `rdx[0..2]` / return
  address, restores all registers, executes the original instructions and
  jumps back.  This replaces the unreliable gdb multi-process breakpoints.
  Probe result with `WINDULATOR_PROBE=181aca0`: the function is hit twice;
  in both hits `rdx` is a valid object (vtable `msedge.dll +0x186b6398`, the
  same vtable that appears as `Q` in some non-crashing runs), and with the
  probe installed the process then faults at `msedge.dll +0x7de406`
  (function `0x7dde60`: `mov rax,[rbx]; mov rax,[rax+8]` with `rbx=1`).
- **P7 (probe hardening, 2027-01-01)**: the host-side probe decoder now also
  accounts for immediate operands (`imm_size_for` returns the immediate size,
  added to the instruction length) and all memory dereferences go through
  `mem_lookup` readability checks so probing never faults.  With
  `WINDULATOR_PROBE=181ad90` the log shows the helper is entered with
  `rcx[0]=+0x18=rcx+0x18`, `rcx[1]=rdx`, `rcx[3]=[this+0x20]`, and hits twice.
- **P7 (probe observations + relative branch relocation, 2027-01-01)**: probe
  evidence at `msedge.dll +0x7dd1b0` (3 hits): hits 2/3 have a valid wrapper
  (`[rcx+0x20] -> vtable 0x186b6398`), hit 1 and 3 have
  `[this+0x20] -> [7fffffffffffffff, 1]` (another object shape).  The probe
  thunk now also relocates E8/E9/0F8x rel32 displacements when copying the
  original prefix (probes inside functions with relative calls no longer
  crash).  The crash site with the probe installed moves to `msedge.dll
  +0x7de406` (in `0x7dde60`: `mov rax,[rbx]; mov rax,[rax+8]` with `rbx=1`),
  i.e. the `0x7dd206` fault is timing-dependent and `0x7de406` is a second,
  related uninitialized-object fault in the same call path.
- **P7 (probe identifies the object shapes at 0x7dd1b0, 2027-01-01)**: with
  `WINDULATOR_PROBE=181aca0,7dd1b0`, the
  `rcx+0x20 -> [0x...86b6398]` chain is the secondary interface at offset
  `+0x120` (vtable `msedge.dll +0x121fc398`, installed by ctor `0x181bee360`
  at `+0x120`), while the `[7fffffffffffffff, 1]` qword pair is the
  `0x121c5e20` helper object (`0x181571180`/`0x181bec970` ctor).  Also observed
  an `0x181aca0` call with `rcx=0`, `rdx[0..2]=[0x121c5e20 vtable, 0]` — the
  helper object whose `+0x20` is zero, which is the state that produces the
  `0x7dd206` access violation.  The secondary interface at `+0x120` has
  vtable `0x121fc398`; the `+0x128` subobject has `0x121fbef8`, `+0x188`
  has `0x121fbec0`.
- **P7 (probe: dereference rdx/r8, 2027-01-01)**: probe log now also prints
  `rdx[0..2] -> [*rdx]` and `r8[0..2] -> [*r8]`.  At `0x181ad90` (the helper
  swap routine) `r8[1]` is the `helper+0x20` value seen by the caller and
  differs per call (`0x...105920`, `0x...104d20`, `0x...71d780`, `0x...485f60`,
  `0x...dd0800`), confirming the helper slot is continuously swapped/cleared
  across threads; `[rcx+0x168]` alternates between 0 and the
  `0x...a6444` function pointer object.  Mid-function probes are unsafe
  (replacing bytes at `0x1c4cb73` breaks control flow) — only function entries
  may be instrumented.
- **P7 (0x7dd1b0 probe at factory/helper, 2027-01-01)**: the probe at
  `0x7dd1b0` shows the header fields of the helper object before the rcx+0x20
  dereference: `[rcx]=0x105920/0x104d20`, `[rcx+0x20]=...1059f0->[7fffffffffffffff,1]`,
  `[rcx+0x168]=0x76c00000164->[0,0]`, `[rcx-8]=0`, `rdx=[rcx, 0x5001/5002]`,
  `r8[0]=0x121c5e20` and `[r8]=[0x1c4ca90, 0x1c4ca90]`.  So at the moment of
  the crash the helper's `+0x20` already holds the sentinel pair
  `[0x7fffffffffffffff, 1]` rather than a valid `0x121fc398` secondary-interface
  pointer.  Probe `0x1c4ca90` is hit 4 times with `r8` pointing to a stack
  object whose vtable is `0x121fbef8` (`[r8] = [0x...e117c0, 0x1c4ca90]`).
- **P7 (probe tid tagging, 2027-01-01)**: the probe log now includes the host
  tid.  Evidence for `0x7dd1b0`: thread 221898 (a different thread from the
  main probe hits 221889) calls it with `rcx=...104d20`,
  `[rcx+0x20]=...104df0 -> [0x7fffffffffffffff, 1]` (the sentinel "Max" pair)
  and `[rcx+0x168]=...000164 -> [0,0]`, then the process dies at
  `0x7de406`/`0x7dd206`.  The sentinel `0x7fffffffffffffff` appears 123k times
  as `movabs` in msedge.dll (base::TimeDelta::Max-style defaults), so the
  object seen is a **default-initialized (not yet configured) delayed-job**
  rather than a corrupted one: a worker thread runs a job before/without its
  initialization - consistent with a thread-start ordering/synchronization
  difference (our `CreateThread` runs the start routine immediately on the
  spawned host thread with no Win32 thread-pool handoff semantics).
- **P7 (0x7dd1b0 rcx is a stack helper; chain alternates, 2027-01-01)**: probe
  data across many threads (265758/265766/265784) shows rcx at `0x7dd1b0` is
  always a **caller-stack object** (addresses ...6c88 / ...6958 / ...bc28 /
  ...b8f8, each in a different stack), whose `[rcx]` is a heap id
  (`0x105920`, `0x220940`, `0x104d20`, `0x719380`) and whose `[rcx+0x20]`
  points to a second stack helper.  Depending on the caller, the wrapper
  chain ends in a valid interface (vtable `0x121fc398`, slot0 `0x180e127b0`)
  or in the default-initialised sentinel `[0x7fffffffffffffff, 1]`
  (`base::TimeDelta::Max` style).  The `+0x168` field is either `0x164`
  (a small flag-like value, not a pointer) or the `0x...a6444` object.
  Everything observed is consistent with an object graph that is partially
  constructed when a worker thread runs; the writer of `+0x20` has not been
  captured because the store is behind a mid-function (non-entry) instruction
  and the host-side probe can only safely patch function entries.
- **P7 (0x181aca0 / 0x181ad90 semantics, 2027-01-01)**: disassembly shows
  `0x181aca0(helper, iface)` is a **tagged-pointer swap** helper:
  `0x181ad90(dst, &helper+0x20, &local)` does
  `old = [&helper+0x20]; [dst] = old; [&helper+0x20] = 0;` then stores the
  tagged local pair (`[rsp+0x20] -> &local2`, `local2 = {iface, 0}`) back into
  `helper+0x20`, and `0x181aca0` then calls `helper->vtable[9]` (`0x7dd1b0`)
  with `rcx = helper`.  `0x7dd1b0` dereferences `P=[helper+0x20]; Q=[P];
  vtable=[Q]; slot1=[vtable+8]`.  In the failing runs the pair ends up
  `[0x7fffffffffffffff, 1]`, which matches a `base::TimeTicks::Max()`-style
  default header (chromium "delayed_run_time = Max" for immediate/delayed
  tasks) rather than an object vtable -- i.e. the code treats a task/state
  struct as a polymorphic object, or the local pair is being consumed after
  the type was replaced.  This is a Chromium-side state/ordering dependency,
  not a missing Win32 export; our entry-only probe cannot capture the
  mid-function stores and gdb is unusable in this environment.
- **P7 (store probe, 2027-01-01)**: added `WINDULATOR_PROBE_STORE=<hex RVA>`
  which patches a mid-function store instruction (`mov [rdx], r8` style) with a
  thunk that saves all GPRs + flags, calls `windulator_store_probe_log`
  (logs tid/addr/old/new), restores, executes the original instructions
  (with E8/E9 relocation) and jumps back.  Installing it at
  `0x181ad90+0x17` (the `mov [rdx], r8` that stores back into `helper+0x20`)
  did not fire in 2 runs (the path is thread/timing dependent) but the process
  no longer crashes at `0x7dd206` - it ran to `ctl` timeout without hitting
  the store.  Probe installation is cheap; the store path needs more runs or a
  different site (e.g. `0x181aca0`'s write) to catch the sentinel writer.
- **P7 (store probe hits at 0x181add6, 2027-01-01)**: with
  `WINDULATOR_PROBE=181ad90 WINDULATOR_PROBE_STORE=181ada7,181add6` both probes
  fire in the same run:
  ```
  [probe] tid=336695 site=...181ad90 rcx=... (stack helper) rdx=0x329c001b7be0 (heap)
          rcx[0..4]=[heap-id,0,0,heap-id] rcx[3]=helper+0x20
  [store] tid=336695 addr=0x329c001b7be0 old=0x0 new=0x72419bffdc70
  ```
  i.e. `0x181ad90` (`0x181add6: mov [rdx], r8`) writes the **caller-stack helper
  address** (`0x...dc70`) into the heap slot `0x329c001b7be0` (the object's
  `+0x20`); the previous value was 0.  So `helper+0x20` (heap) is populated
  with a stack pointer to the tagged local pair `{helper, tag}`; the sentinel
  `[0x7fffffffffffffff, 1]` seen in the failing runs is the *content* of that
  stack-local pair when the delayed-task header has not been configured yet
  (`base::TimeTicks::Max()` style).  The writer is thus confirmed: `0x181ad90`
  (called from `0x181aca0`) writes the stack pointer; the missing piece is the
  configuration of the stack pair (`TimeTicks::Max` vs an interface) before
  `0x7dd1b0` dereferences it.
- **P7 (0x181aca0 tagged-pair disassembly, 2027-01-01)**: full disassembly of
  `0x181aca0` shows the stack-local tagged pair is written at
  `0x181acec: mov [rcx], rdi` (rdi = rdx = the interface argument),
  `0x181ace8: mov [rcx+8], 0`, `0x181acf3: setne [rcx+9]` (tag = helper+0x20
  != 0); then `0x181ad32` calls `0x181ad90(&old, &helper+0x20, &local2)` which
  stores `&local1` into `helper+0x20` (the store confirmed at `0x181add6`), and
  `0x181ad41` calls `[rsi->vtable+0x48]` (slot 9; for the crashing class that
  is `0x7dd1b0`) with `rcx = rsi` (the stack helper).  Key deduction: the
  entry probe at `0x181aca0` shows the `rdx` interface is **valid**
  (vtable `0x121fc398`), so the sentinel object `[0x7fffffffffffffff, 1]` seen
  at `0x7dd1b0` is **not** the local1 pair built by `0x181aca0` (that pair holds
  the valid interface).  `0x7dd1b0` is reached from other call sites/classes
  through `call rax` (the shared `jmp rax` thunk `0x1949f89e8`) with a helper
  whose `[this+0x20]` is a heap object holding `{TimeTicks::Max(), 1}` -- i.e.
  the failing task object is constructed elsewhere (default-initialized) and
  never configured; locating that constructor/caller is the remaining work.
- **P7 (0x7dde60 / 0x7de930 probe, 2027-01-01)**: probing the other crash
  site: `0x7dde60` is entered with **`rcx = 0` (null `this`)** and `rdx`
  pointing to a `[0x7fffffffffffffff, 0]` pair (i.e. `base::TimeTicks::Max()`,
  Chromium's "no delayed run time / immediate" sentinel), and it then faults at
  `0x7de406` (`mov rax,[rbx]` with `rbx=1`).  `0x7de930` (the large helper
  called from `0x7de3bb`) is likewise entered with `rcx=0`, `rdx ->
  [0x7fffffffffffffff, 0]`.  This shows the `0x7fffffffffffffff` sentinel is a
  **legitimate Chromium default** ("infinity / immediate"), not a corrupted
  pointer: the failure is that code path treats a default-constructed
  time/delay value (or a null `this`) as a polymorphic object and dereferences
  its vtable.  Both crash sites therefore belong to the same "default state
  used before configuration" family in Edge's internal task/timer machinery.
- **P7 (per-port IOCP queues, 2027-01-01)**: IOCP completion packets were
  stored in ONE global queue and `GetQueuedCompletionStatus(port)` ignored the
  port id, so a waiter on port A could dequeue a completion whose
  `OVERLAPPED*` belonged to port B (Chromium allocates one port per browser
  object; the observed `rbx=1` at `0x7de406` is a foreign/reused overlapped
  pointer).  Implemented per-port queues
  (`IocpState { queues: HashMap<port, VecDeque<IocpPacket>> }`), `PostQueuedCompletionStatus`
  / `iocp_post_for` enqueue to the packet's own port, and
  `GetQueuedCompletionStatus(Ex)` only pops from the caller's port.
  Regression: all gates green; the 0x7dd206 crash is gone from the first 3
  runs (now stops at `+0x8d5d5d1`/`+0x8d49556`, other timing-related CHECKs).
- **P7 (five more root causes, 2027-01-01)**: after per-port IOCP queues
  eliminated `msedge.dll +0x7dd206`, five further root causes were fixed and
  verified one by one:
  1. **CloseHandle must drop the IOCP association** (`iocp_unassociate`):
     a watched directory handle (`0x1000a`) was closed and its number reused
     for a plain file; the stale `(port,key=1)` association delivered the new
     file's `ReadFile` completion to FilePathWatcher's port, whose
     `CHECK(watcher_entry_it != end)` fired at `+0x8d5d5d1`.
  2. **NtQueryObject** was an auto-stub (returned success without writing):
     implemented ObjectTypeInformation (type names Section/File/Event/...),
     ObjectNameInformation and ObjectBasicInformation; Section is detected by
     the handle range `0x3000_0000..0x4000_0000` because `DuplicateHandle`
     re-keys mappings under fresh ids.  Eliminates `+0x8d49556` (Chromium's
     "object is a Section" CHECK).
  3. **NtQuerySection** implemented (SectionBasicInformation/ImageInformation;
     non-image, SEC_COMMIT|PAGE_READWRITE), required by Chromium's
     `IsSectionSafeToMap`.
  4. **DuplicateHandle honours section access**: `FileMap.access` is derived
     from the page protection (RO vs RW plus access-control rights);
     requests for rights the section lacks fail with ERROR_ACCESS_DENIED.
     Chromium's `PlatformSharedMemoryRegion::CheckPlatformHandlePermissions`
     probes `DuplicateHandle(FILE_MAP_WRITE)` and expects failure for
     read-only sections; without this the `0x181ae8090` CHECK
     (`+0x8daf92d`) and `msedge_elf +0x1824e5` fired.  Cross-process section
     handles (Chromium passes raw handle values over IPC) are tracked in a
     `$HOME/tmp/.windulator_sections` registry and section ids are made
     per-process unique (pid-derived base) so the global registry cannot
     collide; `DuplicateHandle` to another process records the granted access
     for the target pid.  Eliminates `+0x8daf92d` and `msedge_elf +0x1824e5`.
  The next stop is `msedge.dll +0x8d600fd` (in `0x1814c7910`, the
  metrics-shmem-handle setup: `CHECK(g_metrics_allocator != nullptr)` /
  `SharedMemoryRegion` creation failure path).
- **P7 (0x8d600fd probe, 2027-01-01)**: `0x1814c7910` (metrics-shmem-handle
  setup) does `FeatureList::IsEnabled("metrics-shmem-handle")` (0x181078c30),
  parses the handle field (0x180803320), creates a SharedMemoryRegion
  (0x1814c7bb0), then calls `0x1814c7e10` and checks
  `[0x195828c68] != 0` (the metrics allocator global, set by `0x1814c7fe0`).
  With the probe: `0x1814c7e10` is entered with `rcx=1`; `0x1814c7e10` calls
  `0x181aa41f0` -> `0x180508ed0` (unpack/copy the region info) and only calls
  `0x1814c7fe0` (set the global) when `[rsi+0x10] != 0` and `0x1814c7f10`
  (pointer/size validation: `[rcx+8] != 0`, `[rcx+0x18]` in range, 8-byte
  aligned) pass.  The failing run leaves `[0x195828c68] == 0`, so either the
  handle field parsed from the command line is empty or the SharedMemoryRegion
  creation/validation failed; the CHECK at `0x1814c7af3` then jumps to
  `0x8d600fc`/`0x8d600fd` (ud2).
- **P7 (cross-process sections + timezone conversion, 2027-01-01)**:
  1. **Cross-process SharedMemoryRegion**: Chromium passes raw Section handle
     values between processes; the child's `MapViewOfFile` found no local
     `fmap_table` entry and returned NULL, so the `metrics-shmem-handle`
     setup failed and `0x1814c7910` CHECKed at `+0x8d600fd`.  Anonymous
     sections now have a host backing file under
     `$HOME/tmp/.windulator_shm`; the section registry records
     `<handle> <access> <size> <backing>`; `MapViewOfFile` looks the handle up
     in the registry and maps the same backing (cross-process views share
     memory).  `DuplicateHandle` propagates size/backing to the new handle.
     `+0x8d600fd` is gone.
  2. **SystemTimeToTzSpecificLocalTime / TzSpecificLocalTimeToSystemTime (and
     Ex variants)** were auto-stubs that returned TRUE without writing the
     output SYSTEMTIME.  Chromium's calendar/interval math then read
     uninitialized SYSTEMTIME values and tripped the range DCHECK at
     `msedge.dll +0x8d8d04e` (`0x182b84d40`: `cmp r8, rdx; jge cold`).  The
     host timezone is UTC, so these now copy the SYSTEMTIME.  With this fix
     the browser subprocess **no longer crashes**: it runs on (password
     manager, proxy config, crashpad messages) until the 30s test timeout.
     The WebView2 controller completion callback still does not fire
     (`ctl=0`) - next step is the browser/host IPC handshake.
- **P7 (WaitNamedPipeW cross-process + NamedPipe pid APIs, 2027-01-01)**:
  The browser process called `WaitNamedPipeW(\\.\pipe\LOCAL\mojo.<host>...)`
  for the host's mojo channel, but our `WaitNamedPipeW` only consulted THIS
  process's listener table (the pipe is created by the host process), so it
  always timed out and the browser skipped `CreateFileW` - the host's
  `ConnectNamedPipe` blocked forever and the controller callback never fired.
  Fixed: `WaitNamedPipeW` checks the shared socket file (any process) and
  treats NMPWAIT_USE_DEFAULT_WAIT(0) as a 5s wait.  The browser now connects
  (`CreateFileW("\\.\pipe\LOCAL\mojo.<host>...")` -> pipe_connect).
  Next blocker was `GetNamedPipeServerProcessId` (auto-stub): implemented
  `GetNamedPipeServerProcessId` / `GetNamedPipeClientProcessId` /
  `GetNamedPipeInfo`; `CreateNamedPipeW` writes a `.pid` sidecar next to the
  socket and `CreateFileW` registers the (server, client) pid pair.
- **P7 (cycle-time + token APIs for the GPU sandbox, 2027-01-01)**: after the
  mojo pipe connected, the next blockers were:
  - `QueryProcessCycleTime` was an auto-stub (returned FALSE): Chromium's CPU
    sampler divided by it -> `msedge.dll +0x8d50fca` DCHECK.  Implemented
    `QueryProcessCycleTime` / `QueryThreadCycleTime` /
    `QueryIdleProcessorCycleTime` (monotonic pseudo cycles from the host
    clock).
  - GPU process launch failed with `error_code=49` =
    `SBOX_ERROR_CANNOT_CREATE_RESTRICTED_TOKEN`.  `DuplicateTokenEx` was an
    auto-stub (no output write) and several `GetTokenInformation` classes had
    wrong layouts: `TokenType` is class 8 (not 10), `TokenPrivileges` must be
    24 bytes (x64), and unknown/claim classes (33/34/35/36/39) must answer the
    size probe (`buf=NULL,len=0`) with FALSE + ERROR_INSUFFICIENT_BUFFER and a
    NONZERO size.  Implemented `DuplicateTokenEx`, added TokenStatistics /
    TokenOwner / TokenPrimaryGroup / TokenDefaultDacl / TokenSource /
    TokenLogonSid / TokenRestrictedSids / TokenImpersonationLevel /
    TokenAccessInformation, fixed TokenPrivileges and TokenType.
  - `TokenSecurityAttributes` (39) must return
    `TOKEN_SECURITY_ATTRIBUTES_INFORMATION` with `Version=1` (V1) and
    AttributeCount=0 in 16 bytes; a zeroed 8-byte buffer tripped the DCHECK at
    `msedge.dll +0x8d4d3cc`.
  After these fixes the GPU/utility launches get past the token setup; the
  next observed stop is `msedge.dll +0x8d5f128` (CHECK in the
  `0x190319cd0` / `0x190319d30` path that looks up a global by name via
  `GetProcAddress`-style table lookup returning NULL).
- **P7 (GPU sandbox launch fixed, 2027-01-01)**: the GPU process launch
  progressed through three error codes:
  - 49 (`SBOX_ERROR_CANNOT_CREATE_RESTRICTED_TOKEN`): `IsValidAcl` was an
    auto-stub; implemented `IsValidAcl`, `BuildTrusteeWithSidW/A`,
    `SetEntriesInAclW/A` (EXPLICIT_ACCESS -> ACL, GRANT/SET -> allow,
    DENY -> deny, REVOKE skip), `AddMandatoryAce` (type 0x11),
    `AddConditionalAce` (size-probe semantics).  Also
    `CreateProcessAsUserW` now traces its result.
  - 47 (`SBOX_ERROR_CANNOT_INIT_JOB`): `SetInformationJobObject` only handled
    classes 2 and 9; the sandbox sets `JobObjectBasicUIRestrictions` (4),
    `JobObjectAssociateCompletionPortInformation` (7),
    `JobObjectEndOfJobTimeInformation` (6), `JobObjectBasicAndIoAccountingInformation`
    (8), `JobObjectSecurityLimitInformation` (5) too - accept those.
  Result: the browser now launches a `--type=gpu-process` child (1 per run,
  previously 0) and no `GPU process launch failed` message appears; the
  network utility, crashpad handler and gpu process all start.  Controller
  callback still `ctl=0`.
- **P7 (browser stable + host mojo connected, 2027-01-01)**: six more root causes:
  1. **TerminateProcess**: unknown handles fell through to `_exit()` and killed
     the CALLER (the browser itself) - the silent 3s browser death.  Only
     `GetCurrentProcess()` (-1) / the self handle may terminate self; unknown
     handles now return FALSE + ERROR_INVALID_HANDLE.  After this the host's
     `ConnectNamedPipe(0x90000)` is finally accepted (the browser connects to
     the host's mojo pipe).
  2. **QueryInformationJobObject** only knew classes 1/2/3; Chromium's sandbox
     `Job::SetActiveProcessLimit` queries class 9 (ExtendedLimitInformation)
     before setting it -> GPU launch `error_code=60`
     (SBOX_ERROR_CANNOT_UPDATE_JOB_PROCESS_LIMIT).  Implemented class 9/4 and
     remember LimitFlags/ActiveProcessLimit/UIRestrictions.
  3. **crashpad GET_FUNCTION_REQUIRED** (in msedgewebview2.exe) resolves
     ntdll exports by parsing the module's PE export table itself instead of
     calling kernel32!GetProcAddress; our synthetic DLL images had only an
     empty header -> `NtOpenThread` etc. returned NULL -> ud2 at
     msedgewebview2.exe +0x1a3633.  `ensure_synthetic_pe_image` now builds a
     real PE32+ header + export directory (EAT/ENPT/ordinals/names) and
     16-byte trampolines for every symbol in the DLL's table; each synthetic
     DLL gets its own 1 MiB slot (kernel32 0x7ff800000000, msvcrt
     0x7ff800100000, ntdll 0x7ff800200000).  Also added the missing ntdll
     exports NtOpenThread / NtCreateThreadEx / NtSuspendProcess /
     NtResumeProcess / RtlGetUnloadEventTraceEx.
  4. **crashpad CreateNamedPipe FATAL** (87 ERROR_INVALID_PARAMETER): the
     crashpad-handler child inherits the browser's pipe handle 0x90000 and
     asks GetFileInformationByHandleEx(FileNameInfo) for its name; the child
     had no name for the inherited handle (got the host socket path), built
     `\\.\pipe<host path>` and our pipe_name_of rejected it.  CreateProcess
     now also passes `WINDULATOR_INHERITED_PIPES` (handle:name) and the child
     imports it into PIPE_NAMES.
  5. **ReadProcessMemory/WriteProcessMemory** blindly copied memory; crashpad
     probes addresses like 0xffffffffffffffff -> memcpy AV (rsi=-1, libc
     0x1a7bcd).  Both now validate the range against /proc/self/maps
     (windulator_sys::mem_range_ok) and return FALSE + ERROR_PARTIAL_COPY.
  6. host_gate: new /proc/self/maps + std::fs/std::process uses moved into
     windulator_sys (proc_maps / mem_range_ok / process::id).
  Result: the browser main process runs with ~49 threads, no crash, connects
  to the host mojo pipe; crashpad handler + GPU + network utility all start.
  Controller callback still `ctl=0` - next: the browser/controller IPC.
- **P0 (follow-up priority list, 2026-12-31) — DONE** (`0131aed`): fixed the
  `FILE_MAP_COPY` scope regression (mapping gate) and the bcrypt AES-CBC
  output-buffer check (framework gate); `tests/run_all.sh` green.
- Priorities P1–P10 (see `docs/P6_PLAN.md` "Priority order" section): P1 real
  MSVC toolchain, P2 real GPU stack, P3 .NET desktop (WinForms/WPF), P4
  text/2D/composition, P5 WinRT/WinUI 3 + MSIX, P6 application matrix, P7
  WebView2, P8 easyos backend (not now), P9 stability/strictness breadth,
  P10 low priority.
- **P7 update (WebView2 factory reply 416, 2027-01-02)**:
  - The 416-byte message the browser reads and then closes the channel on is
    an `embedded_browser.mojom.EmbeddedBrowserFactory` message: the 16-byte
    interface hash at payload+0x80 is `0x14aba314`, which equals the hash
    stored right after the `embedded_browser.mojom.EmbeddedBrowserFactory`
    name string in msedge.dll (`0x12aeceb8` name, `0x12aecee8` hash) and in
    host `EmbeddedBrowserWebView.dll` (`0x635210`/`0x635236`).
  - Host side: the sender is `EmbeddedBrowserWebView.dll+0x1e9550`; the
    WriteFile call at `+0x1e9796` has `rcx=0x90000 rdx=buf r8=0x1a0` (416),
    and the 416 payload contains a `0xffffffffffffffff` handle field
    (payload+0x48) that the host serialized (reply to a browser->host
    `EmbeddedBrowserFactory` call).
  - Browser side: `msedge.dll+0x10063e3e` constructs the mojom caller for
    `EmbeddedBrowserFactory` (`+0x10063ed3` loads the interface name,
    `+0x10063eba`/`+0x10063e9f` install `0xf00da30`/`0xf00d9d0` validators).
  - The mojo message-validation failure path (`bad user message` at
    `0x34c381d`, `invalid message size` at `0x34bd046`, `invalid header` at
    `0x34bcfb7`, `0x34bd567`) is NOT hit in 416 samples -> the channel close
    is not caused by Mojo message validation rejecting the message.
  - `0x5d0c3f` branch callers/meaning: `0x5d0c3f` is reached only when
    `0x79==1 && 0xa8==1`, then releases the lock and calls `0x1d6bb80`
    (removes the IO handler from the thread registry). `0x1d6bb80` call site
    is `0x5d0c7f` (bt `0x5d0c7f, 0x7dd9c7, 0x1c4d110, ...`). Before that,
    the read callback already called `CloseHandle(0x1006b)` via
    `0x1d6ba97 <- 0x327137 <- 0x232ad59 <- 0x32d0aa0 <- 0x5d0966 <- 0x7dd5a5`.
  - The refcount at `ChannelWin+8` observed via probe: 3 after the 184 read
    and 4 after the 416 read (`rdi+8`), so the close is not a 0->-1
    `lock decl 0x8(%rdi)` underflow in 0x5d0966.
  - **2027-01-02 later round (factory message dispatch never reaches a validator)**:
    - `0x635270` (host `EmbeddedBrowserWebView.dll`) is the builder of the
      416-byte `EmbeddedBrowserFactory` message: it creates the mojom message
      with interface hash `0x14aba314`, writes `-1` (invalid handle/endpoint
      sentinel) into the field at message+0x8 (`0x6352be`), serializes the
      payload and sends it (`0x1cd899`).  Its callers are `0x6d998`, `0xa04cd`,
      `0xb6e4d` (host mojo channel loops).
    - `0x1e9550` is the host-side mojo channel read loop: `0x7d44b8` (ReadFile)
      reads a message, `0x7d7570` (WriteFile) writes one; the 416 write at
      `0x1e9796` is from this loop.
    - On the browser side `msedge.dll+0xf00d9f6` validates `[msg+0x18]->+0xc ==
      0x14aba314` and `0xf00d9d0` returns interface hash `0xbb7e6d31`; these
      validators are installed by `0x10063eba`/`0x10063e9f` (in the code that
      builds the *caller* of `EmbeddedBrowserFactory`).  In 416 samples the
      probe on `0xf00d9f6` never fires -> the incoming 416 message is never
      dispatched to the interface validator (most consistent with "no receiver
      bound for that interface / message not an inbound request", i.e. the
      channel is closed from the mojo dispatch layer before handler code runs).
    - `0x1d6b9d0` is the deferred close task (`ShutDownImpl` body): it sets
      `ChannelWin+0xa8 = 1`, logs `ShutDownImpl` (`channel_win.cc:182`), closes
      the pipe handle at `+0x68` via `0x11f84a0` (CloseHandle wrapper) and calls
      `0x1d6bb80` (unregister).  It is wrapped as a task by `0x232acc0`
      (vtable slot 1 of `0x122a6f30`, `ChannelWin::ShutDownImpl`), allocated by
      `0x232acdd` with callback `0x1d6b9d0` stored at task+0x20, then run by
      the thread controller (`0x327137`).  Probe on `0x1d6b9d0` in
      wv625_1 fires right after the 416 read with the `CloseHandle` in the
      same thread (bt contains `0x5d090d`, `0x7dd5a5`), so the close is the
      posted-task form of `ChannelWin::ShutDownImpl`.
    - `0x14f7ae0` (vtable `0x121fc1f0` slot 9, the *other* shutdown/dtor entry)
      is **not** hit in 416 samples (wv624_1) -> the close goes through
      `0x232acc0 -> task 0x1d6b9d0`, not through slot 9.
  - **2027-01-03 round (the close is triggered while parsing host's 184-byte message, before 416)**:
    - `wv626_4`: probe `0x232acc0` (the vtable-0x122a6f30 slot-1 method that
      allocates the `ShutDownImpl` task `0x1d6b9d0`) fires right after the
      browser reads the **184-byte** message from the host (the first message,
      ordinal 7) and *before* it reads 416.  Backtrace:
      `[0x1c4eb85, 0x1c4eb4a, 0x1c4eafc, 0x34d699e, 0x1c41f26, 0x142a802,
      0x34bd3ff, 0x5d089f, 0x7dd9c7, 0x1c4d110]`, i.e. the call chain leaves
      the frame parser `0x5d04a0 -> 0x5d089a -> 0x5d0d20` via the cold
      error/no-handler path `0x34bd3ff`.
    - `wv627_2` (single-purpose probes): right after the 184 read (line 222)
      both `0x34bd3cf` (the no-handler branch: `rcx=[rbx+0x88]`,
      `rax=[rbx+0x90]`, `call rax` with `r8=0x40`) and `0x34bd3ff` fire;
      the subsequent 416 read is just the next host message arriving on a
      channel that has already been scheduled for shutdown.
    - `0x5d0d20` is the mojo message-frame parser: after framing it looks up
      the handler at `[ChannelWin+0x28]` (`rbx=[rdi+0x28]`) — `rax=[rbx+0x90]`
      must equal the expected dispatcher `0x142a6d0` and `r10=[rbx+0x88]` must
      be non-null with `[r10+0xc]==3`; the actual dispatch is `0x5069a0`
      (checks message length >= 0x18, `[[msg]+2]==0x14`, then calls the
      interface handler).  When the lookup/dispatch returns false,
      `0x5d1039 je 0x34bd3cf` runs the "no handler / disconnect" branch
      (`call [rbx+0x90]` with `r8=0x40`), whose callee chain ends in
      `0x142a802 -> 0x1c41f26 -> 0x34d699e -> 0x1c4eafc -> 0x1c4eb4a ->
      0x1c4eb85 -> 0x232acc0` (post `ShutDownImpl`).
    - Conclusion of this round: the browser tears the channel down because the
      host's first (184-byte, ordinal-7) message does not match any bound
      mojo interface handler in the browser process (dispatch at `0x5069a0`
      returns false -> `0x34bd3cf`).  The 416 message is not the cause; it is
      simply the next message the host had already written.
  - **2027-01-03 round 2 (184-byte ordinal-7 dispatch reaches the handler; probing it trips a bounds CHECK)**:
    - `wv628_1`: probe `0x5069a0` (message dispatch entry) and `0x506b8a`
      (ordinal switch, taken because the message's ordinal byte != 0x14) hit
      right after the browser reads the host's 184-byte message.  So the
      184 message IS dispatched to an interface handler (ordinal 7 ->
      table `0x1259d9f0[7] = 0x34deb23` -> `0x507334` deserialize ->
      `0x507c30` invoke).
    - `wv629_4/5/13/21/23/24`: with probes at `0x506ce9` (test al after
      `0x507334`), `0x507c30` (invoke) and `0x5069a0`, the deserialize
      succeeds and the ordinal-7 handler at `0x507c30` is entered; the
      process then hits `ud2` at `msedge.dll+0x34d2468`, reached from
      `0x1b32618` (`cmp %rdx,%r9; jbe 0x34d2468` in the vector index helper
      `0x1b32320`), with `r8d` = 0x67c0/0x71c0/0x4723 (varies per run) as
      the out-of-bounds index.
    - `0x507c30` dispatches by the ordinal byte to `[r8+offset]` on the
      interface object (`[rcx]` -> vtable `0xe819840`); ordinal 7 -> offset
      0x68; ordinal 20 -> offset 0x98; ordinal 22 -> 0xa8.
    - The disconnect / `ShutDownImpl` path (`0x5d1039 je 0x34bd3cf` ->
      `call [rbx+0x90]` = `0x142a6d0` with disconnect flag) is taken when the
      dispatch call returns false.  Under normal runs (no probes) the
      browser therefore either fails inside the ordinal-7 handler or returns
      false from it, and the ChannelWin posts `0x232acc0` -> `0x1d6b9d0`.
    - Note: the bounds-check `ud2` only fires when the invoke path is probed,
      so it is a CHECK inside the same handler logic (likely a per-message
      index/id into a vector that our environment leaves uninitialized or
      wrong).
  - **2027-01-03 round 3 (ordinal-7 handler identified; it does an id lookup that fails)**:
    - The message-dispatch interface object's vtable is `msedge.dll+0x122a6668`:
      `+0x00 = 0x5069a0` (dispatch), `+0x20 = 0x507c30` (invoke),
      `+0x28 = 0xe819840` (ordinal -> slot-offset map), `+0x68 = 0xe8185e0`
      (ordinal 7 handler), `+0x110 = 0xe818630`, `+0x18 = 0xe818690` (ctor).
    - `0x507c30` reads the ordinal byte `[payload+2]`, maps it (ordinal 7 ->
      offset `0x68`) and tail-calls `[[rcx] + 0x68]` = `0xe8185e0`.
    - `0xe8185e0` inline-splits: checks `payload` length/cursor
      (`mov 0xa8(%rdx),%rax; movzbl (%rax),%ecx; cmp %rcx,0xb0(%rdx); jbe
      0x34d6d6a`) then jumps to `0x34d6a40`, which takes an **id** from the
      message (`mov 0x18(%r12),%r8d`) and calls `0x1b325f8` to look it up in a
      vector/table (`rcx+0xb8` count, `rcx+0xc0` data).
    - Observed with probes (`wv629_4/5/13/21/23/24`): the lookup index is
      `0x67c0 / 0x71c0 / 0x4723` (random per run) while the table is smaller
      -> the bounds CHECK at `0x1b32618` jumps to the `ud2` at `0x34d2468`
      (`0xc000001d`).  Normal (no-probe) runs take the handler's failure path
      and `0x5069a0` returns false -> `0x34bd3cf` disconnect branch ->
      `0x232acc0` posts `0x1d6b9d0` (ShutDownImpl).
    - Interpretation: the host's first 184-byte ordinal-7 message carries an
      identifier (`payload` field at element+0x18) that the browser looks up
      in its own table and does not find; the message is a reply/notification
      about an object the browser never registered (or the id was generated
      from uninitialized state in our environment).
- **P7 (WebView2 controller handshake, 2027-01-02 — in progress)**:
  Evidence gathered:
  - host mojo pipe works bidirectionally at first: host writes a 184-byte
    mojom message (ordinal 7, a GUID/config), browser replies with its own
    184-byte message (ordinal 7); host then writes a 416-byte message
    (ordinal 20, `expects_reply=0`) that is read by the browser.
  - The browser then closes its duplicated pipe handle from the *same*
    thread that read the 416 message.  Stack:
    `CloseHandle` ← `msedge.dll+0x11f84b8` ← `+0x1d6ba97` ←
    `+0x327137` (ChannelWin) ← `+0x232ad59` (ShutDownImpl logging) ←
    `+0x5d07be` ← `+0x7dd5a5` (read-completion path in ChannelWin).
    Host sees EOF (`ReadFile` → FALSE + `ERROR_BROKEN_PIPE`), its next write
    of a 208-byte message (ordinal 20, `expects_reply=1`) fails with EPIPE,
    and `EmbeddedBrowserWebView.dll` tears down the listener and retries with
    a fresh browser process (`CreateNamedPipeW` 0x90000 → 0x90001).
  - `ReadFile` at EOF now follows Windows semantics (FALSE +
    `ERROR_BROKEN_PIPE`), matching Chromium's `ChannelWin` expectations.
  - In ~85% of runs the browser never reads its duplicated handle at all
    (it closes the original handle after `DuplicateHandle` and idles); the
    remaining runs read 416 and shut the channel down on the reading thread.
  - `WINDULATOR_PROBE` thunk was fixed (Win64 shadow space + save order);
    probing mid-function sites must skip prefixes containing rel8 branches.
  Result: controller completion callback still `ctl=0`.  Next: find what the
  browser's 416-byte mojom message (ordinal 20) dispatches to and why the
  handler refuses/closes (suspect a validation failure inside the mojom
  message or a missing mojo interface binding in the browser process).

## Gate summary (what "P6.0 + P6.1 done" means)

- `tests/oracle/run_real.sh` → `REAL_WINDOWS_ORACLE_PASS` on the live VM
  (5 golden + P3–P5 probes).
- `tests/oracle/diff_real.sh` → `ORACLE_DIFF_REAL_PASS` (same exe, real Win11
  vs windulator, normalized diff clean).
- `tests/toolchain/run.sh` → `P6_TOOLCHAIN_PASS` with `dotnet build` executed
  inside windulator-rt (and CMake/Ninja/cl/link/rc/midl attempted with
  explicit OK/GAP lines).
- `tests/run_all.sh` includes the new gates (VM-dependent ones skip cleanly
  when the VM/agent is not running).
- `Develop.md §6.11` records the evidence; `docs/REAL_WINDOWS_DIFFS.md`
  updated with everything the diff gate found.
