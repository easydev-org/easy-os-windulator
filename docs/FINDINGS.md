# Findings

## Phase 0 results (2026-12-25)

### Toolchain
* Host: Ubuntu 26.04 x86_64, Rust 1.93.1 (`cargo` from apt), mingw-w64
  (`x86_64-w64-mingw32-gcc` 13-win32), clang/lld 21, llvm-nm/objdump/readobj.
* Test PE built with `x86_64-w64-mingw32-gcc -O1 -nostdlib
  -Wl,--subsystem,console -Wl,-e,main hello.c -o hello.exe -lkernel32`
  (needs a `void __main(void) {}` stub because mingw gcc emits a call to `__main`).
* Inspect a PE with `llvm-readobj --coff-imports`, `--file-headers`,
  `--sections`, `llvm-objdump -d`.
* `-nostdlib` PE has no `.reloc` section (`DllCharacteristics` /
  `IMAGE_FILE_RELOCS_STRIPPED`), so it must be mapped at its ImageBase
  (`0x140000000`) or it cannot relocate.

### PE64 facts observed
* DOS header `MZ`, `e_lfanew` at 0x3c -> `PE\0\0` + COFF header (20 bytes) +
  optional header (PE32+, magic 0x20b).
* Optional header offsets (PE32+): EntryPoint RVA +16, ImageBase +24,
  SectionAlignment +32, FileAlignment +36, SizeOfImage +56, SizeOfHeaders +60,
  Subsystem +68, DllCharacteristics +70, NumberOfRvaAndSizes +108, DataDirectory
  at +112 (16 x 8 bytes): [0] Export, [1] Import, [5] BaseReloc.
* Section table after the optional header: 40-byte entries (name 8,
  VirtualSize +8, VirtualAddress +12, SizeOfRawData +16, PointerToRawData +20,
  Characteristics +36).
* Imports: `IMAGE_IMPORT_DESCRIPTOR` 20 bytes: OriginalFirstThunk (ILT) +0,
  Name RVA +12, FirstThunk (IAT) +16. ILT entries are 64-bit RVAs (or high-bit
  ordinal) terminated by 0; the IAT slots at `base + FirstThunk + i*8` must be
  overwritten with the resolved function address. **IAT writes go to
  `base + RVA`, not to the file offset.**
* Imported mingw `GetStdHandle`/`WriteFile` are called via `call *rip+disp`
  through the IAT slots; functions use the Microsoft x64 ABI.

### Linux-host TEB / GS base
* Windows x64 uses `gs:[0x30]` -> TEB, `gs:[0x60]` -> PEB. On Linux x86_64 the
  GS base is unused by user space except TLS/stack-protector (Rust std uses
  **FS**, not GS), so the base-linux backend sets it with
  `arch_prctl(0x1001 /*ARCH_SET_GS*/, teb)` (syscall 158).  Verified: writing
  `teb+0x30 = teb` then `mov rax, gs:[0x30]` reads it back.
* Rust supports the MS x64 calling convention natively: `extern "win64" fn`.
  Verified: argument/return passing matches; calling a PE entry through
  `extern "win64"` works.
* Windows reserve 32 bytes of shadow space above the return address for every
  callee (the caller allocates it); PE code does this automatically. When
  calling guest code from Rust we call it as a normal function; the guest's own
  prologue/calls handle the shadow space. When calling a Win32 API implemented
  in Rust, our Rust function receives the shadow space already in place and
  may use its own stack normally.
* TEB layout (minimal): +0x08 StackBase, +0x10 StackLimit, +0x30 Self,
  +0x40 UniqueProcess, +0x48 UniqueThread, +0x60 PEB pointer; PEB:
  +0x10 ImageBaseAddress. `CreateThread` creates a fresh TEB+PEB per thread in
  the Windows path (see below) and sets GS for that host thread.

## Phase 1 results — CRT and real modern app (curl)

