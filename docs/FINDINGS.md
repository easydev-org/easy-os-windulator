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
  GS base is unused by user space except TLS/stack-protector, so the base-linux
  backend sets it with `arch_prctl(0x1001 /*ARCH_SET_GS*/, teb)` (syscall 158).
  Verified: writing `teb+0x30 = teb` then `mov rax, gs:[0x30]` reads it back.
  This is the same technique Wine uses on Linux (Wine uses `set_thread_area` for
  32-bit and `arch_prctl` for 64-bit TEB).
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
  +0x60 PEB pointer, +0x68 LastErrorValue, +0x100 ... (see winnt.h
  `NT_TIB`/`TEB`). PEB: +0x10 ImageBaseAddress, +0x30 ProcessHeap,
  +0x18 Ldr (module list; populated in phase 1).

### Design observations for modern apps
* Modern MSVC binaries import `api-ms-win-core-*.dll`, `kernel32.dll`,
  `vcruntime140.dll`, `ucrtbase.dll`, `user32.dll`, `gdi32.dll`, `shell32.dll`,
  `ntdll.dll` directly (`NtCreateFile`, `Rtl*`). The loader must map API-set
  names to implementing DLLs and provide a real `ntdll.dll` import surface.
* Win64 exception handling is table-driven (`.pdata` RUNTIME_FUNCTION +
  `.xdata` UNWIND_INFO). C++ `try/catch` on MSVC requires
  `RtlLookupFunctionEntry`/`RtlVirtualUnwind` and `__C_specific_handler`.
* Win32 metadata (microsoft/win32metadata NuGet, `Windows.Win32.winmd`) is the
  Windows counterpart of Apple's `.swiftinterface`: it lists every API with
  DLL, signature, and character-set variants. A generator can produce Rust
  stubs and headers grouped per DLL, which is how darwulator achieves large
  API surfaces with small hand-written cores.
