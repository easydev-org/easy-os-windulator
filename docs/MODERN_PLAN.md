# Modern Win64 Application Compatibility Plan (P3.0–P3.12)

> **Status (2026-12-30)**: all twelve workstreams P3.0–P3.12 are implemented on
> the Linux backend, each with a gate under `tests/modern/` (see `Develop.md`
> §6.6 for the per-stream summary).  easyos-specific display service work
> (P3 / `Present` service) remains deferred as agreed.
>
> **Depth pass (2026-12-30, `Develop.md` §6.7)**: BCrypt multi-hash/HMAC/
> AES-128/192/256-CBC/GCM/RSA-PSS/OAEP; certificate chain verification,
> CertFindCertificateInStore, PKCS#12 import, CryptHashCertificate; HDROP/
> IFileOperation/IShellItemImageFactory/ITaskbarList3; PostThreadMessage,
> WM_UNICHAR, menu mnemonics, ReadConsoleInput; STARTUPINFOEX attribute lists
> and AddDllDirectory/LoadLibraryExW; WSAIoctl + WinHTTP timeouts/options;
> WIC clipper/flip-rotator/color-context/metadata-reader.
>
> **P4 (2026-12-30, `Develop.md` §6.8, `2c855aa..d363c10`)**: real window
> manager (GWL indices, z-order, WS_CLIPCHILDREN compositing, activation,
> navigation, FindWindow); software D3D11 + DXGI (factory/adapter/device/
> context/textures/RTV/buffers/shaders/swapchain, software rasteriser, Present);
> MSVC STL /MD breadth (std::thread, std::async via _Schedule_chore, codecvt +
> locale facets, filesystem); named pipes server/client + rpcrt4 UUID/runtime +
> registry-driven COM activation (InprocServer32 → DllGetClassObject); WinHTTP
> status callbacks, named proxy, RFC 6455 WebSocket, WinINet session API;
> minimal WinRT activation (Uri/PropertyValue/ValueSet/WwwFormUrlDecoder) +
> MSIX package identity APIs; real-app gate (jq/sqlite3/busybox/ripgrep/curl/
> plink); easyos loader backend (no_std EasyHost + simulated-microkernel gate).
>
> **P4 completion pass (2026-12-30, `Develop.md` §6.9, `d2c168c..8160be2`)**:
> HTTPS through the named proxy (CONNECT tunnel + TLS over it); drag borders /
> caption drag-move / WM_NCHITTEST defaults / modal input queue; real RPC/NDR
> server dispatch (NdrServerCall2/NdrStubCall2 + RpcServerRegisterIf/Listen)
> and client NdrClientCall2 over a named-pipe transport with an -Oicf format
> interpreter (scalars, simple refs, strings, fixed arrays, structs).
>
> **P5 follow-up priorities (2026-12-30, `Develop.md` §6.10, `7faf286..cf2e083`)**:
> real-app set + auto-stub zero-hit allowlist gate; D3D11 texture sampling,
> depth buffer, alpha blending, culling; WinRT Storage/Async/Package + MSIX
> manifest DLL activation; NDR conformant arrays + COM LocalServer32; ECDH
> P-256 / ECDSA P-384 + WinHTTP proxy Basic auth + chunked upload; token info,
> Job process list, SCM enumeration; perf/fuzz smoke and real-Windows oracle
> notes.

This plan lists every capability needed to run *modern* Windows 64-bit desktop
and CLI applications on windulator (base-linux first; easyos deferred), beyond
the P0–P2 work already landed.  "Modern" = Win10/11-era, MSVC/UCRT-built,
x86_64, Win32 + COM + (optionally) Direct2D/DirectWrite, CoreCLR .NET, or
self-contained/portable packaging.  Out of scope stays: 32-bit/WOW64, Win9x,
.NET Framework CLR, MSI as a product feature, GPU DirectX, full UWP/WinRT.

Each workstream has: goal, concrete API/COM surface (measured against the repo
at the time of writing), acceptance probe/gate, and dependencies.

---

## P3.0 Baseline: ABI / loader / CRT hardening

**Goal**: modern app imports never hit auto-stubs; 64-bit ABI and CRT edge
cases are complete enough for third-party apps.

