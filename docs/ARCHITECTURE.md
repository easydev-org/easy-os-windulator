# windulator Architecture — a Windows-style system on easyos

windulator is not a Linux-hosted Wine clone. The destination is a
**Windows-style operating system built on easyos**, with its own NT-style
executive services, Win32 subsystem, desktop shell, and Rust-rewritten system
components, able to run **modern 64-bit Windows applications**. A Linux host
backend (`base-linux`) exists only so that the loader, NT API surface, Win32
DLLs and behavior gates can be developed and CI-tested before the same code
runs on easyos.

## 1. Layering

```
  application (PE64, MSVC/UCRT/C++/Win32, modern SDK only)
        |
  Win32 user-mode subsystem (Rust): user32/gdi32/comctl32/comdlg32/
        shell32/shlwapi/ole32/oleaut32/advapi32/bcrypt/ws2_32/dwrite/...
        |
  NT native layer (our own stable user-mode ABI, `windulator-ntdll`):
        Nt*/Zw* syscall-like services, Rtl*, TEB/PEB/Ldr, SEH/unwind, TLS
        |
  NT executive services (Rust, ring-3 system services on easyos):
        object manager, process/thread, synchronization, I/O manager,
        memory manager, registry (config manager), ALPC, security tokens,
        window manager / GDI (win32k equivalent), service control manager
        |
  easyos microkernel primitives:
        task/VSpace/Frame/Thread, waitable notifications, IPC/doorbell,
        per-thread GS base (TEB), user fault delivery, timers
        |
  easyos kernel
```

On `base-linux` the NT executive services are regular Linux processes with
the same internal API; the ntdll backend uses Linux syscalls/IPC. On easyos
the same services run as ring-3 servers and ntdll uses easyos IPC/doorbells.
No code above the ntdll backend changes.

## 2. How this differs from Wine

* Wine translates Win32 to POSIX and relies on the host OS for objects,
  registry, services and window management. Here the **NT executive is our
  own system layer** implemented in Rust; the OS itself is Windows-shaped
  (object manager, registry hives, SCM, session/desktop, `C:\Windows`,
  `C:\Users`).
* The kernel exposes only minimal mechanisms (memory/thread/IPC/timers/GS
  base/fault forwarding); NT kernel objects live in ring-3 executive
  services (microkernel discipline, mirroring easyos/darwulator).
* Only **modern Win64** applications are in scope: UCRT, C++17/20 MSVC ABI,
  Win32 metadata-era APIs, API sets (`api-ms-win-*`). No 32-bit/WOW64,
  Win9x, .NET Framework, MSI, DirectX/D3D, UWP/WinRT full stack, drivers.

## 3. Components to rewrite in Rust

### Layer A — loader and runtime
* `loader` — PE/COFF parser (DOS/NT headers, sections, imports, exports,
  delay imports, base relocations, `.pdata/.xdata`, resource directory),
  in-process mapper, API-set name resolution.
* `ntdll` — TEB/PEB/Ldr, `Nt*`/`Zw*` services, `Rtl*` helpers, Win64 SEH
  (`RtlLookupFunctionEntry`, `RtlVirtualUnwind`, `__C_specific_handler`),
  TLS, critical sections.
* `crt` — `ucrtbase` / `msvcrt` (malloc/stdio/printf family/`_wfopen`/
  `_beginthreadex`/`qsort`…), `vcruntime140` (`_CxxThrowException`, RTTI,
  `operator new/delete`, `__CxxFrameHandler3/4`), minimal `msvcp140`.

