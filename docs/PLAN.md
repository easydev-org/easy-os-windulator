# windulator PLAN

## Approach (inspired by darwulator; smaller than Wine)

darwulator aligns against the Apple SDK `.swiftinterface` + symbol graph and
generates large API surfaces from machine-readable contracts. Windows has an
equivalent machine-readable contract:

* **Win32 metadata** (`microsoft/win32metadata`, shipped as the
  `Microsoft.Windows.SDK.cpp`/`Win32Metadata` NuGet packages) describes every
  public Win32 type, struct, constant, and function (with DLL name, calling
  convention, parameter/return types, and `#if` feature guards). A generator
  can emit Rust `extern "win64"` stubs/tables from it, grouped by DLL.
* **Windows API sets** (`api-ms-win-core-*.dll`, `api-ms-win-*`) form the
  stable import contract. The loader maps API-set names to the implementing
  DLL (e.g. `api-ms-win-core-file-l1-1-0.dll` -> `kernelbase.dll`/`kernel32.dll`).
* **MSVC/UCRT ABI** is documented and stable (x64 calling convention, stack
  layout, `.pdata/.xdata` unwind, `x64` exception handling).

Target: **modern Win64 apps** (built with Visual Studio 2019+/2022+, UCRT,
Win32 metadata), not legacy Win9x/DirectX/MSI/.NET Framework.

### Two compatibility levels (same as darwulator)
* **L1** — rebuildable open-source apps (win32 ports of FOSS: MinGW/MSVC
  builds). Easiest; used for incremental bring-up.
