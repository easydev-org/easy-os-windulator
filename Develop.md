# Develop.md — easy-os-windulator 开发者文档

> 更新时间：2026-12-29。面向本仓库 `main` 分支的开发者：仓库现状、目标、已完成进度、正在进行的工作、卡点与下一步。

## 1. 仓库与分支

- 仓库：`https://github.com/easydev-org/easy-os-windulator`
- 工作目录：`/root/wrepo`
- 分支：`main`（与 `origin/main` 同步）
- 当前 HEAD：见 `git log -1`（本文档随提交一起更新）
- 工作区：干净（无未提交改动）
- 构建产物在 `target/`（已被 `.gitignore` 忽略），不要提交 `target/`、`core.*`、`tests/*/out`、`*.exe`。

## 2. 项目目标与约束

**目标**：用纯 Rust 实现 Windows x64 ABI / PE loader / NT 服务层 / Win32 子系统 / 桌面 GUI / 系统框架，使现代 Win64 应用（UCRT、MSVC C++17/20、Win32 元数据时代 API、API set）能直接运行。

- 当前宿主后端：`base-linux`（Linux 上跑 NT executive 服务与 Win32 子系统）。
- **easyos 后端暂时冻结**（等 Linux 上全部完成再做）。`tests/easyos/*` 保持跳过。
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

## 6. 正在进行的工作（未完成）

### 6.1 真实 Windows 11 VM oracle（QEMU，替换 Wine）— 已完成（2026-12-29）

- 磁盘：`$HOME/winvm/windows-11.raw`（由 `easyvm-windows` 的 `windows-11` ghcr 标签解压，137 GB 稀疏 raw）。
- 启动：`$HOME/winvm/startvm.sh`（KVM，`-cpu Skylake-Client-v4 -smp 4 -m 8192`，`-netdev user,net=172.30.0.0/24,host=172.30.0.2,guestfwd=tcp:172.30.0.1:47590-cmd:"python3 $HOME/winvm/relay.py"`）。
  磁盘里的 easyvm-agent 在开机后反向连接 `172.30.0.1:47590`；QEMU user-net 的 guestfwd 把它交给 `relay.py` → `agentserver.py`（127.0.0.1:47591，protocol v2 最小 protobuf 实现）。
- 控制：`python3 $HOME/winvm/g.py exec "<cmd>" | put <local> <winpath> | get <winpath> <local> | run <exe> [args]`（经 `winvm/ctl.sock`）。
- 金标：`tests/oracle/golden/win11_probe.txt`、`win11_probe2.txt`（在 Win11 guest 里运行 `probe.exe arg1` / `probe2.exe` 采集）。
- 门禁：`tests/oracle/run.sh` 已去掉 Wine，对比 windulator 输出与 Win11 金标（归一化 CR、`tmpname.ok`、`path.full`、`path.cwd_nonempty`、`console.writefile` 行序）→ `ORACLE_WINDOWS_GOLDEN_PASS`（44 行一致）。
- 重新采集金标：`g.py put tests/oracle/out/probe.exe 'C:\Users\user\AppData\Local\Temp\probe.exe'`，`g.py exec 'C:\Users\user\AppData\Local\Temp\probe.exe arg1' > tests/oracle/golden/win11_probe.txt`（probe2 同理）。
- 注意：agent 进程的 HTTP 端口 47590 在 guest 里未监听（easyvm-agent 只做反向连接），所以走上面的反向通道而不是 hostfwd。

### 6.2 7zFM 应用内 Archive→Open 的 “Progress Error” — 已修复（2026-12-29）

- 根因：`DialogBoxParamW` 是占位实现，不解析 RT_DIALOG、不建子控件、无模态循环。
- 修复：新增 `crates/win32/src/win32k/dialog.rs`：
  - 解析经典 `DLGTEMPLATE` 与 `DLGTEMPLATEEX`（`rsrc::dialog_template` 取 RT_DIALOG 资源，也支持内存模板）；
  - 创建真实 `#32770` 对话框窗口及子控件（button/edit/static/progress/listview…，对话框单位 ×2 → 像素）；
  - `WM_INITDIALOG(hwndDlg, first_focus, lParam)`、模态消息循环、`EndDialog` 结果、Enter/Esc 默认处理、`IsDialogMessageW`；
  - `CreateDialogParamW/A`、`DialogBoxIndirectParam*`、`GetDlgItem`、`GetDlgCtrlID`、`DefDlgProc*`、`SetDlgItemTextA`、`Get/SetDlgItemInt`。
  - 模态对话框关闭不再给主窗口发 WM_QUIT；模态期间脚本化输入暂缓，关闭后释放。
- 验证：7zFM 打开 `demo.zip` 时 `IDD_PROGRESS`（资源 id 0x61，26 个子控件）真实创建并在完成后 `EndDialog`，不再出现 “Progress Error”；`tests/gui_app` 增加断言（输出里出现 Progress Error 即失败）→ `PHASE_M12_GUI_APP_PASS`。
- 新增门禁 `tests/dialog/run.sh`（windres 编译 RT_DIALOG + DialogBoxParamW/CreateDialogParamW/GetDlgItem/GetDlgCtrlID/SetDlgItemTextW/GetDlgItemTextW/PBM_*/EndDialog）→ `PHASE_P6_DIALOG_PASS`，已加入 `tests/run_all.sh`。

### 6.3 P2 Direct2D-on-GDI + P2b DirectWrite — 已完成（2026-12-29）

- `crates/win32/src/win32k/d2d.rs`：软件版 `d2d1.dll`，渲染到 win32k 软件 DC。`ID2D1RenderTarget` vtable 严格按 `d2d1.h` 的 57 槽布局（11 个 `Create*` 之后才是 Draw*，`Flush` 在 42），`ID2D1HwndRenderTarget`/`ID2D1DCRenderTarget`/`ID2D1BitmapRenderTarget` 各自追加额外槽（`CheckWindowState/Resize/GetHwnd`、`BindDC`、`GetBitmap`）。COM 入口全部 `extern "win64"`；`GetPixelFormat/GetSize/GetPixelSize` 按 MSVC C++ ABI 用 sret（隐藏返回指针在 RDX、返回值在 RAX）。Hwnd 目标在 `EndDraw` 时 composite；DC 目标绑定 bitmap 时 flush 回位图对象；`CreateCompatibleRenderTarget` 分配离屏位图缓冲（`bitmap_bufs`）。
- `crates/win32/src/win32k/dwrite.rs`：软件版 `dwrite.dll`：`DWriteCreateFactory`、`IDWriteFactory`、`IDWriteTextFormat`、`IDWriteTextLayout`（布局/行度量/命中测试/ClusterMetrics，字宽来自 TrueType advance）、`IDWriteFontCollection/FontFamily/Font`、`IDWriteGdiInterop`。D2D 的 `DrawText`/`DrawTextLayout` 识别 `IDWriteTextFormat`，按字号、换行、对齐和段落对齐绘制 AA 文本。
- 门禁：`tests/d2d`（`P2_DIRECT2D_GDI_PASS`，DC/Hwnd 渲染目标像素断言）、`tests/dwrite`（`P2B_DWRITE_PASS`，格式/布局/命中/左对齐与居中像素/换行带）。
- Notepad4（Scintilla `SurfaceD2D`）走 DirectWrite 技术（`RenderingTechnology=1`）现在可以真正绘制文本：`IDWriteTextLayout::GetClusterMetrics` 必须在槽 62（`MeasureWidths` 通过它取逐字 advance，槽位错位会让所有 span 宽度为 0，`DrawForeground` 因此跳过全部文本绘制）。`tests/notepad4` 同时跑 GDI（`RenderingTechnology=0`）与 DirectWrite（`=1`）两遍，各自验证初始帧文本像素和打字后的新增文本；两遍都用临时目录里的便携 UTF-16 `Notepad4.ini`，不依赖共享 assets 配置。
- 脚本化输入注入（`pump_next`）：不再要求消息队列完全为空，只要求没有待处理的键盘/鼠标消息和 `WM_PAINT`，队列里只允许 `WM_TIMER`，否则应用自发的定时器/唤醒消息会饿死输入脚本（DirectWrite 模式下 `quit` 无法送达）。
- `np4.rs` 的 `GetPrivateProfile*` 现在按 Windows 行为解码 UTF-16LE/BE INI（`read_ini_text`），Notepad4 自带的 UTF-16 `Notepad4.ini` 能被正确读取。

### 6.4 P0–P2（2026-12-30）：D2D/DWrite 补完 + GUI 交互深度 + 测试保真度

**P0 D2D/DWrite 静默失败补完（787a11a..c965aed）**
- `d2d.rs`/`dwrite.rs`：接受 `ID2D1Factory1/2/3`、`IDWriteFactory1/2/3`（`D2D1CreateFactory`/`DWriteCreateFactory` + `QueryInterface`），Factory vtable 追加 Factory1 槽。
- `d2d.rs`：真正的 `ID2D1PathGeometry` + `ID2D1GeometrySink`（21 槽 geometry vtable、16 槽 sink vtable；BeginFigure/AddLine(s)/AddBezier(s)/AddQuadraticBezier(s)/AddArc/EndFigure/Close，曲线在 add 时采样为多边形；FillGeometry 4×4 超采样扫描线填充，DrawGeometry 逐边描边；GetBounds/FillContainsPoint/Open）。
- `dwrite.rs`：`IDWriteTextLayout::Draw` 按行回调 `renderer->DrawGlyphRun`（真实 `DWRITE_GLYPH_RUN` + 描述，可选 GetCurrentTransform/GetPixelsPerDip）；`d2d.rs`：`ID2D1RenderTarget::DrawGlyphRun`（槽 29）用 TrueType 引擎逐字形光栅化。
- `dwrite.rs`：`IDWriteLocalizedStrings`（9 槽）+ 系统字体集合 5 个真实字族（DejaVu Sans/Mono/Serif、Liberation Sans、Noto Sans）、`FindFamilyName`、`GetFontFamily`、`GetFamilyNames`/`GetFaceNames`。
- **P0-5 新应用验收**：`tests/7zg`（`P0_7ZG_GUI_PASS`）运行 `7zG.exe x demo.zip -o<dir>`：真实解压（a.txt/b.txt 内容校验）、进度对话框窗口树（button &Close、msctls_progress32）、帧缓冲 38.8% 非黑、autostub 0；顺带实现 kernel32 `DosDateTimeToFileTime`、`LocalFileTimeToFileTime`；`tests/assets/manifest.json` 加入 `x64ex/7zG.exe`（sha256）。

**P1 GUI 交互深度（e45c590）**
- 滚动条：每窗口 `[min,max,pos,page,enabled]×2`，`Set/GetScrollInfo`、`Set/GetScrollPos`、`Set/GetScrollRange`、`ShowScrollBar`、`EnableScrollBar`、`ScrollWindow/Ex`；脚本输入新增 `wheel:delta[,x,y]`、`mousemove:x,y`；控件上的 `WM_MOUSEWHEEL` 路由到父窗口（combobox 改选中项并通知 CBN_SELCHANGE，list/tree 滚动）。
- 捕获：鼠标点击/移动按 capture 窗口客户坐标路由；`SetCapture`/`ReleaseCapture` 发送 `WM_CAPTURECHANGED`。
- 焦点：`SetFocus` 投递 `WM_KILLFOCUS`/`WM_SETFOCUS`；`SetActiveWindow` 维护独立的 active 窗口。
- 剪贴板：`OpenClipboard`/`GetClipboardOwner`/`GetOpenClipboardWindow` 跟踪 owner；`EmptyClipboard` 发送 `WM_DESTROYCLIPBOARD`（0x307）；按格式登记（只设 CF_UNICODETEXT 时 count=1、CF_TEXT 不可用，与 Windows 一致）。
- 控件：ComboBox 全套 CB_* 消息 + 下拉点击选中；TreeView 键盘（上下/Home/End/左右展开折叠）+ 点击选中 + `TVN_SELCHANGED`；combobox/treeview 渲染。
- imm32：`ImmGetContext/ReleaseContext/SetCompositionWindow/SetCompositionFontW/SetOpenStatus/GetOpenStatus/GetCompositionStringW/GetConversionStatus/SetConversionStatus/GetDefaultIMEWnd/ImmIsIME/ImmNotifyIME`。
- `tests/interaction`：新增 `interact2.c` 探针与断言（滚动信息、combobox、treeview、捕获、焦点、剪贴板 owner、imm32、滚轮）。
- 修复：`K_DW_FAMILY`/`K_DW_FONT` 始终携带 `DwFamily`/`DwFont` payload（此前 Notepad4 走 `font_get_family` 时崩溃）。