### Win64 variadic ABI (`printf` family)
* The MS x64 ABI passes the first four integer/pointer args in
  rcx/rdx/r8/r9 (float args in xmm0-3) and reserves 32 bytes of home space at
  `[rsp+8..rsp+0x28]` above the return address; further args follow at
  `[rsp+0x28]`.  A `va_list` is a pointer to that contiguous slot array.
* mingw/ucrt `printf(const char *fmt, ...)` needs the varargs in contiguous
  slots.  We use a small `global_asm!` trampoline that spills rcx/rdx/r8/r9
  into the caller-provided home space and passes a pointer to the first
  variadic slot plus `fmt` to a Rust formatter.  UCRT's
  `__stdio_common_vfprintf(options, stream, fmt, locale, va)` is implemented
  the same way (stream/fmt/va are at fixed stack slots).
* UCRT `FILE*` on x64 is an opaque 48-byte struct; `__acrt_iob_func(i)` returns
  `&IOB[i]`.  Our stdio identifies the three standard streams by pointer
  identity and routes them to host stdout/stderr.
* **Pitfall found**: naming an ELF symbol `malloc` (`#[export_name = "malloc"]`)
  interposes on the host libc's `malloc` for the whole runner — Rust std itself
  then calls our CRT `malloc` and dies.  Never export ELF symbols from the
  Windows DLL crates; bind PE imports through `export_table()` symbol tables
  only.

### API sets
* `api-ms-win-crt-*` contracts map to `ucrtbase.dll`; `api-ms-win-core-*` to
  `kernel32.dll`; `api-ms-win-security-*`/`-service-*` to `advapi32.dll`;
  `api-ms-win-shcore-*` to `shcore.dll`; `api-ms-win-rtcore-*` to `ntdll.dll`.
  The table lives in `windulator-rt` (`API_SET_MAP`, printable with
  `--api-set-map`).
* Modern mingw `curl.exe` (8.24.0 from curl.se/windows) imports 278 symbols
  across 30 DLLs: 14 `api-ms-win-crt-*` contracts, `KERNEL32`, `WS2_32`,
  `bcrypt`, `CRYPT32`, `Normaliz`, `IPHLPAPI`, `Secur32`, `WLDAP32`, `USER32`.
  All 278 bind; `curl --version`, `file://` and HTTP over loopback work.

### Winsock
* `WSADATA` is 408 bytes on x64: wVersion@0, wHighVersion@2, szDescription@4
  (257), szSystemStatus@261 (129), iMaxSockets@390, iMaxUdpDg@392,
  lpVendorInfo@400.  Writing past 408 corrupts the caller's stack.
* `fd_set` on Win64 is `{ u32 fd_count; SOCKET fd_array[64]; }` (8-byte
  aligned) — NOT the 32-bit `u_long` bitmap.  `select` must read/write that
  layout and translate `sockaddr_in`/`sockaddr_in6` (AF_INET6 is 23 on Windows,
  10 on Linux).
* Windows `SOL_SOCKET` option numbers differ from Linux and `IPPROTO_TCP`
  options (`TCP_KEEPIDLE=3`, `TCP_KEEPINTVL=0x11`, `TCP_KEEPCNT=0x10`) also
  differ; translate in `setsockopt`/`getsockopt`.  curl's init queries
  `SO_ERROR` (0x1007) and sets TCP keepalive options on every connect.
* SECUR32 `InitSecurityInterfaceA` must return a non-null (stub) table; curl
  treats NULL as "no SSPI".

## Phase 2 results — C++/SEH/threads

### Win64 SEH table unwinding
* The x64 exception model is table-driven: `.pdata` holds sorted
  `RUNTIME_FUNCTION { BeginAddress, EndAddress, UnwindInfoAddress }`;
  `.xdata` holds `UNWIND_INFO` followed by unwind codes and (if
  `UNW_FLAG_EHANDLER`/`UHANDLER`) the handler RVA and handler data.