- API-set schema: add explicit mapping for the Win10/11 contract groups not yet
  served (`api-ms-win-core-winrt-*`, `api-ms-win-shcore-*`, `api-ms-win-devices-*`,
  `api-ms-win-eventing-*`, `api-ms-win-appmodel-*`) — currently only 8 prefixes
  are mapped in `crates/rt/src/main.rs::API_SET_MAP`; unknown contracts fall
  back to the contract name and fail to load.
- `kernel32`/`kernelbase` split: modern apps import `kernelbase.dll` directly
  (not only via API sets); expose the same table under `kernelbase.dll`.
- UCRT: `_crt_*` variants, `setlocale`/`_create_locale`, `strtod`/`_wcstod_l`,
  `qsort_s`, `bsearch_s`, `_aligned_malloc/free`, `_dupenv_s`, `_wdupenv_s`,
  `__stdio_common_vfprintf_s`, `_get_osfhandle`, `_open_osfhandle`, `_fdopen`,
  `_wfdopen`, `_setmode(_O_U16TEXT/_O_WTEXT)`, `_lock_file`.
- MSVC C++ runtime (`msvcp140`/`concrt140`): `std::filesystem` path ops,
  `std::chrono` high-res clock, `std::regex`, `std::condition_variable_any`,
  `std::shared_mutex`, `std::async`/`future` thread pool hooks, `_Mtx_*` on
  real threads, `std::locale` facets for `wcout`.
- SEH: `SetUnhandledExceptionFilter` (currently 1 stub), `UnhandledExceptionFilter`,
  `RaiseFailFastException`, `AddVectoredContinueHandler`, `RtlCaptureStackBackTrace`.
- ABI gates: `symbol_gate`/`layout_gate`/`surface_gate`/`host_gate`/`autostub_gate`
  stay green; add a `modern_imports` gate that compiles probe apps importing the
  new surfaces above and requires 100% coverage with 0 auto-stub hits.
- **Acceptance**: probes in `tests/modern/` for each surface; `tests/run_all.sh`
  extended.

## P3.1 Imaging: WIC (`windowscodecs.dll`) + GDI+

**Goal**: apps that load/save/scale/encode images (editors, viewers, chat
clients, installers) work.

- WIC: `windowscodecs.dll` is currently **absent from `win32_surface.txt` and
  unimplemented**. Implement:
  - `IWICImagingFactory` (`CoCreateInstance(CLSID_WICImagingFactory)`),
    `IWICImagingFactory2`.
  - `IWICStream`, `IWICBitmapDecoder` + `IWICBitmapFrameDecode`
    (`GetSize`, `GetPixelFormat`, `CopyPixels`, `GetMetadataQueryReader`),
    `IWICBitmapEncoder` + `IWICBitmapFrameEncode` (`SetSize`, `SetPixelFormat`,
    `WritePixels`, `Commit`).
  - Codecs: PNG, JPEG, BMP, GIF, ICO (pure Rust: `png`, `jpeg-decoder`-style
    decoders or vendored minimal decoders; no C sources), TIFF optional.
  - `IWICBitmap`, `IWICBitmapScaler`, `IWICBitmapClipper`,
    `IWICFormatConverter`, `IWICBitmapLock`, `IWICColorContext`.
  - `IWICBitmapSource::CopyPixels` -> RGBA/BGRA buffers usable by D2D
    `CreateBitmapFromWicBitmap` / GDI.
- GDI+ (`gdiplus.dll`, 636 exports in surface, **zero implementations**):
  - `GdiplusStartup`/`GdiplusShutdown`, `GpGraphics` from HDC/HWND,
    `GpBitmap` (`GdipCreateBitmapFromFile`, `FromScan0`, `GetHBITMAP`,
    `GdipGetImageWidth/Height`), `GpImage` (`GdipLoadImageFromFile`,
    `GdipSaveImageToFile`), `GpGraphics` drawing (`GdipDrawImage*`,
    `GdipDrawString`, `GdipFillPath`, `GdipDrawPath`, `GdipFillRectangle`,
    `GdipDrawLine`, `GdipSetSmoothingMode`), `GpPen`/`GpBrush`/`GpPath`/
    `GpFont`/`GpStringFormat` basic properties.
  - Implement by translating to the existing software GDI/D2D surfaces.