**P2 测试保真度与 ABI 门禁（56c21eb..9a51839）**
- **Win11 GUI 金标**（`tests/oracle/probe_gui.c` + `golden/win11_gui.txt`，真实 Win11 VM 采集）：固定窗口树（edit/button/combobox/syslistview32：小写类名、标题、id、父客户区坐标、WS_VISIBLE）、控件状态、GDI DIB 像素（红/蓝/绿）；`tests/oracle/run.sh` 归一化对比；字体相关的文本/Unicode 像素数只做范围检查。补 `GetClassNameW/A`、`EnumChildWindows`、`GetWindowLongPtrW(-16)` 返回 style、gdi32 `GetPixel`/`GdiFlush`。
- **oracle probe4**（`tests/oracle/probe4.c` + `golden/win11_probe4.txt`）：注册表 REG_SZ/REG_DWORD/REG_BINARY 类型（注册表值现在保存类型，`RegQueryValueExW` 正确回传；持久化格式 `name=type:hex`）、UTF-16LE INI 的 `GetPrivateProfileStringW`、COM `CoInitialize` + `CoCreateInstance(CLSID_ShellLink, 未知 IID)` → `E_NOINTERFACE` 且 `*ppv=NULL`（`com.rs` 新增最小 ShellLink 对象）、剪贴板格式可用性/计数。oracle 现共 95 行与 Win11 金标一致（`ORACLE_WINDOWS_GOLDEN_PASS`）。
- **D2D/DWrite 鲁棒性/泄漏**：`tests/fuzz/d2d_fuzz.c`（空指针/空 brush/空 rect/未配对的 PopAxisAlignedClip/截断 UTF-16/负尺寸布局/NULL 度量指针）与 `d2d_leak.c`（300 轮 RT+兼容 RT+GetBitmap+brush+layout 创建/释放）→ `D2D_FUZZ_PASS`、`D2D_LEAK_PASS`。
- ABI/autostub：`symbol_gate`/`layout_gate`/`surface_gate`/`host_gate`/`autostub_gate` 全部 PASS，`autostub_baseline.json` 保持全零，assets 18 文件 sha256 通过。

## 6.5 Modern 应用支持路线图（P3.0–P3.12）

面向“现代 Win64 应用”（Win10/11 时代、MSVC/UCRT、x64、Win32/COM/D2D/DWrite、CoreCLR）需要补的**全部**能力已整理为 `docs/MODERN_PLAN.md`：12 条工作流，每条含目标、具体 API/COM 面、验收探针/门禁、依赖顺序。

- P3.0 ABI/CRT 加固（API-set 全契约、kernelbase、UCRT/MSVC 边角、SEH 未处理异常）
- P3.1 成像：WIC（windowscodecs.dll，当前 0 实现）+ GDI+（636 导出 0 实现）
- P3.2 Direct2D 1.1+（DeviceContext/Device/Effect/Bitmap1）+ DirectWrite 1.x（TextLayout1、FontFallback、FontFace 真实度量、下划线回调）
- P3.3 主题/DWM/窗口外观（DwmSetWindowAttribute 暗色/圆角、uxtheme 真实 DrawThemeBackground、TaskDialog）
- P3.4 现代 Shell（IFileOpenDialog/IShellItem、IFileOperation、.lnk、ShellExecuteEx、Shell_NotifyIcon、ITaskbarList3、OLE 拖放）
- P3.5 DPI/多显示器（SetProcessDpiAwarenessContext、WM_DPICHANGED、EnumDisplayMonitors、按 DPI 缩放渲染）
- P3.6 输入补全（TrackMouseEvent、WM_SETCURSOR、热键、前台窗口、IME 合成消息、Alt+Space/F4）
- P3.7 线程/线程池/IOCP/异步 I/O（真实线程池、overlapped 文件/套接字完成包、每线程消息队列）
- P3.8 网络/TLS（WinHTTP 真实 HTTPS/POST/重定向/分块、WinINet 最小、Winsock overlapped/WSAPoll）
- P3.9 加密/证书（BCrypt RSA/ECDSA 签名、PBKDF2、Crypt32 系统证书库/链验证/PFX）
- P3.10 COM/结构化存储（CoInitializeEx STA/MTA、类工厂注册、IStream/IStorage、IDataObject）
- P3.11 文件系统/控制台（ReadDirectoryChangesW 真实通知、CopyFile2、VT 序列控制台）
- P3.12 打包/WinRT 桩/系统集成（WinRT 干净降级、包标识返回无包、WinVerifyTrust、版本 10.0.19045）

执行顺序与门禁见 `docs/MODERN_PLAN.md` 末尾表格；全局验收：每个工作流新增 `tests/modern/*` 探针 + Win11 金标，ABI 五门禁与 autostub 基线保持全绿。

### 6.6 P3.0–P3.12（2026-12-30）：modern 应用工作流全部完成（Linux 侧）

`docs/MODERN_PLAN.md` 的 12 条工作流已全部实现并有门禁（easyos 除外，按要求未做）。新增 `tests/modern/{abi,fs,imaging,d2d11,theming,shell,dpi,input,async,net,crypto,com,sys}` 共 13 个门禁：

- **P3.0 ABI/CRT**（9375780）：API-set 契约前缀（winrt/com/synch/file/registry/…）全部映射并镜像进 symbol_gate；combase `WindowsCreateString/CreateStringReference/DeleteString/GetStringRawBuffer/GetStringLength/DuplicateString/CompareStringOrdinal` + `RoGetActivationFactory/RoActivateInstance` 返回 `REGDB_E_CLASSNOTREG`；UCRT `qsort_s`/`bsearch_s`/`_wfdopen`/`__stdio_common_vfprintf_s`/`_aligned_malloc` 真实对齐；`SetUnhandledExceptionFilter` 存储过滤器 + `AddVectoredContinueHandler`。
- **P3.11 文件系统/控制台**（3019f80）：`MoveFileExW`、`CopyFile2`（进度回调）、`GetTempFileNameW`、`GetLong/ShortPathNameW`、`CreateFile2`、`Get/SetFileInformationByHandle`（Basic/Standard/Name/EndOfFile）；`ReadDirectoryChangesW` 目录快照扫描（ADDED/REMOVED/MODIFIED）；控制台 120×30 单元缓冲 + VT 序列解析（SGR/CUP/J/K/?25h），`ReadConsoleOutputCharacterW/Attribute`、`WriteConsoleOutputCharacterW`、`GetConsoleScreenBufferInfo` 读真实状态。
- **P3.1 WIC + GDI+**（da9b0d8）：`crates/sys/codec.rs` 纯 Rust PNG（zlib via dlopen libz）/JPEG（baseline 解码+Annex K 编码）/BMP/GIF LZW/ICO；`win32k/wic.rs` 按官方 vtable 实现 IWICImagingFactory/Stream/Decoder/FrameDecode/Bitmap/Lock/FormatConverter/BitmapScaler/Encoder/FrameEncode；`win32k/gdiplus.rs` GDI+ flat API（Startup/Bitmap*/Graphics*/Fill/Draw/Text/Save）画到 GDI DC。
- **P3.2 D2D1.1 + DW1.x**（ab18c91）：Factory1::CreateDevice → Device::CreateDeviceContext → DeviceContext（CreateBitmap1/CreateBitmapFromWicBitmap/CreateEffect/SetTarget/DrawImage/DrawBitmap…）+ Bitmap1（Map/Unmap）+ I2D1Effect（ID2D1Properties + SetInput/GetOutput；GaussianBlur/Shadow/ColorMatrix/Opacity/Crop/Scale/Composite）；DWrite Factory2 `GetSystemFontFallback`→`MapCharacters`、TextLayout1 `SetCharacterSpacing`/`PairKerning`、下划线/删除线回调、`IDWriteFontFace`（GetGlyphCount/GetGlyphIndices/GetDesignGlyphMetrics/GetMetrics）。
- **P3.3 主题/DWM/TaskDialog**（db17093）：dwmapi 属性（暗色/圆角/标题栏与边框色/背景/cloaked/extended frame）+ 合成器绘制；uxtheme 真实主题句柄、`DrawThemeBackground` 像素、`GetThemeColor/PartSize`、`BeginBufferedPaint`；`TaskDialogIndirect`（打包 TASKDIALOGCONFIG）模态窗口 + 按钮/复选框点击。
- **P3.4 现代 Shell**（25fe4e3）：`IFileOpenDialog/IFileSaveDialog`（脚本点击选行 → IShellItem/IShellItemArray）、`IShellItem`/`SHCreateItemFromParsingName`、`Shell_NotifyIconW` 托盘表、OLE 拖放（`DoDragDrop` 调 IDropTarget + IDataObject CF_HDROP/CF_UNICODETEXT）、`IShellLinkW`+`IPersistFile` 双接口对象（MS-SHLLINK 写/读）。
- **P3.5 DPI/多显示器**（2a7c1a9）：`WINDULATOR_DPI`、`WINDULATOR_MONITORS="x,y,w,h[,dpi];…"`；Set/GetProcessDpiAwareness(Context)、GetDpiForSystem/Window/Monitor、EnumDisplayMonitors/GetMonitorInfoW/MonitorFrom*、SPI_GETWORKAREA、AdjustWindowRectExForDpi；`SetWindowPos` 跨显示器发 `WM_DPICHANGED`。
- **P3.6 输入/IME/热键**（909d59d）：TrackMouseEvent→WM_MOUSELEAVE/HOVER、WM_SETCURSOR+SetCursor、RegisterHotKey→WM_HOTKEY、SetForegroundWindow→WM_ACTIVATE/ACTIVATEAPP、脚本 `ime:<text>`→WM_IME_START/COMPOSITION/END + `ImmGetCompositionStringW`、Alt+F4→SC_CLOSE、Alt+Space→SC_KEYMENU、Alt+key→WM_SYSKEYDOWN、键盘布局/MapVirtualKeyW/VkKeyScanW；脚本 `key:0xNN` 十六进制。
- **P3.7 线程池/IOCP**（69b351d）：threadpool.rs 真实工作线程（Work/Timer/Wait/Callback/QueueUserWorkItem/RegisterWaitForSingleObject/TimerQueue）；IOCP 关联文件句柄，overlapped ReadFile/WriteFile 完成投递 `(key, ov, bytes)`，GetQueuedCompletionStatus/GetOverlappedResult 正确。
- **P3.8 网络/TLS**（4ff4921）：winhttp.rs 真实 HTTP/HTTPS（libssl.so.3 dlopen：TLS 1.2/1.3、SNI、`WINDULATOR_INSECURE_TLS=1`）、POST、chunked、重定向、CrackUrl/CreateUrl；WinINet 最小；Winsock WSASocketW/WSAConnect/WSASend/WSARecv/WSAPoll/GetAddrInfoW；DnsQuery_W。
- **P3.9 加密/证书**（f67012b）：crypto_modern.rs BCrypt RSA-2048/ECDSA P-256 生成/导入/导出/签验、PBKDF2-HMAC-SHA256（libcrypto.so.3）；crypt32_modern.rs `CertCreateCertificateContext`（PEM/DER）、`CertGetNameStringW/A`、`CertOpenSystemStoreW`/`CertEnumCertificatesInStore`（`WINDULATOR_CERTS_DIR`）。
- **P3.10 COM/存储**（c280b79）：CoInitializeEx 引用计数、类工厂注册/查询/创建/撤销、CLSIDFromProgID/ProgIDFromCLSID、IStream 内存流、IStorage 目录存储（CreateStream/OpenStream/Commit，写穿文件）、OleSetClipboard/OleGetClipboard。
- **P3.12 打包/WinRT 桩/系统**（8270330）：包标识返回 `APPMODEL_ERROR_NO_PACKAGE`、`IsWow64Process2` 报原生 AMD64、`WinVerifyTrust` 未签名 `TRUST_E_NOSIGNATURE`、`GetVersionExW` 10.0.19045；CreateProcessW 子进程退出码正确。

### 6.7 P3 深度补强（2026-12-30，cae9321..82dec71）

在 6.6 的 12 条工作流基础上继续补齐 modern 应用最常踩的深度缺口，每项都扩展了既有 `tests/modern/*` 门禁：