* **UNWIND_CODE array size and handler RVA alignment**: the handler RVA
  follows the code array *aligned to an even number of 2-byte slots* (i.e.
  `4 + ((count + 1) & !1) * 2` bytes from the start of UNWIND_INFO when using
  the raw `count`, not the running offset — because multi-slot codes count as
  extra slots in `count`).  Getting this wrong yields a garbage handler address.
* Unwind ops: `ALLOC_LARGE` info=0 -> u16 size/8, info=1 -> u32 bytes;
  `SAVE_NONVOL`/`SAVE_XMM128` use u16 scaled by 8/16; `SAVE_NONVOL_FAR`/
  `SAVE_XMM128_FAR` use u32 bytes.  SAVE offsets are relative to the
  *establisher frame* (RSP at function entry after prolog for leaf frames, or
  `FrameReg - FrameOffset*16` when a frame register is used), not the current
  RSP.
* `CONTEXT` on x64 is 1232 bytes: Rax=0x78 ... R15=0xF0, Rip=0xF8.
  `RtlCaptureContext` must be a naked assembly function (anything compiled
  captures its own prolog-modified RSP and a stale RSP for the return).
* `RtlUnwindEx` is the phase-2 unwinder: it unwinds from the context passed by
  the personality routine (the throw-site CONTEXT), calls each frame's handler
  with `EXCEPTION_UNWINDING` (2) and `EXCEPTION_TARGET_UNWIND` (0x20) for the
  target frame; the target handler sets `ContextRecord->Rdx` from
  `ExceptionInformation[3]`; resume at `TargetIp` with `RSP = EndFrame`,
  `RAX = ReturnValue`.  The whole set of Win64 exception dispatch must stay in
  naked/trampoline asm at the boundary — Rust frames have no WinSEH metadata,
  so any Rust frame between `RaiseException` and the Windows frame chain
  breaks unwinding.
* `RaiseException` itself is a naked trampoline that captures the caller's
  RIP/RSP/callee-saved registers and calls a Rust dispatcher.
* `__C_specific_handler`: `SCOPE_TABLE` is `{ u32 Count; ScopeRecord[] }` with
  `{ Begin, End, Handler, JumpTarget }` RVAs.  In the search phase run the
  filter (`Handler == EXCEPTION_EXECUTE_HANDLER (1)` means execute directly)
  and call `RtlUnwindEx` to `JumpTarget`; in unwind phase call the `__finally`
  funclet (`JumpTarget == 0`) with RSP switched to the establisher frame.
* GCC's mingw C++ personality (`_GCC_specific_handler` → `__gxx_personality_seh0`)
  implements two-phase via a *colliding* exception: phase 1 finds a handler,
  calls `RtlUnwindEx`, phase 2 stops at the target frame with
  `EXCEPTION_TARGET_UNWIND`, where GCC's handler returns 1 after setting
  `Rdx`; a `__finally` that runs during unwinding can `RaiseException`
  (`STATUS_GCC_UNWIND` = 0x21474343) to re-enter the dispatcher.  Once the
  target-frame context and flags are right, `throw`/`catch` by base class,
  cross-frame unwinding and destructors all work.
* C++ probes: `x86_64-w64-mingw32-g++ -O1 -static-libgcc -static-libstdc++`
  produces a self-contained exe importing only kernel32/msvcrt (72 imports,
  mostly SEH + CRT); it runs with all 72 bound.

### Threads and TLS
* `CreateThread` starts a real host thread with its own TEB/PEB and GS base;
  thread handles are waitable (`WaitForSingleObject(s)` polls the per-thread
  done flag).
* Win32 TLS slot indices are **process-global**, while values are per-thread.
  An early implementation allocated a fresh slot list per thread (slot 0 on
  every thread) so `TlsSetValue` in a worker wasn't visible; fixed by a global
  slot counter with per-thread value vectors keyed by host thread id.
