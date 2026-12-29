# develop.md — 交接文档 (easy-os-windulator)

> 更新时间：2026-12-29。写给接手的同事：仓库现状、目标、已完成进度、正在进行的工作、卡点与下一步。

## 1. 仓库与分支

- 仓库：`https://github.com/easydev-org/easy-os-windulator`
- 工作目录：`/root/wrepo`
- 分支：`main`（与 `origin/main` 同步）
- 交接时 HEAD：`890b50b` — `docs: update P2/P3 evidence (interactive 7zFM, win32k split, SQLite 3.50 MSVC L2, symbol_gate autostub counter)`
- 工作区：干净（无未提交改动）。本交接提交只新增本文件 `develop.md`。
- 构建产物在 `target/`（已被 `.gitignore` 忽略），不要提交 `target/`、`core.*`、`tests/*/out`、`*.exe`。

## 2. 项目目标与约束

**目标**：用纯 Rust 实现 Windows x64 ABI / PE loader / NT 服务层 / Win32 子系统 / 桌面 GUI / 系统框架，使现代 Win64 应用（UCRT、MSVC C++17/20、Win32 元数据时代 API、API set）能直接运行。

- 当前宿主后端：`base-linux`（Linux 上跑 NT executive 服务与 Win32 子系统）。
- **easyos 后端暂时冻结**（用户明确指示：不要做 easyos 后端，等 Linux 上全部完成再做）。`tests/easyos/*` 保持跳过。
- 系统层只用 Rust；不引入自写 C/C++/Java 源码；不 vendoring Wine 代码。
- **行为 oracle 必须用真实 Windows（QEMU 启动 easyvm-windows 的 Win11 磁盘），不再用 Wine**（Wine 曾是过渡方案，现已要求替换）。
- 保持 `GetACP() == 0`。
- 不能回归的门禁：`symbol_gate`、`layout_gate`、`surface_gate`、`thin`、`l2`、`dotnet`、`cpp_msvc`、`autostub`、`oracle`、`gui_controls`、`framework`、`fuzz`、`leak`、`perf`、`tests/run_all.sh`。
- 除了 7zFM，还要继续添加更多经典 Windows 应用做测试。

## 3. 目录结构

```
crates/
  loader/      PE64 解析、映射、导入/导出/重定位/资源
  peapi/       PE 结构定义
  ntdll/       TEB/PEB/Ldr、Nt*/Rtl*、SEH/unwind、TLS
  kernel32/    进程/线程/文件/同步/控制台/Heap 等
  msvcrt/      MSVCRT/UCRT C 运行时
  msvcp/       MSVC C++ 运行时 msvcp140 / concrt140
  win32/       user32/gdi32/comctl32/comdlg32/shell32/ole32/advapi32/
               bcrypt/crypt32/ws2_32/winhttp 等；autostub.rs；abi surface
  desktop/     文件系统映射 (C:\...) 等
  rt/          windulator-rt 运行时入口
tools/abi/
  win32_surface.txt   55 个 DLL / 18,265 个导出符号表（从 mingw-w64 import libs 生成）
  win32_arity.json    元数据参数宽度（arity）
  symbol_gate.py / layout_gate.py / surface_gate.py
tests/         每个子系统一个 run.sh + 压测/门禁脚本（见 §5）
docs/
  ARCHITECTURE.md / PLAN.md / FINDINGS.md
```

关键实现文件：
- `crates/win32/src/win32k/{mod.rs,gdi.rs,controls.rs}`：窗口管理器、GDI、通用控件（ListView/TreeView/Toolbar/StatusBar/Progress/Tab/Button/Edit）。`mod.rs` 约 1805 行，`gdi.rs` 555 行，`controls.rs` 786 行。
- `crates/win32/src/msvcp.rs`：C++ STL/iostream/thread ABI。
- `crates/win32/src/autostub.rs`：未实现导出统一生成可观测 auto-stub（`WINDULATOR_AUTOSTUB_STRICT=1` 退出码 86，`WINDULATOR_AUTOSTUB_REPORT=1` 打印命中统计）。

## 4. 构建与常用命令