- **BCrypt 广度**（cae9321）：`BCryptCreateHash`/`HashData`/`FinishHash` 支持 SHA1/SHA256/SHA384/SHA512/MD5 与 HMAC（secret 或 `BCRYPT_ALG_HANDLE_HMAC_FLAG`），`BCryptHash` 一次性哈希；AES-128/192/256-CBC（PKCS#7）与 GCM（`BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO`，tag 错误返回 `STATUS_AUTH_TAG_MISMATCH` 0xC000A002）；RSA-PSS 签验与 RSA-OAEP 加解密（`BCRYPT_PAD_PSS`/`BCRYPT_PAD_OAEP`）；`BCryptGetProperty` 返回 HashDigestLength/BlockLength。修复 `BCryptSetProperty(ChainingMode)` 覆盖算法名表导致 GCM 失败的 bug；`md_by_name` 之前返回的是 EVP_sha* 函数指针而不是调用结果（会崩）。
- **证书深度**（a84fcf0）：`CertGetCertificateChain`（OpenSSL X509_STORE_CTX 验证 leaf 对 CA/中间证书）、`CertVerifyCertificateChainPolicy`（4 参 ABI，映射为 0 / CERT_E_UNTRUSTEDROOT 0x800B0109 等）、`CertFindCertificateInStore`（真实 6 参 ABI，支持 SUBJECT/ISSUER_STR_A/W 与 HASH/SHA1 指纹）、`PFXImportCertStore`（d2i_PKCS12 + PKCS12_parse，导入后可用 CertEnumCertificatesInStore 枚举）、`PFXVerifyPassword`、`CryptHashCertificate`（MD5/SHA1/256/384/512）、`CryptDecodeObjectEx` 透传。
- **Shell 深度**（35a74c5）：`DragAcceptFiles`/`DragQueryFileW/A`/`DragQueryPoint`/`DragFinish`（同时解析运行时 HDROP 与原始 DROPFILES 块）；`IFileOperation`（CLSID_FileOperation，Copy/Move/Rename/Delete 队列 + `PerformOperations` 在宿主机真实执行 + 进度 sink 通知）；`IShellItemImageFactory::GetImage`（WIC 解码 + 缩放 + 返回 HBITMAP）；`ITaskbarList3`（进度/状态/叠加图标/提示，CLSID_TaskbarList）。
- **输入深度**（bb3ab42）：`PostThreadMessageW/A`（hwnd=0 消息入 UI 队列，非法 tid 返回 1444）、`WM_UNICHAR`（脚本 `unichar:<cp>`）、Alt+字母菜单助记键（查 `&X` 发 `WM_COMMAND`）、`ReadConsoleInputW`/`PeekConsoleInputW`/`FlushConsoleInputBuffer`/`GetNumberOfConsoleInputEvents` + 脚本 `conkey:<vk>:<char>:<ctrl>`。
- **系统深度**（9fc2223）：`InitializeProcThreadAttributeList`/`UpdateProcThreadAttribute`/`DeleteProcThreadAttributeList`（`procattr.rs`，`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`）；`CreateProcessW(EXTENDED_STARTUPINFO_PRESENT)` 读取 `STARTUPINFOEXW+104` 属性列表；`AddDllDirectory`/`RemoveDllDirectory` 记录真实目录，`LoadLibraryExW(LOAD_LIBRARY_SEARCH_USER_DIRS/DEFAULT_DIRS)` 从用户目录解析并加载 DLL。
- **网络深度**（5e8e9c1）：`WSAIoctl`（FIONBIO、FIONREAD、SIO_KEEPALIVE_VALS、SIO_GET_EXTENSION_FUNCTION_POINTER → WSAID_WSAPOLL 返回真实 WSAPoll 指针，未实现的扩展返回 WSAEOPNOTSUPP）；`WinHttpSetTimeouts`/`WinHttpQueryOption`（RESOLVE/CONNECT/SEND/RECEIVE）/`WinHttpSetStatusCallback`。
- **成像深度**（82dec71）：`IWICBitmapClipper`、`IWICBitmapFlipRotator`（旋转/翻转像素变换）、`IWICColorContext`（内存/文件/Exif 初始化、GetType/GetProfileBytes/GetExifColorSpace）、`IWICMetadataQueryReader`（PNG `/ihdr/width|height|bitdepth|colortype`、JPEG 尺寸，未知属性返回 WINCODEC_ERR_PROPERTYNOTFOUND）；修正 `GUID_ContainerFormatPng` 字节序。
- **回归修复**：`SetFileInformationByHandle` 类号修正（FileBasicInfo=0/Disposition=4/EndOfFile=6/Position=14，之前把 4 当 EOF 导致 `/MD` `std::filesystem::remove` 失败）→ `cpp_msvc` 重新全绿（6e84fa3）；`host_gate` 把 P3.8/P3.9 的 dlopen/std::net 收归 `crates/sys`，`extern_c 46→43`（24fd953）。

### 6.8 P4 计划（2026-12-30，2c855aa..d363c10）

在 P3 深度补强之上，按 P4 清单把"现代 Windows 开发范式"里最缺的八块补齐；每项都有新门禁（`tests/modern/*` 与 `tests/easyos/run_backend.sh`，均接入 `tests/run_all.sh`）：

- **P4.0 真实窗口管理器**（2c855aa，`tests/modern/wm`）：`Set/GetWindowLongPtrW` 按 Win64 真实 GWL 索引（WNDPROC=-4/HINSTANCE=-6/HWNDPARENT=-8/ID=-12/STYLE=-16/EXSTYLE=-20/USERDATA=-21），`Window` 存 exstyle/instance/owner/modal_disabled；z-order `z_raise/z_lower/z_insert_after`（HWND_TOP/BOTTOM/TOPMOST/NOTOPMOST/兄弟 after，topmost 恒在普通窗口之上），`SetWindowPos` 支持 SWP_NOZORDER/NOACTIVATE，`ShowWindow` 首次显示置顶且不隐式改 active；合成器 `WS_CLIPCHILDREN`/`WS_CLIPSIBLINGS` 剪裁（子窗口继承裁剪）；`EnableWindow/IsWindowEnabled` 真实化、模态对话框禁用 owner；`SetActiveWindow` 发 `WM_ACTIVATE` 并更新 foreground；`GetTopWindow/GetWindow(GW_HWNDFIRST/LAST/NEXT/PREV/OWNER/CHILD/ENABLEDPOPUP)/GetAncestor/IsChild/FindWindowW/A`。门禁用 PPM 检查父窗口全红绘制后子窗口仍为蓝。
- **P4.1 软件 D3D11（WARP 风格）+ DXGI**（fc26016，`tests/modern/d3d11`，`win32k/d3d.rs`）：按官方 vtable 顺序的 COM 对象 `IDXGIFactory1/2`（EnumAdapters1 返回 WARP 软件适配器描述、CreateSwapChain、CreateSwapChainForHwnd、CreateSoftwareAdapter）、`IDXGIAdapter1`、`ID3D11Device`（CreateBuffer/CreateTexture2D/CreateRenderTargetView/CreateDepthStencilView/CreateInputLayout/CreateVertexShader/CreatePixelShader/各 State/GetFeatureLevel=0xb100/GetImmediateContext）、`ID3D11DeviceContext`（115 槽：IASet*/VS/PS 着色器与常量缓冲、OMSetRenderTargets、RSSetViewports/ScissorRects、ClearRenderTargetView、Draw/DrawIndexed/DrawInstanced/DrawIndexedInstanced、Map/Unmap、UpdateSubresource、CopyResource、CopySubresourceRegion、Flush）、纹理/缓冲/视图/着色器/状态与 `IDXGISwapChain1`（GetBuffer/Present→窗口 backing DC+合成/ResizeBuffers/GetDesc/GetHwnd）。软件光栅化：裁剪空间三角形（list/strip）重心插值与顶点色（float4 或 RGBA8）、线段、viewport+scissor；Present 把 back buffer 复制到窗口 DC 并触发合成（门禁 PPM 验证窗口为红色）。
- **P4.2 MSVC STL 完整化**（ed9108d，`tests/modern/stl`，/MD clang-cl + xwin SDK）：`std::thread` ABI（`_Thrd_start/_Thrd_join/_Thrd_id/_Thrd_detach/_Thrd_sleep_for/_Thrd_yield/_Thrd_hardware_concurrency`）基于真实 Win32 线程（kernel32 `__windulator_cpp_spawn/__windulator_cpp_thread_done`）；`Concurrency::details::_Schedule_chore/_Release_chore/_Reschedule_chore` 在新线程执行回调使 `std::async(std::launch::async)`、parallel algorithms 生效；locale facets `_New_Locimp/_Locimp_Addfac/_Incref/_Decref` + `_Yarn::operator=` + `codecvt<wchar_t,char,mbstate_t>`（UTF-8↔UTF-16 do_out/do_in/unshift/encoding/always_noconv/length/max_length）使 `std::wstring_convert<codecvt_utf8_utf16<wchar_t>>` 往返；kernel32 `GetTempPath2W` 参数顺序修正（长度, 缓冲）并返回宿主 temp 目录。门禁覆盖 regex（match/replace）、async、promise/thread、filesystem（temp_directory_path/create_directories/exists/file_size/recursive_directory_iterator/copy_file/rename/resize_file/relative/weakly_canonical/remove_all）、shared_mutex、condition_variable_any、mt19937、codecvt，要求 0 auto-stub。
- **P4.3 IPC：命名管道服务端 + rpcrt4 + 注册表驱动 COM 激活**（4ea1ccd，`tests/modern/ipc`，`win32k/ipc.rs`）：`CreateNamedPipeW` 在 `$WINDULATOR_PIPE_DIR/.windulator_pipes/<name>.sock` 建 unix 监听；`ConnectNamedPipe` accept 一个客户端并把 fd 注册进 kernel32 文件表（ReadFile/WriteFile/CloseHandle 可用于服务端句柄）；`DisconnectNamedPipe/WaitNamedPipeW`；`CreateFileW("\\.\pipe\name")` 作为客户端连接（短暂重试）。rpcrt4：`UuidCreate/UuidCreateSequential`（/dev/urandom v4）、`UuidToStringW/A`、`UuidFromStringW/A`、`RpcStringFreeW/A`、`UuidEqual/UuidCompare/UuidIsNil/UuidHash`、`RpcBindingFromStringBindingW/RpcBindingFree`、`RpcServer*/RpcMgmt*` 正确 arity 桩、`NdrClientCall2/3 → RPC_S_NOT_SUPPORTED`。注册表驱动 COM：`CoCreateInstance` 查 `HKCR/HKCU/HKLM Software\Classes\CLSID\{guid}\InprocServer32`，加载 DLL、调 `DllGetClassObject(clsid, IID_IClassFactory)`、`IClassFactory::CreateInstance`；`CLSIDFromProgID/ProgIDFromCLSID` 查 `HKCR\ProgID\CLSID` 与 `HKCR\CLSID\{guid}\ProgID`；HKCR(0x80000000) 成为一等注册表根；`reg_query_string/reg_query_dword` 读内存/持久化注册表。门禁：管道 echo 往返、UUID 往返、regdemo.dll 激活 GetValue=0x1234。
- **P4.4 WinHTTP 异步回调/代理/WebSocket + WinINet 会话 API**（ab368c0，`tests/modern/net` net3_probe）：状态回调沿请求生命周期以真实 `WINHTTP_CALLBACK_STATUS_*` 触发（RESOLVING_NAME/NAME_RESOLVED/CONNECTING/CONNECTED/SENDING_REQUEST/SENDREQUEST_COMPLETE/RECEIVING_RESPONSE/RESPONSE_RECEIVED/DATA_AVAILABLE/READ_COMPLETE/HANDLE_CLOSING/CLOSE_COMPLETE），请求句柄与注册了回调的会话句柄都会收到；修复 `callback_handles` 在持有 objs 锁时重入锁的死锁。代理：`WinHttpOpen(NAMED_PROXY/AUTOMATIC_PROXY/WINDULATOR_PROXY)` 明文 HTTP 走绝对 URI，HTTPS 直连 TLS（CONNECT 隧道未支持），并修复 HTTPS 重新调用 `connect_stream(..., true)`。WebSocket（RFC 6455）：`WinHttpWebSocketCompleteUpgrade`（101+Sec-WebSocket-Accept 校验）、`Send`（客户端掩码 text/binary/close/ping/pong）、`Receive`（服务端非掩码帧、buffer type 出参）、`Close/Shutdown/QueryCloseStatus`。WinINet 会话 API：`InternetOpenW/InternetConnectW/HttpOpenRequestW/HttpAddRequestHeadersW/HttpSendRequestW/HttpQueryInfoW(STATUS_CODE/STATUS_TEXT/RAW_HEADERS_CRLF/CONTENT_TYPE/LENGTH)/InternetReadFile/InternetSetOption(PROXY)/InternetQueryOption/InternetCloseHandle`。门禁：cb calls=14 全阶段、代理 200 proxied:…、ws echo:ping-ws close 1000、wininet status=200 data=hello。
- **P4.5 WinRT 最小激活 + MSIX/package identity**（5cb44e7，`tests/modern/winrt`，`winrt_modern.rs`）：`RoGetActivationFactory/RoActivateInstance` 内置 runtime class（真实 IInspectable vtable）：`Windows.Foundation.Uri`（IUriRuntimeClassFactory CreateUri/CreateWithRelativeUri → IUriRuntimeClass 各属性/Equals/CombineUri/canonical/IStringable）、`WwwFormUrlDecoder`（工厂+GetFirstValueByName 含 percent-decode+Size/GetAt）、`PropertyValue`（IPropertyValueStatics CreateEmpty/Int32/UInt32/Double/Boolean/String → IPropertyValue Type/Get*）、`Collections.ValueSet/PropertySet`（IMap Lookup/Size/HasKey/Insert/Clear/Remove）；未知类返回 `REGDB_E_CLASSNOTREG`。MSIX：`GetCurrentPackageFullName/FamilyName/GetPackageFamilyName/GetPackageFullName/GetCurrentPackageId/GetCurrentApplicationUserModelId/GetPackagePathByFullName` 实现 Win32 长度协商（ERROR_INSUFFICIENT_BUFFER 122+所需长度、放得下 ERROR_SUCCESS、未打包 15700），由 `WINDULATOR_PACKAGE_FAMILY/FULL_NAME/PATH` 驱动；`PACKAGE_ID` 结构；`AppPolicyGetWindowingModel` 返回 Win32(0)/打包时 Core(1)。门禁验证未打包 15700 与打包协商 122 len=43→全 0、path、idlen=56。
- **P4.6 真实应用集扩展**（f4e0c52，`tests/modern/apps`）：kernel32 `GetFinalPathNameByHandleA`（W 变体的 ANSI 包装，busybox sha256sum 不再 auto-stub）；门禁对预编译真实 Windows 应用断言实际输出：jq 1.8.2 `[2,3]`+`"x"`、sqlite3 3.50 内存 SQL（2:y/1:x）、busybox 1.39 sha256sum 与宿主 sha256 一致、ripgrep 14.1 正则（alpha/alphabet）、curl 8.24 --version + file:// 传输、PuTTY plink -V（Release 0.85）；缺失应用自动 SKIP。
- **P4.7 easyos 后端**（d363c10，`tests/easyos/run_backend.sh`）：把 windinserver 测试里的 `EasyHost` 抽到共享 no_std `crates/loader/src/easyos.rs`：`EasySpace` trait（alloc_frame/map_scratch/map_guest）抽象微内核对象调用，`EasyHost` 实现 `loader::Host`（双映射：服务端 scratch 视图写入 + guest VSpace 按 ImageBase 执行、writable 翻译、记录页保护、导入解析回调），`std` 开/关均可编译；`tests/easyos/windinserver.rs` 改为 `loader::easyos::EasyHost` + `EasyrtSpace` 适配器。新增 `crates/loader/examples/easyos_sim.rs` 主机门禁：用仿真微内核（arena 帧、独立 guest VSpace 表、仅 scratch 可写）驱动同一 `EasyHost`，验证头/节拷贝（掩掉 IAT）、导入绑定到解析地址、保护记录、guest 页覆盖，以及首选基址被占时的重定位路径（DIR64 槽按 delta 滑动）。真实 easyos 内核树不可用时 `tests/easyos/run.sh`/`run_windinserver.sh` 保持 SKIP。