- **Acceptance**: `tests/modern/imaging` probe: decode a PNG/JPEG/BMP/ICO
  (embedded byte arrays), encode PNG and re-decode (round-trip pixel compare),
  scale + format-convert, GDI+ draw image + string to a DIB and check pixels;
  Win11 golden for the WIC/GDI+ metadata lines.

## P3.2 Direct2D 1.1+ / DirectWrite 1+ depth

**Goal**: modern Direct2D/DirectWrite apps (which default to DeviceContext and
DW 1.x) render text, effects and bitmaps.

- D2D 1.1:
  - `ID2D1Factory1::CreateDevice` (software `ID2D1Device` over the existing
    software renderer), `ID2D1Device::CreateDeviceContext`,
    `ID2D1DeviceContext` (target bitmap, `SetTarget`, `DrawImage`,
    `DrawBitmap`, `CreateBitmapFromWicBitmap`, `DrawTextLayout`,
    `DrawGlyphRun`, `PushLayer`/`PopLayer` with bounds, `GetImageLocalBounds`).
  - `ID2D1Bitmap1` (DPI, options, `Map`/`Unmap`, `GetSurface` minimal),
    `ID2D1Image`/`ID2D1ImageSource` minimal, `ID2D1Effect` + built-in effects:
    `CLSID_D2D1Blur`, `CLSID_D2D1Shadow`, `CLSID_D2D1ColorMatrix`,
    `CLSID_D2D1Opacity`, `CLSID_D2D1Composite`, `CLSID_D2D1Crop`,
    `CLSID_D2D1Scale`, `CLSID_D2D1Transform`; `ID2D1EffectContext` and
    `ID2D1Properties` for effect parameter setting.
  - `ID2D1Factory2`/`3` QI already accepted; extend vtables with the 1.2/1.3
    factory methods as clean `E_NOTIMPL`.
- DirectWrite 1.x:
  - `IDWriteFactory1` (`GetEudcFontCollection`), `IDWriteFactory2`
    (`GetSystemFontFallback`, `CreateFontFallbackBuilder`),
    `IDWriteFactory3` (`CreateFontFaceReference`, `CreateGlyphRunAnalysis`).
  - `IDWriteTextLayout1` (`SetCharacterSpacing`, `SetPairKerning`,
    `GetCharacterSpacing`), `IDWriteTextLayout2` (trimming sign, `GetMetrics`).
  - `IDWriteFontFallback` + `IDWriteFontFallbackBuilder` with the existing
    fallback chain (DejaVu -> Mono -> Noto CJK -> WQY -> Droid -> Symbola).
  - `IDWriteFontFace` real `GetGlyphIndices`, `GetDesignGlyphMetrics`,
    `GetMetrics`, `GetGdiCompatibleMetrics`, `GetGlyphRunOutline`.
  - `DrawUnderline`/`DrawStrikethrough`/`DrawInlineObject` in the
    `IDWriteTextRenderer` path (currently no-ops in `lay_draw`).
  - `IDWriteFontCollection1`, `IDWriteFontFamily1` (`GetFontFaceReference`),
    `IDWriteFont3` (`GetFontFaceReference`, `HasCharacter`).
- **Acceptance**: extend `tests/d2d` (DeviceContext + Blur/Shadow effect
  pixels), `tests/dwrite` (CharacterSpacing, font fallback for CJK, glyph
  metrics, underline callback), Win11 golden for metrics lines.

## P3.3 Theming, DWM and window chrome

**Goal**: windows look/behave like a Win10/11 app (dark title bar, rounded
corners, backdrop, themed controls) without breaking classic fallback.

- DWM (`dwmapi.dll`, 42 exports, currently zero): `DwmSetWindowAttribute`
  (`DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_WINDOW_CORNER_PREFERENCE`,
  `DWMWA_BORDER_COLOR`, `DWMWA_CAPTION_COLOR`, `DWMWA_SYSTEMBACKDROP_TYPE`),
  `DwmGetWindowAttribute` (`DWMWA_EXTENDED_FRAME_BOUNDS`,
  `DWMWA_CLOAKED`), `DwmExtendFrameIntoClientArea`,
  `DwmEnableBlurBehindWindow`, `DwmIsCompositionEnabled`,
  `DwmFlush`, `DwmSetWindowAttribute` for Mica/Acrylic approximated by a
  blurred backdrop in the software compositor.