```bash
cd /root/wrepo
/usr/bin/cargo build --release --offline
# 运行时：target/release/windulator-rt <exe> [args...]

python3 tools/abi/symbol_gate.py      # SDK/L2/.NET 符号覆盖 + arity + auto-stub hits
python3 tools/abi/layout_gate.py      # 结构体/ABI 布局
python3 tools/abi/surface_gate.py     # 55 DLL / 18265 exports
./tests/run_all.sh                    # 全量门禁
```

有用的调试环境变量：
- `WINDULATOR_ROOT=<dir>`：每次运行用独立根目录（隔离 `C:\` 映射）。
- `WINDULATOR_TRACE_GUI=1`：打印 SendMessage/控件消息/点击命中等。
- `WINDULATOR_WINDOWS_DUMP=1`：退出时转储窗口树与控件状态到 stderr。
- `WINDULATOR_FRAMEBUFFER=/path/out.ppm`：软件帧缓冲输出。
- `WINDULATOR_INPUT=$'click:x,y\ntimer\nquit'`：脚本化合成输入。
- `WINDULATOR_VERBOSE=1` / `WINDULATOR_AUTOSTUB_STRICT=1` / `WINDULATOR_AUTOSTUB_REPORT=1`。

## 5. 当前进度（P0–P5 在 Linux 上已完成）

最近一次全量门禁结果：`tests/run_all.sh` → **33 passed, 2 skipped (easyos), 0 failed**；`symbol_gate` PASS（SDK 308/308、L2 684/684、.NET 433/433、arity 981、autostub 0）；`layout_gate` PASS；`surface_gate` PASS（55 DLL / 18,265 exports）；thin ABI PASS；`ORACLE_WINE_PASS`（45 行行为对照，**待替换为真实 Windows oracle**）。

- **P0 MSVC C++ 运行时**：`crates/win32/src/msvcp.rs` 纯 Rust 实现 `msvcp140`/`concrt140`（iostream/stringstream、cout/cerr、`_Mtx/_Cnd/_Thrd` 线程 ABI、locale facet、异常辅助），1515+291 导出全绑定；`tests/cpp_msvc`（clang-cl `/MT` + `/MD`）通过。
- **P1 导出表面**：`win32_surface.txt` 合并进 `windulator_win32::symbol_tables()`，真实实现优先，缺失符号走可观测 autostub（strict 模式退出 86）；`surface_gate.py`、`tests/autostub`、`symbol_gate.py` auto-stub 计数。
- **P2 行为 oracle + L2 应用集**：
  - L2：curl 8.24、trurl、jq 1.8.2、BusyBox、ripgrep 14.1.1、7-Zip 24.09、SQLite 3.50（MSVC `/MD` amalgamation + mingw 版）→ `L2_APPS_PASS`。
  - Oracle：`tests/oracle/{probe.c,probe2.c,run.sh}` 目前仍是 Wine 对照（`ORACLE_WINE_PASS`），**下一步要改为真实 Win11 VM 采集的金标输出**。
- **P3 GUI/桌面栈**：win32k 拆分；ListView/TreeView/Toolbar/StatusBar/Progress/Tab/Button/Edit 控件状态+消息+渲染；`WM_NCCREATE`/`WM_CREATE` 带真实 `CREATESTRUCTW`，`WM_SIZE`、`InvalidateRect`→`WM_PAINT`、`LVN_GETDISPINFOW` 虚拟列表文本、`LVN_ITEMCHANGED`、toolbar 点击命中、嵌套子窗口命中、窗口树 dump；`tests/gui_app`（7zFM 交互 E2E，命令行打开 `/tmp/arch/demo.zip` 后 257 色/561k 暗像素、`lv_sel=1`、`a.txt`/`b.txt`）、`tests/gui_controls`（151 色）通过。
- **P4 系统框架**：BCrypt HMAC-SHA256 + 纯 Rust AES-256-CBC、Crypt32 base64/hex、Advapi32 修复（`CryptGenRandom` 参数顺序、注册表 A/W）；`tests/framework` 通过。
- **P5 稳定性**：`tests/fuzz`（120 个畸形 PE 变异）、`tests/leak`（3×400 循环）、`tests/perf`（hello ~20–30ms、jq ~32ms）通过。

详细历史证据见 `docs/PLAN.md` 的 “P0-P5 completion” 一节。

## 6. 交接时正在进行的工作（未完成）

### 6.1 真实 Windows 11 VM oracle（QEMU，替换 Wine）

- 参考仓库：`easydev-org/easyvm-windows`（已克隆在 `/tmp/easyvm-windows`；另有旧副本 `/root/sd-windows`）。
- 已确认 ghcr 标签：`windows-11`（id 1694969645，layer 10,894,896,649 bytes）、`windows-11-ehyp`、`windows-10`、`windows-ltsc`、`iso-windows-11`、`answer-windows-11`、`iso-virtio-win`、`easyvm-agent-windows`。
- **磁盘下载进行中**（交接时仍有后台进程在跑）：
  ```bash
  GITHUB_TOKEN=$(gh auth token) \
    bash /tmp/easyvm-windows/.github/pull-artifact.sh \
      ghcr.io easydev-org/easyvm-windows windows-11 \
      /root/winvm/windows-11.raw.zst 12 \
      > /root/winvm/pull.log 2>&1 &
  ```
  - 目标文件：`/root/winvm/windows-11.raw.zst`（下载中为 `.part`）。暂停时 `.part` 约 10.48 GB / 10.89 GB（约 96%），速度 ~9–10 MB/s。
  - 若进程已退出或中断：先检查 `/root/winvm/pull.log` 与 `.part` 大小。`pull-artifact.sh` 支持 Range 断点续传；若文件不完整，删掉 `.part` 重跑同一命令即可（完整文件会按大小识别跳过）。
  - 下载完成后解压为稀疏 raw：
    ```bash
    zstd -d --sparse -f /root/winvm/windows-11.raw.zst -o /root/winvm/windows-11.raw
    ```
- **Guest agent 二进制已下载**：`/root/winvm/agent.exe`（来自 ghcr `easyvm-agent-windows`，sha256 前缀 `ae9e6db1a813085c`，8,257,024 bytes，对应 `easyvm-windows` 的 `stage-agent.py` 中 `AGENT_SHA` 固定值）。该 agent 是 Go 静态二进制，支持：
  - 反向连接协议（guest 拨号 host 的 `:47590`，protobuf v2，见 `/tmp/easyvm-src/internal/daemon/{reverse.go,agentproto.go,agent.go}`）；
  - HTTP 协议（默认 `-connect host:port` / 默认端口 47590，`/healthz`、`/exec`、`/files`、`/file`、`/shutdown`）；
  - 以及 virtio-serial 端口模式（`-virtio-serial`，设备名见下）。
- **环境限制（重要）**：
  - QEMU 10.2.1 已装；**没有 `/dev/kvm`**（容器无 KVM 设备，mknod 打开失败），只能 `-accel tcg` 纯软件模拟，Win11 启动会非常慢，超时要给足（可能 20–60 分钟级）。
  - 无 `/dev/net/tun`、无 `CAP_NET_ADMIN`，不能建 tap/bridge；但 QEMU 用户态网络（`-netdev user` + `hostfwd`/guest 访问 10.0.2.2）可行（easyvm-agent 默认拨 `172.30.0.1:47590`，在 TCG 用户网络下需在 guest 里改 `-connect 10.0.2.2:47590`，或直接走 virtio-serial）。
  - OVMF 已装：`/usr/share/OVMF/OVMF_CODE_4M.fd`、`/usr/share/OVMF/OVMF_VARS_4M.fd`（需拷贝一份 VARS 给 VM 写）。
  - 主机 8 核、约 2TB RAM、磁盘约 680–979G 空闲。
- **Win11 启动配方**（来自 `easyvm-windows/11/steps/install.py`，去掉安装介质相关项）：
  ```bash
  cp /usr/share/OVMF/OVMF_VARS_4M.fd /root/winvm/OVMF_VARS.fd
  qemu-system-x86_64 \
    -machine q35,accel=tcg,vmport=off \
    -cpu Skylake-Client-v4 -smp 4 -m 12288 \
    -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,file=/root/winvm/OVMF_VARS.fd \
    -drive file=/root/winvm/windows-11.raw,format=raw,if=virtio \
    -device VGA,xres=1920,yres=1080,vgamem_mb=32 \
    -device qemu-xhci,id=xhci -device usb-tablet,bus=xhci.0 -device usb-kbd,bus=xhci.0 \
    -chardev socket,id=agent0,path=/root/winvm/agent.sock,server=on,wait=off \
    -device virtio-serial -device virtserialport,chardev=agent0,name=org.easyvm.agent.0 \
    -netdev user,id=n0,hostfwd=tcp::47590-:47590 -device virtio-net-pci,netdev=n0 \
    -display none -vnc :1 -monitor unix:/root/winvm/mon.sock,server,nowait
  ```
  （注意：磁盘里可能已装好 easyvm-agent 计划任务 `EasyVMAgent`；先看能否通过 `org.easyvm.agent.0` virtio-serial 或 HTTP 端口连上，再决定是否需要注入 `/root/winvm/agent.exe`。注入办法：把 exe 打包成 ISO/软盘或通过 `-drive file=fat:rw:/root/winvm/share` 挂载，在 guest 内运行。）
- **完成后要做的**：
  1. 在 guest 里运行 `tests/oracle/probe.exe` / `probe2.exe`（用命令行截图/agent `/exec` 拿 stdout），产出金标文本；
  2. 把 `tests/oracle/run.sh` 改为对比 windulator 输出与仓库内提交的 Win11 金标（保留 `probe.c`/`probe2.c`，去掉 Wine 依赖；可保留一个可选脚本记录如何重采金标）；
  3. 更新 `docs/PLAN.md`（把 `ORACLE_WINE_PASS` 改为 Windows 金标门禁证据）；
  4. 后续更多行为差异可继续用同一 VM 做 oracle。

### 6.2 7zFM 应用内 Archive→Open 的 “Progress Error”（已定位根因，未改代码）

- 现状：命令行传 archive（`/tmp/arch/demo.zip`）已经能正常加载列表（`tests/gui_app` 已覆盖）；但在应用内触发打开/加载流程时弹出 `7-Zip: Progress Error`。
- 已核查 7-Zip 源码（`/tmp/7zsrc`，`git clone https://github.com/ip7z/7zip.git`）：
  - 弹出点：`CPP/7zip/UI/FileManager/ProgressDialog2.cpp:986`，`CProgressDialog::Create()` 里 `DialogBoxParamW` 返回后，若 `!MessagesDisplayed` 且未禁用用户询问，则 `MessageBoxW(wndParent, L"Progress Error", L"7-Zip", MB_ICONERROR)`。
  - 触发链：加载 archive 走进度对话框 `IDD_PROGRESS`（资源 ID 0x61 = 97：`7zFM.exe` RT_DIALOG id 97，见资源枚举：`RT_DIALOG(5) id:97 len 1116`）。我们的 `DialogBoxParamW` 实现是占位版（`crates/win32/src/win32k/mod.rs:912`）：不创建真实对话框/子控件，直接对 `parent` 调用两次 procdure（`WM_INITDIALOG` 用 parent 当 hwnd，然后 `WM_COMMAND IDOK`），没有资源模板解析、没有消息循环、没有 `EndDialog` 语义。结果 `CProgressDialog` 的 `OnInit()` 中 `GetItem(IDC_PROGRESS1)`/`Attach(GetItem(IDCANCEL))` 等得到空句柄，流程失败，弹 Progress Error。
  - 追踪证据：`WINDULATOR_TRACE_GUI=1` 下 `[gui] DialogBoxParamW tmpl=0x61 proc=0x40dc90`，随后 `[gui] SendMessage hwnd=0x0 msg=0x2005/0x1036/0x1061/0x101e`，`ShowWindow hwnd=0x0`，最后 `MessageBoxW text="Progress Error" cap="7-Zip"`。
  - 另外 trace 显示 `DialogBoxParamW` 收到的 `tmpl=0x61`（整数资源 ID）是正确的，但 `proc` 的 `WM_INITDIALOG` 需要真实 `hwndDlg` 和子控件（`GetDlgItem` 依赖 parent 关系）。