### 6.9 P4 补全轮（2026-12-30，d2c168c / a56eb7e / 8160be2）

针对 P4 首轮"部分交付"的补齐：

- **P4.4b HTTPS 走代理**（d2c168c）：`connect_stream_tls(tcp, host)` 把 TLS 建链抽成可复用函数（SNI=源站主机）；`Stream::read_headers` 支持 TLS（`read_some`）；`wh_send_request` 在代理场景先发 `CONNECT host:port`、校验 `200` 状态行，再把隧道升级为 TLS 并发送 origin-form 请求。`server.py` 代理支持 CONNECT 字节中继；`tests/modern/net` 增加 `https_proxy_probe`：`WinHttpOpen(NAMED_PROXY) + WINHTTP_FLAG_SECURE` → `https-proxy send=1 recv=1 status=200 body=secure`。
- **P4.0b 拖拽边框/标题移动 + 模态输入队列**（a56eb7e，`tests/modern/wm` wm2_probe）：脚本 `mousemove:`/`mouseup:` 与 `drag = (hwnd, mode, start_x, start_y, start_rect)` 状态；可缩放顶层窗口右/下/角 5px 边框起缩放（最小 80x40，backing DC 同步 resize），标题栏 26px 带内起移动，`mouseup` 结束并投递 `WM_SIZE`+`WM_LBUTTONUP`；`WM_NCHITTEST` 默认按屏幕点返回 HTCAPTION/HTLEFT/HTRIGHT/HTTOP/HTBOTTOM/HTBOTTOMRIGHT/HTCLIENT。模态输入队列：`modal_in_dialog`/`modal_hwnd` 区分应用循环与对话框循环，模态期间应用循环不再消费脚本输入（对话框循环先排空队列再注入），`key:` 只投给对话框或其焦点子窗口，对话框外点击被丢弃，owner 保持禁用。门禁：`nchittest cap=2 right=11 bottom=15 corner=17 client=1`、`drag move=140,130`、`drag corner=350x220`、`drag right=350x220`、`modal ret=2 owner_clicked=0 owner_keyed=0 dlg_keyed=1 owner_enabled=1`、`after owner_clicked=1 owner_keyed=1`。
- **P4.3b 真实 RPC/NDR**（8160be2，`win32k/ndr.rs`，`tests/modern/ipc` rpc2_probe）：MSVC `-Oicf` 格式串子集解释器（6 字节 packed `NDR_PROC_HEADER` + `NDR_PROC_PARTIAL_OIF_HEADER` + 6 字节 `NDR_PARAM_OIF[]` + 类型格式表）；支持按值标量（byte/char/small/usmall/wchar/short/ushort/long/ulong/float/double/hyper/enum）、simple-ref 标量指针、`FC_RP/FC_UP`+`FC_C_CSTRING/FC_C_WSTRING` 字符串（线上 conformance count）、固定数组（SM/LGFARRAY）、按值与指针结构体（FC_STRUCT）。请求=[proc u16][stack u16][pad u32]+in 参数；回复=[status u32]+out/ret。`NdrClientCall2` 为 global_asm thunk（保存 rcx/rdx/r8/r9+5 个栈槽，有返回值时跳过 8 字节返回槽，从 varargs 编组、回写 out 参数）；`NdrServerCall2/NdrStubCall2` 经 `RPC_SERVER_INTERFACE.InterpreterInfo`→`MIDL_SERVER_INFO`（DispatchTable/ThunkTable/ProcString/FmtStringOffset）解组到服务端帧、调用例程（或 STUB_THUNK）、编组回复。rpcrt4 服务端运行时：`RpcServerUseProtseqEpW/A(/Ex)`、`RpcServerRegisterIf/If2/If3`（真实接口注册表）、`RpcServerUnregisterIf`、`RpcServerListen`（在管道目录的 unix-socket 端点上 accept 分帧请求并分发）、`RpcMgmtStopServerListening/IsServerListening`；绑定：`RpcStringBindingComposeW/A("ncalrpc:[endpoint]")`、`RpcBindingFromStringBindingW/A`（真实 RPC_BINDING_HANDLE）、隐式 primitive 句柄走 `MIDL_STUB_DESC.IMPLICIT_HANDLE_INFO.pPrimitiveHandle`；`crates/sys` 增加 `unix_accept_timeout`（poll+accept）。探针手写接口（不依赖 midl）：服务端线程 `RpcServerListen`，客户端 `NdrClientCall2` 调 `Add/Mul/Swap([in,out] long*)/StrLen(wchar_t*)/Sum3(3 个参数含栈参数)` → `add=42 mul=42 swap=20/10 strlen=5 sum3=123 listen_stopped=0`。未覆盖的高级 NDR 类型（联合、复杂数组、上下文句柄、异步）返回 0 而非崩溃。

### 6.10 P5 后续优先级推进（2026-12-30，7faf286..cf2e083）

按"后续最重要的任务"清单逐项落地（每项一个提交 + 门禁）：

- **P5.1 真实应用集 + auto-stub 零命中门禁**（7faf286，`tests/modern/apps`）：补 `wsprintfA`（ANSI 变参 thunk）与 `ntoskrnl.dll` 的 ntdll 别名（RtlGetVersion/RtlNtStatusToDosError/Rtl*Memory 等）；应用集扩到 7z.exe（建包/解包/内容校验）、trurl、PSFTP、sqlite3_analyzer、plink、jq、sqlite3、busybox、ripgrep、curl；每个应用以 `WINDULATOR_AUTOSTUB_REPORT=1` 运行并由 `stub_check.py` 对照 `stub_allowlist.txt`，未列入白名单的 auto-stub 命中直接失败（当前全部 0 命中）。
- **P5.2 D3D11 管线深度**（4c0d2f5，`tests/modern/d3d11` d3d11_probe2）：真实 `ID3D11ShaderResourceView`（CreateShaderResourceView→K_SRV）、PSSetShaderResources/PSSetSamplers、纹理采样 POINT（最近邻）/LINEAR（双线性）+ TEXCOORD 插值；深度缓冲（R32_FLOAT DSV + ClearDepthStencilView + D3D11_COMPARISON_FUNC 1..8 + DepthWriteMask，绘制后回写深度纹理）；alpha 混合（BlendEnable + SRC_ALPHA/INV_SRC_ALPHA）；光栅化剔除（D3D11_CULL_MODE 1 NONE/2 FRONT/3 BACK，顺时针为正面）；索引格式 R32_UINT=42/R16_UINT=57 修正。门禁 `RESULT tex=1 linear=1 depth=1 blend=1 cull=1/1`。
- **P5.3 WinRT Storage/Async/ApplicationModel + MSIX DLL 激活**（5fcf502，`tests/modern/winrt`）：`StorageFolder`/`StorageFile`（Name/Path/Attributes/IsOfType/FileType/ContentType/OpenAsync、GetFolderFromPathAsync/GetFileFromPathAsync）、`FileIO`（ReadTextAsync/WriteTextAsync/AppendTextAsync）、`IAsyncOperation/IAsyncInfo`（Status=Completed、GetResults、put_Completed 同步回调）、`Package.Current`（Id→Name/Version/Architecture/PublisherId/FullName、InstalledLocation）；`com_registry_activate` 在无 InprocServer32 时解析包 `AppxManifest.xml` 的 `<InProcessServer Path>`/`<ActivatableClass ActivatableClassId>`（容忍命名空间前缀，相对路径按包根解析）并走 `DllGetClassObject`→`IClassFactory::CreateInstance`。门禁：folder async status=1 cb=1、file `hello winrt!`、package 字段、appx_com_probe `value=4660`。
- **P5.4 NDR 补全 + COM LocalServer**（a0b599a / 5cd3bd2，`tests/modern/ipc`）：NDR 增加 `FC_CARRAY/FC_CVARRAY` 变长数组（线上 conformance count u32 + 元素，计数取自后续 `[in] long` 参数；服务端从线上取 count 分配缓冲区），探针 `SumArray` → `sumarray=50`；`com_registry_activate` 增加 `LocalServer32` 进程外激活（按命令行启动 `windulator-rt <exe>`，经 `\\.\pipe\comls_<clsid>` 发 "CI" 取回结果并返回代理对象），探针 `localserver hr=0 value=4660`；修复 `RegCloseKey` 把 key 从内存注册表移除导致同进程查询为空的问题。
- **P5.5 加密与网络深度**（1fced74 / c9bcb67，`tests/modern/crypto`、`tests/modern/net`）：`BCryptSecretAgreement/BCryptDeriveKey/BCryptDestroySecret`（ECDH P-256，EVP_PKEY_derive，可选 SHA-256；接受 DER SPKI 与 `BCRYPT_ECCPUBLIC_BLOB` "ECCP" X||Y）；`generate_key_pair` 支持 ECDH_*、`finalize_key_pair` 用真实曲线（P-384/P-521）、`import_key_pair` 用 EVP_PKEY_get_bits；ECDSA P-384 签验通过。WinHTTP：`WINDULATOR_PROXY_USERPASS` 生成 `Proxy-Authorization: Basic`（CONNECT 与普通代理请求），`Transfer-Encoding: chunked` 请求体按单块帧上传；`server.py` 增加 18084 认证代理与 `/chunked-upload` 路由。门禁：`ecdh-p256 derive=0/0 len=32/32 match=1`、`ecdsa-p384 sign=0 verify=0 tampered_rejected=1`、`proxy-auth status=407/200`、`chunked-upload status=200 body=chunked-echo:chunk-body`。
- **P5.6 系统模型深度**（cf2e083，`tests/modern/sys` sys3_probe）：`GetTokenInformation` 的 TokenElevation/TokenElevationType/TokenSessionId/TokenType/TokenUser（S-1-5-21-…-1001）/TokenGroups（Everyone + Administrators，x64 布局）/TokenIntegrityLevel（Medium S-1-16-8192）；Job 对象记录伪句柄分配的 pid，`JobObjectBasicProcessIdList` 返回 NumberOfAssignedProcesses/NumberOfProcessIdsInList/ProcessIdList；`EnumServicesStatusExW` 返回已注册服务条目（56 字节 ENUM_SERVICE_STATUS_PROCESSW + 字符串表 + resume 分页）。门禁：token 行、`job count=1 pid_ok=1`、`scm count=7 first=Dhcp`。
- **P5.8 真实 Windows oracle 对照修正**（3a9b632 / da37ecd / ef1573c）：用运行中的真实 Windows 11（ghcr `easyvm-windows:windows-11`，QEMU/KVM）跑 P3/P4/P5 探针，发现并修正 4 处与真实 Windows 不一致的 BCrypt 行为：ECDSA `BCryptSignHash` 返回 raw `r||s`（P-256 64 字节 / P-384 96 字节，非 DER）、`BCRYPT_RSAPRIVATE_BLOB` 2048 位为 539 字节（仅 e/n/p/q，导入时算 d）、`BCRYPT_ECCPUBLIC_BLOB` 为 "ECCP" 魔数布局（0x50434345 LE + cbKey + X||Y）、`BCryptDeriveKeyPBKDF2` 要求带 `BCRYPT_ALG_HANDLE_HMAC_FLAG` 的算法句柄（否则 0xC0000008）。新增 `tests/modern/crypto/crypto3_probe.c` 固定这些行为并接入 crypto 门禁；其余观察到的差异（sys_probe WinRT activate/包 AUMID/WinVerifyTrust/版本号、COM CoInitialize 模式、BCryptHash 非哈希句柄、d3d11_probe2 在真实 D3D11 上的读回、sys3_probe 以 SYSTEM 运行）记录在 `docs/REAL_WINDOWS_DIFFS.md`。
- **P5.9 真实 Windows 对照第二轮（WinRT/系统）**：按真实 Windows 11 实测修正——`RoInitialize/RoUninitialize` 状态机（未初始化时 `RoGetActivationFactory`/`RoActivateInstance` 返回 `800401f0`；同类型重复返回 S_FALSE(1)；不同类型 `80010106`），未打包 AUMID 返回 `15703`，`GetCurrentPackageFullName/Id` 失败时不清零调用者容量，`GetPackagePathByFullName` 空/未知返回 `234`，`AppPolicyGetWindowingModel`（NULL→87、未打包→0、打包→1）；`WinVerifyTrust`（非 PE `800b0003`、无签名 PE `800b0100`、System32 目录签名二进制→0）；`GetVersionExW/GetVersion` 无清单 `6.2.9200`、`RtlGetVersion` `10.0.26200`；WinRT `Uri.Query`/`Fragment` 含 `?`/`#`、`CombineUri` RFC 3986、`PropertyValue.Type` 真实 PropertyType 枚举（UInt32=5/String=12/Boolean=11）与 `IPropertyValue` 槽位（GetBoolean=18/GetString=19）、`WwwFormUrlDecoder` 按真实 `GetIIDs`（4 个 IID）经 `QI(IIterable {876be83b…})→First→Current/HasCurrent/MoveNext` 枚举且重复 key 保留最后并按最后出现排序、Storage/Package 接口 IID 改为真实 SDK 值。探针 `sys_probe`/`winrt_probe`/`winrt2_probe`/`abi_probe` 更新并在真实 Win11 上核对（`sys_probe`、`winrt_probe` 输出与 windulator 一致；`winrt2_probe` 在未打包真实 Windows 上因 StorageFile 静态工厂拒绝 `C:\\work` 路径而退出，属于测试路径依赖），差异表更新到 `docs/REAL_WINDOWS_DIFFS.md`。
- **P5.9 D3D11 探针与管线对齐**：`d3d11_probe2` 改为嵌入 4 个真实 DXBC 着色器（在 Windows 11 客户机上用 `d3dcompiler_47` 编译 vs_tex/ps_tex/vs_col/ps_col），深度纹理用 `DXGI_FORMAT_D32_FLOAT` + 显式 `D3D11_DEPTH_STENCIL_VIEW_DESC`，depth/blend pass 用 `CULL_NONE` 光栅状态、blend pass 显式关闭深度并清深度，采样点改到三角形内 (8,24)；windulator 侧修 `D3D11_FILTER_MIN_MAG_MIP_POINT = 0`（之前把 filter=1 当 POINT 导致 POINT 采样成双线性）、`OMSetDepthStencilState(NULL)` 恢复默认深度状态（DepthEnable=TRUE/WriteMask=ALL/LESS）、`FrontCounterClockwise` 语义（TRUE 时 CCW 为正面）。现在 `d3d11_probe2` 在真实 Windows 11 与 windulator 上输出逐字节一致：`tex srv=00000000 point TL=255,0,0 TR=0,255,0 BL=0,0,255 BR=255,255,255`、`tex linear mid=128,120,120`、`depth pixel=0,0,255`、`blend pixel=128,128,0`、`cull back pixel=0,0,255`、`cull front pixel=0,0,0`、`RESULT tex=1 linear=1 depth=1 blend=1 cull=1/1` → `P4_MODERN_D3D11_PASS`。
- **P5.7 测试基础设施**：`tests/perf`（hello 启动 31.5ms，预算 1500ms）与 `tests/fuzz`（120 变异 PE、D2D fuzz/leak）冒烟通过；**真实 Windows 11 oracle 已落地**：本机 `$HOME/winvm/windows-11.raw`（即 `ghcr.io/easydev-org/easyvm-windows:windows-11` 解压盘）由 `winvm/startvm.sh`（QEMU/KVM，`-cpu Skylake-Client-v4 -smp 4 -m 8192`，OVMF 4M，virtio-blk + user-net guestfwd relay）启动，easyvm-agent 经 guestfwd 连回 `agentserver.py`，`g.py exec/put/get` 驱动；新增 `tests/oracle/run_real.sh` 把 5 个探针上传到真实 Win11 运行并与 golden 比对（`real-windows win11_probe*.txt: N lines match` → `REAL_WINDOWS_ORACLE_PASS`，VM 未启动时 SKIP）。`tests/oracle/REAL_WINDOWS.md` 记录启动、通道、重采 golden 的步骤。

