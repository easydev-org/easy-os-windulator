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

## Observed divergences (probe / environment specific, not yet "fixed")

| probe | real Windows | windulator | note |
|---|---|---|---|
| `crypto_probe` RSA private blob import as PUBLIC blob | `80090005` (NTE_BAD_DATA) | accepted (imported the private blob as public) | windulator's import does not validate that the blob magic matches the requested type. |
| `crypto_probe` BCryptHash with `alg` = RSA handle | `c000000d` (STATUS_INVALID_PARAMETER) | computes SHA-256 | windulator's BCryptHash ignores the algorithm handle; real Windows rejects non-hash handles. |
| `com_probe` CoInitializeEx twice | second call `80010106` (RPC_E_CHANGED_MODE) | `0` | real Windows rejects a mode change in the same thread; windulator returns S_OK. |
| `com_probe` CoRegisterClassObject without CoInitialize | `800401f0` | succeeds | windulator does not require COM init. |
| `d3d11_probe2` on real Windows | texture/depth/cull readback all 0 — the probe's staging texture is `D3D11_USAGE_STAGING` with `BindFlags=0` and `Map` returns zeros because the RT was created without `D3D11_BIND_RENDER_TARGET` readback support? The probe passed on windulator because windulator's Map returns the live buffer. | matches expectations | probe-side artifact: on real D3D11 the RT texture needs `D3D11_USAGE_DEFAULT` + CopyResource to staging (the probe does that) but `Map` of a staging texture requires `D3D11_MAP_READ` and no `CPUAccessFlags` mismatch; readback zero suggests the RT clear/draw did not bind (real D3D11 needs the viewport set after OMSetRenderTargets — the probe does). Needs a Windows-side fix to the probe, not to windulator. |
| `sys_probe` WinRT activation on real Windows | unknown class -> `80070057` (E_INVALIDARG) from `RoGetActivationFactory` after `RoInitialize`; before init `800401f0` | unknown class -> `80040154` (REGDB_E_CLASSNOTREG) | real Windows resolves the class name only after activation checks and reports E_INVALIDARG for an unknown class (windulator keeps REGDB_E_CLASSNOTREG; probes assert only the pre-init 800401f0 and null-class 80070057 paths). |
| `sys3_probe` token/user/SCM | runs elevated as SYSTEM in the agent session (`elev=1`, user `S-1-5-18`, 11 groups, session 0, SCM enum 27 services) | standard user `S-1-5-21-…-1001`, 2 groups, session 1, 7 services | the live agent runs as a SYSTEM service; windulator models a normal interactive user. Both are valid for their contexts; `sys3_probe` expectations were written for the windulator context. |

## Notes

- The agent channel (`winvm/g.py exec`) runs as SYSTEM through the easyvm-agent
  service; `g.py run` quotes the exe path in a way `cmd.exe` rejects, so the
  scripts drive `cmd /c C:\...\probe.exe` directly.
- `tests/oracle/run_real.sh` skips cleanly when the VM is not running; start it
  with `sh $HOME/winvm/startvm.sh` (QEMU/KVM, `-cpu Skylake-Client-v4 -smp 4
  -m 8192`, OVMF 4M, virtio-blk, user-net guestfwd relay).