- UxTheme (`uxtheme.dll`, 82 exports): real `OpenThemeData`/`OpenThemeDataForDpi`
  handle, `DrawThemeBackground`/`DrawThemeText`/`DrawThemeEdge` for button,
  edit, combobox, scrollbar, tab, progress, listview header, menu,
  `GetThemeColor`/`GetThemeSysColor`/`GetThemeFont`/`GetThemePartSize`,
  `SetWindowTheme` (allows disabling themes), `IsThemeActive`/`IsAppThemed`
  true when themed, `BeginBufferedPaint`/`EndBufferedPaint`/`BufferedPaintInit`.
- `TaskDialog`/`TaskDialogIndirect` (modern common dialog) with a real window,
  command links, progress bar, verification checkbox.
- **Acceptance**: `tests/modern/theming` probe: `DwmSetWindowAttribute` dark
  mode flag readable via `DwmGetWindowAttribute`; `OpenThemeData` non-null;
  `DrawThemeBackground` paints non-background pixels into a DIB; TaskDialog
  window tree + click; Win11 golden for attribute values.

## P3.4 Modern shell / file dialogs / drag-drop / tray

**Goal**: apps that integrate with the shell work.

- COM file dialogs: `IFileOpenDialog`/`IFileSaveDialog`/`IFileDialog`
  (`Show`, `SetTitle`, `SetFileName`, `GetFileName`, `GetResults` ->
  `IShellItem`, `SetFileTypes`/`SetFileTypeIndex`, `SetOptions`:
  `FOS_ALLOWMULTISELECT`, `FOS_PICKFOLDERS`, `FOS_OVERWRITEPROMPT`,
  `FOS_FILEMUSTEXIST`), `IShellItem` (`GetDisplayName`,
  `GetAttributes`, `BindToHandler` minimal), `IShellItemArray`,
  `SHCreateItemFromParsingName`, `SHCreateItemFromIDList`,
  `IShellItemImageFactory` (thumbnail via WIC), `IFileOperation` (copy/move/
  delete/rename with progress).
- Shell execute/associations: `ShellExecuteExW` (open file/URL/folder with
  `SEE_MASK_NOCLOSEPROCESS`), `ShellExecuteW`, `.lnk` parse/create
  (`IShellLinkW` real `GetPath`/`SetPath`/`GetArguments`/`SetArguments`/
  `GetWorkingDirectory`/`SetWorkingDirectory`/`Resolve`; `IPersistFile::Load`/
  `Save`; MS-SHLLINK binary format), `SHGetFileInfoW` (icon index/attributes),
  `SHGetKnownFolderPath`/`SHGetFolderPathW`/`SHGetSpecialFolderPathW`
  (already partial), `SHBrowseForFolderW`.
- Tray/taskbar: `Shell_NotifyIconW` (add/modify/delete/version, `NIF_ICON`,
  `NIF_TIP`, `NIF_MESSAGE`, `NIM_ADD/MODIFY/DELETE/SETVERSION`),
  `ITaskbarList`/`ITaskbarList3` (`HrInit`, `SetProgressValue`,
  `SetProgressState`, `ThumbBarAddButtons`, `SetOverlayIcon`).
- Drag & drop: OLE `RegisterDragDrop`/`RevokeDragDrop`/`DoDragDrop` with
  `IDropTarget`/`IDropSource`/`IDataObject` (`CF_HDROP`, `CF_UNICODETEXT`),
  `OleSetClipboard`/`OleGetClipboard`, `WM_DROPFILES` + `DragAcceptFiles`/
  `DragQueryFileW`/`DragFinish`.
- **Acceptance**: `tests/modern/shell` probe: `IFileOpenDialog::Show` driven
  by scripted click returns `IShellItem` display name; `DoDragDrop` loop with
  a fake `IDropTarget`; `Shell_NotifyIconW` creates a tray entry rendered in
  the taskbar; `.lnk` round-trip; Win11 golden for `.lnk` fields.

## P3.5 DPI, multi-monitor, display configuration

**Goal**: apps render correctly on HiDPI and multi-monitor setups.

- `SetProcessDpiAwarenessContext`/`GetThreadDpiAwarenessContext`/
  `GetWindowDpiAwarenessContext`/`GetDpiFromDpiAwarenessContext`,
  `SetProcessDpiAwareness` (already partial), `GetDpiForMonitor` (real
  values), `GetDpiForWindow` (per-window DPI), `WM_DPICHANGED` delivery on
  `SetWindowPos`/monitor change, `AdjustWindowRectExForDpi`.