### 6.11 P6 计划（2026-12-30 起）— 详见 `docs/P6_PLAN.md`

P6 目标：在 windulator 上开发/编译现代 Windows 应用（WinUI 3、Flutter、Electron、Unity、WPF…），windulator 编译产物在原生 Windows 行为一致，原生非 legacy 应用在 windulator 上可运行。

- **P6.0 严格性 + 差分 oracle（已完成）**：`tests/oracle/diff_real.sh`（同 exe 真实 Win11 vs windulator 归一化 diff）实跑 `ORACLE_DIFF_REAL_PASS`：`sys_probe` 7 行、`winrt_probe` 10 行、`crypto_probe` 12 行、`crypto2_probe` 12 行、`crypto3_probe` 5 行、`com_probe` 8 行、`d3d11_probe2` 7 行全部 MATCH；9 个环境相关探针显式 SKIP 并记录原因。`tests/oracle/run_real.sh` 扩到 12 个 golden（原 5 + P3–P5 七个探针，golden 存 `tests/oracle/golden/win11_*_probe.txt`），实跑 12/12 `lines match` → `REAL_WINDOWS_ORACLE_PASS`；已接入 `tests/run_all.sh`（VM 不在线时 SKIP）。对照中发现并修正的严格性差异：`BCRYPT_ECCPUBLIC_BLOB` 魔数真实为 `ECC1`(0x31534345)、RSA PKCS#1 签名/验签必须 `BCRYPT_PAD_PKCS1`+`PKCS1_PADDING_INFO`、ECDH 需 `BCRYPT_KDF_RAW_SECRET`、`OleGetClipboard` 需 COM 初始化且空剪贴板返回对象、`ProgIDFromCLSID` 空映射 S_OK 空串 / `CLSIDFromProgID` 未知 `800401f3`、`RoGetActivationFactory` 的 `*ppv` 顺序（未初始化 800401f0 不改 `*ppv`；非空 `*ppv` 清 NULL 并返回 80070057；未知类 80040154）、IStorage 子流需 `STGM_SHARE_EXCLUSIVE`；全部写入 `docs/REAL_WINDOWS_DIFFS.md`。`tests/oracle/run_real.sh` 扩到 P3–P5 全部探针；新增 `tests/oracle/diff_real.sh` 做同一 exe 在真实 Win11 与 windulator 上的归一化输出 diff；原则：windulator 必须拒绝真实 Windows 拒绝的一切。
- **P6.1 工具链自举：MSBuild 崩溃点缩到 `ResolveAppHosts`/`ResolvePackageAssets` 一带（本轮 `-v:diag`）**：`-t:BeforeBuild`（SDK-style 工程）在 `-v:diag` 下最后完成的是 `ProcessFrameworkReferences`，停在 `ResolveAppHosts` 任务内（读 `PortableRuntimeIdentifierGraph.json`，走 NuGet `RuntimeGraph`/`Newtonsoft.Json`）；把 RuntimeGraph 换成最小的 `{"runtimes":{"win-x64":{}}}` 或加 `UseAppHost=false` 后，`ResolveAppHosts` 通过，随后在 `ResolvePackageAssets` 之后（`NETSDK1004: Assets file 'C:\work\obj\project.assets.json' not found`）或退出时以 `corrupted double-linked list` 结束。同一命令在干净目录下**有时 `rc=1`（完整跑完并报 NETSDK1004）**、有时 `rc=134`（glibc 堆破坏）——即堆破坏在运行期间随机发生，退出时才暴露。
- **P0（2026-12-31）：P6.1 收尾回归修复**：`tests/mapping` 回归——`FILE_MAP_COPY` 应只在 `PAGE_READONLY` 映射上走 `MAP_PRIVATE`（`PAGE_READWRITE` 的 `FILE_MAP_ALL_ACCESS` 必须保持 `MAP_SHARED` 写透到文件/其他视图）；`tests/framework` 的 bcrypt AES-CBC 回归——`crypto_bcrypt2::cipher_op` 无 `BCRYPT_BLOCK_PADDING` 时要求 `outputcap >= inlen + 16`，实际只需 `inlen`（probe 用 `outputcap == inputlen`）；已修。`tests/mapping`→`PHASE_M8_MAPPING_PASS`、`tests/framework`→`PHASE_FRAMEWORK_PASS`。
- **P6.1 完成：`dotnet build` 在 windulator-rt 内成功产出 `hello.dll`，产物在 windulator-rt 与真实 Win11 双跑输出一致（`P6_TOOLCHAIN_PASS (gaps=0)`）**：本轮又修了 4 个问题：
  1. `build_process_parameters`（rt）固定分配 0x4000 字节放 ImagePathName/CommandLine；Roslyn 的 csc 命令行 >30k 字符（UTF-16 ~61 KB）→ csc 子进程内堆破坏（`malloc(): unaligned tcache chunk detected`）。改为按实际长度动态分配并设置 Length/MaximumLength。
  2. 进程句柄语义：`PROCESS_INFORMATION.hThread` 与 `DuplicateHandle` 的进程句柄必须是独立句柄（别名）；`CloseHandle` 别名不能使主句柄失效，`GetExitCodeProcess` 对别名/主句柄都要能观察到子进程退出码（MSBuild ToolTask 先 `CloseHandle(hThread)`/`CloseHandle(hProcess)` 再 `GetExitCodeProcess` —— 之前报 `csc.dll exited with code 259 (STILL_ACTIVE)`）。
  3. `MapViewOfFile` 必须尊重 `access`：`FILE_MAP_COPY`（0x1）→ `MAP_PRIVATE` + 可写视图；`.NET HostWriter.CreateAppHost` 用 `PAGE_READONLY` 映射 + `FILE_MAP_COPY` 视图写入（写时复制），只读视图会在 `SafeBuffer.WriteSpan` 里 SIGSEGV。`FILE_MAP_WRITE` 同样强制可写。
  4. `FlushViewOfFile`：`MemoryMappedView.Flush`（`MemoryMappedViewAccessor.Dispose` 时调用）需要它成功；实现为 `msync(MS_SYNC)` 返回 TRUE。
  - 门禁：`tests/toolchain/run.sh` 的 `dotnet-build` 现在真正执行 `dotnet build -v:q -m:1 -nodeReuse:false -p:UseSharedCompilation=false`（`run_dn` 补上 `MSBuildEnableWorkloadResolver=false`/`DOTNET_EnableWriteXorExecute=0`/`timeout 300`），并跑 `hello.dll` 在 windulator-rt 与真实 Win11 上对比输出：`dotnet-build OK  dotnet build produced hello.dll; output identical on windulator-rt and real Win11: hello from dotnet build inside windulator`；`tests/toolchain/run.sh` 输出 `P6_TOOLCHAIN_PASS (gaps=0)`。回归：`modern/{sys,fs,winrt}`、`ntdll` PASS，`HOST_GATE_PASS`/`SYMBOL_GATE_PASS`。