- 修复方向（下一步）：
  1. 解析 PE `RT_DIALOG` 资源模板（DLGTEMPLATE/DLGITEMTEMPLATE）并用真实窗口创建对话框及其子控件（按控件 ID 建 button/static/edit/progress/listview 等），`GetDlgItem(dlg,id)` 返回真实句柄；
  2. `DialogBoxParamW/A` 实现模态循环：调用 `WM_INITDIALOG(hwndDlg, lParam)`，处理 `EndDialog` 保存结果；期间泵送消息；配合 `SetTimer`/`PostMessage`；
  3. 检查 `CProgressDialog` 线程/事件（`_createDialogEvent`、线程结束、`PostMsg(kCloseMessage=WM_APP+1)`）在我们线程/消息实现下的行为；确认 `SetTimer` 参数（我们内部 `SetTimer` 有 6 参数映射，需核对 `SetTimer(kTimerID, kTimerElapse)` 的宏展开与返回值）；
  4. 用 `tests/gui_app` 增加“点击工具栏/菜单触发 Open”的断言（可用 `click:<x>,<y>` 命中 toolbar 或 `key:...` 发 Enter），确保不再出现 `Progress Error`。
- 备注：此会话未改任何业务代码，只做了调查（`git status` 干净）。

## 7. 下一步清单（建议顺序）

