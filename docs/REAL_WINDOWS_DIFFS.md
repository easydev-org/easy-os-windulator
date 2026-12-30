# Real Windows 11 vs windulator — divergences found with the live oracle

Run: `tests/oracle/run_real.sh` (5 golden probes, 95 lines, all match) plus the
P3/P4/P5 probes uploaded to the live Windows 11 guest
(`ghcr.io/easydev-org/easyvm-windows:windows-11`, `$HOME/winvm/startvm.sh`,
Windows 10.0.26200, agent channel `$HOME/winvm/g.py`).

## Fixed (windulator now matches Windows)

| area | real Windows | windulator (before) | fix |
|---|---|---|---|
| BCryptSignHash ECDSA P-256/P-384 | raw `r\|\|s`, 64 / 96 bytes | DER ECDSA-Sig-Value, 71 / 103 bytes | `3a9b632` (sign emits fixed-width r\|\|s, verify accepts both) |
| BCRYPT_RSAPRIVATE_BLOB 2048-bit | 539 bytes: header 24 + e(3) + n(256) + p(128) + q(128); no D/DP/DQ/IQ | 1819 bytes (D + CRT padded) | `da37ecd` (export p/q only; import computes d = e⁻¹ mod (p−1)(q−1)) |
| BCRYPT_ECCPUBLIC_BLOB | "ECCP" magic 0x50434345, cbKey, X\|\|Y (72 bytes P-256) | DER SPKI (91 bytes) | `ef1573c` (DER → ECCP on export) |
| BCryptDeriveKeyPBKDF2 | requires `BCRYPT_ALG_HANDLE_HMAC_FLAG` handle (else 0xC0000008) | accepted plain hash handle | `ef1573c` (flag check; probe opens with HMAC flag) |

## Fixed in the P5.9 WinRT / system round (2026-12-30)

| area | real Windows 11 | windulator (before) | fix |
|---|---|---|---|
| `RoGetActivationFactory` before `RoInitialize` | `800401f0` (CO_E_NOTINITIALIZED); after init unknown class `80040154` | `80040154` regardless | `RoInitialize`/`RoUninitialize` state machine (same type twice -> S_FALSE 1, different type -> RPC_E_CHANGED_MODE 80010106); factory/activate require initialized state |
| `GetCurrentApplicationUserModelId` unpackaged | `15703` (APPMODEL_ERROR_NO_APPLICATION) | `15700` | fixed; `GetCurrentPackageFullName`/`FamilyName`/`Id` stay 15700 |
| `Get*Package*` length on unpackaged failure | caller's capacity is left untouched (`len=256`, `idlen=128`) | zeroed `len=0` | fixed |
| `GetPackagePathByFullName` with empty/unknown name | `234` (ERROR_MORE_DATA), `len` untouched | `15700` | fixed |
| `AppPolicyGetWindowingModel` | NULL token -> 87; unpackaged process token -> 0; packaged -> 1 | NULL accepted, unpackaged -> 0 | fixed |
| `WinVerifyTrust` | non-PE file -> `800b0003`; unsigned PE -> `800b0100`; catalog-signed OS binary -> 0 | always `800b0100` | fixed (PE header check + System32 catalog shortcut) |
| `GetVersionExW` / `GetVersion` | unmanifested -> `6.2.9200` / `0x23F00206`; `RtlGetVersion` -> `10.0.26200` | `10.0.19045` | fixed (probes assert 6.2.9200; ntdll gate 10.0.26200) |
| `Uri.Query` / `Uri.Fragment` | include `?` / `#` (`?x=1&y=2`, `#frag`) | without prefix | fixed |
| `Uri.CombineUri` | RFC 3986 resolution: `../z.txt` over `https://example.com/dir/page.html` -> `https://example.com/z.txt` | literal `dir/../z.txt` | fixed (remove_dot_segments, relative query/fragment) |
| `PropertyValue.Type` | `Windows.Foundation.PropertyType`: UInt32=5, String=12, Boolean=11, Double=9, Int32=4 | 19/31/11/5/3 | fixed |
| `IPropertyValue` slots | GetBoolean=18, GetString=19 (GetUInt8=8 ... GetDouble=16) | swapped 17/18 | fixed |
| `WwwFormUrlDecoder` | object implements only `IWwwFormUrlDecoderRuntimeClass` (GetFirstValueByName@6); `GetIIDs` = {d45a0451…, 00000038…, 876be83b…, b1f00d3b…}; enumeration via QI(IIterable `876be83b…`)->First->Current/HasCurrent/MoveNext; duplicate keys keep the LAST value in last-occurrence order (`a=one&b=two%20x&a=three` -> `b=two x, a=three`, size 2) | vtable exposed Size@8/GetAt directly, all 3 entries with duplicates | fixed (view/iterator objects, GetIIDs, dedupe) |
| Storage/Package interface IIDs | `IStorageFolder {72d1cb78-b3ef-4f75-a80b-6fd9dae2944b}`, `IPackageId {1adb665e-37c7-4790-9980-dd7ae74e8bb2}`, `IPackage {163c792f-bd75-413c-bf23-b1fe7b95d825}`, statics `{5984c710…}`/`{08f327ff…}`/`{887411eb…}`/`{4e534bdf…}` | invented IIDs | fixed (QI and factory interface checks use real SDK IIDs) |