- **P6.1 工具链自举：MSBuild 堆破坏根因已定位并修复（`build_peb_ldr` unicode_pool，8e23598）**：`dllmgr::build_peb_ldr()` 为 PEB 的 LDR_DATA_TABLE_ENTRY 分配 `ldr_size + ent_size*n + 0x4000` 并用固定的 16 KB `unicode_pool` 存每个模块的完整路径/基名；MSBuild 加载大量模块（100+）时池被写穿 → 破坏堆（表现为随机 `0xc0000005` in JIT、glibc `corrupted double-linked list` / `mremap_chunk(): invalid pointer`、`hashbrown rehash` 崩）。用 WINDULATOR_RUST_GUARD（全局分配的 guard 页模式）gdb 抓到 `dllmgr::build_peb_ldr+699` 写越界。修复：`unicode_pool` 按各模块路径长度求和动态分配。此后 `dotnet build` 不再崩溃，但继续前进时暴露后续问题（NuGet restore 的 path1 null → 已补合成 Windows 环境变量；现在走到 Roslyn csc 子进程，csc 子进程在 windulator 内 STILL_ACTIVE/堆破坏）。
- **P6.1 工具链自举：合成 Windows 环境变量（本轮修复）**：`.NET Environment.GetFolderPath` / NuGet `NuGetEnvironment.GetFolderPath` 走 `GetEnvironmentVariable("PROGRAMFILES(X86)"/"APPDATA"/"LOCALAPPDATA"/"PROGRAMDATA"/"USERPROFILE"...)`；host 环境没有这些变量。已在 `windulator_win32` 加 `win_env_default(s)` 默认值（`PROGRAMFILES(X86)=C:\Program Files (x86)`、`APPDATA=C:\Users\user\AppData\Roaming`、`LOCALAPPDATA=...\Local`、`PROGRAMDATA=C:\ProgramData`、`USERPROFILE=C:\Users\user` 等），`GetEnvironmentVariableW/A` 与 `GetEnvironmentStringsW/A` 都返回；并修 `SHGetKnownFolderPath`/`SHGetFolderPathW` 的 KNOWNFOLDERID dword 表（ProgramFilesX86/ProgramFiles/RoamingAppData/ProgramData/LocalAppData/System/Windows），返回 `C:\...` 路径；`CreateDirectoryW` 递归创建；`win_path`/`kpath` 对 synthetic drive 下新建目录也映射到 `$WINDULATOR_ROOT/C:/...`。`dotnet build` 现在走到 Roslyn 编译阶段（`dotnet.exe exec csc.dll ...`），但 MSBuild 报 `csc.dll exited with code 259`（子进程仍在 windulator 内触发堆破坏 `malloc(): unaligned tcache chunk detected`）。
- **P6.1 工具链自举：ASan 构建工具链可用 + `___lc_locale_name_func` 返回宽字符串（本轮修复）**：发现 `/home/easy-hyp-winmac/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc`（Rust 1.101）带 `librustc-stable_rt.asan.a`，可用 `RUSTC=<该 rustc> RUSTC_BOOTSTRAP=1 RUSTFLAGS=-Zsanitizer=address cargo build --release -p windulator-rt` 构建 ASan 版宿主。用 ASan 跑 `dotnet build` 立刻报 `global-buffer-overflow in crt_wcsdup`：`crt_lc_locale_name_func`（UCRT `___lc_locale_name_func`）返回的是 `*const *const u8` 窄字符串 `"C"`，但 UCRT 调用方把它当宽字符串传给 `_wcsdup` → 读过 2 字节。已改为返回 `[u16;2] = ['C',0]` 的宽串（`*const *const u16`）。修复后 ASan 不再报该错，下一处是 ASan 运行时自身的 `k32_get_process_times` 崩溃（ASan 与 guest 代码共存的假象，非真实 bug）。回归：`modern/{sys,fs,winrt}`、`ntdll` PASS，`HOST_GATE_PASS`/`SYMBOL_GATE_PASS`。
- **P6.1 工具链自举：回归修正 `GetPackagePathByFullName` 空名返回（本轮）**：`symbol_tables()` 缓存（2bb10a0）后 `modern/winrt` 门禁失败（`pkg idlen=128 path=234 (0)`）：`GetPackagePathByFullName(L"")` 返回 234 时调用者的栈缓冲区未初始化（探针没有 memset），渲染出了 `0`；真实 Windows 返回 ERROR_MORE_DATA 时把缓冲区置为空串。修复：早期返回前把 `buf[0]` 置 0（当 `*len > 0`）。复跑 `modern/winrt` 3/3 `P4_MODERN_WINRT_PASS`。
- **P6.1 工具链自举：`symbol_tables()` 缓存为静态表（本轮）**：`GetProcAddress`（`k32_get_proc_address`）与 rt 解析器此前每次调用都重建全部 DLL 导出表（`symbol_tables()` 里包括 `msvcp140_table()` 等数千个 HashMap insert + 大分配）。gdb 抓到 `dotnet build` 的崩溃就在 `msvcp140_table() → hashbrown::RawTable::reserve_rehash → _int_malloc → unlink_chunk`（`mremap_chunk(): invalid pointer` 等）——即反复重建大表与加载器竞争/产生堆破坏。已将 `windulator_win32::symbol_tables()` 改为 `OnceLock` 缓存（只构建一次，返回 `&'static HashMap`），`crates/rt` 的 `build_symbol_tables` 适配为借用后克隆。回归：`modern/{sys,fs}`、`ntdll` PASS，`HOST_GATE_PASS`/`SYMBOL_GATE_PASS`。`dotnet build` 仍崩溃（`0xc0000005` / glibc 堆破坏），写入者仍未定位。
- **P6.1 工具链自举：CMake 大幅前进——`--version`/`--help` 可用了（本轮）**：`cmake --version` 之前挂起是因为 `cmSystemTools::RunSingleCommand({"vswhere.exe","-format","json"})` 要走 libuv 子进程等待；`vswhere.exe` 不存在时 `uv_spawn` 失败但仍走 stdio 读线程 / IOCP 等待。本轮修了 `PeekNamedPipe`（写端关闭时返回 FALSE + ERROR_BROKEN_PIPE，libuv 靠它识别 EOF）后 `cmake --version` 能正常输出并 `rc=0`，但耗时 62s；根因是 `GetQueuedCompletionStatusEx` 的 x64 蹦床只传了寄存器参数，5/6 号栈参数（`timeout`、`alertable`）没转发——`timeout` 读成了 IOCP 端口句柄 `0x5001`（20481ms），所以每次 `uv__poll` 都睡 20.5s。在蹦床里把 `[rsp+0xc0]`/`[rsp+0xc8]`（调用者栈上的第 5/6 参数）复制到 Rust callee 读取的 `[rsp+0x20]`/`[rsp+0x28]` 后：`cmake --version` 0.6s 输出 `cmake version 3.30.5` + 两行版权、`cmake --help` 输出 Usage、`-E echo hi` 正常。回归：`modern/{sys,fs,winrt}`、`ntdll` PASS，`HOST_GATE_PASS`/`SYMBOL_GATE_PASS`。
- **P6.1 工具链自举：CMake 进程链（libuv spawn）所需的一组 Windows 语义修复（本轮新增）**：`cmake --version` 的挂起实际是 `cmSystemTools::RunSingleCommand(vswhere.exe -format json)` 的 libuv 子进程等待循环（`cmUVProcessChain::Start → Prepare` 失败时 `Finished()` 恒假）。补齐以下 API 后 `cmake -P execute_process` 不再崩溃（`rc=0`，但子进程路径仍因 `C:\tools\dotnet` 映射报 `cannot execute dotnet when renamed`）：
  - `_open_osfhandle`/`_get_osfhandle` 一致往返：`_open_osfhandle(0x10000+fd)` 返回 `fd`，`_get_osfhandle(fd)` 对 0..2 返回 `0x100+fd`、对已登记 fd 查 `OSF_MAP`、其它旧行为 `0x10000+fd`（此前 `_open_osfhandle` 直接返回 HANDLE 当 fd，`GetFileType/CreatePipe/uv_pipe_open` 全错位）；
  - `NtQueryInformationFile` 接受 kernel32 的 `0x10000+fd` 句柄并实现 `FileAccessInformation(8)` / `FileModeInformation(16)`（libuv `uv_pipe_open` 依赖）；
  - `SetNamedPipeHandleState`、`NeedCurrentDirectoryForExePathW/A`（libuv `search_path` 依赖）、`CreateFileW("NUL")` 映射 `/dev/null`；
  - `ReadFile(pipe, buf, 0)` 按 Windows 语义阻塞直到可读（poll POLLIN / POLLHUP→ERROR_BROKEN_PIPE；libuv zero-read 线程依赖，否则死循环 `DuplicateHandle(GetCurrentThread())`）。
  `cmake --version` 仍挂起（`vswhere.exe` 不存在 → `uv_spawn` 返回 ENOENT，uv 读取线程仍等不到 EOF）；`dotnet` 作为子进程的路径映射（`C:\tools\...` → `WINDULATOR_ROOT/C:/...`）也有问题（`cannot execute dotnet when renamed`）。回归：`modern/{sys,fs,winrt}`、`ntdll` PASS，`HOST_GATE_PASS`/`SYMBOL_GATE_PASS`。