### Layer B — NT executive services (ring-3 Rust services on easyos)
* Object manager: named objects, handle tables, refcounts, `DuplicateHandle`.
* Process/thread: creation, PEB/TEB, suspend/resume, priorities, Job objects.
* Synchronization: mutex/event/semaphore/timer, blocking waits with wakeups.
* I/O manager: NT paths (`\??\C:\...`, `\\?\`), directory enumeration,
  async I/O and I/O completion ports, pipes, memory-mapped sections.
* Memory manager: reserve/commit/protect (`VirtualAlloc`), guard pages,
  heap API on top.
* Config manager (registry): `HKLM`/`HKCU`, value types, persistence to our
  own hive format.
* ALPC: request/reply IPC used by SCM, CSRSS equivalent and COM.
* Security: token/privilege/ACL structures sufficient for token queries.
* win32k equivalent: windows station/desktop, windows, message queues, GDI
  object records, clipboard, cursor, input queues, compositor.

### Layer C — Win32 DLLs (Rust, generated from Win32 metadata)
* `kernelbase`/`kernel32`, `advapi32`, `user32`, `gdi32`, `comctl32`,
  `comdlg32`, `shell32`, `shlwapi`, `ole32`, `oleaut32`, `bcrypt`/
  `crypt32`, `ws2_32`, `dwrite`, `winhttp`, `version`, `psapi`.
* Each DLL is a Rust crate exporting exact Win64 ABI symbols, with
  name/ordinal exports, API-set forwarders, and both A/W variants.
* The API *surface* is generated from `microsoft/win32metadata`
  (the Windows counterpart of Apple's `.swiftinterface`); hand-written code
  provides behavior for the modern subset.

### Layer D — Windows-style system shell (own Rust UI)
* `windesktop` (taskbar, start menu, window switcher, notifications),
  `winexplorer`, `winregedit`, `wintaskmgr`, `winservices` (SCM),
  `winsettings`, dialogs (run box, Open/Save, message boxes).
* `windir` layout: `C:\Windows\System32`, `C:\Program Files`,
  `C:\Users\<user>\AppData`, shortcut `.lnk`, file associations.
* Application packaging: directory/zip-style apps and our `.wapp` bundle;
  no MSI.

## 4. Kernel boundary (minimal mechanisms on easyos)

1. Task/VSpace/Frame/Thread scheduling.
2. Blocking/wakeup primitives for ring-3 waitable objects (no busy loops).
3. Per-thread GS base (or kernel-managed user TLS pointer) for TEB.
4. User-mode fault delivery: page faults, breakpoints and CPU exceptions
   forwarded to the thread's user-mode exception dispatcher (NT SEH).
5. VSpace reserve/commit/protect/guard semantics (or fault notifications)
   for NT virtual memory.
6. Timers, IPC timeouts, I/O readiness notifications.

All NT kernel objects are implemented outside the kernel; requests for
missing kernel mechanisms are filed against `easyos-kernel`.

## 5. Backends

* `base-linux` — development/CI. NT services run as Linux processes; ntdll
  backend uses Linux syscalls/shared memory; `windulator-rt` maps PE images
  with host `mmap`, sets TEB with `arch_prctl(ARCH_SET_GS)`, calls entries
  with the Microsoft x64 ABI.
* `easyos` — production. `windinserver` maps PE images into a fresh VSpace
  from Frame capabilities, maps TEB/PEB, installs GS base, forwards faults,
  and delegates services to ring-3 executive servers over easyos IPC.
* Both share loader, ntdll, Win32 DLLs, CRT and shell. Host and easyos
  E2E suites compare output byte-for-byte (same matrix model as darwulator).

## 6. Gates (darwulator-style, from Win32 metadata)

1. **API symbol gate** — compile Win32 clients against real Windows SDK
   import libraries; extract undefined imports; require our DLL export
   tables to cover them (`tests/abi/symbol_gate.json`).
2. **Gap baseline** — record unresolved imports across the corpus; fail on
   new gaps.
3. **Layout gate** — `sizeof`/`offsetof` of Win32 structs/constants checked
   against the real SDK headers.
4. **Behavior E2E** — Win32 programs compiled against the SDK and our
   headers; output compared with a real Windows oracle (VM golden) later.
5. **L1/L2 tracks** — L1: rebuildable open-source Win32 programs; L2:
   prebuilt Windows-SDK binaries (the ABI proof).

## 7. Roadmap

| Phase | Content | Acceptance |
|---|---|---|
| P0 (done) | PE64 loader, base-linux runner, TEB/GS, minimal kernel32 | mingw hello.exe prints `hello windulator` |
| P1 | ntdll/NT boundary, API-set map, TEB/PEB/Ldr, file/console/env/process/thread/sync, SEH unwind | normal mingw CRT & MSVC C console programs run |
| P2 | UCRT + C++ ABI (throw/catch, RTTI, new/delete), DLL loading, Win32 metadata generator + symbol gate | MSVC prebuilt C++ programs pass L2 |
| P3 | kernel32/kernelbase breadth, registry, SCM, tokens, bcrypt, ws2_32 | several real open-source Win32 CLI apps run |
| P4 | win32k equivalent + user32/gdi32/comctl32/comdlg32 + software compositor/text | Win32 hello-window with button/menu/text renders + handles input |
| P5 | Windows desktop shell (explorer/settings/taskmgr/regedit/services/dialogs) | desktop session usable on easyos |
| P6 | easyos ring-3 `windinserver` + service migration + QEMU matrix | host and easyos suites pass byte-for-byte |

## 8. Non-goals
32-bit/WOW64, ARM64, Win9x/Win16, .NET Framework CLR, MSI, DirectX/D3D GPU,
full UWP/WinRT, kernel drivers, undocumented kernel internals.