- Renderer scaling: GDI font sizes and control metrics scale with the window
  DPI; D2D/DWrite DPI (`SetDpi`) honoured (already partial); software
  compositor scales window bitmaps on monitor mismatch.
- Multi-monitor: `EnumDisplayMonitors`, `GetMonitorInfoW`, `MonitorFromWindow`,
  `MonitorFromPoint`, `MonitorFromRect`, `EnumDisplaySettingsW`,
  `ChangeDisplaySettingsExW` (report fixed virtual monitors: e.g. 1024x768 +
  1920x1080 via `WINDULATOR_MONITORS`), `GetSystemMetrics(SM_CMONITORS)`,
  `SystemParametersInfo(SPI_GETWORKAREA)`.
- **Acceptance**: `tests/modern/dpi` probe: `SetProcessDpiAwarenessContext` +
  `GetDpiForWindow` returns configured DPI (e.g. 144 via
  `WINDULATOR_DPI=144`), text renders larger (pixel-count check), `WM_DPICHANGED`
  delivered after moving to another monitor.

## P3.6 Input and interaction completeness

**Goal**: real desktop interaction beyond scripted clicks/keys.

- Mouse: `TrackMouseEvent` (`TME_LEAVE`/`TME_HOVER` -> `WM_MOUSELEAVE`/
  `WM_MOUSEHOVER`), `WM_SETCURSOR` + `SetCursor`/`LoadCursor` real cursor
  tracking, `ClipCursor`, `GetKeyState`/`GetAsyncKeyState` per thread,
  `GetKeyboardLayout`, `MapVirtualKeyW`, `VkKeyScanW`, `ToUnicodeEx`.
- Keyboard: full `WM_SYSKEYDOWN`/`WM_SYSCOMMAND` (Alt+Space, Alt+F4), menu
  mnemonics (`&File` + Alt), `WM_UNICHAR`, dead keys minimal.
- Touch/pen: `WM_POINTER*` minimal (enable/disable, `GetPointerInfo`).
- IME: `ImmGetContext`/`ImmSetCompositionWindow`/`ImmSetOpenStatus` already
  minimal; add `WM_IME_STARTCOMPOSITION`/`WM_IME_COMPOSITION`/`WM_IME_ENDCOMPOSITION`
  scripted input (`ime:...`), `ImmGetCompositionStringW` returning the
  composition string, `ImmSetCandidateWindow` no-op.
- Hotkeys / foreground: `RegisterHotKey`/`UnregisterHotKey` (`WM_HOTKEY`),
  `SetForegroundWindow`/`AllowSetForegroundWindow`/`GetForegroundWindow`,
  `WM_ACTIVATE`/`WM_ACTIVATEAPP`, `SetWindowPos` z-order `HWND_TOPMOST`.
- **Acceptance**: `tests/modern/input` probe: hover/leave, hotkey fires
  `WM_HOTKEY`, Alt+F4 closes window, scripted IME composition produces
  `WM_IME_COMPOSITION`; `tests/interaction` extended.

## P3.7 Threads, threadpool, IOCP, async I/O

**Goal**: apps that use overlapped I/O, thread pools and per-thread message
loops work correctly.

- Per-thread message queues: `PostThreadMessageW` to a thread without windows,
  `GetMessage`/`PeekMessage` per thread, `SendMessage` cross-thread blocking
  (with a real wait), `AttachThreadInput` minimal.
- Thread pool: `CreateThreadpoolWork`/`SubmitThreadpoolWork`/`WaitForThreadpoolWorkCallbacks`/
  `CloseThreadpoolWork`, `CreateThreadpoolTimer`/`SetThreadpoolTimer`,
  `CreateThreadpoolWait`/`SetThreadpoolWait`, `TrySubmitThreadpoolCallback`,
  `RegisterWaitForSingleObject`/`UnregisterWaitEx`, `CreateTimerQueue`/
  `CreateTimerQueueTimer`/`DeleteTimerQueueTimer` (currently stubs).
- IOCP: real `CreateIoCompletionPort` association with files/pipes/sockets,
  `GetQueuedCompletionStatus(Ex)` blocking with timeout, `PostQueuedCompletionStatus`,
  overlapped `ReadFile`/`WriteFile`/`WSARecv`/`WSASend` completion packets,
  `GetOverlappedResult(Ex)` (`bWait`), `CancelIo(Ex)`, `SetFileCompletionNotificationModes`.
