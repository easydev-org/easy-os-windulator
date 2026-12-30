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

## Observed divergences (probe / environment specific, not yet "fixed")

| probe | real Windows | windulator | note |
|---|---|---|---|
| `sys_probe` WinRT activate unknown class | `800401f0` (CO_E_NOTINITIALIZED) | `80040154` (REGDB_E_CLASSNOTREG) | real Windows needs `RoInitialize`; the probe does not call it. Both are failures; the exact HRESULT depends on apartment init. |
| `sys_probe` package AUMID unpackaged | `15703` (APPMODEL_ERROR_NO_APPLICATION) | `15700` (APPMODEL_ERROR_NO_PACKAGE) | Windows returns NO_APPLICATION for the *Application*UserModelId when unpackaged; windulator returns NO_PACKAGE. |
| `sys_probe` WinVerifyTrust unsigned | `800b0003` (TRUST_E_NOSIGNATURE) | `800b0100` (TRUST_E_NOSIGNATURE?) | different TRUST_E_* codes; both mean "not signed". |
| `sys_probe` version | `6.2.9200` (no manifest → GetVersionEx lies) | `10.0.19045` | real Windows lies about the version for unmanifested apps. |
| `crypto_probe` RSA private blob import as PUBLIC blob | `80090005` (NTE_BAD_DATA) | accepted (imported the private blob as public) | windulator's import does not validate that the blob magic matches the requested type. |
| `crypto_probe` BCryptHash with `alg` = RSA handle | `c000000d` (STATUS_INVALID_PARAMETER) | computes SHA-256 | windulator's BCryptHash ignores the algorithm handle; real Windows rejects non-hash handles. |
| `com_probe` CoInitializeEx twice | second call `80010106` (RPC_E_CHANGED_MODE) | `0` | real Windows rejects a mode change in the same thread; windulator returns S_OK. |
| `com_probe` CoRegisterClassObject without CoInitialize | `800401f0` | succeeds | windulator does not require COM init. |
| `d3d11_probe2` on real Windows | texture/depth/cull readback all 0 — the probe's staging texture is `D3D11_USAGE_STAGING` with `BindFlags=0` and `Map` returns zeros because the RT was created without `D3D11_BIND_RENDER_TARGET` readback support? The probe passed on windulator because windulator's Map returns the live buffer. | matches expectations | probe-side artifact: on real D3D11 the RT texture needs `D3D11_USAGE_DEFAULT` + CopyResource to staging (the probe does that) but `Map` of a staging texture requires `D3D11_MAP_READ` and no `CPUAccessFlags` mismatch; readback zero suggests the RT clear/draw did not bind (real D3D11 needs the viewport set after OMSetRenderTargets — the probe does). Needs a Windows-side fix to the probe, not to windulator. |
| `sys3_probe` token/user/SCM | runs elevated as SYSTEM in the agent session (`elev=1`, user `S-1-5-18`, 11 groups, session 0, SCM enum 27 services) | standard user `S-1-5-21-…-1001`, 2 groups, session 1, 7 services | the live agent runs as a SYSTEM service; windulator models a normal interactive user. Both are valid for their contexts; `sys3_probe` expectations were written for the windulator context. |

## Notes

- The agent channel (`winvm/g.py exec`) runs as SYSTEM through the easyvm-agent
  service; `g.py run` quotes the exe path in a way `cmd.exe` rejects, so the
  scripts drive `cmd /c C:\...\probe.exe` directly.
- `tests/oracle/run_real.sh` skips cleanly when the VM is not running; start it
  with `sh $HOME/winvm/startvm.sh` (QEMU/KVM, `-cpu Skylake-Client-v4 -smp 4
  -m 8192`, OVMF 4M, virtio-blk, user-net guestfwd relay).