* **L2** — prebuilt binaries built against the real Windows SDK (imports the
  real `kernel32.dll`, `user32.dll`, `api-ms-win-*`, `vcruntime140.dll`,
  `ucrtbase.dll`). Verified with a symbol gate: compile small Win32 clients
  against the real Windows SDK headers/import libs, extract their undefined
  imports with `llvm-nm`/`llvm-readobj`, and require our DLL exports to cover
  them (the Windows analogue of darwulator's `apple_symbol_gate.py`).

## Phases

### Phase 0 — minimal vertical slice (DONE)

> **Superseded priority note**: see "Revised priority" below; the M15-M17
> thin-ABI contract suite comes before further app breadth.
- `windulator-loader`: PE64 parse (DOS/NT/optional header, sections, imports,
  exports, base relocations), map at ImageBase, bind IAT, apply relocations.
- `windulator-rt` (base-linux): map image, install TEB via
  `arch_prctl(ARCH_SET_GS)` (`gs:[0x30]` TEB, `gs:[0x60]` PEB), call entry
  with Microsoft x64 ABI.
- `windulator-kernel32`: GetStdHandle, WriteFile, GetLastError, SetLastError,
  ExitProcess, GetCurrentProcessId/ThreadId, GetTickCount,
  QueryPerformanceCounter, GetSystemTime, GetProcessHeap, HeapAlloc/Free,
  GetCommandLineA, GetProcAddress.
- Test: mingw-w64 `hello.exe` prints `hello windulator` (PHASE0_PASS).

### Phase 1 — ntdll + process/loader surface (DONE for host)

> Status: implemented `msvcrt`/ucrtbase surface, API-set map, kernel32
> file/dir/env/sync/memory/time, WinSock over host sockets, BCrypt, and the
> first L2 app (curl 8.24.0) runs `--version`, `file://` and HTTP.  See
> FINDINGS.md.
- `crates/ntdll`: `NtCreateFile/NtOpenFile/NtReadFile/NtWriteFile/NtClose`,
  `NtQueryInformationProcess/Thread`, `NtAllocateVirtualMemory`/
  `NtProtectVirtualMemory`/`NtFreeVirtualMemory`, `NtQuerySystemTime`,
  `RtlInitUnicodeString`, `RtlAnsiStringToUnicodeString`,
  `RtlLookupFunctionEntry`/`RtlVirtualUnwind`/`RtlUnwindEx` (Win64 SEH),
  `RtlAddVectoredExceptionHandler`.
- PE loader: `LoadLibraryExW`/`GetProcAddress`/`FreeLibrary` for DLLs
  (SxS-free: search order app dir, System32 dir from `windulator` libs).
- TEB/PEB population: `PeB.Ldr` (InMemoryOrder module list), `ProcessParameters`
  (command line, environment), `TlsAlloc/TlsGetValue`.
- API-set mapping table in the loader (`api-ms-win-*.dll` -> real DLL).
- Unwind: parse `.pdata`/`.xdata`, RUNTIME_FUNCTION lookup, virtual unwind.
- Test: a C/C++ Win32 console program using `CreateFileW`/`ReadFile`/
  `WriteFile`/`CreateProcessW`, `GetModuleFileNameW`, `VirtualAlloc`,
  `TlsAlloc`.

### Phase 2 — UCRT & C++ runtime (DONE for host)

> Status: mingw CRT + C++ (`std::string/vector`, throw/catch, RTTI,
> destructors across frames), Win64 SEH tables/unwind (`RtlLookupFunctionEntry`,
> `RtlVirtualUnwind`, `RtlUnwindEx`, `RtlCaptureContext`, `RaiseException`),
> C `__try/__except/__finally` via `__C_specific_handler`, real `CreateThread`
> with per-thread TEB and process-wide TLS, `_beginthreadex`, and a
> symbol gate (`tools/abi/symbol_gate.py`).  See FINDINGS.md.
- UCRT (ucrtbase) functions modern MSVC binaries import: `malloc/free/realloc`,
  `_CxxThrowException`, `__C_specific_handler`, `_initialize_onexit_table`,
  `__stdio_common_vfprintf`, `_wfopen`, `_set_fmode`, `strtoul`, `qsort`,
  `localeconv`, `_beginthreadex`, `_endthreadex`, `_errno`.
- MSVC C++ ABI: `operator new/delete`, `std::exception`, RTTI `type_info`
  vtable, `_CxxThrowException` + SEH catch dispatch.
- `vcruntime140.dll` / `msvcp140.dll` minimal exports (or redirect to our
  Rust implementations via API-set/forwarder mapping).
- Test: MSVC-built "hello world" C++ console exe (prebuilt, L2) runs.

### Phase 3 — kernel32/kernelbase breadth + synchronization
- Files: `CreateFileA/W`, `ReadFile/WriteFile`, `SetFilePointerEx`,
  `GetFileSizeEx`, `DeleteFile`, `MoveFile`, `CreateDirectory`, `FindFirstFile*`,
  `GetFileAttributesEx`, `GetTempPath`, `GetCurrentDirectory`.
- Threads/sync: `CreateThread`, `ExitThread`, `WaitForSingleObject`,
  `WaitForMultipleObjects`, `CreateEvent`, `SetEvent`, `CreateMutex`,
  `InitializeCriticalSection`, `Sleep`, `Interlocked*`, `CreateSemaphore`.
- Memory: `VirtualAlloc/Free/Protect/Query`, `GetSystemInfo`, `GlobalAlloc`.
- Process/env: `GetEnvironmentVariable`, `GetCommandLineW`, `GetStartupInfoW`,
  `GetModuleHandle`, `GetModuleFileName`, `InitializeCriticalSectionAndSpinCount`.
- Time: `GetSystemTimeAsFileTime`, `FileTimeToSystemTime`, `SYSTEMTIME`.
- Console: `ReadConsoleW`, `GetConsoleMode`, `SetConsoleMode`, `WriteConsoleW`.
- Registry: in-memory `RegOpenKeyEx/QueryValueEx/EnumKey/CloseKey` backed by a
  `windulator.reg` file in the app data dir.
- Scope: real thread creation on Linux (pthread) with Win64 ABI trampolines
  and per-thread TEBs (GS base). On easyos, TCB/thread-create syscalls.

### Phase 4 — user32 / gdi32 / comctl32 (windows, drawing, text)
- `user32`: window classes (`RegisterClassExW`, `CreateWindowExW`,
  `DefWindowProcW`), message loop (`GetMessageW`, `DispatchMessageW`,
  `TranslateMessage`, `PostMessageW`, `SendMessageW`, `PeekMessageW`),
  window show/update/size/move, child controls (Edit, Button, Static, ListBox,
  ComboBox, ScrollBar), menus (`CreateMenu`, `AppendMenuW`,
  `TrackPopupMenu`), dialogs (`DialogBoxParamW`, `EndDialog`,
  `GetDlgItemTextW`, `SetDlgItemTextW`), timers (`SetTimer`), carets,
  clipboard (`OpenClipboard`, `SetClipboardData`), cursor, keyboard/mouse
  input (`WM_KEYDOWN`, `WM_CHAR`, `WM_MOUSEMOVE`, ...).
- `gdi32`: `CreateCompatibleDC`, `SelectObject`, `CreateSolidBrush`,
  `CreatePen`, `Rectangle`, `TextOutW`, `DrawTextW`, `BitBlt`, `StretchBlt`,
  `CreateBitmap`, `LoadImageW`, `GetTextExtentPoint32W`, fonts via CoreText
  style shim (parse TTF: reuse andrulator's ttf.rs / darwulator's CoreText).
- `comctl32`/`comdlg32`: common dialogs (`GetOpenFileNameW`), `InitCommonControlsEx`,
  status bar, list-view stub.
- Backend: our software framebuffer (`windulator-rt` writes a PPM / shows in a
  window when X11/Wayland absent; no toolkit dependency in core).
- Test (L1 + L2): a Win32 "hello window" with a button, a menu, and text
  renders to framebuffer and responds to synthetic input.

### Phase 5 — modern app runtime dependencies
- `shell32`/`shlwapi`/`ole32`/`oleaut32`: path functions, `CoInitializeEx`,
  `CoCreateInstance` (our own COM class registry), `SHGetKnownFolderPath`.
- `bcrypt`/`crypt32`: SHA-256/HMAC for apps that verify bundles.
- `ws2_32` (Winsock) -> host sockets on Linux / easyos net syscalls.
- `dwrite` (DirectWrite) -> our text layout (HarfBuzz + FreeType, see
  andrulator's text stack); `d2d1` backend excluded.
- `winhttp`/`wininet` minimal HTTP client.
- Windows API-set forwarders mapped.
- Test: 5 real modern Win32 apps (no GPU) from a corpus (e.g. Notepad-like
  FOSS apps, 7-Zip CLI, curl, PuTTY, etc.).

### Phase 6 — easyos ring-3 integration
- `windinserver`: loads PE in a fresh VSpace from Frame caps, answers
  delegated Win32 syscalls over the easyos message channel, maps TEB/PEB in
  the guest VSpace, uses the kernel's GS-base facility.
- Same tests run under QEMU/easyos and host; byte-for-byte output comparison.

## Non-goals
- 32-bit/WOW64, ARM64, Win9x/Win16, .NET Framework CLR, MSI installer,
  DirectX/D3D, UWP/WinRT, kernel drivers, undocumented kernel internals.
- GPU acceleration (software rasterizer only in the near term).

## Gates (darwulator-style)
1. **API symbol gate** — compile Win32 clients against real Windows SDK import
   libs (x86_64) and require our DLL export tables to cover every undefined
   import. Tracked in `tests/abi/symbol_gate.json`.
2. **Gap baseline** — record every unresolved import from the corpus and
   fail on new gaps.
3. **Layout/ABI gate** — `sizeof`/`offsetof` of Win32 structs and constants
   verified against the real SDK headers (compile a probe with mingw + MSVC
   layouts as a golden).
4. **Behavior E2E** — small Win32 programs compiled against the SDK and our
   headers; output compared to the same program on a real Windows oracle
   (later).


## Revised priority (thin-ABI first, darwulator-style)

After M14 and the CoreCLR GC investigation, the next work is ordered by ABI
"thinness" instead of app breadth.  The Windows analogue of darwulator's
Mach-O + libSystem + ObjC-runtime vertical slice is the **ntdll layer +
SEH/unwind + thread-context + virtual-memory primitives**; everything above
(kernel32, UCRT, user32, .NET) must be a thin wrapper over those contracts.

### M15 — Thin-ABI contract suite (ntdll-level primitives) — DONE (host)
1. **PT-ABI-0 deterministic smoke suite** (`tests/thin/`): small Win64 PE
   probes compiled against the real SDK headers, each printing a fixed token
   and ending in `*_PASS`.  Run in seconds; every thin primitive has a gate.
2. **VM state-machine contract** (`tests/thin/vm.c`):
   - `MEM_RESERVE` -> `VirtualQuery` reports `MEM_RESERVE`, `AllocationBase`
     at 64KB granularity, `RegionSize` to the end of the reservation.
   - `MEM_COMMIT` inside the reservation -> `MEM_COMMIT`, writable; re-commit
     of an already committed page preserves data.
   - `VirtualProtect` returns the previous protection and blocks writes with
     `PAGE_READONLY` (`STATUS_ACCESS_VIOLATION` handled by SEH).
   - `MEM_DECOMMIT` keeps the reservation, faults on access, re-commit yields
     zeroed pages.
   - `MEM_RELEASE` needs the reservation base; range becomes `MEM_FREE`.
   - `MEM_RESET` must not zero/unmap pages synchronously under a concurrent
     GC (keep mapped content).
   - kernel32 `VirtualAlloc/Free/Protect/Query` and ntdll
     `NtAllocateVirtualMemory/NtFreeVirtualMemory/NtProtectVirtualMemory/
     NtQueryVirtualMemory` share one state machine.
3. **SEH/unwind contract** (`tests/thin/unwind.c`):
   - Walk a real stack through prologues with `push nonvol`, `sub rsp`,
     frame register (`rbp`), saved XMM (`xmm6`..`xmm15`), chained unwind info,
     and inside an epilogue; `RtlVirtualUnwind` must restore RSP/RIP and every
     saved nonvolatile register exactly.
   - `RtlRestoreContext` must resume at the restored RIP/RSP with nonvolatile
     and SSE state intact.
4. **Thread-context contract** (`tests/thin/threadctx.c`):
   - A PE thread spinning in a known function is suspended; `GetThreadContext`
     reports RIP inside the PE module and a stack-pointer inside the TEB
     stack bounds.
   - `SetThreadContext` redirects RIP/RSP to a test stub; `ResumeThread`
     executes the stub and the redirected thread can `RtlRestoreContext` its
     original context and continue (the CoreCLR GC-suspension protocol).
   - Suspend/resume redirect storm (500 iterations): no lost wakeup, no stale
     context; verbatim redirect-to-stub + `RtlRestoreContext` protocol works
     (covered in `tests/thin/run.sh`, `storm` probe).

### M16 — ntdll as the root ABI, kernel32 as thin wrappers — IN PROGRESS (VM done, SEH raise done)
- Move the single VM state machine into `crates/win32/src/ntdll.rs`
  (`nt_allocate`, `nt_free`, `nt_protect`, `nt_query`) and make
  `kernel32!VirtualAlloc/Free/Protect/Query` argument/error-code wrappers.
- Move thread suspend/resume/context/event/wait semantics into the same
  layer (threads currently live in `threads.rs` + kernel32 tables):
  `NtSuspendThread`, `NtResumeThread`, `NtGetContextThread`,
  `NtSetContextThread`, `NtWaitForSingleObject`, `NtWaitForMultipleObjects`,
  `NtCreateEvent`, `NtSetEvent`, `NtResetEvent`.
- Keep every existing gate green (308/308 symbol gate, 684/684 L2 imports,
  M1-M14 tests, `tests/dotnet/run.sh`).
- [x] Fix the CoreCLR `0x80131506` GC corruption using the M15 contracts as
  the reproducibility vehicle (thread-context redirect protocol + VM
  semantics).  Root cause: `GetSystemInfo` / `GetProcessAffinityMask`
  reported **1 processor** while guest threads actually ran on all host
  CPUs.  CoreCLR derived its processor count from those APIs and used
  uniprocessor synchronization assumptions under real SMP, so its GC
  occasionally observed a stale GC-mode / thread state and scanned a thread
  that was allocating.  Host CPU count (clamped to 64 for the 64-bit
  affinity mask) is now reported consistently; `t_f.exe` went from ~7-12/30
  failures to 0/60, `tests/dotnet/run.sh` 5/5 and `tests/run_all.sh` 3/3
  consecutive passes.

### M17 — ABI contract generation/gate — IN PROGRESS (gates extended)
- Extend `tools/abi/symbol_gate.py` with signature/layout checks generated
  from Win32 metadata (x64 struct sizes/offsets, calling convention arity).
- Generate `.def`/headers/API-set map from the export tables.
- [x] Gate coverage extended: `layout_gate.py` covers PROCESSOR_NUMBER,
  GROUP_AFFINITY, SLPI/SLPIEX, GROUP_RELATIONSHIP, SYSTEM_INFO fields,
  STARTUPINFO, PROCESS_INFORMATION, UNICODE_STRING, SYSTEMTIME, SRWLOCK/
  CONDITION_VARIABLE/INIT_ONCE; `symbol_gate.py` adds an API-set map contract
  check (no dead contracts) and a .NET host import gate (coreclr/hostfxr/
  hostpolicy, 431/431).
- [x] L2 corpus restored (curl 8.24.0, trurl 0.16.2, jq 1.8.2, BusyBox 1.39,
  ripgrep 14.1.1, 7-Zip 24.09): L2 imports 684/684 covered by the symbol gate,
  `tests/l2/run.sh` passes all apps' functional checks.
- [x] Signature/arity checks from Win32 metadata for the full export table:
  `tools/abi/gen_win32_arity.py` parses `monodis --method` of the official
  `Microsoft.Windows.SDK.Win32Metadata` 71.0.60-preview package
  (`Windows.Win32.winmd`) and snapshots the arity of every exported API into
  `tools/abi/win32_arity.json` (926 exported names / 934 API bindings).
  `symbol_gate.py` parses the Rust `extern "win64" fn` parameter lists and
  export tables (including module-qualified bindings and `global_asm!`
  trampolines) and fails on any wrapper whose parameter count disagrees with
  the metadata: `ARITY MISMATCH: <Api> -> <fn> has [...] params, metadata
  arity [...]`.  85 mismatches were found and all fixed (split shared
  wrappers CompareStringW/Ex, LCMapStringW/Ex, GetStringTypeW/ExW, RtlRaiseException
  vs RaiseException, CreateWaitableTimerW/ExW, FindFirstFileExA/W, per-arity
  COM/LDAP/event/Cert/BCrypt/SCM/COM-dialog/GDI/WinHTTP/Winsock stubs, plus
  InitOnceBeginInitialize/Complete/ExecuteOnce context semantics,
  GetConsoleScreenBufferInfoEx, SetThreadStackGuarantee, etc.).  The gate also
  validates the runtime `--api-set-map` entries against the gate's alias table
  in both directions and that every target DLL has exports.  Negative test:
  injecting a wrong `GetStringTypeW` arity fails the gate.  Thin suite adds a
  `sig` probe exercising the previously-crashing and split signatures
  (`GetStringTypeW` 4 args, CompareStringEx/LCMapStringEx 9 args,
  InitOnce* 4 args + context, FindFirstFileExW 6, GetConsoleScreenBufferInfoEx
  2, GetLogicalProcessorInformationEx 3, SetThreadStackGuarantee 1).

### P0/P2 ABI behavior work (2026-12-28)
- CPU topology: host processor count from online CPU count (capped to one
  64-bit group), `GetCurrentProcessorNumber/Ex` via `sched_getcpu`,
  `GetActiveProcessorCount`, real `GetLogicalProcessorInformation/Ex`
  records (core/package/NUMA/cache/group), process/thread group affinity,
  `SetThreadAffinityMask`, ideal processor queries.
- Synchronization: non-blocking `TryEnterCriticalSection`; real semaphores
  (`CreateSemaphoreA/W/ExW`, `ReleaseSemaphore`, wait decrement, over-release
  error 298); mutex ownership/recursion (`CreateMutexA/W`, `ReleaseMutex`,
  wait acquire); `WaitOnAddress`/`WakeByAddressSingle/All` with compare under
  lock; `CopyContext(dst, mask, src)`; thread exit codes.
- Misc: `IsProcessorFeaturePresent` via CPUID; `GlobalFree`/`LocalFree` really
  free, `GlobalSize` reads the heap header; `GetFinalPathNameByHandleW` from
  `/proc/self/fd`; `GetDiskFreeSpaceExW` via `statvfs`; `SetFileTime` via
  `futimens`; `CreateHardLinkW` via `hard_link`; `GetProcessTimes`/
  `GetThreadTimes`; `SetEnvironmentVariableA/W`; per-thread priority;
  `FindFirstFileW` failure returns `INVALID_HANDLE_VALUE`;
  `RemoveDirectoryW`/`SetFileAttributesW` drive-letter path mapping;
  `OpenEventW` named event lookup; `shcore.dll` DPI exports; UCRT
  `_wremove`/`_wrename`; ntdll `NtWaitForMultipleObjects`/`NtContinue`.
- Thin suite (`tests/thin/run.sh`) adds `sync` (critical section try,
  semaphore, WaitOnAddress, CPU topology, LPIE group, CopyContext, OpenEvent)
  and `thr2` (thread exit code) probes.
- Evidence: `t_f.exe` 0/30 failures; `tests/dotnet/run.sh` 3/3;
  `tests/l2/run.sh` L2_APPS_PASS; `tests/thin/run.sh`
  PHASE_M15_THIN_ABI_PASS; symbol gate 308/308 SDK + 684/684 L2 + 431/431
  .NET host; layout gate LAYOUT_GATE_PASS; `tests/run_all.sh` 25 passed,
  2 skipped (easyos), 0 failed.

### M15 evidence (2026-12-28)
- `tests/thin/run.sh` → `PHASE_M15_THIN_ABI_PASS`: VM state machine
  (RESERVE/COMMIT/re-commit preserves data/PROTECT old value/transaction/
  DECOMMIT zero on re-commit/RELEASE/MEM_RESET/SZ comparison), ntdll VM entry
  points (`NtAllocateVirtualMemory/NtProtectVirtualMemory/NtQueryVirtualMemory/
  NtFreeVirtualMemory`), RtlVirtualUnwind stack walk (5 frames), thread
  suspend/GetThreadContext/SetThreadContext redirect+RtlRestoreContext,
  CONTEXT/MEMORY_BASIC_INFORMATION/EXCEPTION_RECORD/RUNTIME_FUNCTION layout
  and RtlCaptureContext/RtlLookupFunctionEntry.
- `ntdll.rs` now holds the single VM state machine
  (`nt_allocate/nt_free/nt_protect/nt_query`) used by kernel32 wrappers;
  `ntdll` exports `NtQueryVirtualMemory`, `NtReadVirtualMemory`,
  `NtWriteVirtualMemory`, `NtRaiseException`, `RtlRaiseException`, plus thin
  thread/event/wait entry points (`NtSuspendThread`, `NtResumeThread`,
  `NtGetContextThread`, `NtSetContextThread`, `NtWaitForSingleObject`,
  `NtCreateEvent`, `NtSetEvent`, `NtResetEvent`); the thin suite covers all of
  them (`ntthr`, `rwvm` probes).
- `tests/thin/run.sh` also includes a 500-cycle suspend -> GetThreadContext ->
  SetThreadContext(redirect to stub) -> ResumeThread -> RtlRestoreContext
  storm (`storm` probe), mirroring CoreCLR's GC thread-redirect protocol; it
  passes repeatedly (observed 5/5).
- `tests/run_all.sh`: 23 passed, 3 skipped, 0 failed (with thin suite);
  `tests/dotnet/run.sh` 10-run sample: 8 pass / 2 fail (the known M14
  intermittent GC issue, unrelated to VM changes).

## Milestone status (host / base-linux)

| Milestone | Status | Evidence |
|---|---|---|
| M1 — real DLL loading, PEB/Ldr, MSVC CRT | done | `tests/dll` (LoadLibrary + GetProcAddress name/ordinal + DllMain + PEB->Ldr), `tests/l2` jq 1.8.2 (MSVC UCRT binary), **7-Zip 24.09 runs fully**: `i`/`t`/`l`/`x` commands, extracts real .7z archives (MSVC C++ EH personality `__CxxFrameHandler`/`__CxxFrameHandler3` implemented) |
| M2 — UCRT/vcruntime/api-set surface + symbol gate | done | `tools/abi/symbol_gate.py` 308/308 SDK probe imports covered; ucrtbase/msvcrt 300+ exports incl. math, wide stdio, time, fs, console; L2 corpus (curl, trurl, jq, BusyBox, 7-Zip) 684/684 imports covered |
| M3 — NT executive: objects/wait/threads/I/O/console | done (host) | per-thread TEB+GS, waitable events/mutex/semaphore/thread handles, auto-reset events, pipes, `CreatePipe`, volume/console stubs, `pthread_exit` thread exit, `_beginthreadex`, BusyBox 1.39 runs echo/cat/wc/grep/ls/uname/uptime, curl+jq+BusyBox |
| M4 — registry, token, crypto, shell32/COM/winhttp | done (host) | registry persistence (`$WINDULATOR_REGISTRY`), advapi32 token/crypto/security (CryptAcquireContextA/CryptGenRandom/OpenProcessToken/GetUserNameA), BCrypt SHA-256, shell32/shlwapi/ole32/version/winhttp tables, `tests/registry` |
| M5 — win32k + user32/gdi32/comctl32/comdlg32 | done (host, headless) | `crates/win32/src/win32k.rs`: window classes, top-level/child windows, message queue GetMessage/PeekMessage/Send/Post, timers/menus/clipboard, GDI DCs + software rasterizer + 8x8 font, BitBlt/StretchBlt, PPM framebuffer + synthetic input script; `tests/gui` button click/menu/timer/paint, PPM frame verified (text/rect/button rendered) |
| M6 — shell/desktop components + easyos bridge | done (host shell + easyos ring-3 desktop guest + host/easyos byte-for-byte matrix) | `crates/desktop`: .lnk parser/writer, .wapp bundles, file associations, known folders, `C:\\Windows` layout, Start Menu, `windesktop` shell/tools (desktop renderer, explorer/regedit/taskmgr/services/settings/dialogs), shared no_std manifest; `advapi32` SCM (services); `comdlg32` Open/Save dialog; `tests/desktop`, `tests/services`, `tests/easyos` (QEMU/KVM ring-3 `windesktop_guest` manifest matches host byte-for-byte: EASYOS_WINDESKTOP_MATRIX_PASS) |
| M8 — hardware exceptions, ntdll, resources, TLS, mappings, OVERLAPPED | done (host) | host signal→NT status (`tests/exceptions`), real ntdll `Nt*`/`Rtl*` (`tests/ntdll`), PE `.rsrc` + `LoadString/LoadIcon/LoadBitmap` and PE TLS callbacks + `__declspec(thread)` (`tests/rsrc_tls`), real file mappings + OVERLAPPED positioned I/O (`tests/mapping`) |
| M9 — UCRT/C++ runtime breadth | done (host) | converters `_strtoi64/_itoa_s/_itow_s`, secure `_s` strings, env/cwd/access/stat/find, path split/make, ctype/math, C++ runtime helpers, CRT locale init before guest entry; `tests/ucrt` |
| M10 — networking & COM | done (host) | real WinHTTP client over host sockets (`tests/winhttp`), real COM runtime with class-object registry + `IUnknown`/`IClassFactory` + `CoTaskMem*`/GUID (`tests/com`) |
| M11 — win32k/GDI/fonts/controls | done (host, headless) | pure-Rust TrueType parser/rasterizer used by GDI text, real bitmap/DIB objects + `SelectObject` pixel sync + `GetDIBits` + `BitBlt` ROPs; `tests/gdi` |
| M12 — shell layer | done (host) | real shell32/shlwapi/version (`PathCombine/PathFileExists/PathRemoveFileSpec/PathCanonicalize/...`, `SHGetKnownFolderPath/SHGetFolderPathW/SHCreateDirectoryExW/SHFileOperationW/ShellExecuteExW/CommandLineToArgvW`, `GetFileVersionInfoW/VerQueryValueW` reading RT_VERSION); `tests/shell` |

## M7 — process model & Host abstraction (done for host)

- [x] Object manager basics: real `CloseHandle` (fd/sync/process) and
      `DuplicateHandle` (dup(2) for files/pipes).
- [x] Real `CreateProcessA/W`: spawns `windulator-rt <exe> [args...]` as a
      host child, `STARTUPINFO` std-handle redirection (`STARTF_USESTDHANDLES`),
      ANSI/UTF-16 environment blocks, working directory, `PROCESS_INFORMATION`.
- [x] Process handles: `WaitForSingleObject(s)` polls `try_wait`,
      `GetExitCodeProcess`, `GetProcessId`, `OpenProcess`, `TerminateProcess`.
- [x] `GetStartupInfoW` reports the current std handles; `tests/proc` (Win32
      parent spawns a child through a pipe, inherits env, reads output, exit
      code, `DuplicateHandle`; also launches BusyBox).
- [x] `Host` trait extraction (`windulator_loader::Host` + `map_image_with`; base-linux `LinuxHost`, easyos server maps Frames directly).
- [x] Handle metadata table: `SetHandleInformation`/`GetHandleInformation`, `SECURITY_ATTRIBUTES.bInheritHandle`, `DuplicateHandle` inherit flag, `CloseHandle` cleanup; `tests/handles`.
- [x] Blocking waits: condvar + generation hub; pure sync/event/thread waits block until `SetEvent`/thread-finish wakes them, process handles poll (8 ms bound).
- [x] `CreateProcess` inherits all inheritable file/pipe handles beyond the std handles (fd table + `$WINDULATOR_INHERITED_HANDLES`); Job objects (`CreateJobObjectA/W`, `OpenJobObjectW`, `AssignProcessToJobObject`, `TerminateJobObject`, `IsProcessInJob`, `Query/SetInformationJobObject`).

## M8 — hardware exceptions & ntdll surface (done for host)

- [x] Hardware faults mapped to NT exceptions on base-linux: SIGSEGV ->
      STATUS_ACCESS_VIOLATION (0xC0000005, params [access, address]),
      SIGFPE -> STATUS_INTEGER_DIVIDE_BY_ZERO (0xC0000094),
      SIGILL -> STATUS_ILLEGAL_INSTRUCTION (0xC000001D),
      SIGTRAP/int3 -> STATUS_BREAKPOINT (0x80000003), SIGBUS -> AV.
- [x] Vectored exception handlers run first (AddVectoredExceptionHandler /
      RemoveVectoredExceptionHandler / RtlAddVectoredExceptionHandler),
      can continue execution by fixing the faulting CONTEXT.
- [x] `RtlRaiseException` exported alongside `RaiseException`.
- [x] `tests/exceptions` covers real CPU faults caught by `__try/__except`,
      filters inspecting ExceptionRecord params, and vectored continue.
- [x] Real ntdll surface (`crates/win32/src/ntdll.rs`): NtCreateFile/NtOpenFile/
      NtReadFile/NtWriteFile/NtClose/NtQueryInformationFile/NtSetInformationFile,
      NtAllocateVirtualMemory/NtFreeVirtualMemory/NtProtectVirtualMemory,
      NtQueryInformationProcess/Thread, NtQuerySystemTime/NtQueryPerformanceCounter,
      NtDelayExecution/NtYieldExecution, NtTerminateProcess,
      RtlInitUnicodeString/RtlInitAnsiString/RtlAnsiStringToUnicodeString/
      RtlUnicodeStringToAnsiString/RtlFreeUnicodeString/RtlNtStatusToDosError/
      RtlGetVersion/RtlZeroMemory/RtlCopyMemory/RtlMoveMemory/RtlEqualMemory/
      RtlCompareMemory/RtlCaptureStackBackTrace/NtCurrentTeb/RtlGetCurrentPeb;
      `tests/ntdll`.
- [x] PE `.rsrc` resource directory parser (`crates/win32/src/rsrc.rs`):
      FindResourceA/W/Ex, LoadResource, LockResource, SizeofResource,
      LoadStringA/W, LoadIconA/W, LoadCursorA/W, LoadBitmapA/W, LoadMenuA/W,
      LoadImageA/W; `tests/rsrc_tls` (windres STRINGTABLE/ICON/BITMAP).
- [x] PE TLS directory (`crates/win32/src/tls.rs`): TLS image registration,
      `_tls_index`, TLS callbacks at process attach/detach and thread
      attach, per-thread TLS block at TEB+0x58 (`__declspec(thread)`).
- [x] Real file mappings: `CreateFileMappingA/W`, `OpenFileMappingA/W`,
      `MapViewOfFile`, `MapViewOfFileEx`, `UnmapViewOfFile` (file-backed
      MAP_SHARED write-through, named anonymous shared mappings, pagefile
      backing); `tests/mapping`.
- [x] OVERLAPPED I/O: positioned ReadFile/WriteFile (`pread`/`pwrite`),
      completion event signalling, `GetOverlappedResult` (status/bytes/wait),
      `CancelIoEx`; covered in `tests/mapping`.

## M9 — UCRT & C++ runtime breadth (done for host)

- [x] Integer/wide conversions: `_strtoi64/_strtoui64/_atoi64/_wcstoi64/
      _wcstoui64/_wtoi/_wtol/_wtoi64/wcstol/wcstoul/wcstoll/wcstoull/wcstod/
      _wtof`, `_itoa_s/_ltoa_s/_ultoa_s/_i64toa_s/_ui64toa_s` and wide forms.
- [x] Secure string functions: `strcpy_s/strcat_s/strncat_s/strnlen_s/
      memcpy_s/memmove_s/memset_s/wcscat_s/wcsncat_s/wcsnlen_s` (+ underscore
      aliases), wide string/memory helpers (`wmemcpy/wmemset/wcscspn/...`).
- [x] Environment/cwd/fs: `getenv_s/_dupenv_s/_wgetenv_s/_wdupenv_s/_wgetenv/
      _putenv_s/_wputenv_s/_getcwd/_wgetcwd/_access/_waccess/_chmod/_wfullpath/
      _wstat64/_stat64i32/_fstat64i32/_wfindfirst64i32/_findfirst64`.
- [x] Path split/make (`_splitpath_s/_makepath_s` + wide), ctype/math helpers
      (`islower/isprint/ispunct/iscntrl/isgraph/isblank/iswalpha/iswdigit/
      iswspace/towlower/towupper/_isctype/_isnan/_finite/_controlfp_s`),
      CRT error/abort helpers, `__std_exception_copy/destroy/terminate`,
      `__current_exception(_context)`, `__uncaught_exceptions`, `_Xlength_error`,
      `_Xout_of_range`, `_fopen_s/_wfopen_s`, `_strdate_s/_strtime_s`,
      locale helpers, `_sprintf_s/_snprintf_s` varargs trampolines.
- [x] CRT `init()` (locale tables, argv/env) runs before guest code including
      TLS callbacks.
- [x] `tests/ucrt` E2E.

## M10 — networking & COM (done for host)

- [x] Real WinHTTP client over host TCP (`crates/win32/src/winhttp.rs`):
      `WinHttpOpen/Connect/OpenRequest/AddRequestHeaders/SendRequest/WriteData/
      ReceiveResponse/ReadData/QueryHeaders/QueryDataAvailable/SetOption/
      CloseHandle/CrackUrl`; HTTP status/headers/body, POST bodies, chunked
      decoding, 404 handling.
- [x] Real COM runtime (`crates/win32/src/com.rs`): `CoInitialize(Ex)/
      CoUninitialize`, `CoRegisterClassObject/CoRevokeClassObject/
      CoGetClassObject/CoCreateInstance`, `IClassFactory` creation,
      `IUnknown` QueryInterface/AddRef/Release, `CoTaskMemAlloc/Free/Realloc`,
      `CLSIDFromString/IIDFromString/StringFromGUID2/CoCreateGuid`.
- [x] `tests/winhttp` (loopback HTTP server) and `tests/com` E2E.

## M11 — win32k / GDI / fonts / controls (done for host)

- [x] Pure-Rust TrueType parser/rasterizer (`crates/win32/src/font.rs`):
      sfnt table parsing, cmap formats 4/12, simple + composite `glyf`
      outlines, quadratic curve flattening, 4x supersampled coverage,
      system font discovery (`WINDULATOR_FONT`, DejaVu/Liberation/FreeSans).
- [x] GDI text (`TextOutW`, `DrawTextW`, `GetTextExtentPoint32W`) uses the
      TrueType rasterizer with the built-in 8x8 font as fallback.
- [x] Real GDI bitmap objects: `CreateCompatibleBitmap`, `CreateBitmap`,
      `CreateDIBSection` (writable 32bpp pixel buffer, top-down/bottom-up),
      `SelectObject` pixel sync to/from the DC, `GetDIBits` readback,
      `BitBlt` SRCCOPY/SRCINVERT/WHITENESS/BLACKNESS, `StretchBlt`, and
      user32 `FillRect`/`GetDIBits` aliases.
- [x] `tests/gdi` E2E.

## M12 — shell layer (done for host)

- [x] Real `shlwapi` (`crates/win32/src/shell.rs`): `PathCombineW/A`,
      `PathFileExistsW/A`, `PathIsDirectoryW`, `PathRemoveFileSpecW/A`,
      `PathFindFileNameW`, `PathFindExtensionW`, `PathRenameExtensionW`,
      `PathAddBackslashW`, `PathRemoveBackslashW`, `PathCanonicalizeW`,
      `PathAppendW`, `PathIsRelativeA/W`, `PathStripToRootW`, `PathStripPathW`,
      `CharLowerW/A`, `CharUpperW/A`, `StrStrIW`, `StrCmpIW`, `StrCmpNIW`.
- [x] Real `shell32`: `SHGetFolderPathW`, `SHGetSpecialFolderPathW`,
      `SHGetKnownFolderPath`, `ShellExecuteExW`, `ShellExecuteW/A`,
      `SHCreateDirectoryExW`, `SHFileOperationW` (FO_COPY/MOVE/DELETE/RENAME
      over the host filesystem), `CommandLineToArgvW`, `IsUserAnAdmin`.
- [x] Real `version.dll`: `GetFileVersionInfoSizeW/A`, `GetFileVersionInfoW/A`,
      `VerQueryValueW/A` parsing the PE `RT_VERSION` resource
      (`VS_FIXEDFILEINFO` root + `StringFileInfo`/`VarFileInfo` blocks,
      tolerant of tightly packed children).
- [x] `tests/shell` E2E (path helpers, known folders, SHFileOperation,
      CommandLineToArgvW, VS_VERSION_INFO readback, ShellExecuteW launching a
      real PE child).

## M13 — easyos full backend (done for the matrix)

- [x] `windulator-loader` is `no_std` + `alloc` (default `std` feature adds the
      base-linux `LinuxHost`); the parser and the `Host`-driven mapper
      (`map_image_with`) run unchanged on the easyos ring-3 server.
- [x] `Host` trait covers guest virtual addresses, dual mapping
      (`alloc`/`writable`/`protect`/`resolve`/`missing`): `LinuxHost` maps
      anonymous pages with `mmap`, the easyos server's `EasyHost` retypes
      Frames from the boot Untyped and maps each page into its scratch window
      (writable) and into a fresh guest VSpace (PE ImageBase).
- [x] `tests/easyos/windinserver.rs` rewritten on top of the shared loader:
      runs **two** real Win64 PE64 guests (`hello.exe`, `hello2.exe`, exit
      code 7) in one boot, each in a fresh VSpace/TCB, capturing stdout
      through the shared output page.
- [x] `tests/easyos/run_windinserver.sh` regenerates the embedded guests +
      Win64 stub page and compares the easyos output with host
      `windulator-rt` byte-for-byte: `EASYOS_WINDINSERVER_MATRIX_PASS`.
- [ ] Full Win32 DLL set inside the easyos server (the server currently
      provides the Win64 stub page for GetStdHandle/WriteFile; a full guest
      matrix would embed the Rust DLL implementations or delegate over IPC).
- [ ] easyos filesystem / console / process services (FsSession, child
      processes, network) for real applications.

## M14 — real GUI applications (in progress)

- [x] `7zFM.exe` (7-Zip File Manager, x64 MSVC) starts, creates its main window
      (`7-Zip`, 800x540 with toolbar + panel children), runs its message loop
      and renders the window into the software framebuffer (43.9% of the
      frame; `tests/gui_app`, `PHASE_M12_GUI_APP_PASS`).
- [x] `user32` menu model (`Get/Set/InsertMenuItemW`, `Enable/CheckMenuItem`,
      `CheckMenuRadioItem`, `RemoveMenu`, `GetSubMenu`, `GetMenuItemCount`,
      `DrawMenuBar`, `GetSystemMenu`), window helpers (`GetParent`/`SetParent`,
      `ScreenToClient`/`ClientToScreen`, `Get/SetWindowLongPtrW`,
      `GetWindowTextLengthW`, `Get/SetWindowPlacement`, `IsIconic`,
      `IsWindowEnabled`, `Get/SetCursorPos`, `MapVirtualKeyW`,
      `MonitorFromWindow`/`GetMonitorInfoA`, `EnumDisplayMonitors`,
      `WindowFromPoint`, `ChildWindowFromPointEx`, `GetClassInfoW`,
      `CallWindowProcW`, `RegisterClipboardFormatW`, `DestroyIcon`),
      `comctl32` (`ImageList_*`, `CreateToolbarEx`, `CreateStatusWindowW`,
      `PropertySheetW`), `ole32` (`OleInitialize/OleUninitialize`,
      `RegisterDragDrop/RevokeDragDrop/DoDragDrop`, `ReleaseStgMedium`).
- [x] Headless window semantics: `CW_USEDEFAULT` placement, `SWP_SHOWWINDOW`,
      `WINDOWPLACEMENT.showCmd`, `GetStartupInfoA/W` `wShowWindow`,
      `SHGetFileInfoW` fields, `CoTaskMemAlloc`/`Free` allocator consistency.
- [x] `ripgrep 14.1.1` (Rust MSVC binary): runs default mmap mode, `--no-mmap`
      and stdin search; verified `--version`, line-numbered/regex/count output
      and stdin filtering (`tests/l2`, part of `L2_APPS_PASS`). Required real
      `HeapAlloc/ReAlloc/Size/Free`, `NtReadFile/NtWriteFile` handle bridges,
      `ProcessPrng` (bcryptprimitives), `CompareString/LCMapString/GetStringType`,
      `CreateWaitableTimerExW/SetWaitableTimer`, environment strings,
      `IsDebuggerPresent/EncodePointer`, `GetComputerNameExW`, `FindFirstFileExW`,
      `GetModuleHandleExW`, `GetFinalPathNameByHandleW`, `ReadFileEx/WriteFileEx`,
      ProcThreadAttribute, `WaitOnAddress/WakeByAddress*`, real
      `GetFileInformationByHandle(Ex)`, file-backed `MapViewOfFile` fallback
      copy, `GetFullPathNameW` arg order, `CreateFileW` `INVALID_HANDLE_VALUE`/
      `OPEN_EXISTING` semantics, `GetConsoleMode` on pipes.
- [x] `.NET 8` Win64 app (`tests/dotnet/run.sh`, `DOTNET_E2E_PASS`): a real
      self-contained .NET 8 console app (`hello.exe` built with the .NET SDK
      win-x64) runs through `hostfxr.dll` -> `hostpolicy.dll` -> `coreclr.dll`
      to JIT-compiled managed code and prints `hello dotnet on windulator`,
      `squares=1,4,9,16,25` and `args=...` (exit code 0), with both the real
      ICU globalization path and `DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1`.
      Required fixes along the way: PE DIR64 relocation; full-path
      `LoadLibraryExW`/`GetModuleHandleExW`; drive-qualified
      `GetModuleFileNameW` (`C:\...`) and matching DLL search-path
      normalization; `\\?\` extended paths; dynamic TLS slot extension;
      C++ SEH `STATUS_UNWIND_CONSOLIDATE`/rethrow/CHAININFO semantics;
      lazy 256GB GC heap reservations with per-page commit; named events
      (`CreateEventW`/`OpenEventW`); real SRWLock/ConditionVariable/InitOnce/
      CriticalSection blocking primitives; 64KB `VirtualAlloc`/
      `NtAllocateVirtualMemory` granularity; flat mapping of IL-only PE32
      managed assemblies; `RtlInstallFunctionTableCallback` for JIT unwind
      info; `icu.dll` Win64->SysV ABI bridge to host libicuuc/libicui18n;
      kernel32/advapi32 breadth (`GetUserPreferredUILanguages`,
      `GetSystemTimePreciseAsFileTime`, `GetTempPath2W`,
      `GetCurrentPackageId`, `EventSetInformation`, `RoInitialize`,
      `GetLocaleInfoEx` locale values).  Managed exception dispatch works:
      real 8-arg `RtlVirtualUnwind` with `EstablisherFrame` output,
      `RtlLookupFunctionEntry` `ImageBase` out param, JIT code-heap
      personality at `base+0` (zero handler RVA in dynamic tables), real
      `RtlUnwind` thunk starting from the throw-site context, `CONTEXT`
      16-byte alignment for `fxrstor`, `LocateXStateFeature` NULL when no
      XSTATE, and resuming the frame walk at the owning guest frame when a
      rethrow/nested throw escapes a handler invoked on the host stack.
      `tests/dotnet/run.sh` additionally swaps in `tests/dotnet/throwtest.il`
      (prebuilt `throwtest.dll`) covering recursion, loops, nested
      try/finally + catch, rethrow, throw-inside-catch and filter clauses.
      Further managed breadth verified with C# apps: custom exceptions and
      inner exceptions, `using`/IDisposable, generics, iterators (`yield`),
      lambdas/delegates, `List`/`Dictionary`/LINQ, `StringBuilder`,
      `DateTime` formatting (needs `GetCalendarInfoEx`/
      `EnumCalendarInfoExEx` and full en-US `GetLocaleInfoEx` table incl.
      `LOCALE_RETURN_NUMBER`), `Thread`, `GC.Collect`, `string.Format`;
      `Task.Run`/`ThreadPool` need real I/O completion ports
      (`CreateIoCompletionPort`/`GetQueuedCompletionStatus(Ex)`/
      `PostQueuedCompletionStatus`) and per-thread TEB stack bounds.
      `GC.Collect` after `Task.Run` needs real cross-thread suspension:
      signal-based `SuspendThread`/`ResumeThread` with ucontext register
      capture, `GetThreadContext`/`SetThreadContext` (including
      `CONTEXT_EXCEPTION_REPORTING` so CoreCLR redirects threads at GC
      suspension and guest-frame recovery through libgcc's DWARF unwinder),
      plus `InitializeContext`/`InitializeContext2` buffer-size semantics
      used by CoreCLR's OS-context allocation. `RtlVirtualUnwind` must leave
      pre-filled `KNONVOLATILE_CONTEXT_POINTERS` slots intact (only
      overwriting saved registers) or the GC turns register roots into NULL
      and fails fast with `0x80131506`. This compat program is included as
      `tests/dotnet/compat.dll` and checked by `tests/dotnet/run.sh`.
- [ ] Full common controls (list-view/tree-view rendering, real toolbar
      bitmaps, property sheet pages), real file dialogs, keyboard/mouse input
      into controls, real `7zFM` interaction (open archive via GUI).
- [ ] easyos backend for GUI apps (display/input service + Win32 DLLs).

### P0-P5 completion (2026-12-28, base-linux host)

P0 (MSVC C++ runtime) — done:
- `crates/win32/src/msvcp.rs` implements `msvcp140.dll`/`concrt140.dll`
  surfaces in Rust: `ios_base`/`basic_ios`/`basic_streambuf`/`basic_ostream`/
  `basic_istream`/`basic_iostream`, `cout`/`cerr`/`clog`/`cin` console objects,
  int/uint/float/pointer/bool formatting with width/fill/base/flags, `operator>>`
  numeric/bool parse, getline/read/gcount/peek, `setw`/`setdecimal` etc.
  manipulators, locale facet lookup (`_Locimp`/`facet` id tables),
  `_Mtx_*`/`_Cnd_*`/`_Thrd_*`/`_Query_perf_*` thread ABI on our real Win32
  threads, exception throw helpers; all 1515 `msvcp140` and 291 `concrt140`
  export names bound (real impls or generic fallback). Fixed `__std_exception_data`
  layout (`{const char*, bool}`), `_beginthreadex` Win64 bridge, `GetTempPathA/W`
  and `GetFullPathNameA` argument order, `__declspec(thread)` TLS, and a
  lost-wakeup hang in `wait_notified` (bounded poll).
- Gate: `tests/cpp_msvc/run.sh` (clang-cl /MT + /MD: STL containers, iostream,
  stringstream, threads/mutex/condition_variable, exceptions, filesystem, TLS,
  50+20 stress runs); `MSVC_CPP_PASS`.

P1 (metadata-driven export surface) — done:
- `tools/abi/win32_surface.txt` (18,265 exports from 55 mingw-w64 import
  libraries) merged into `windulator_win32::symbol_tables()`; real impls take
  precedence, missing names get unique `autostub` thunks
  (`WINDULATOR_VERBOSE=1` logs `AUTO-STUB dll!name`,
  `WINDULATOR_AUTOSTUB_STRICT=1` exits 86).
- `tools/abi/surface_gate.py` verifies all 55 DLLs / 18,265 symbols are present;
  `tests/autostub/run.sh` verifies strict mode failure on `user32!MessageBeep`
  and zero hits for `hello.exe`; wired into `tests/abi/run.sh` and
  `tests/run_all.sh` (`AUTOSTUB_GATE_PASS`).
- Synthetic DLL handles in `GetModuleHandle`/`GetProcAddress` are unique per DLL
  and resolve against that DLL's table first.

P2 (Windows behavior oracle + L2 corpus) — done:
- Wine 10 installed as a reference oracle only (no vendored code/runtime dep).
  `tests/oracle/{probe.c,probe2.c,run.sh}` compare 45 deterministic behavioral
  lines (paths, files, locale/date/time, env, sync objects/threads, strings,
  console, registry, semaphores/mutex, FindFirst/Next, temp file/atoms,
  FormatMessage) between windulator and Wine: `ORACLE_WINE_PASS`.
- L2 corpus restored and passing: curl 8.24, trurl, jq 1.8.2, BusyBox, ripgrep
  14.1.1, 7-Zip 24.09, plus new modern MSVC C++ app **SQLite 3.50** (MSVC /MD
  amalgamation build with `_msize` heap calls + official win-x64 CLI; SQL
  create/insert/select/group_concat/tables assertions) and modern mingw SQLite
  3.50 (`L2_APPS_PASS`). Proper quoted `GetCommandLineW/A` reconstruction added
  so CRT re-parsing sees original argv.

P3 (GUI/desktop stack) — done:
- `win32k`: real state+messages for ListView (insert/get/set text, state,
  selected count/next, columns, delete, ensure-visible), TreeView (insert/get/
  delete/expand/select/count/next), Toolbar (add buttons/state), StatusBar
  (set text/parts), ProgressBar (range/pos), Tab control (insert/count/cur-sel/
  get item), Button check, Edit text; controls render into the framebuffer
  (headers, selection highlight, buttons, progress fill, tabs, status parts).
- `CreateFontIndirectW`/`CreateFontW`, `GetDlgItemTextA`, `SetDefaultDllDirectories`/
  `AddDllDirectory`. 7zFM opens and renders (`PHASE_M12_GUI_APP_PASS`).
- Gate: `tests/gui_controls/run.sh` (`PHASE_GUI_CONTROLS_PASS`, 151 framebuffer
  colors) + `tests/gui_app/run.sh` (`PHASE_M12_GUI_APP_PASS`): 7zFM now builds
  its full hierarchy (toolbar 7 buttons, panel, `syslistview32` with 18 columns
  and 4 items, rebar + second toolbar + comboboxex, status bar with 4 parts)
  through real `WM_NCCREATE`/`WM_CREATE` with `CREATESTRUCTW`, `WM_SIZE` after
  `SetWindowPos`, `WM_PAINT` delivery after `InvalidateRect`, virtual-list text
  via `LVN_GETDISPINFOW`, selection via `LVN_ITEMCHANGED`, toolbar click
  hit-testing.  Opening `/tmp/arch/demo.zip` on the command line populates
  `a.txt`/`b.txt` (257 framebuffer colors, 561k dark text pixels), and synthetic
  `click:140,203` selects a row (`lv_sel=1`).
- `win32k` was split into `win32k/{mod,gdi,controls}.rs` (1805/555/677 lines);
  `symbol_gate` parses all submodules. Contract tests: `tests/gui_controls`,
  `tests/gui`, `tests/gdi`, `tests/gui_app`.
- Known remaining limit: triggering Archive→Open through the toolbar/menu path
  (file-dialog route while an archive is loaded) still reports "Progress Error";
  command-line archive open and in-window selection/render are covered.

P4 (system framework breadth) — done:
- BCrypt: SHA-256, HMAC-SHA256 keyed hashes, AES-256-CBC encrypt/decrypt with
  PKCS#7 padding and `ChainingMode` property, symmetric key objects,
  `BCryptHash`, RNG. Crypt32: `CryptBinaryToStringA/W` (BASE64/HEX) +
  `CryptStringToBinaryA/W`. Advapi32: fixed `CryptGenRandom` argument order
  (hProv, dwLen, pbBuffer), registry DWORD A/W values, `RegCreateKeyExA`/
  `RegDeleteKeyA`, `GetUserNameA/W`.
- Gate: `tests/framework/run.sh` (`PHASE_FRAMEWORK_PASS`).

P5 (stabilization/fuzz/perf) — done:
- `tests/fuzz/fuzz.py` (120 malformed PE64 mutants: headers, truncation,
  section count, data directories, bit flips): no panic/hang (`FUZZ_PE_PASS`).
- `tests/leak/run.sh`: 3x400 event/thread/heap create-destroy loops
  (`LEAK_GATE_PASS`).
- `tests/perf/run.sh`: startup baselines (hello ~22-32 ms, jq -n ~32 ms,
  budgets 1500/2500 ms): `PERF_GATE_PASS`.

Final host gate (`tests/run_all.sh`): 32 passed, 3 skipped (easyos x2, .NET app
not present in this environment), 0 failed. Symbol gate: SDK 308/308, L2
684/684, metadata arity 976; layout gate PASS; surface gate 55 DLLs/18,265
exports PASS; thin ABI PASS.

Remaining follow-ups (not blocking P0-P5): .NET app re-download for dotnet gate,
easyos backend (deferred per instruction), deeper GUI interaction (keyboard/
mouse routing into real controls, bitmap toolbar, property sheets, file dialogs),
WinHTTP HTTPS, COM object breadth.

### P6 dialog manager + real Windows 11 oracle (2026-12-29, base-linux host)

- Dialog manager (`crates/win32/src/win32k/dialog.rs`): parses classic
  `DLGTEMPLATE` and `DLGTEMPLATEEX` from `RT_DIALOG` resources
  (`rsrc::dialog_template`) or in-memory templates; creates a real `#32770`
  dialog window plus its child controls (button/edit/static/progress/listview,
  dialog units -> pixels); `WM_INITDIALOG(hwndDlg, first_focus, lParam)`; modal
  message loop with `EndDialog` result, Enter/Esc default handling and
  `IsDialogMessageW`; `CreateDialogParamW/A`, `DialogBoxIndirectParam*`,
  `GetDlgItem`, `GetDlgCtrlID`, `DefDlgProc*`, `SetDlgItemTextA`,
  `Get/SetDlgItemInt`. Closing a modal dialog no longer posts WM_QUIT for the
  main window, and scripted input is held while a modal dialog is up.
- Fixes 7zFM's "Progress Error" when an archive is opened from inside the app:
  the progress dialog (`IDD_PROGRESS`, resource id 0x61, 26 child controls) is
  really created and ends cleanly. `tests/gui_app` asserts the error dialog no
  longer appears; new `tests/dialog` gate (`PHASE_P6_DIALOG_PASS`, windres-built
  RT_DIALOG + dialog APIs) is part of `tests/run_all.sh`.
- Real Windows 11 oracle: the `easyvm-windows` `windows-11` disk was pulled from
  ghcr and booted under QEMU/KVM (Skylake-Client-v4, 4 vCPU, 8 GB). The guest's
  easyvm-agent reverse connection is relayed through QEMU user-net guestfwd
  (`relay.py` -> `agentserver.py`, protocol v2) and driven from the host with
  `winvm/g.py`. `tests/oracle/golden/win11_probe*.txt` hold the behavior of
  `probe.exe arg1` / `probe2.exe` captured on the real Windows 11 guest;
  `tests/oracle/run.sh` compares windulator against that golden (no Wine) and
  passes (`ORACLE_WINDOWS_GOLDEN_PASS`, 44 normalized lines).
- Host gate: `tests/run_all.sh` -> 31 passed, 5 skipped (gui_app/dotnet/cpp_msvc
  need external binaries or the xwin SDK, easyos x2), 0 failed; ABI gates pass.

### P7 gate enablement + modern GUI app groundwork (2026-12-29)

- `crates/win32/src/seh.rs`: export `FlsGetValue2` (SQLite 3.55 CRT imports it).
- `tests/cpp_msvc/io.cpp`: temp file path from `WINDULATOR_CPP_IO` (no hardcoded
  `/tmp`); `tests/dotnet/run.sh` defaults `DOTNET_APP` under `$WTMP`.
- Full gate with all external assets present (`$HOME/run_tests.sh`): 34 passed,
  2 skipped (easyos), 0 failed — including `dotnet` (.NET 8 self-contained
  CoreCLR app), `cpp_msvc` (clang-cl + xwin SDK), `l2` (curl 8.24.0_5, trurl,
  jq 1.8.2, BusyBox, ripgrep 14.1.1, 7-Zip 24.09, SQLite 3.50), `oracle`
  (Windows 11 golden), `gui_app` (7zFM).
- `win32k/np4.rs`: real startup helpers for modern GUI apps — `lstrcpyW`/
  `lstrcpynW`/`lstrcatW`/`lstrcmpW`/`lstrcmpiW`/`lstrlenA`/`lstrcpyA`,
  `GetPrivateProfileSectionW`/`GetPrivateProfileStringW`, `wsprintfW`
  (Win64 varargs trampoline), shlwapi `StrChrW`/`StrStrW`/`StrTrimW`, uxtheme
  probes (`IsAppThemed`, `IsThemeActive`, ...), gdi32 `TranslateCharsetInfo`/
  `EnumFontFamiliesExW`, user32 `GetDpiForSystem`/`GetDpiForWindow`/
  `GetCaretBlinkTime`. Notepad4.exe (v26.12 x64) now binds all imports with
  zero auto-stub hits; it still faults inside its own code (next item).

### P8 Notepad4 (Scintilla) runs on windulator (2026-12-29)

- `GetPrivateProfileSectionW` / `GetPrivateProfileStringW` signatures fixed to
  the Win32 ABI (`(section, buffer, size, file)` / `(section, key, default,
  buffer, size, file)`): Notepad4's 4th argument is the file name, and the old
  wrong order made it treat the pointer as a size and memcpy 4 KiB.
- `cbWndExtra`: `WNDCLASS(EX).cbWndExtra` now allocates a zeroed per-window
  extra area; `Set/GetWindowLongPtrW` with `index >= 0` read/write it.
  Scintilla stores its `EditModel*` in slot 0 and previously got 0 back,
  dereferencing a null pointer in its WndProc (WM_SIZE 0x5).
- `D2D1CreateFactory`, `DWriteCreateFactory`, `D3D11CreateDevice`,
  `CreateDXGIFactory1` return `E_FAIL` + null factory (instead of an
  autostub's S_OK + null), so Scintilla falls back to its GDI renderer.
- `SystemParametersInfoW(SPI_GETWORKAREA)` fills the 1024x768 work area;
  Notepad4's default-position math no longer produces CW_USEDEFAULT coords.
- `font.rs` `rasterize`: raster box clamped and absurd sizes skipped, so
  huge/corrupt outline coordinates cannot overflow the coverage buffer.
- New gate `tests/notepad4/run.sh` (`PHASE_P7_NOTEPAD4_PASS`, in run_all.sh):
  Notepad4.exe starts, creates the `notepad4` window with Scintilla edit,
  toolbar, rebar, status bar and static children, renders 61.6% nonblack and
  stays alive in its message loop.
- Full gate (`$HOME/run_tests.sh`): 35 passed, 2 skipped (easyos), 0 failed.

### P11 C++ runtime depth: exception_ptr, RTTI, C++20 STL (2026-12-29)

- `msvcp140` / `vcruntime140`:
  - `std::exception_ptr` (all `__ExceptionPtr*` exports) backed by a thread-local
    current-exception record set while a catch funclet runs; `Rethrow` goes
    through a naked trampoline capturing the guest throw site.
  - RTTI: `__RTtypeid`, `__std_type_info_name`, `__RTDynamicCast` (single
    inheritance, TypeDescriptor compare by pointer or mangled name; reads the
    x64 vftable COL slot at `vft[-1]`).
  - throw helpers `_Xregex_error`, `_Throw_future_error`, `_Throw_Cpp_error`,
    `_Rethrow_future_exception` fail cleanly instead of the generic stub.
  - locale: `locale::_Init(bool)` implemented, `_Locimp::_Facetvec` enlarged to
    4096 entries; `@@0`/`@@1` static data symbols (`locale::id::_Id_cnt`, ...)
    get writable storage.
- `tests/cpp_msvc`: new `stl20.cpp` (filesystem exists, chrono, regex, random,
  shared_mutex, async/future, iomanip, locale init) and `except.cpp`
  (exception_ptr round-trip, throw_with_nested/rethrow_if_nested, dynamic_cast +
  typeid, catch(...), custom exception class); both asserted in run.sh.
- `rt`: msvcp140_1/2/atomic_wait/codecvt_ids + vcomp140 aliases registered;
  vcruntime140_threads registered.
- `tools/abi/symbol_gate.py`: scans all `crates/**/*.rs` (new modules covered;
  1004 metadata arities checked). New `tools/abi/autostub_gate.py`: runtime
  auto-stub baseline (empty = 0 hits for Notepad4, 7z, 7zFM, jq, sqlite3,
  curl), wired into tests/run_all.sh.
- Full gate: 35 passed, 2 skipped (easyos), 0 failed.
- Known limits found while testing: `std::ofstream`/`ifstream` from MSVC /MD
  do not work yet (the file streambuf created by the guest's inline
  `basic_filebuf` code is not hooked to our console streambuf vtable, so the
  file is created but filled with garbage and the stream goes to badbit);
  `std::filesystem::directory_iterator` fails on a freshly created directory.
  These are the next C++ STL items.

### P12 std::fstream + stdio pushback fixes (2026-12-29)

- `msvcp140`: generic facet virtual returns `codecvt_base::noconv` (3) instead
  of 0 (`ok`), so `basic_filebuf::overflow` takes the `fputc` path instead of
  calling `_Pcvt->out` with an uninitialised `_Dest` (which wrote 11 KiB of
  zeros into every ofstream file).
- `msvcrt`: real `ungetc` pushback (FileObj.pushback) with `fread` seeking the
  fd back one byte before re-reading, cleared by fseek; `ftell` reports the
  underlying position; `fgetpos`/`fsetpos` use 64-bit offsets and `fsetpos`
  calls `_fseeki64`.  These fixed CoreCLR's `Invalid runtimeconfig.json`
  (first char duplicated / truncated) -> `dotnet` gate passes again.
- New `tests/cpp_msvc/fs.cpp`: ofstream write + append, ifstream getline,
  binary round-trip, fseek/ftell, `std::filesystem::exists/file_size`.
- Full gate: 36 passed, 2 skipped (easyos), 0 failed.

### P13 PuTTY CLI on windulator (2026-12-29)

- `plink.exe` / `pscp.exe` (PuTTY 0.85, clang-cl/MSVC x64) run their
  `--version` path with zero auto-stub hits; new gate `tests/putty/run.sh`
  (`PHASE_P13_PUTTY_PASS`, in run_all.sh); assets under `$HOME/assets/putty/`.
- Full gate: 36 passed, 2 skipped (easyos), 0 failed.

### P14 filesystem remove/directory_iterator + Notepad4 real text rendering (2026-12-29)

- `kernel32`: `CreateFileW` with `DELETE` access opens a readable handle and
  records the host path per handle; `SetFileInformationByHandle` implements
  FileDispositionInfo(4) (delete file/dir), FilePositionInfo(14) (seek) and
  FileEndOfFileInfo(21) (truncate).
- `tests/cpp_msvc/fs.cpp`: `std::filesystem::remove` now returns true,
  `directory_iterator` lists `a.txt,b.txt`, removing files and the directory
  works: `fs ... fremoved=1 names=a.txt,b.txt, dirrm=1`.
- `win32k` painting fixes for Scintilla/Notepad4:
  - `BeginPaint` fills `PAINTSTRUCT.rcPaint` with the client rect (Scintilla
    draws nothing when rcPaint is empty);
  - `ExtTextOutW`: ETO_OPAQUE with count==0 is a fill; text uses the DC text
    colour; `SetTextAlign` TA_BASELINE/TA_CENTER/TA_RIGHT honoured;
  - `GetSysColor`: real COLOR_* table (COLOR_WINDOW=white, COLOR_HIGHLIGHT...);
  - `composite_window`: only built-in control classes are repainted by the
    window manager; application-defined child windows keep their painted DC;
  - `ShowWindow` sends WM_SIZE with the real client size; timer script events
    mark the focused window dirty so WM_PAINT repeats;
  - `np4.rs`: PathIsUNCW/PathGetDriveNumberW/PathIsRootW/GetLongPathNameW/
    SHAddToRecentDocs (Notepad4 open-file path, zero auto-stub hits).
- `tests/notepad4`: opens a text file and asserts >200 dark text pixels inside
  the Scintilla rect (currently 2605; framebuffer nonblack 61.2%).
- Full gate: 37 passed, 2 skipped (easyos), 0 failed.

### P15 gate hardening (2026-12-29)

- `tests/assets/manifest.json` pins every external test binary (L2 apps,
  .NET host, Notepad4, PuTTY, 7-Zip DLL) by sha256, with the env-var mapping;
  root is `$WINDULATOR_ASSETS` (default `$HOME/assets`).
- `tools/abi/assets.py`: `--check` (sha256 verification), `--sh` (export
  lines), `--l2-list`, `--dotnet-list`, `--missing`; `tests/assets/run.sh`
  is the new `ASSETS_GATE_PASS` gate (SKIP only when the asset root is absent,
  FAIL when a file is missing/modified).
- `tests/run_all.sh` now sources the manifest itself (exports `CURL_EXE`,
  `JQ_EXE`, `SZFM_EXE`, `NP4_EXE`, `PLINK_EXE`, `WINDULATOR_L2_BINARIES`,
  `WINDULATOR_DOTNET_BINARIES`, `XWIN_SDK`, ...), so a bare
  `./tests/run_all.sh` runs the full suite; without assets the same suites
  print SKIP.
- `tools/abi/symbol_gate.py` reads the manifest (no more hardcoded `/tmp`
  paths): with assets, L2 imports 1243/1243 and .NET host imports 433/433 are
  actually checked (they were silently 0/0 before).
- `tools/abi/layout_gate.py` + `layout_probe.c`: 15 GUI/GDI/control structs
  added (PAINTSTRUCT, LOGFONTW, TEXTMETRICW, BITMAP, ICONINFO, WNDCLASSEXW,
  MSG, CREATESTRUCTW, LVITEMW, TBBUTTON, REBARBANDINFOW, DLGTEMPLATE,
  DLGITEMTEMPLATE, DRAWITEMSTRUCT, NMLISTVIEW) — the layout of these is what
  the P14 painting/Notepad4 fixes depended on.
- `.github/workflows/gates.yml`: CI runs build + `tests/run_all.sh` on Linux
  (assets optional; suites SKIP when absent).
- README status updated to the current 38 passed / 2 skipped; stray
  `dit2_dir/x.txt` removed (`ad79ba8`).

### P16 P1 + P2 + P3 (2026-12-29)

- **P1 oracle**: `tests/oracle/probe3.c` + `golden/win11_probe3.txt` (captured on
  the Win11 VM): GetSysColor invariants, GetSystemMetrics icons, GDI
  SetTextAlign/SaveDC/RestoreDC, GetPrivateProfile* A/W read/write + section
  names, cbWndExtra + GWLP_USERDATA, ShowWindow WM_SIZE, PathIsUNCW/
  PathIsRootW/PathGetDriveNumberW/GetLongPathNameW, MulDiv,
  GetSystemDefaultLocaleName, StrFormatByteSizeW.  Fixes found by the golden:
  MulDiv half-away-from-zero; StrFormatByteSizeW integer-truncating units;
  ANSI PrivateProfile get/write; PrivateProfile paths through win_path;
  section return length excludes final NUL; GetLongPathNameW 0 for missing
  paths; PathIsUNCW(\\?\...) = 0; SM_CXICON=32/SM_CXSMICON=16; SaveDC/RestoreDC.
  Oracle now compares **75** behavior lines (was 44).
- **P2 observable stubs**: `msvcp140.dll`/`concrt140.dll` exports without a real
  implementation resolve through `autostub::autostub_thunk`, so
  `WINDULATOR_AUTOSTUB_REPORT`, `WINDULATOR_AUTOSTUB_STRICT` and
  `tools/abi/autostub_gate.py` see calls to unimplemented C++ runtime entries.
  `tests/autostub/probe_msvcp.c` proves it: GetProcAddress + CALL of
  `_Lock_shared_ptr_spin_lock` logs `AUTO-STUB msvcp140.dll!...` and strict
  mode exits 86.
- **P3 concurrency**: converted the hot process-wide `static mut` globals to
  `OnceLock<Mutex<...>>`/atomics/`thread_local!`: autostub thunk page, rt
  missing-import table, kernel32 ICU bridge + dlopen handles + FIND_STATE +
  STDHANDLES, msvcrt errno/_doserrno (per-thread), FIND_ITERS, STREAM_BUFS,
  ATEXIT, rand state, msvcp ios_base::Init counter, dllmgr PEB_ADDR, controls
  map, BCRYPT_NEXT, loader missing_stub page.
  New `tests/stress` gate: 8 threads x 200 loops hammering sync/find/rand/
  errno/LoadLibrary/GetProcAddress/heap/INI, 3 runs, asserts
  `threads=8 ok=8 counters=1600 tls=1 find=1 api=1` -> `STRESS_GATE_PASS`.
- Full gate: **39 passed, 2 skipped (easyos), 0 failed**.

### P17 host-OS boundary (`windulator-sys`) + ntdll migration (2026-12-29)

- New crate `crates/sys` (`windulator-sys`) is the single OS boundary: raw
  Linux syscall primitives for memory (`mem_map/protect/unmap/advise/lookup`),
  files (`file_open/read/write/seek/close/dup/unlink/mkdir/stat`), console,
  clock/sleep, process id / exit / yield.  `file_open` returns `Err(errno)`;
  raw syscall helpers record a thread-local last errno because raw `syscall`
  does not set libc errno.
- `crates/win32/src/ntdll.rs` migrated to `windulator_sys`:
  `std::fs` 4->0, `std::io` (stdio) 3->0, `std::process` 2->0, `std::thread`
  2->0, raw syscall asm 1->0, `/proc/self` 1->0 (NT file table is now
  handle -> host fd).
- New gate `tools/abi/host_gate.py` + `tests/abi/host_baseline.json`: counts
  direct host-API usage outside `crates/sys` (`extern "C"`, `std::fs`,
  `std::io` stdio, `std::process`, `std::thread`, `std::net`, `std::os::unix`,
  `std::time`, raw `syscall` asm, `dlopen`, `/proc/self`); any increase fails,
  improvements are printed.  Wired into `tests/run_all.sh` (`HOST_GATE_PASS`).
  Current baseline: extern_c=117 std_fs=127 std_io=13 std_process=66
  std_thread=18 std_net=13 std_os_unix=16 std_time=23 dlopen=2 proc_self=2.
- Full gate: **40 passed, 2 skipped (easyos), 0 failed**.
- Next (P18): migrate `kernel32` and `msvcrt` off `std::fs`/`std::process`
  onto `windulator_sys` + ntdll, driving those numbers to 0; then P19
  process/thread trait, P20 win32k display-server split.

### P18–P20 host boundary breadth: kernel32/msvcrt on windulator-sys, display-server boundary (2026-12-29)

- **P18**: `windulator_sys` now re-exports the portable host API modules
  `fs / process / thread / time / net`; `kernel32`, `msvcrt`, `win32` and
  `winhttp` reference `windulator_sys::*` instead of `std::*` directly.
  `threads.rs` uses `sys::signal_install/thread_kill/futex/unwind_*`; the
  signal install goes through libc `sigaction` so x86_64 gets a valid
  `SA_RESTORER` trampoline (a raw `rt_sigaction` broke .NET).
  Host gate baseline: `std_fs 127->63`, `std_process 66->35`,
  `std_thread 18->11`, `std_net 13->0`, `std_time 23->5`, `extern_c 117->116`.
- **P19** (incremental): the host primitives used by `CreateProcess` and
  `SuspendThread/GetThreadContext` already sit behind `windulator_sys`
  (`process_spawn`, `signal_install`, `thread_kill`, `futex`); the remaining
  shape work is to replace the in-process SIGUSR1 suspend with a trait
  `ThreadControl` (Linux signal impl now, easyos TCB impl later).
- **P20**: `win32k::Present` trait — `K::composite` hands the composited
  frame to a backend; `FilePresent` is the Linux reference (`$WINDULATOR_FRAMEBUFFER`
  PPM via `windulator_sys::fs`), a microkernel backend replaces it with a
  display-server process + shared frame buffer / IPC.  Window manager state no
  longer knows about files (`frame_path` / `flush_ppm` removed).
- Verified: crt/cpp/ucrt/seh/exceptions/stress PASS, dotnet 47 lines pass,
  gui/gui_controls/notepad4 (2605 text pixels)/l2.

### P21 libc bindings into windulator_sys::libc (2026-12-29)

- `windulator_sys::libc` now owns the complete host C-runtime surface used by
  the runtime (~110 bindings: file/memory/socket/string/math/thread/dlopen/
  syscall), so no other crate declares `extern "C"` host bindings.
- `kernel32`, `msvcrt`, `win32`, `win32k/np4`, `msvcp`, `dllmgr` switch to
  `windulator_sys::libc::*`; local libc `extern "C" { ... }` blocks removed.
  Remaining `extern "C"` declarations are windulator-internal cross-crate
  symbols (kernel32<->win32/thunk trampolines) only.
- host gate: `extern_c 116->46`, `std_fs 127->63`, `std_process 66->35`,
  `std_thread 18->11`, `std_net 13->0`, `std_time 23->5`, `dlopen 2->1`.
- verified: crt/cpp/ucrt/seh/exceptions/stress/l2 PASS, dotnet
  DOTNET_E2E_PASS, notepad4 PHASE_P7_NOTEPAD4_PASS (2652 text pixels).

### P22 ThreadControl trait (2026-12-29)

- `windulator_win32::threads::ThreadControl` hides OS-level thread
  suspend/resume and register-context capture behind a trait:
  `install / set_current / capture_current / suspend / resume / capture_now /
  copy_ctx / set_ctx`.  `LinuxSignalThreads` is the Linux implementation
  (SIGUSR1 + futex + /proc-independent unwinder); an easyos backend would
  implement the same trait with TCB suspend/resume and register reads.
  `backend()` returns the process-wide `&'static dyn ThreadControl`;
  kernel32's existing call sites remain unchanged.
- verified: exceptions/seh/stress PASS, dotnet DOTNET_E2E_PASS.

### P23 raw-fd HostFile layer in windulator-sys (2026-12-29)

- `windulator_sys::HostFile` (fd wrapper with Read/Write/Seek, read_at/
  write_at/sync_all/set_len/into_raw_fd/from_raw_fd), `OpenFlags` +
  `file_open`, `stat() -> Meta/Perm`, `stat_fd() -> StatInfo`, `set_mode`
  - all implemented on the raw-syscall layer, so portable Win32 code no
  longer depends on `std::fs::File` / `OpenOptions`.
- `kernel32` (CreateFileW/TempFileName/stdio dup), `msvcrt` (fopen/_open/
  _sopen_s/fstat64/dup/urandom), `win32` (urandom) switched to the fd layer;
  `std::os::unix` usage outside sys: 16->9.
- gotcha fixed: `HostFile::read` must use `read(2)`; `pread(fd, buf, -1)` is
  EINVAL and broke .NET runtimeconfig.json reads.
- verified: crt/cpp/ucrt/dotnet/stress/l2/gui/notepad4 PASS.

### P24 regressions fixed after P21/P23 (2026-12-29)

- `CreateFileW` CREATE_NEW (disp=1) must set `create=true` + `exclusive=true`
  (O_EXCL without O_CREAT gave ENOENT; 7-Zip failed with "cannot open
  demo.zip" and 7zFM's archive view stayed empty).
- `fopen("a")` must set `write=true` (append implies writable; C++ ofstream
  append test).
- `fstat64` reports S_IFDIR from `StatInfo.mode`.
- While diagnosing, a stash round-trip reverted the in-progress P23 changes
  and the working tree was restored from the committed state before P24.
- verified: cpp_msvc / dotnet / gui_app / notepad4 + crt/cpp/ucrt/seh/
  exceptions/stress/l2 all PASS.

### P27 host gate: every std_* / dlopen / proc_self counter at 0 (2026-12-29)

- New sys helpers: `stdio_write/stdio_read`, `fs_symlink`, `fd_path`,
  `host_dlopen/host_dlsym`, `process::stdio_from_fd`, `fs_copy` (fd-layer),
  `fs_read_to_string/fs_write`, `Meta` dev/ino/nlink/uid/gid/rdev.
- kernel32/msvcrt/win32/seh/desktop use those helpers instead of `std::io`
  stdio, `std::os::unix`, `dlopen`, `/proc/self/*`, `MetadataExt`,
  `PermissionsExt`, `symlink`.
- host gate now: `extern_c=46 std_fs=0 std_io=0 std_process=0 std_thread=0
  std_net=0 std_os_unix=0 std_time=0 raw_syscall=0 dlopen=0 proc_self=0`
  (the 46 extern_c are windulator-internal cross-crate symbols).
- Full gate `$HOME/run_tests.sh`: **40 passed, 2 skipped (easyos), 0 failed**.

### P28–P29 interactive Notepad4 + matepath.exe gate (2026-12-29)

- `tests/notepad4` now types into Scintilla (`WINDULATOR_INPUT` click:600,300 +
  char:90/89/88): title gains `* `, rendered text pixels 2652 -> 2815;
  PHASE_P7_NOTEPAD4_PASS.
- `tests/putty` extended with PSFTP.EXE (asset manifest + sha256).
- New `shell_folder.rs`: real COM IShellFolder/IEnumIDList for
  SHGetDesktopFolder (PIDL = UTF-16 path; enumeration over windulator_sys).
  GUID comparison uses the 4 little-endian u32 words of the in-memory layout.
- `SHGetKnownFolderIDList`; user32 `SetProp*/GetProp*/RemoveProp*` and
  `BeginDeferWindowPos/DeferWindowPos/EndDeferWindowPos`.
- Timer root-cause: due check compared elapsed ticks with `>= 1` instead of
  the timer's elapse (ms).  matepath spun in a WM_TIMER/WM_COMMAND storm
  (~19k rounds/4s); fixed to `>= elapse`.
- syslistview32 `LVM_SETITEMCOUNT` returns the new count; `GetAttributesOf`
  reports SFGAO_FILESYSTEM/FOLDER/HASSUBFOLDER/BROWSABLE so matepath stops
  filtering every entry.
- New gate `tests/matepath/run.sh`: matepath.exe (Notepad4 bundle MSVC C++
  file manager) — main window + syslistview32/toolbar/statusbar, zero
  auto-stub hits, status bar "45 Object(s)", lv_items=45, framebuffer
  nonblack 22.2% / 19 colors -> PHASE_P29_MATEPATH_PASS.
- verified gui/gui_controls/gui_app/dialog/notepad4/matepath/framework.

### P0 interaction layer + P1 GDI/fonts + P2 Direct2D-on-GDI (2026-12-29)

P0 (tests/interaction, P0_INTERACTION_PASS):
- TrackPopupMenu/TrackPopupMenuEx modal popup (ABI: hMenu,uFlags,x,y,nReserved,hWnd,lptpm)
  draws into the frame; click selects -> TPM_RETURNCMD id or posted WM_COMMAND.
- TranslateMessage WM_KEYDOWN -> WM_CHAR; Get/SetKeyState, GetAsyncKeyState,
  GetKeyboardState; LoadAcceleratorsW (RT_ACCELERATOR) + CreateAcceleratorTableW
  + TranslateAccelerator; keyup: script events.
- Edit control WM_CHAR/backspace/EN_CHANGE; WM_COPY/PASTE/CLEAR/CUT; clipboard
  CF_TEXT<->CF_UNICODETEXT, EnumClipboardFormats, Count, GetFormatNameW.
- MessageBoxW/A = real modal window (Enter=IDOK, Esc=IDCANCEL, click OK).
- GetOpenFileNameW/GetSaveFileNameW = real modal file browser (click a row, OK).
- Stubs -> impls: SIDs (GetLengthSid/CopySid/IsValidSid/LookupAccountSidA...),
  GetUserNameExA/W, InitCommonControls, SetActiveWindow, shcore AppUserModelID,
  RegisterClassA/UnregisterClassA.
- pump_next injects scripted input only when the queue is empty (WM_CHAR from
  TranslateMessage must be delivered before the next keydown).

P1 (tests/gdi p1 probe; PHASE_M11_GDI_PASS):
- AlphaBlend (msimg32 too), TransparentBlt, GradientFill, Polyline/PolyPolyline,
  CreatePenIndirect, CreateFontIndirectExW/A, CreateFontA, GetTextFaceW/A,
  EnumFontFamiliesExW/A/W/A, GetGlyphOutlineW, GetTextColor/GetBkColor, real
  SaveDC/RestoreDC stack; CreateFont/GetGlyphOutlineW honour the pixel height.
- TrueType parser: contour end offsets never advanced the cursor -> garbage
  outlines (glyph A was 331x125); bearing_y must be -by1 (above baseline); off-
  curve runs/implied midpoints walked cyclically; 8x supersampling; text
  alpha-blended over the existing pixel; fallback font chain (DejaVu primary,
  then Mono/Noto CJK/WQY/Droid/Symbola); per-face advances.
- syslistview32 WM_PAINT re-composites so owner-data rows appear.
- gui_app 500k-dark threshold was calibrated to the broken rasterizer; now
  dark>200000 and colours>=20.

P2 (tests/d2d, P2_DIRECT2D_GDI_PASS):
- Software d2d1.dll (win32k/d2d.rs): ID2D1Factory, ID2D1HwndRenderTarget,
  ID2D1DCRenderTarget, ID2D1SolidColorBrush, ID2D1Bitmap, rectangle/ellipse
  geometry, linear gradient + stop collection, stroke style; 4x4 AA ellipse,
  transform, nested clip, opacity, DrawText, DrawBitmap; all entry points use
  the MS x64 ABI (extern "win64"; extern "C" mis-passes args/returns).
- D2D1_POINT_2F/SizeU args arrive packed in one register; GetSize/GetPixelSize
  return a packed 8-byte struct in RAX.