* `_beginthreadex`/`_endthreadex` and `GetCurrentThreadId`/`WaitForSingleObject`
  are also re-exported from the CRT tables because mingw UCRT-style binaries
  import them from `ucrtbase`.

## Verification status (host)

```
hello/run.sh   PHASE0_PASS
crt/run.sh     PHASE1_CRT_PASS
cpp/run.sh     PHASE2_CPP_PASS
seh/run.sh     PHASE2_SEH_THREADS_PASS
l2/run.sh      L2_CURL_PASS
```

`tools/abi/symbol_gate.py` compiles 4 SDK probes (console/files/env/sync,
Win32 UI, Winsock/crypto, C++ runtime) against the real mingw import libraries
and checks ~308 imports against our export tables; the current baseline is
78 unimplemented symbols (mostly user32/gdi32/comctl32/comdlg32, i.e. the
Phase 4 window-system surface) and 0 in the L2 curl corpus.  A new gap not in
`tests/abi/gap_baseline.json` fails the gate.

## Phase 3+ results — real apps, GUI, shell

### Real applications (L1 + L2)
* curl 8.24.0 (mingw): `--version`, `file://`, HTTP over loopback.
* jq 1.8.2 (MSVC-built `jq-win64.exe`, UCRT api-sets, 214 imports):
  `--version`, `-n` filters, `--arg`, file input.  Notable requirements: UCRT
  math exports (libm passthrough), wide argv/environ `__p___wargv`,
  `_configure_wide_argv`, `_initialize_wide_environment`, `_iob`, `_onexit`.
* BusyBox 1.39 (real Win64 mingw CLI): `echo`, `cat`, `wc`, `grep`, `ls`,
  `uname`, `uptime`; needs `_filbuf`, `_chdir`, `GetSystemDirectoryA`,
  `LoadLibraryExA`, `_environ`/`__p__environ` data symbol, console
  stubs.  `_environ` is a DATA import: provide it as a static pointer.
* 7-Zip 24.09 (`7z.exe`, MSVC2010, imports `7z.dll` + `oleaut32` by ordinal):
  **works fully** — `i` (formats), `t` (test archive: Everything is Ok), `l`
  (list), `x` (extract; file contents verified).  Required the full MSVC C++
  exception personality (`__CxxFrameHandler`/`__CxxFrameHandler3`):
  - x64 FuncInfo (RVA layout): `{magic, unwind_count, unwind_table, try_count,
    try_map, ipmap_count, ipmap, unwind_help[, expect_list, flags]}`; VC6-style
    HandlerData points directly at FuncInfo, VC8 `__CxxFrameHandler3` stores a
    4-byte RVA to it.
  - ThrowInfo fields use RVAs relative to exception params[3] (image base) but
    the ThrowInfo/CatchableType/TypeDescriptor *addresses* are absolute.
  - `_CxxThrowException` must capture the *guest throw-site* registers in a
    naked thunk (otherwise the walk starts in the Rust wrapper and cannot find
    guest frames).
  - RtlVirtualUnwind: UNWIND_CODEs are replayed in array order (descending
    prolog offset); UWOP_ALLOC_LARGE(info=0) has a u16 (×8) argument, not u8 —
    the earlier u8 read made large-frame unwinds pop a bogus return address.
  - STATUS_UNWIND_CONSOLIDATE: RtlUnwindEx starts from the captured throw-site
    context, runs local unwind handlers up to the catcher, then calls the
    consolidate callback (MSVC's call_catch_block -> catch funclet with
    RDX = establisher frame) and resumes at the funclet's returned
    continuation; the catch funclet returns the address after the catch.
  - Other fixes this required: `_iob` 48-byte x64 FILE entries (guest writes
    overflowed and corrupted the host heap when we used a different layout),
    `SysAllocStringLen(NULL, n)` zero-allocates n wide chars,
    `GetCurrentDirectoryW(n, buf)` parameter order, Windows path normalization
    for CreateDirectory/DeleteFile/MoveFile/FindFirstFileW, GetFileSize/
    SetFilePointer/GetFileInformationByHandle/GetFileTime/SetEndOfFile real
    implementations (fd-based), GetFileAttributesExW size/times.