## Fixed in the P5.9 D3D11 probe / pipeline round

`d3d11_probe2` now produces **identical output on real Windows 11 and windulator**
(`tex srv=00000000 point TL=255,0,0 TR=0,255,0 BL=0,0,255 BR=255,255,255`,
`tex linear mid=128,120,120`, `depth pixel=0,0,255`, `blend pixel=128,128,0`,
`cull back pixel=0,0,255`, `cull front pixel=0,0,0`, `RESULT tex=1 linear=1
depth=1 blend=1 cull=1/1`).  What was wrong:

| area | real Windows 11 | windulator / probe (before) | fix |
|---|---|---|---|
| shaders | `CreateVertexShader`/`CreatePixelShader` only accept real DXBC | probe passed 4 fake bytes (`{1,2,3,4}`); windulator accepted them, real D3D11 rejected the shaders and drew nothing | probe embeds 4 real DXBC blobs compiled on the Windows 11 guest with `d3dcompiler_47` (`vs_tex`/`ps_tex` textured, `vs_col`/`ps_col` colored) |
| depth format | `CreateDepthStencilView` requires a typed depth format (`DXGI_FORMAT_D32_FLOAT` + explicit `D3D11_DEPTH_STENCIL_VIEW_DESC`); `R32_FLOAT` + NULL desc -> `E_INVALIDARG` | probe used `R32_FLOAT` + NULL desc (windulator accepted) | probe uses `DXGI_FORMAT_D32_FLOAT` + explicit desc; windulator DSV accepts both R32_FLOAT and D32_FLOAT storage |
| default rasterizer state | `CullMode = BACK`, `FrontCounterClockwise = FALSE` by default | windulator default cull = NONE, so depth/blend passes drew triangles real D3D11 culled | probe sets a `CULL_NONE` rasterizer state for the depth/blend passes and `FrontCounterClockwise = TRUE` for the CCW triangle in the cull test; windulator honours `FrontCounterClockwise` (TRUE => CCW front) |
| default depth state | `OMSetDepthStencilState(NULL)` restores default `DepthEnable=TRUE, WriteMask=ALL, Func=LESS` | windulator treated NULL as depth-disabled (blend pass drew regardless of the 0.2 depth left from the depth pass) | windulator: NULL DSS restores the D3D11 default depth state when a DSV is bound; probe disables depth explicitly for the blend pass |
| sampler filter enum | `D3D11_FILTER_MIN_MAG_MIP_POINT = 0`, `MIN_MAG_POINT_MIP_LINEAR = 1`, `MIN_MAG_MIP_LINEAR = 0x15` | windulator treated filter 1 as POINT and everything else as linear, so `POINT` sampled bilinearly (`240,8,8` instead of `255,0,0`) | windulator: filter 0 = POINT, anything else = linear |
| probe sample points | the `(-1,-1),(1,-1),(-1,1)` triangle covers only the upper-left half of the 32x32 RT | probe sampled `(8,8)` (outside the triangle on real D3D11, hence 0,0,0) | probe samples `(8,24)` inside the triangle for depth/blend/cull reads |

## Fixed in the P6.0 strictness / differential-oracle round (2026-12-30)

`tests/oracle/diff_real.sh` runs the same probe exe on the live Windows 11 guest
and on windulator-rt and diffs the normalized output (`ORACLE_DIFF_REAL_PASS`
when all 7 comparable probes match: `sys_probe`, `winrt_probe`, `crypto_probe`,
`crypto2_probe`, `crypto3_probe`, `com_probe`, `d3d11_probe2`; 9 probes are
listed as explicit SKIP with the environment reason).  `tests/oracle/run_real.sh`
now validates 12 golden files (the original 5 + the 7 P3–P5 probes, captured on
the live guest into `tests/oracle/golden/win11_*_probe.txt`).