- Synchronization: `CreateMutexExW`, `PulseEvent`, `CreateSRWLock` variants,
  `TryAcquireSRWLock*`, `SleepConditionVariableSRW`, `WaitOnAddress`/
  `WakeByAddressSingle` (present), `InitOnceBeginInitialize`/`Complete`,
  `CreateWaitableTimerExW`, `SetWaitableTimerEx`.
- **Acceptance**: `tests/modern/async` probe: threadpool work runs on another
  thread (thread id differs), timer fires, overlapped file read completes via
  IOCP with correct bytes, `WaitForSingleObject`/`SleepEx(TRUE)` APC delivery;
  stress loop with 8 threads × 10k operations; leak gate unchanged.

## P3.8 Networking and TLS

**Goal**: apps that talk HTTP(S), DNS, WebSocket or raw TCP work.

- WinHTTP real: `WinHttpOpen`/`Connect`/`OpenRequest`/`SendRequest`/
  `ReceiveResponse`/`QueryHeaders`/`ReadData`/`QueryDataAvailable`/
  `SetOption`/`WriteData` (POST), HTTPS via TLS (rustls or host OpenSSL
  through `windulator_sys`), chunked transfer, redirects, proxies
  (`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`), `WinHttpCrackUrl`/`WinHttpCreateUrl`,
  `WinHttpSetTimeouts`, async callbacks/status.
- WinINet minimal (`InternetOpen*`/`InternetOpenUrl*`/`InternetReadFile`/
  `HttpSendRequest*`) — modern apps still use it occasionally.
- Winsock: `WSASocketW`, `WSASend`/`WSARecv` (overlapped), `WSAConnect`,
  `WSAIoctl` (`SIO_GET_EXTENSION_FUNCTION_POINTER`, `FIONBIO`, `SIO_KEEPALIVE_VALS`),
  `WSAPoll`, `select` (present), `getaddrinfo`/`GetAddrInfoW` (present),
  `inet_pton`/`inet_ntop`, `setsockopt`/`getsockopt` for common options,
  IPv6, `WSAGetLastError` thread-local.
- DNS: `DnsQuery_W`/`DnsRecordListFree` via host resolver; `getnameinfo`.
- **Acceptance**: `tests/modern/net` probe against a local Python HTTP/HTTPS
  server (self-signed CA injected via `WINDULATOR_CA` or `SSL_CERT_FILE`):
  WinHTTP GET/POST/redirect/chunked, HTTPS, Winsock overlapped send/recv,
  WSAPoll; 0 auto-stub.

## P3.9 Crypto and certificates

**Goal**: apps that verify signatures, use TLS client certs, or call
`BCryptSignHash` work.

- CNG: RSA/ECDSA key generation (`BCryptGenerateKeyPair`,
  `BCryptFinalizeKeyPair`), import/export (`BCryptImportKeyPair`,
  `BCryptExportKey`), `BCryptSignHash`/`BCryptVerifySignature` (RSA PKCS#1
  v1.5/PSS, ECDSA P-256/P-384), `BCryptCreateHash`/`BCryptHashData`/
  `BCryptFinishHash` (SHA1/256/384/512 already partial), `BCryptEncrypt`/
  `BCryptDecrypt` AES-CBC/GCM (partial), `BCryptDeriveKeyPBKDF2`,
  `BCryptGenRandom` (present).
