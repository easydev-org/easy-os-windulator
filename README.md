# easy-os-windulator

Windows (Win64 x86_64) user-space compatibility layer for easyos: a Rust
reimplementation of the Windows NT user-mode ABI (PE loader / ntdll /
kernel32 / user32 / gdi32 / ...), targeting **modern Windows applications**.

* **Scope**: `x86_64` Win64 PE executables only (no 32-bit/WOW64, no ARM64).
* **No C/C++ sources of our own**: user-mode DLL reimplementations are Rust;
  Win32 API surfaces are exported with the Microsoft x64 ABI (`extern "win64"`).
  Headers are generated from our exports; the mingw-w64 headers may be used as
  a read-only reference for structure/constant definitions.
* **Backends**: `base-linux` (development/CI: run a Win64 PE as a Linux
  process) and `easyos` (production: ring-3 `windinserver` in an easyos zone).
* **No Wine code reuse**: Wine/WineHQ are read-only references for API
  semantics and ABI details; we do not vendor Wine or its C sources.

## Why a smaller subset than Wine

Wine has to cover 30 years of Win32 history, 16-bit/32-bit binaries, every
control-panel applet, DirectX 1-11, MSI, .NET Framework, and undocumented
kernel behavior. Modern applications are built against narrow, well-documented
Win32/UCRT surfaces:

* 64-bit only, UCRT statically or dynamically linked.
* Win32 APIs are covered by the machine-readable **Win32 metadata**
  (`Microsoft.Windows.SDK.cpp` / microsoft/win32metadata) and the **Windows
  API sets** (`api-ms-win-*`) which decouple imports from DLL names.
* The typical modern app uses a small slice: user32 (windows, messages,
  dialogs, menus, common controls), gdi32/dwrite/comctl32 (drawing, text),
  kernel32/ntdll (files, threads, sync, memory, registry), shell32/ole32
  (COM basics, file dialogs, drag-and-drop), plus pure-CPU math/crypto (BCrypt,
  CNG). Everything GPU-heavy is deferred (see docs/PLAN.md).

## Layout

```
crates/loader      PE/COFF parser, section mapping, imports/exports/relocations/naming
crates/peapi       shared Win64 ABI types (HANDLE, DWORD, SYSTEMTIME, FILETIME, ...)
crates/kernel32    kernel32.dll (phase 0: console, last-error, time, heap, GetProcAddress)
crates/rt          base-linux runner: maps the PE, installs a Win64 TEB via
                   arch_prctl(ARCH_SET_GS), calls the entry with the MS ABI
docs/PLAN.md       phased plan (L1: open-source rebuilds; L2: prebuilt binaries)
docs/FINDINGS.md   observations, ABI notes, toolchain details
tests/             host E2E suites (hello.exe, ...)
```

## Phase 0 status

`tests/hello/run.sh` -> `PHASE0_PASS`: a mingw-w64 `x86_64` PE64 `hello.exe`
(`GetStdHandle`/`WriteFile` only) is parsed by `windulator-loader`, mapped at
`ImageBase`, its IAT bound to `crates/kernel32` Rust exports (Mi x64 ABI),
a minimal TEB installed with `arch_prctl(ARCH_SET_GS)` (`gs:[0x30] -> TEB`,
`gs:[0x60] -> PEB`), and the PE entry called via `extern "win64"`.

## Build & run

```bash
cargo build --release
./target/release/windulator-rt tests/hello/hello.exe
```

## Design principles

1. **One Rust DLL crate per Windows module**, exporting `export_table()` with
   the exact Mi x64 calling convention. Import binding is name- or
   ordinal-based, resolved through the Windows API-set map
   (`api-ms-win-*` -> real DLL) in `windulator-loader`/`dyld`-style.
2. **No runtime "stub everything" fallback that fabricates wrong-typed
   objects**: missing APIs are tracked in an ABI gap baseline and reported.
3. **Load the real ntdll surface**: modern apps import `ntdll.dll` directly
   (`NtCreateFile`, `NtQueryInformationProcess`, `Rtl*`), not only kernel32.
4. **TEB/PEB on Linux**: `arch_prctl(ARCH_SET_GS)`, same mechanism Wine uses;
   on easyos the per-thread GS base is a kernel-supported TLS base.
5. **SEH/unwind**: Win64 uses table-based `.pdata/.xdata` unwinding; the
   loader parses these and provides `RtlLookupFunctionEntry`/
   `RtlVirtualUnwind` in phase 1, reusing our unwind crate approach from
   andrulator/darwulator.
6. **Window system**: own software windowing (`gdi32`/`user32` surface) with
   a framebuffer backend on Linux and easyos scanout later; no X11/Wayland
   dependency required for the core.

See `docs/PLAN.md` for the phased roadmap and `docs/FINDINGS.md` for the
technical notes.