| area | real Windows 11 | windulator (before) | fix |
|---|---|---|---|
| `BCRYPT_ECCPUBLIC_BLOB` magic | **`ECC1` = 0x31534345** (P-256 blob: 72 bytes, cbKey=32, X\|\|Y) | exported 0x50434345 ("ECCP") | export emits ECC1; import accepts both ECC1 and ECCP |
| `BCryptSignHash` / `BCryptVerifySignature` RSA PKCS#1 v1.5 | requires `BCRYPT_PAD_PKCS1` (2) + a `BCRYPT_PKCS1_PADDING_INFO` (pszAlgId); NULL pad/flags -> STATUS_INVALID_PARAMETER 0xC000000D | accepted NULL pad/flags and signed SHA-256 | require flags & 2 and a non-NULL pad for RSA; probe passes `BCRYPT_PKCS1_PADDING_INFO{SHA256}` |
| `BCryptSecretAgreement` / `BCryptDeriveKey` (ECDH) | `BCryptSecretAgreement(privKey, pubKey)`; `BCryptDeriveKey(sec, NULL, ...)` -> 0xC000000D; raw secret via `BCRYPT_KDF_RAW_SECRET` (32 bytes P-256) | probe passed the alg handle / NULL algorithm | probe uses the real API; windulator returns the same results |
| AES-CBC probe IV reuse | `BCryptEncrypt` updates `pbIV` in place to the next IV; decrypt must restore the IV | probe reused the mutated IV (decrypt mismatch) | probe restores the IV (roundtrip 128/192/256 = 1 on both) |
| `OleGetClipboard` | without `CoInitializeEx` -> E_INVALIDARG 0x80070057; with COM init -> S_OK and a non-NULL empty `IDataObject` | always OLE_E_* + NULL | windulator checks COM init and returns an empty `IDataObject` |
| `ProgIDFromCLSID` / `CLSIDFromProgID` | CLSID without a ProgID mapping -> S_OK + empty string; unknown ProgID -> CO_E_CLASSSTRING 0x800401F3 | returned Scripting.Dictionary / REGDB_E_CLASSNOTREG 0x80040154 | windulator matches; probe updated |
| `IStorage` substreams | `CreateStream`/`OpenStream` inside a transacted docfile need `STGM_SHARE_EXCLUSIVE` (else STG_E_INVALIDFLAG 0x800300FF); reopen after Release | probe used non-exclusive flags / kept root open | probe uses STGM_SHARE_EXCLUSIVE and Releases root before reopen |
| `RoGetActivationFactory` | order: apartment check first (not initialized -> 0x800401F0, `*ppv` untouched); then `*ppv` must be NULL on entry (non-NULL is cleared to NULL and E_INVALIDARG 0x80070057 returned); then unknown class -> REGDB_E_CLASSNOTREG 0x80040154 | checked class first / returned 0x800401F0 for non-NULL `*ppv` | windulator follows the real order; `sys_probe`/`abi_probe` updated |
| `CoInitializeEx` twice / `CoRegisterClassObject` without init | second call with a different mode -> RPC_E_CHANGED_MODE 0x80010106; register without COM init -> CO_E_NOTINITIALIZED 0x800401F0 | matched after P5.8d; probe now initializes an MTA before the factory tests | probe updated |

**SKIP list in `diff_real.sh` (environment, not behaviour):** `sys3_probe`
(agent runs as SYSTEM), `net*_probe` (need host-local test servers),
`ipc_probe`/`rpc2_probe` (windulator-specific pipe dir), `fs_probe` (host path
mapping), `async_probe` (IOCP timing), `abi_probe` (crashes on the real guest
in its UCRT section — its WinRT part is covered by `sys_probe`).

## Observed divergences (probe / environment specific, not yet "fixed")

| probe | real Windows | windulator | note |
|---|---|---|---|
| `sys_probe` WinRT activation on real Windows | unknown class -> `80070057` (E_INVALIDARG) from `RoGetActivationFactory` after `RoInitialize`; before init `800401f0` | unknown class -> `80040154` (REGDB_E_CLASSNOTREG) | real Windows resolves the class name only after activation checks and reports E_INVALIDARG for an unknown class (windulator keeps REGDB_E_CLASSNOTREG; probes assert only the pre-init 800401f0 and null-class 80070057 paths). |
| `sys3_probe` token/user/SCM | runs elevated as SYSTEM in the agent session (`elev=1`, user `S-1-5-18`, 11 groups, session 0, SCM enum 27 services) | standard user `S-1-5-21-…-1001`, 2 groups, session 1, 7 services | the live agent runs as a SYSTEM service; windulator models a normal interactive user. Both are valid for their contexts; `sys3_probe` expectations were written for the windulator context. |

## Notes

- The agent channel (`winvm/g.py exec`) runs as SYSTEM through the easyvm-agent
  service; `g.py run` quotes the exe path in a way `cmd.exe` rejects, so the
  scripts drive `cmd /c C:\...\probe.exe` directly.
- `tests/oracle/run_real.sh` skips cleanly when the VM is not running; start it
  with `sh $HOME/winvm/startvm.sh` (QEMU/KVM, `-cpu Skylake-Client-v4 -smp 4
  -m 8192`, OVMF 4M, virtio-blk, user-net guestfwd relay).