- Crypt32: `CertOpenSystemStoreW`/`CertOpenStore`, `CertEnumCertificatesInStore`,
  `CertGetCertificateChain`, `CertVerifyCertificateChainPolicy`,
  `CertFindCertificateInStore`, `CryptDecodeObjectEx`/`CryptEncodeObjectEx`
  (X.509/PKCS#7 minimal), `CryptQueryObject`, `CryptVerifySignatureW`,
  `PFXImportCertStore`/`PFXVerifyPassword`.
- **Acceptance**: `tests/modern/crypto` probe: RSA-2048 sign/verify,
  ECDSA P-256 sign/verify, PBKDF2 vector, X.509 self-signed decode + chain
  verify against Win11 golden bytes (public key/serial/subject).

## P3.10 COM / shell / structured storage breadth

**Goal**: apps that use COM beyond `CoCreateInstance` basics work.

- `CoInitializeEx` (STA/MTA, refcount, `CoUninitialize`), `CoRegisterClassObject`/
  `CoRevokeClassObject`, `IClassFactory` real call path, `CoGetClassObject`,
  `CoCreateInstanceEx`, `CoTaskMemAlloc/Free/Realloc` (present),
  `CoGetMalloc`, `StringFromCLSID`/`CLSIDFromString`/`StringFromGUID2` (present),
  `CLSIDFromProgID`/`ProgIDFromCLSID` (registry `CLSID` lookup).
- `IStream`/`IStorage`/`IEnumSTATSTG` (structured storage over files),
  `CreateStreamOnHGlobal`, `GetHGlobalFromStream`, `StgOpenStorage(Ex)`,
  `StgCreateDocfile`.
- Shell data: `IDataObject` (CF_HDROP/CF_UNICODETEXT/CF_BITMAP),
  `OleSetClipboard`/`OleGetClipboard`, `IShellItem`/`IShellItem2`,
  `IShellFolder` (present partial), `IEnumIDList` (present), `SHGetDesktopFolder`,
  `SHParseDisplayName`, `ILCreateFromPathW`/`ILFree` (present).
- **Acceptance**: `tests/modern/com` probe: STA/MTA init counts, registered
  class factory returns object, `IStream` round-trip over memory, `IStorage`
  substorage round-trip, `IDataObject` drag payload; Win11 golden for
  ProgID/CLSID mapping.

## P3.11 File system, change notification, console

**Goal**: editors, sync tools, build tools and CLI apps behave like on Windows.

- File system: `ReadDirectoryChangesW`/`FindFirstChangeNotificationW` real
  (inotify-backed via `windulator_sys`), `GetFinalPathNameByHandleW`,
  `CopyFile2`, `MoveFileExW` (`MOVEFILE_REPLACE_EXISTING`/`COPY_ALLOWED`),
  `CreateHardLinkW` (present), `CreateSymbolicLinkW`/`GetFileAttributesExW`,
  `SetFileInformationByHandle`/`GetFileInformationByHandleEx`
  (`FILE_BASIC_INFO`/`FILE_STANDARD_INFO`/`FILE_NAME_INFO`),
  `CreateFile2`, `GetDiskFreeSpaceExW` (present), `GetVolumeInformationW`,
  `FindFirstFileExW` (`FIND_FIRST_EX_LARGE_FETCH`), `GetLongPathNameW`/
  `GetShortPathNameW`, `GetTempPath2W` (present), `GetTempFileNameW`,
  `SetFileTime`/`GetFileTime`/`SetEndOfFile` (present), `LockFileEx`/`UnlockFileEx`.
- Console: VT sequence processing in `WriteConsoleW`/`WriteFile` to console
  (`ENABLE_VIRTUAL_TERMINAL_PROCESSING`, SGR colors, cursor movement, erase),
  `GetConsoleScreenBufferInfo(Ex)`, `SetConsoleCursorPosition`,
  `SetConsoleTitleW`, `GetConsoleMode`/`SetConsoleMode` flags,
  `ReadConsoleInputW` with key/mouse/resize events, `PeekConsoleInputW`,
  `WriteConsoleOutputCharacterW`, `AttachConsole`/`FreeConsole`/`AllocConsole`.
- **Acceptance**: `tests/modern/fs` probe: write file, read change
  notification after rename/create, `CopyFile2` progress callback, `GetFinalPathNameByHandleW`;
  console probe with VT output produces expected screen buffer (colors + cursor).

## P3.12 Packaging, WinRT stub and system integration

**Goal**: apps that assume a Windows 10/11 system API surface either work or
degrade cleanly; packaging/updaters behave.

- WinRT projection minimal: `RoInitialize`/`RoUninitialize` (present),
  `WindowsCreateString`/`WindowsCreateStringReference`/`WindowsDeleteString`/
  `WindowsGetStringRawBuffer`, `RoGetActivationFactory` returning
  `E_NOTIMPL`/`REGDB_E_CLASSNOTREG` cleanly, `RoActivateInstance` — apps that
  probe WinRT must fall back to Win32 without crashing.
- AppModel/package identity: `GetCurrentPackageFullName` (`APPMODEL_ERROR_NO_PACKAGE`),
  `GetCurrentPackageId`, `GetPackageFamilyName`, `AppPolicyGetProcessTerminationMethod`
  (present), `GetCurrentApplicationUserModelId`.
- Installer/update helpers: `GetFileVersionInfoSizeW`/`GetFileVersionInfoW`/
  `VerQueryValueW` (present partial), `WinVerifyTrust` (via Crypt32),
  `CreateProcessW` with `STARTUPINFOEX`/attribute lists,
  `SetDefaultDllDirectories`/`AddDllDirectory`, `GetProcAddress` delay-load.
- System info: `GetSystemInfo`/`GetNativeSystemInfo`, `GlobalMemoryStatusEx`,
  `GetLogicalProcessorInformation(Ex)`, `GetComputerNameExW`, `GetUserNameExW`
  (present), `GetVersionExW` (10.0.19045 compatibility), `IsWow64Process2`,
  `GetSystemTimePreciseAsFileTime` (present), `QueryUnbiasedInterruptTime`.
- **Acceptance**: `tests/modern/sys` probe: version reports Win10 19045,
  package identity returns no-package error, `WinVerifyTrust` on unsigned
  file returns `TRUST_E_NOSIGNATURE`, `CreateProcessW` with attribute list,
  `AddDllDirectory` + `LoadLibraryExW(LOAD_LIBRARY_SEARCH_USER_DIRS)`.

---

## Sequencing and gates

| Order | Stream | Depends on | New gate |
|---|---|---|---|
| 1 | P3.0 baseline/ABI | — | `tests/modern/abi` |
| 2 | P3.11 fs + console (quick wins, used by many apps) | P3.0 | `tests/modern/fs` |
| 3 | P3.1 imaging WIC + GDI+ | P3.0 | `tests/modern/imaging` |
| 4 | P3.2 D2D1.1 + DW1.x | P3.0, P3.1 (WIC bitmap) | extend `tests/d2d`, `tests/dwrite` |
| 5 | P3.3 theming/DWM | P3.2 | `tests/modern/theming` |
| 6 | P3.4 shell/dialogs/drag/tray | P3.1, P3.10 | `tests/modern/shell` |
| 7 | P3.5 DPI/monitors | P3.3 | `tests/modern/dpi` |
| 8 | P3.6 input/IME/hotkeys | P3.0 | `tests/modern/input` |
| 9 | P3.7 threads/pool/IOCP | P3.0 | `tests/modern/async` |
| 10 | P3.8 net/TLS | P3.9 (TLS keys) | `tests/modern/net` |
| 11 | P3.9 crypto/certs | P3.0 | `tests/modern/crypto` |
| 12 | P3.10 COM/storage | P3.4 | `tests/modern/com` |
| 13 | P3.12 packaging/WinRT stub/sys | P3.0 | `tests/modern/sys` |

**Global acceptance for every stream**
1. Probe(s) compiled against real SDK headers; Win11 golden captured with
   `winvm/g.py` for deterministic lines.
2. `symbol_gate`/`layout_gate`/`surface_gate`/`host_gate`/`autostub_gate` PASS;
   `autostub_baseline.json` stays empty for every app in the list.
3. `tests/run_all.sh` adds the new gate; existing 45 gates stay green.
4. Every new `extern "win64"` export gets its arity checked by `symbol_gate`
   metadata (fix mismatches before commit).
5. Docs: update `Develop.md` §6 and `docs/PLAN.md` with the stream evidence.

**P6 plan (2026-12-30)**: the next phase — modern application *development*
(WinUI 3, Flutter, Electron, Unity, WPF) inside windulator and cross-platform
behaviour parity — is planned in `docs/P6_PLAN.md` (P6.0 strictness +
differential oracle, P6.1 toolchain bootstrap, P6.2 real GPU stack, P6.3
text/composition, P6.4 WinRT/WinUI/MSIX, P6.5 .NET desktop incl. WPF, P6.6
application matrix).  WPF is explicitly *not* legacy and is a required P6.5
acceptance target.

**Explicit non-goals** (do not spend time here): 32-bit/WOW64, ARM64, Win9x,
.NET Framework CLR, MSI as a first-class installer, GPU Direct3D/DXGI,
full UWP/WinRT app container, kernel drivers, multi-user sessions.