1. 等 `/root/winvm/windows-11.raw.zst` 下载完成 → 解压 → QEMU TCG 启动 Win11 → 接通 guest agent（virtio-serial / HTTP hostfwd）→ 采集真实 Windows oracle 金标，替换 `tests/oracle` 的 Wine 对照。
2. 实现对话框资源模板 + 模态 `DialogBoxParamW` + 子控件创建，修掉 7zFM 的 `Progress Error`，扩充 `tests/gui_app` 交互断言。
3. 增加更多经典 Win 应用到 L2 / 测试（候选：Notepad2/Notepad4、PuTTY CLI、SumatraPDF、7zG/7zFM 交互、更多 MSVC C++ 工具），更新 `tools/abi` 符号门禁与测试脚本。
4. 全量回归 `tests/run_all.sh` + 三个 ABI gate，更新 `docs/PLAN.md`，提交并推送 `main`。
5. easyos 后端继续 deferred，等 Linux 侧全部完成后再做。

## 8. 环境与临时资产（交接给同一台机器时可用）

- `/root/wrepo`：主仓库（HEAD `890b50b` + 本 `develop.md` 提交）。
- `/root/winvm/`：
  - `agent.exe`：easyvm-agent Windows 二进制（sha256 `ae9e6db1a813085c...`）。
  - `windows-11.raw.zst.part` / 完成后 `windows-11.raw.zst`、`windows-11.raw`。
  - `pull.log`：下载日志。
