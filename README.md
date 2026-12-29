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
crates/loader      PE/COFF parser, section mapping, imports/exports/relocations
crates/peapi       shared Win64 ABI types (HANDLE, DWORD, SYSTEMTIME, FILETIME, ...)
crates/kernel32    kernel32.dll (console, files, dirs, env, sync, threads, memory,
                   time, console, GetProcAddress, SEH/TLS forwarding)
crates/msvcrt      msvcrt.dll/ucrtbase.dll CRT: heap, strings, stdio (Win64 variadic
                   printf ABI), fd layer, time, filesystem find, CRT startup
crates/win32       ws2_32 (real host sockets), bcrypt (RNG/SHA-256), crypt32,
                   normaliz, iphlpapi, secur32, user32 stubs, wldap32, advapi32
                   registry, shell32/shlwapi/ole32/version/winhttp, plus ntdll
                   SEH/unwind/TLS (`seh.rs`)
crates/win32/src/seh.rs     Win64 SEH tables/unwind (Rtl*, RaiseException, __C_specific_handler)
crates/win32/src/dllmgr.rs  real PE64 DLL loader (LoadLibrary, GetProcAddress, forwarded exports, DllMain, PEB->Ldr)
crates/win32/src/win32k.rs  win32k equivalent: windows/messages, GDI rasterizer, framebuffer, synthetic input
crates/desktop     Rust shell components: .lnk parser, .wapp bundles, file associations, known folders
crates/rt          base-linux runner: maps the PE, installs a Win64 TEB via
                   arch_prctl(ARCH_SET_GS), resolves API-set imports, calls the
                   entry with the MS ABI; `--dump-exports`, `--api-set-map`
tools/abi          symbol gate (SDK probes + L2 corpus vs export tables)
docs/PLAN.md       phased plan (L1: open-source rebuilds; L2: prebuilt binaries)
docs/FINDINGS.md   observations, ABI notes, toolchain details
tests/             host E2E suites: hello, crt, cpp, seh+threads, proc, handles, exceptions, rsrc_tls, mapping, ntdll, ucrt, gdi, shell, winhttp, com, easyos, l2
```

## Status (host / base-linux)

```
$ tests/run_all.sh
assets/run.sh            ASSETS_GATE_PASS
hello/run.sh             PHASE0_PASS
thin/run.sh              PHASE_M15_THIN_ABI_PASS
abi/run.sh               PHASE_ABI_GATES_PASS
crt/run.sh               PHASE1_CRT_PASS
cpp/run.sh               PHASE2_CPP_PASS
seh/run.sh               PHASE2_SEH_THREADS_PASS
dll/run.sh               PHASE_M1_DLL_PASS
gui/run.sh               PHASE_M5_GUI_PASS
registry/run.sh          PHASE_M4_REGISTRY_PASS
desktop/run.sh           PHASE_M6_DESKTOP_PASS
services/run.sh          PHASE_M6_SERVICES_PASS
proc/run.sh              PHASE_M7_PROC_PASS
handles/run.sh           PHASE_M7_HANDLES_PASS
exceptions/run.sh        PHASE_M8_EXCEPTIONS_PASS
rsrc_tls/run.sh          PHASE_M8_RSRC_TLS_PASS
mapping/run.sh           PHASE_M8_MAPPING_PASS
ntdll/run.sh             PHASE_M8_NTDLL_PASS
ucrt/run.sh              PHASE_M9_UCRT_PASS
gdi/run.sh               PHASE_M11_GDI_PASS
gui_app/run.sh           PHASE_M12_GUI_APP_PASS   7zFM.exe window rendered
shell/run.sh             PHASE_M12_SHELL_PASS
winhttp/run.sh           PHASE_M10_WINHTTP_PASS
com/run.sh               PHASE_M10_COM_PASS
easyos/run.sh            SKIP (easyos kernel/toolchain not present)
easyos/run_windinserver.sh SKIP (easyos kernel/toolchain not present)
l2/run.sh                L2_APPS_PASS             curl/trurl/jq/busybox/ripgrep/7-Zip/SQLite
dotnet/run.sh            DOTNET_E2E_PASS          .NET 8 self-contained Win64 app
cpp_msvc/run.sh          MSVC_CPP_PASS            clang-cl /MT + /MD, C++20 STL, exceptions
autostub/run.sh          AUTOSTUB_GATE_PASS
../tools/abi/autostub_gate.py AUTOSTUB_RUNTIME_GATE_PASS
oracle/run.sh            ORACLE_WINDOWS_GOLDEN_PASS  Windows 11 golden (75 lines)
../tools/abi/host_gate.py HOST_GATE_PASS           direct host-API usage outside crates/sys
dialog/run.sh            PHASE_P6_DIALOG_PASS
gui_controls/run.sh      PHASE_GUI_CONTROLS_PASS
notepad4/run.sh          PHASE_P7_NOTEPAD4_PASS   Notepad4 + Scintilla, text rendered
putty/run.sh             PHASE_P13_PUTTY_PASS     plink/pscp 0.85
framework/run.sh         PHASE_FRAMEWORK_PASS
fuzz/run.sh              FUZZ_PE_PASS
leak/run.sh              LEAK_GATE_PASS
stress/run.sh            STRESS_GATE_PASS    8 threads x 200 loops shared-state stress
perf/run.sh              PERF_GATE_PASS
summary: 40 passed, 2 skipped, 0 failed
```

### External assets

The real-app gates (L2, .NET, Notepad4, PuTTY, xwin SDK) use binaries that are
not committed.  They are described (path + sha256) in
`tests/assets/manifest.json`; put them under `$WINDULATOR_ASSETS`
(default `$HOME/assets`).  `tests/run_all.sh` exports the matching environment
variables itself and `tests/assets/run.sh` verifies the digests; without
assets those suites print `SKIP` instead of failing.

`tools/abi/symbol_gate.py` compiles Win32 probes against the real mingw-w64
import libraries and checks the imports against our DLL export tables (baseline
tracked in `tests/abi/gap_baseline.json`).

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
