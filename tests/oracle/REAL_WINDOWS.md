# Real Windows 11 oracle

`tests/oracle/run.sh` compares the Win32 behavior probes against committed
golden files (`tests/oracle/golden/win11_*.txt`) captured on a real Windows 11
guest.  `tests/oracle/run_real.sh` runs the SAME probes on a **live** Windows 11
VM and re-validates the golden files end-to-end (skips cleanly when the VM is
not running, so it is safe in the default matrix).

## The VM

The disk is the published `ghcr.io/easydev-org/easyvm-windows:windows-11`
image (10.9 GB compressed `windows-11.raw.zst`, 128 GiB sparse raw) — the
same disk the easyvm-windows CI uses.  On this host it lives in
`$HOME/winvm/`:

| file | purpose |
|---|---|
| `windows-11.raw` (+ `.zst`) | the Windows 11 24H2/25H2 disk (already decompressed) |
| `OVMF_VARS.fd` | UEFI variables copy (from `/usr/share/OVMF/OVMF_VARS_4M.fd`) |
| `agentserver.py` | host-side easyvm-agent protocol v2 server (protobuf over TCP, JSON-lines on `ctl.sock`) |
| `relay.py` | QEMU user-net `guestfwd` relay from the guest to `127.0.0.1:47591` |
| `g.py` | control helper: `exec` / `put` / `get` / `run` |
| `startvm.sh` | boots QEMU/KVM with the disk + agent channel |

`startvm.sh` uses the required machine shape (Windows 11 24H2 refuses to boot
on `qemu64`/1 core — see the easyvm-windows README):

```
qemu-system-x86_64 -machine q35,accel=kvm,vmport=off \
  -cpu Skylake-Client-v4 -smp 4 -m 8192 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
  -drive if=pflash,format=raw,file=OVMF_VARS.fd \
  -drive file=windows-11.raw,format=raw,if=virtio \
  ... -netdev user,id=n0,net=172.30.0.0/24,host=172.30.0.2,\
guestfwd=tcp:172.30.0.1:47590-cmd:"python3 $HOME/winvm/relay.py" ...
```

The guest image has `easyvm-agent.exe` installed as a SYSTEM startup task; it
dials `172.30.0.1:47590` (the guestfwd relay) which forwards to
`agentserver.py` on `127.0.0.1:47591`.  The VM reaches its desktop in ~1–2
minutes under KVM; the agent then answers `ping`/`info`/`exec` on
`$HOME/winvm/ctl.sock`.

## Usage

```sh
sh $HOME/winvm/startvm.sh                  # boot the disk (KVM)
python3 $HOME/winvm/g.py exec "cmd /c ver" # smoke: agent + cmd
./tests/oracle/run_real.sh                 # run probes on the live VM, compare with golden
```

`run_real.sh` uploads `probe.exe`/`probe2.exe`/`probe3.exe`/`probe_gui.exe`/
`probe4.exe` to `C:\Users\user\AppData\Local\Temp\`, runs them via
`cmd /c` (the g.py `run` helper's quoted path is rejected by cmd.exe), applies
the same normalizations as `run.sh` and prints
`REAL_WINDOWS_ORACLE_PASS` when all five golden files still match the live
Windows 11 output.

## Re-capturing golden files

If a probe changes intentionally, re-capture on the live VM:

```sh
python3 $HOME/winvm/g.py exec "cmd /c C:\Users\user\AppData\Local\Temp\probe.exe arg1" \
  | tr -d '\r' > tests/oracle/golden/win11_probe.txt
# ... same for probe2/probe3/probe_gui/probe4
```