- `/tmp/easyvm-windows`：easyvm-windows 源码（含 `.github/pull-artifact.sh`、`11/steps/install.py`、`.github/actions/ehyp-smoke/`、`scripts/stage-agent.py`）。
- `/root/sd-windows`：easyvm-windows 的旧副本，`docs/WINDOWS-GUEST-AGENT.md` 说明 guest agent 机制与踩坑记录。
- `/tmp/easyvm-src`：easyvm 主机侧源码（反向 agent 协议在 `internal/daemon/{agent.go,agentproto.go,reverse.go}`）。
- `/tmp/7zsrc`：7-Zip 源码（用于排查 Progress Error）。
- `/root/xwin-sdk`（软链 `/tmp/xwin-sdk`）：MSVC SDK/CRT 头文件与库，供 clang-cl 编译测试。
- `/tmp/x64ex/`：7zFM.exe / 7z.exe / 7z.dll / 7zG.exe 等。
- `/tmp/arch/demo.zip`：7zFM 测试 archive。
- `/tmp/sqlite3_msvc.exe`、`/tmp/sqlite3.exe`、`/tmp/jq.exe`、`/tmp/busybox64.exe`、`/tmp/curl/` 等 L2 二进制。
- Wine 历史上装过（`/usr/bin/wine64`），但按用户要求 **不再作为 oracle**。

## 9. 注意事项

- 提交前保持 `git status` 干净，不要提交二进制/`target/`/`tests/*/out`。
- 不要触碰/提交 GitHub token；`pull-artifact.sh` 需要 `GITHUB_TOKEN=$(gh auth token)`（`gh` 已登录账号 `SilverMelon233`）。
- 用户偏好中文沟通；技术文档可用英文/中文混写。
- 不要修改 `tests/easyos/*` 为启用状态；easyos 后端冻结中。
- 保持 `GetACP() == 0`。
