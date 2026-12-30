# Real Windows oracle (P5.7)

`tests/oracle/run.sh` currently compares against golden output captured on
Windows 10/11 (the `probe*.c` programs print deterministic values only).  A
live Windows VM oracle is the next step when a Windows image is available on
the host:

1. Provision a Windows 11 VM (QEMU/KVM, TCG or WHPX) with a virtio-serial or
   HTTP guest agent (`/root/winvm/agent.exe` on the original build host).
2. Copy `tests/oracle/probe*.exe` into the VM, run each with the same
   arguments the gate uses and capture stdout to `tests/oracle/golden/<name>.txt`.
3. Point `tests/oracle/run.sh` at the golden directory (`ORACLE_GOLDEN_DIR`)
   and drop the Wine comparison path.

Until then `tests/oracle/run.sh` keeps the committed golden files and is
deterministic on any host (no Wine required).