### Win32k / GUI
* `win32k.rs`: window manager + message queue (GetMessage/PeekMessage/Send/
  Post), DefWindowProc, WM_PAINT background, buttons/static children render
  into the parent composite, timers, menus, clipboard, GDI DCs over RGBA
  software surfaces, 8x8 bitmap font (A-Z, 0-9, punctuation), BitBlt/
  StretchBlt, PPM framebuffer via `WINDULATOR_FRAMEBUFFER`, synthetic input
  script via `WINDULATOR_INPUT` (`key:`, `char:`, `click:x,y`, `timer`, `quit`).
* COLORREF is 0x00BBGGRR while the framebuffer is RGB, so GDI stores converted
  colors.  Child window coordinates are parent-client-relative; the synthetic
  click script uses screen coordinates.
* `GetMessageW` blocks only while windows exist / input remains; scripted
  input is injected one event per pump; timer due threshold is 1 tick for
  deterministic tests.

### Shell components (Rust)
* `crates/desktop`: .lnk parser (MS-SHLLINK header + LinkInfo local base path),
  .wapp bundle (`wapp.conf`: name/exe/args), extension associations, known
  folders (GUIDs compared as little-endian u32 first dword).
* Registry persistence: text file `[HKEY\...]` + `name:hex` under
  `$WINDULATOR_REGISTRY` (default `~/.config/windulator/registry.txt`).

## easyos ring-3 windinserver (Win64 PE guest on easyos)

* `tests/easyos/windinserver.rs` runs as an easyos root task (no_std, easyrt
  seL4 ABI).  It retypes `OT_X64_PML4` (VSpace), `OT_X86_4K` (Frames) and
  `OT_TCB` from the boot Untyped, copies the PE headers/sections into frames
  (mapped twice: at `SCRATCH_BASE` in its own VSpace for writing, and at the
  PE ImageBase `0x140000000` in the guest VSpace), maps stub/stack/output
  pages, patches the IAT to the Win64 stub page (GetStdHandle @0x000,
  WriteFile @0x100, return sentinel @0x200) and runs the TCB.
* Trap-frame gotchas for a fresh VSpace task (x86_64 easyos):
  - The initial RSP must be a **canonical user address**; easyos user VAs
    start at `0x80_0000_0000` (PML4[1]).  Using `0x8000_0010_0000` (bit 47 set
    with high bits zero) makes the first `iretq` raise `#SS` (vector 12) in
    ring 0, which the catch-all `isr_spurious` gate turned into a misleading
    `#GP` at the `iretq` instruction.
  - `TCB_WriteRegisters` writes the logical register context (FaultIP, SP,
    FLAGS, RAX..R15); `enter_user_frame` builds CS=0x23/SS=0x1b itself.
  - Child TCBs start at priority 0; the root task is MAX_PRIO (255).  Lower
    the server and/or raise the guest, then yield for the scheduler to run
    the guest.  The guest returns to the sentinel (curl-style `ret` into
    `STUB_VA+0x200`), which sets `done=2` and idles; the server polls the
    shared output page.
  - Verified: easyos guest output equals host `windulator-rt` output
    byte-for-byte: `hello windulator` (`EASYOS_WINDINSERVER_PASS`).
* Kernel #GP `err=0x1000` on the catch-all `isr_spurious` gate is what a
  non-canonical or otherwise invalid iretq frame looks like; register the
  CPU-error-code vectors (10/11/12/17/21) with stubs that do NOT push a
  second error code when debugging such faults.