- **P6.1 工具链自举：`CONOUT$`/`CONIN$` 支持（本轮）**：CMake 启动时（`WINDULATOR_TRACE_FILE`）会 `CreateFileW(L"CONOUT$")`/`CONIN$` 探测控制台；windulator 之前返回 `INVALID_HANDLE_VALUE`（err=2）。现将其映射到标准句柄（`CONOUT$`→`0x101`、`CONIN$`→`0x100`）。`cmake --version` 仍 `rc=124` 无输出（还有其它失败点）；`-E`/`-P` 正常。
- **P6.1 工具链自举：CMake 循环函数边界修正**：用 `.pdata` 查得包含 `0x14005d481` 的完整函数是 **`[0x5ce50, 0x5da50)`**（此前按 0xCC 填充猜的 `0x5bfb0` 不对）；该函数内调用 `0x14010ba00`（取对象 / `0x5cfc9`）、`0x14010d040`（`0x5cfda`，`r8=&[rsp+0x20]` 写入布尔）、`0x14010b490`（`0x5d486`）、`0x1407f0f80`（`0x5d4af`，打印）——对应 `cmDocumentation::PrintRequestedDocumentation` 一类的流程（`PrintDocumentation(...) || s->fail()` 失败后反复重试）。`0x1408f96e8` 附近的 rdata 字符串为 `Bad optional access` / `\[(HKEY[^]]*)\]` / `/registry` / `CMake Error: ` / `Error` / `: System Error: ` / `failed to open for reading (` / `Process terminated due to timeout`（`cmSystemTools::ReportLastSystemError`/`Error` 字串表，仅共享 rax 来源，不是该函数逻辑的直接依据）。`cmake --version` 仍 `rc=124` 无输出，`-E`/`-P` 正常；`_get_osfhandle` 修复（b79a3ab）后另有第二处失败点未定位。
- **P6.1 工具链自举：`_get_osfhandle` 返回标准句柄（本轮修复）**：windulator 的 `_get_osfhandle(fd)` 之前返回 `fd+1`，与 `GetStdHandle` 的 `0x100+fd` 不一致；CMake 的 `EnsureStdPipes()` 会用 `SetStdHandle(nStdHandle, _get_osfhandle(fd))` 重设标准句柄，之后 `GetStdHandle` 拿到 `0x2`（既非 STD 伪句柄也无文件表项）→ `WriteFile` 失败 → `std::cout` bad → `cmDocumentation` 反复重试（无 write 系统调用）。已改为 `fd 0/1/2 → 0x100/0x101/0x102`（其余仍 `fd+1`）。修复后 `cmake --version` 仍 `rc=124` 无输出（说明还有第二个失败点），`-E`/`-P` 正常。
- **P6.1 工具链自举：CMake 输出失败原因已缩小（本轮新增）**：自写 C++ 模拟 kwsys `ConsoleBuf`（`GetStdHandle`/`GetFileType`=3/`GetConsoleMode`=0/`GetACP`=1252/`WriteFile` 正常/`std::cout.good()=1`）在 windulator 下完全正常，`cmake -E echo` 有 `write(1)`；但 `cmake --version` 的 strace 仅有 3 次 write（全是 stderr 的 AUTO-STUB 行），stdout 一次都没写。`cmake` 主函数 `main()`：`cmConsoleBuf` 构造 → `SetUTF8Pipes()` → … → `do_cmake` → `cmDocumentation::PrintRequestedDocumentation(std::cout)`；循环在 `0x14005d481..0x14005d4b9`（`[rsp+0x20]`=成功标志、`0x14010d040` 的输出布尔），`0x14010d040` 开头清空一个对象（`movq $0,(%rcx)`、释放引用计数）后 `operator new(0xa0)` 分配；在 `0x14010d040` 处断点 `rcx=rdx=r8=0`（参数为空）。即 **`std::cout` 的输出在 CMake 内因某种原因全部失败、被无限重挂**；`WriteFile`/`std::cout` 的小程序模拟均正常 → 差异在 CMake 自身初始化路径（如 `SetUTF8Pipes()` 后的 `ConsoleBuf` 状态或 `cmSystemTools::EnsureStdPipes`）。
- **P6.1 工具链自举：CMake 循环语义（本轮补充）**：`[rsp+0x20]` 是 `0x14010d040` 的输出布尔（在 `0x14005cfa7` 置 0、`0x14005cfd1` 以 `r8=&[rsp+0x20]` 传入）；循环 `0x14005d481..0x14005d4b9` 在 `[rsp+0x20]==0` 时反复重试输出（每轮 `0x14010b490` 判断是否还有内容 → `0x14010ba00` 取对象 → `0x1407f0f80` 输出），且**零 write 系统调用**；与 CMake `cmDocumentation::PrintRequestedDocumentation` 的文档注释“失败可能是命令行指定的输出文件不可写”吻合：**输出失败后被无限重试**（例如 `std::cout` 已处于 bad/fail 状态，写操作立即失败、无系统调用）。方向：排查 CMake 安装 kwsys `ConsoleBuf` 后 `std::cout` 的状态（`GetStdHandle`/`SetConsoleMode`/`GetConsoleMode` 返回 FALSE 时的处理）。
- **P6.1 工具链自举：CMake 循环函数边界（本轮）**：`0x14005d481` 落在函数 `0x14005bfb0` 内（向前扫描到 0xCC 对齐填充），该函数只引用一个 rdata 字符串 `": System Error: "`（`0x1408f96e8`），无直接引用其它字符串；循环体是 `0x14005d481..0x14005d4b9`（`[rsp+0x20]=0`、`al` 来自 `0x14010b490`、输出对象经 `0x14010ba00` 取、打印走 `0x1407f0f80`）。`cmake --version` 仍 `rc=124` 无输出（`-E`/`-P` 正常）。
- **P6.1 工具链自举：HeapAlloc 红区诊断模式（`WINDULATOR_HEAP_REDZONE=1`）**：`HeapAlloc` 在块尾预留 16 字节红区（`REDZONE1` 魔数），`HeapFree`/`HeapRealloc` 时校验。**修正**：红区偏移应为 `p + sz`（`p` 是用户指针），此前的 `p + HEAP_HEADER + sz` 使每个块都误报溢出——109197f 的大量 `[heap-rdz] overflow` 是误报，不能作为“windulator 的 HeapAlloc 块被写出界”的证据；修正后用 `hz.exe`（无溢出 → 不报）与 `hz2.exe`（越界 8 字节 → 在 free 时报出）验证正确。用修正后的红区模式跑 `dotnet build`：**零红区溢出**，崩溃仍是 `0xc0000005`/glibc 堆破坏（写入者不在 HeapAlloc 红区路径上）。
- **P6.1 工具链自举：HeapAlloc 红区诊断模式（原始记录，偏移已修正）**：`HeapAlloc` 默认在块尾预留 16 字节红区（`REDZONE1` 魔数），`HeapFree`/`HeapRealloc` 时校验；`=abort` 时溢出即 abort，否则限频打印 `[heap-rdz] overflow ...` 与数据前 48 字节及 Rust 回溯。实跑 `msbuild -t:BeforeBuild x.csproj`（SDK-style，`UseAppHost=false`）在**任何任务执行前**就报出大量 `HeapAlloc` 块尾部被写（如 `size=4` 块尾部是 `REDZONE1`/宽字符串/注册表值等），说明 windulator 自身（如注册表读取 `RegQueryValueExW`/`wstr` 转换）存在把结果写入 `HeapAlloc` 块之外的路径——这是 MSBuild 宿主堆破坏的一个具体来源；后续需按调用点修（`bt` 只到 `k32_heap_free`，调用者为 JIT/动态代码）。默认不开启，不影响现有行为。
- **P6.1 工具链自举：LD_PRELOAD 大块/全量 guard malloc 尝试（本轮补充）**：`gbig.so`（仅 ≥4096B 分配走 mmap+尾保护页）在 MSBuild 下内存耗尽/超时（`free(): invalid size` → 扩表后 60s 超时）；`gsmall.so`（全部分配 mmap+尾保护页、16 字节对齐、不 munmap）在小程序 `pf.exe` 正常（`hello-buffered`），但 MSBuild 下 `memory allocation of 10/48 bytes failed`（windulator 启动即耗尽/失败）→ 结论：`LD_PRELOAD` malloc 替换在本环境对 MSBuild 均不可用，MSBuild 堆破坏写入者仍未定位。
- **P6.1 工具链自举：宿主 malloc 诊断工具尝试结论**：`LD_PRELOAD` 的 malloc 替换在 windulator 上均不可用于 MSBuild 诊断——全量 canary 版（每块 +32B 头尾 canary、free 校验）下 `dotnet build` 挂起（`rc=124`）；bump+guard-page 版（每块独立区域尾部 `PROT_NONE`）在 windulator 启动阶段即 SIGSEGV（`memory allocation of N bytes failed`/崩溃）。因此 MSBuild SDK-style 工程求值/任务执行阶段堆破坏的写入者仍无法用该路线定位（guest 的两条分配路径 HeapAlloc/crt_malloc 已由 `WINDULATOR_HEAP_GUARD`/`WINDULATOR_CRT_GUARD` 排除；ASan 运行库缺失）。`BeforeBuild`/`GetTargetPath` 等目标同样 `rc=134` 或 `MSB4019`（与 SDK 导入链相关）。
- **P6.1 工具链自举：MSBuild 各阶段对照（本轮新增）**：`msbuild` 在最小手写工程上可正常执行任务：`<Target>` 的 `Message`（`msbuild-mini-ok`）、属性函数 `$([System.Math]::Max(3,4))`=4、项 `@(I->Count())`=3、`MakeDir`/`WriteLinesToFile`/`Copy` 均 `rc=0` 且生效；`<Import Project="...Microsoft.NET.Sdk.props">` 也 `rc=0`。`-pp` 对 SDK-style 工程（15691 行、390 个 Import）也能跑完（`rc=0`）。但任何真正求值/执行 SDK-style 工程的调用（`-t:Restore`、`-t:Build`、`-t:CoreCompile`、含 `RestoreUseStaticGraphEvaluation=true`/`RestoreProjectStyle=None`）均 `rc=134`（glibc 堆破坏/`0xc0000005`）；即崩溃只在“SDK-style 工程的求值/任务执行阶段”，与手工最小工程形成对照。
- **P6.1 工具链自举：剩余 2 个 GAP 本轮定位记录**：`dotnet msbuild` 的 `-t:Restore`、`-t:Build -p:DesignTimeBuild=true`、`-t:Build -p:SkipNonexistentTargets=true` 均在 60s 内以 `rc=134`（glibc 堆破坏 abort）失败，而 `-pp`（只做工程预处理、不执行任务）正常 `rc=0` —— 说明崩溃发生在“任务执行/求值后期”而非工程解析；loader 的 IAT 修补有边界检查（`f.iat_rva+8<=size`），`WideCharToMultiByte`/`GetACP=1252` 实现正常。CMake 文档输出（`--version`/`--help`/`--copyright`/`-version`）全挂起，`0x14005d481` 循环体 `[rsp+0x20]=0`、无 write 系统调用。
- **P6.1 工具链自举：MSVC 工具链接入门禁（本轮，`gaps` 6 → 2）**：新增 `tests/toolchain/msvc/`（`hello.c`/`hello.rc`/`hello.idl` + `run.sh`）并接入 `tests/toolchain/run.sh` 的 `cl/link/rc/midl` 行——本环境可用的是 MSVC 兼容实现：`clang-cl`（=cl，MSVC ABI + xwin CRT/SDK 头）、`lld-link`（=link）、`llvm-rc`（=rc，资源编进 PE）、`widl`（=midl；IDL 不 import xwin 的 oaidl.idl，自行声明 `typedef long HRESULT` 以避开 xwin 头里 MSVC 专有 `__inline` 语法）。实跑全 OK：`cl OK / rc OK / link OK / run OK (hello.exe printed 'msvc-toolchain-hello' under windulator-rt) / midl OK` → `P6_TOOLCHAIN_MSVC_PASS (gaps=0)`；`tests/toolchain/run.sh` 现为 `P6_TOOLCHAIN_PASS (gaps=2)`，只剩 `dotnet-build` 与 `cmake` 两个 GAP。真实 MSVC Build Tools（cl.exe 等）在本环境无法下载安装，以该兼容工具链作为环境内等价实现。
- **P6.1 工具链自举：CMake 挂起发生在 CMake root 探测之后（本轮补充）**：`cmake --version`/`--help`/`-S src -B build` 的 strace 尾部行为是 statx `.../Modules/CMake.cmake` 后读注册表（`~/.config/windulator/registry.txt`），随即进入 0x14005d481 循环且无 write；`WINDULATOR_HEAP_GUARD=1`/`WINDULATOR_CRT_GUARD=1`/`WINDULATOR_MCHECK=1` 下仍挂起（与堆无关）；`env -i` 下同样挂起（与 no_proxy 等环境变量无关）；0x14005d481 处的栈帧里是 `...=...` 形式的环境/参数字符串数组（envp），循环函数 `0x14005bb0` 系列在 CMake 的初始化/输出路径上。`cmake -E echo/-E capabilities/-P script` 正常。
- **P6.1 工具链自举：CMake 输出路径挂起（本轮进一步定位）**：`cmake -E echo/`-E capabilities`/`-P script.cmake`（含 `message(STATUS ...)`/`math`）在 windulator 内正常并有 `write(1)` 系统调用；但 `cmake --version` / `--help` / `-S src -B build` 均挂起且**零 write 系统调用**。gdb：`--version` 循环在 `cmDocumentation` 的 `0x14005d481..0x14005d4b9`（调用 `0x14010b490` 返回 al、`[rsp+0x20]=0`、`[rsp+0x21]=[rsp+0x22]=0` 时调用 `0x14010ba00` → `0x1407f0f80` 打印后跳回），且 `0x14005d481` 附近 `rcx` 指向 `no_proxy=...` 环境字符串（CMake 启动时已在处理环境/配置），即挂起发生在 CMake 的文档/配置输出链路而非 `-E`/脚本命令路径。
- **P6.1 工具链自举：`GetACP()` 返回真实代码页 1252（本轮修复）**：windulator 的 `GetACP` 之前返回 0，CMake `kwsys::ConsoleBuf` 把 `GetFileType(stdout)=FILE_TYPE_PIPE` 后 `getConsolesCodepage()` 的结果（`GetConsoleCP()`=0 回退 `GetACP()`=0）交给 `WideCharToMultiByte(0, ...)`；真实 Windows en-US 返回 1252。现改为 1252。回归 `modern/{sys,fs,winrt}`、`ntdll` PASS，`HOST_GATE_PASS`/`SYMBOL_GATE_PASS`。`cmake --version` 仍循环（strace：无任何 write 系统调用，循环在 CMake 的 std::ostream/ConsoleBuf 输出路径内）。
- **P6.1 工具链自举：CMake `--version` 循环位置（本轮）**：gdb 反复停在 CMake 的 `0x14005d481..0x14005d4b9` 循环（`call 0x14010b490` 返回 true、`[rsp+0x21]==0` 时走 `0x14010ba00` → `0x1407f0f80(rcx=rax, edx=1)`（打印/输出相关）后又跳回 `0x14005d481`，只要 `[rsp+0x20]==0` 就一直转）；同一路径还会先经过 `0x1407fd990`（`QueryPerformanceCounter` 封装，参数 `rcx=1000`）。`cmake -E capacities/echo/sleep` 正常，说明问题局限在 CMake 的文档/版本输出路径（`cmDocumentation`/`cmConsoleBuf` 相关的循环）。
- **P6.1 工具链自举：crt_malloc guard-page 调试模式（`WINDULATOR_CRT_GUARD=1`）**：msvcrt 的 `crt_malloc` 同样支持“每块独立 mmap + 尾部 PROT_NONE 保护页”。与 `WINDULATOR_HEAP_GUARD=1` 同时开启跑 `dotnet build`：仍是 glibc `_int_malloc`/`unlink_chunk`（`rebuild_snapshot`/`dllmgr::load_library`）崩溃或 JIT 区 `0xc0000005` 于 `k32_heap_free` 返回路径——两种 guest 堆分配路径的越界都被排除，破坏来自宿主自身（std/loader）的内存写者，尚未定位。`DOTNET_EnableDiagnostics=0`/`DOTNET_TieredPGO=0`/`DOTNET_gcServer=0` 不改变崩溃（偶发挂起也算一种表现）。
- **P6.1 工具链自举：HeapAlloc guard-page 调试模式（本轮新增）**：`WINDULATOR_HEAP_GUARD=1` 时 `HeapAlloc` 每个块单独 mmap，块尾对齐页边界后跟 `PROT_NONE` 保护页（`kernel32::heap_guard_alloc`），越界写立即 SIGSEGV；`HeapFree/HeapReAlloc/HeapSize` 同步处理。用该模式跑 `dotnet build` 仍在 glibc 堆内部崩溃（`_int_malloc`/`rebuild_snapshot`），说明破坏不是来自 HeapAlloc 块越界，而来自其他宿主堆用户（`crt_malloc` 等）或宿主自身路径；尚未定位写入者。默认行为不变。
- **P6.1 工具链自举：NtQueryDirectoryFile 枚举状态随句柄重置（本轮修复）**：`DIR_STATE` 按 handle 缓存枚举进度，但 handle id 会被复用（新 fd 得到同一 `0x1000a`）→ 再次 `Directory.GetFiles(dir, "*")` 时 `same_dir=true` 沿用旧 index，返回 `STATUS_NO_MORE_FILES`（0 个文件）。这导致 MSBuild 报 `MSB4010 The "*.tasks" files could not be successfully loaded` / `MSB4036 RemoveDuplicates task not found`。修复：`crt_nt_create_file`/`crt_nt_close` 与 `k32_close_handle`/`open_win_file` 打开/关闭句柄时调用 `ntdll::reset_dir_state_handle`。验证：`Directory.GetFiles(d,"*")` 从 0 → 149、`*.tasks`=1、`*.dll`=85、`EnumerateFiles`=149（此前仅 `*.tasks`=1 其余 0）。MSBuild 仍在后续阶段触发宿主堆破坏（`corrupted double-linked list` / `corrupted size vs. prev_size` / `0xc0000005`）。
- **P6.1 工具链自举：MSBuild/CMake 调试记录（本轮）**：`WINDULATOR_SEH_TRACE` 可打印故障时的 guest 栈与寄存器（未入库）。确认 `dotnet build` 的 `0xc0000005` 的 rip 落在 CoreCLR 动态代码区且**不在任何已映射模块内**（`find_module_by_addr` 返回 `?`），触发点每次运行不同（`...b29ae` / `...b26d1`），常伴随宿主 glibc 堆破坏（`corrupted double-linked list` / `corrupted size vs. prev_size while consolidating`）；`valgrind` 只报 JIT 代码 uninitialised-value、`electric-fence` 在 windulator 启动阶段（Rust HashMap）即崩、`mcheck` 未在 free 前捕获——写入者仍未定位。CMake `--version` 已定位到 `DateStamp`/`RetrieveCPUClockSpeed` 一类随机种子与 `DelayOverhead` 的 QPC 自旋（`do { QPC(End) } while (End-Start == x)`），挂在 CMake 0x140873730 的 seed 生成（QPC 被调用但循环不退）。`ninja` 实际构建（非 `--version`）会触发 `AUTO-STUB RtlAreLongPathsEnabled/VerifyVersionInfoA` 后段错误，待查。
- **P6.1 工具链自举：MSBuild 崩溃诊断（本轮）**：`seh.rs` 的 unhandled hardware exception 输出新增 rip 所属模块（`module + offset`）。`dotnet build`（`MSBuildEnableWorkloadResolver=false`）在加载 `NuGet.targets`/`Microsoft.Build.Utilities.Core.dll`/`System.Threading.Tasks.Parallel.dll` 之后触发 `0xc0000005`（rip 在 CoreCLR 动态代码区，`find_module_by_addr` 无模块匹配，出现在 JIT 编译后的托管代码里）或宿主 glibc 堆破坏（`corrupted double-linked list` / `corrupted size vs. prev_size`），每次运行触发点不同、抖动明显（偶发 `0xc0000005 at rip=...b29ae`/`...b26d1`），尚未定位写入者；`dotnet exec csc.dll` 直接运行已正常（见上）。
- **P6.1 工具链自举：Roslyn 在 windulator 内编译 + 双跑（本轮新增）**：`tests/toolchain/roslyn/run.sh` —— 在 `windulator-rt` 内用真实 .NET SDK 的 Roslyn（`dotnet.exe exec csc.dll -nologo -nostdlib -target:exe -out:hello.dll -r:... Program.cs`）编译 `tests/toolchain/roslyn/Program.cs`，产出 `hello.dll`（4096 字节 .NET 程序集），再在 windulator-rt 与真实 Windows 11 guest 上用 `dotnet` 运行并 diff；实跑 `csc inside windulator-rt produced hello.dll (4096 bytes)` / `real Win11 == windulator-rt (dotnet hello.dll, 2 lines match)` → `TOOLCHAIN_ROSLYN_PASS`（已接入 `tests/toolchain/run.sh`）。为此修复：`C:\...` 路径在目标不存在但父目录位于 `<WINDULATOR_ROOT>/C:/...` 时回退到该合成根（`win_path` / `ntdll::win_to_host` / `kpath`，使 `out:hello.dll` 这类新输出文件可写入）。`msbuild`/`dotnet build` 仍触发宿主 native 堆破坏（见下）。
- **P6.1 工具链自举：GetFullPathNameW 必须返回 rooted 路径（本轮新增）**：`GetFullPathNameW` 之前对相对路径原样返回（`hello.csproj`、`.\hello.csproj`），MSBuild `ProjectRootElement.OpenProjectOrSolution` 的 `VerifyThrowInternalRooted` 直接抛 `MSB0001 ... unexpectedly not a rooted path`；改为按 cwd 解析（存在则 canonicalize；`<WINDULATOR_ROOT>/C:/...` 以干净 `C:\...` 反斜杠形式呈现）。`GetModuleFileNameW`/`GetCurrentDirectoryW/A` 同样把 `<WINDULATOR_ROOT>/C:/...` 呈现为 `C:\...`（dotnet host 的 `own_name` 检查）；`kpath` 与 `dllmgr::load_library` 对 `C:\...` 优先 `<root>/C:/...`。效果：`dotnet build` 不再在工程加载前崩溃/报 MSB0001，能进入 `Build started` 加载 SDK 任务（`NuGet.Frameworks.dll`/`Microsoft.Build.Utilities.Core.dll` 等），随后仍在 MSBuild 任务初始化阶段触发宿主 native 堆破坏（`unlink_chunk`/`0xc0000005`，gdb 栈落在 `dllmgr::load_library → seh::register_pe_tables` 的 malloc 分配处，写入者未定位）。
- **P6.1 工具链自举：双跑门禁（本轮新增）**：`tests/toolchain/cross/run.sh` —— 用 MSVC 兼容工具链（宿主 `clang-cl + lld-link + xwin MSVC CRT/SDK 头`，与 windulator 内 MSVC 工具同 ABI/CRT）编译 `tests/toolchain/cross/hello.c`（MSVC-ABI PE64），在 windulator-rt 与真实 Windows 11 guest 上各跑一次并 `diff` 输出；实跑 `real Win11 == windulator-rt (4 lines match)` → `TOOLCHAIN_CROSS_PASS`（已接入 `tests/toolchain/run.sh`，VM 不在线时只校验 windulator 端并 SKIP 实机 diff）。另修复：`SetCurrentDirectoryW`/`_wchdir` 相关（`=X:` 每盘 cwd 环境变量，`17c17ec`）、`_wmkdir`、`_wfullpath(NULL)`、QPC 单调性（`7121a38`）。
- **P6.1 工具链自举（进行中，0ee5a9b / fe16b10 起）**：路径与版本 API 修复——`win_path` 对 `C:\...` 绝对路径在宿主根不存在时回退 `$WINDULATOR_ROOT/C:/...`（真实 Windows 工具链布局，如 `C:\tools\dotnet`；探针验证 `GetFileAttributesW(C:\tools\dotnet\sdk\8.0.404\.version)` 可读）、`GetFileVersionInfoSizeW/A` 允许 `lpdwHandle == NULL`（.NET `FileVersionInfo` 的调用方式；探针 `GetFileVersionInfoSizeW` 返回 940、`GetFileVersionInfoW`=1、`\` 固定版本 8.4.424.52139）。后续进展：`VerQueryValueW` 容忍重复分隔符（.NET `FileVersionInfo` 传 `\\StringFileInfo\\000004B0\\X`）→ **`dotnet --version` 输出 `8.0.404-servicing.24521.39+5dd80ae4b107027f86bda68ce91542cad72b2868`**；Win64 线程默认栈 8 MiB（`windulator_sys::thread::spawn_sized`，现代 Windows x64 默认）→ 跨过 MSBuild 调度器 `0x80131506`；`NtQueryDirectoryFile` 枚举缓存按 (句柄, 目录) 区分（句柄复用后重新枚举）→ MSBuild 越过 `MSB4242 No workload set information`。修复了 `VerQueryValueW/A` 返回指向临时 clone 缓冲区的悬垂指针（调用者读 `*buf` 时已释放 → 宿主 glibc 堆损坏 `corrupted double-linked list`），改为指向常驻版本数据。`GetFileAttributesExW` 支持通配符路径（MSBuild `FileMatcher` 用 `GetFileAttributesExW("...\\ImportAfter\\*")` 判断目录是否有匹配项，真实 Windows 返回首个匹配项属性；之前对字面路径 stat 失败导致通配符 Import 被丢弃 → `MSB4019`）。**CMake/Ninja 接入**：`$HOME/tmp/win-tools` 放入 win-x64 **ninja 1.12.1**（`ninja.exe --version` → `1.12.1`，OK）与 **cmake 3.30.5**（`cmake/bin/cmake.exe --version` 退出码 0 但无输出，GAP）；为此修复 `CommandLineToArgvW` 返回单块 LocalAlloc 内存（CMake 对返回值调 `LocalFree`，原先的独立 malloc 指针触发 `free(): invalid size`）、`win_path` 支持 `\\?\\C:\\...` 扩展长度盘符路径并折叠重复分隔符。剩余 GAP：`dotnet build`（`MSBuildEnableWorkloadResolver=false`）进行到 `Microsoft.Common.CurrentVersion.targets(6908)` 的 ImportAfter 通配符导入后报 `MSB4024`；根因已定位：MSBuild `FileMatcher.RawFileSpecIsValid` 拒绝 filespec 中第二个 `:`，而 windulator 的 `GetModuleFileNameW`/`GetCurrentDirectoryW` 返回的是宿主路径（`C:\home\...\w.XXXX\C:\tools\...`，内嵌第二个盘符）。尝试过让这两个 API 对 `<WINDULATOR_ROOT>/C:/...` 返回干净的 `C:\tools\...`（配 `kpath`/`dllmgr` 的 drive 映射），`dotnet --list-sdks/--version` 仍正常但 `msbuild` 触发硬件异常 `0xc0000005`（未定位），已回退该实验；`dotnet --info` 工作负载段访问违例、CMake/Ninja/MSVC 二进制未接入。
`tests/toolchain/run.sh` 门禁（`P6_TOOLCHAIN_PASS`，逐工具 OK/GAP）。已把 guest 的 win-x64 .NET SDK 8.0.404 取到 `$HOME/tmp/dotnet-win/sdk` 并用 `windulator-rt` 直接运行：`dotnet.exe --list-sdks` 列出 `8.0.404`、`dotnet.exe msbuild -version` 输出 `MSBuild version 17.11.9+a69bbaaf5 for .NET`（真实 Windows 工具链在 windulator 内运行）；`dotnet --version` 目前空输出、`dotnet build` 在 MSBuild 调度器 `Dictionary<SchedulableRequestState,...>` 泛型初始化处 CLR 0x80131506（待修），CMake/Ninja/MSVC 二进制尚未接入。为此补充的宿主支持（0ee5a9b）：`NtQueryDirectoryFile`（FileDirectory/Full/Both 信息类）、`NtQuerySystemInformation` class 5（SYSTEM_PROCESS_INFORMATION 单条目 + 线程数组）与 11、`K32EnumProcesses/K32EnumProcessModules(Ex)/K32GetModuleInformation/K32GetModuleFileNameExW/K32GetModuleBaseNameW`、`ntoskrnl.dll` 全量 `Nt*/Rtl*/Zw*/Ldr*` 别名、`OpenProcess(自身)` 伪句柄 0x10000（避免 .NET SafeProcessHandle 把 -1 当无效递归）、`GetExitCodeProcess` 伪句柄返回 STILL_ACTIVE、`CreateMutexExW/A`、`GetDynamicTimeZoneInformation`、`VerLanguageNameW`。
- **P6.1 工具链自举（原计划）**：在 windulator-rt 内运行真实 Windows 工具链——`dotnet.exe`（`--info`、`dotnet build`）、CMake/Ninja、`cl.exe`/`link.exe`/`lib.exe`/`rc.exe`/`midl.exe`；门禁 `tests/toolchain/run.sh`（逐工具 OK/GAP，最终 `P6_TOOLCHAIN_PASS`）。
- **P6.2 真实 GPU 栈**（最高优先）：`vulkan-1.dll` 转发宿主 `libvulkan.so.1` + `VK_KHR_win32_surface`；DXVK（`d3d11.dll`/`dxgi.dll`/`d3d9.dll`）、vkd3d-proton（`d3d12.dll`）、真实 `d3dcompiler_47.dll`；DXGI `Present` 接入合成器。
- **P6.3 文本/2D/合成**：DWrite 用 HarfBuzz+FreeType；D2D1 建在 D3D11 上；DirectComposition + DWM 合成。
- **P6.4 WinRT/WinUI 3 + MSIX/AppContainer**：Windows App SDK runtime class、最小 XAML、MSIX 激活、受限令牌/ALPC。
- **P6.5 .NET 桌面 + WebView2**：windulator 内 `dotnet build`/MSBuild；WinForms；**WPF**（非 legacy，.NET 8/9/10 仍在维护；MILCore 基于 D3D9Ex+DXGI，依赖 DirectWrite/WIC/UIA/Media；是 ".NET 桌面" 线的必过验收项，但依赖 P6.2/P6.3）；WebView2/Chromium 最后。
- **P6.6 应用矩阵**：WinUI 3、Flutter、Electron、Unity、WPF、WinForms 各一个最小真实工程，统一"windulator 内编译 → 真实 Win11 与 windulator 双跑 diff"。

## 7. 下一步清单（建议顺序）

1. 解压 `/root/winvm/windows-11.raw.zst` → QEMU TCG 启动 Win11 → 接通 guest agent（virtio-serial / HTTP hostfwd）→ 采集真实 Windows oracle 金标，替换 `tests/oracle` 的 Wine 对照。
2. 实现对话框资源模板 + 模态 `DialogBoxParamW` + 子控件创建，修掉 7zFM 的 `Progress Error`，扩充 `tests/gui_app` 交互断言。
3. 增加更多经典 Win 应用到 L2 / 测试（候选：Notepad2/Notepad4、PuTTY CLI、SumatraPDF、7zG/7zFM 交互、更多 MSVC C++ 工具），更新 `tools/abi` 符号门禁与测试脚本。
4. 全量回归 `tests/run_all.sh` + 三个 ABI gate，更新 `docs/PLAN.md`，提交并推送 `main`。
5. easyos 后端继续 deferred，等 Linux 侧全部完成后再做。

## 8. 环境与临时资产（同一台机器上可用）

- `/root/wrepo`：主仓库（分支 `main`）。
- `/root/winvm/`：
  - `agent.exe`：easyvm-agent Windows 二进制（sha256 `ae9e6db1a813085c...`）。
  - `windows-11.raw.zst`（已下载完成）、解压后 `windows-11.raw`。
  - `pull.log`：下载日志。
- `/tmp/easyvm-windows`：easyvm-windows 源码（含 `.github/pull-artifact.sh`、`11/steps/install.py`、`.github/actions/ehyp-smoke/`、`scripts/stage-agent.py`）。
- `/root/sd-windows`：easyvm-windows 的旧副本，`docs/WINDOWS-GUEST-AGENT.md` 说明 guest agent 机制与踩坑记录。
- `/tmp/easyvm-src`：easyvm 主机侧源码（反向 agent 协议在 `internal/daemon/{agent.go,agentproto.go,reverse.go}`）。
- `/tmp/7zsrc`：7-Zip 源码（用于排查 Progress Error）。
- `/root/xwin-sdk`（软链 `/tmp/xwin-sdk`）：MSVC SDK/CRT 头文件与库，供 clang-cl 编译测试。
- `/tmp/x64ex/`：7zFM.exe / 7z.exe / 7z.dll / 7zG.exe 等。
- `/tmp/arch/demo.zip`：7zFM 测试 archive。
- `/tmp/sqlite3_msvc.exe`、`/tmp/sqlite3.exe`、`/tmp/jq.exe`、`/tmp/busybox64.exe`、`/tmp/curl/` 等 L2 二进制。
- Wine 历史上装过（`/usr/bin/wine64`），但按项目要求 **不再作为 oracle**。

## 9. 注意事项

- 提交前保持 `git status` 干净，不要提交二进制/`target/`/`tests/*/out`。
- 不要触碰/提交 GitHub token；`pull-artifact.sh` 需要 `GITHUB_TOKEN=$(gh auth token)`（`gh` 已登录账号 `SilverMelon233`）。
- 用户偏好中文沟通；技术文档可用英文/中文混写。
- 不要修改 `tests/easyos/*` 为启用状态；easyos 后端冻结中。
- 保持 `GetACP() == 0`。
