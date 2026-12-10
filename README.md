# Orca Drop

面向 Windows 11 的极简原生桥接工具：通过 Windows `ShareTarget`（Sparse Package）接收 **Windows PC 微信（4.x）**「转发到其他应用」发出的纯文字、截图以及多选合并转发 ZIP，弹出轻量 `tao + wry`（系统自带 Edge WebView2）置顶浮层供你补充附言并选择目标 Orca 会话，最终标准化落盘并投递到本机 Orca。

> **系统版本前置说明（实测结论）**：微信 PC 4.2 的「转发到其他应用」插件 `WinWeixinShare\shareSender.exe` 依赖微软 WinRT `TransferTargetWatcher` API，实测硬性要求 **Windows 11 Build 26100.7015+**（Windows 11 24H2 及以上）。在 Windows 10（如 Build 19045）上该微信入口列表为空，属于微信与系统 API 门槛限制，并非 `Orca Drop` 注册问题。本仓库当前版本已完整实现 Win11 `ShareTarget` + 轻量 WebView2 浮层与 Orca 投递，留待 Windows 11 24H2+ 环境直接安装验收。

- **0 MB 常驻内存**：平时不驻留后台，由系统共享按需拉起，投递完成弹 Windows Toast 通知即退出。
- **全目标投递**：支持 ✨ 新建 Bot 会话、🤖 Bot 已有会话 / Home Chat、📌 已有 Orca Item（支持 `--file` 附带原图附件）、🛠️ Worktree 活跃 Agent。
- **微信载荷清洗**：自动解包多选合并转发 ZIP（防 Zip Slip）、按文件头魔数修复缺失或错配的 PNG/JPEG/WebP/GIF/BMP 后缀、支持发前剔除不需要的截图。

---

## 前置条件

- **Windows 11 Build 26100.7015+（Windows 11 24H2 及以上，内置 Edge WebView2 运行时）**
  - 微信 PC 4.2 的 `WinWeixinShare\shareSender.exe` 依赖 WinRT `TransferTargetWatcher` API；Windows 10（如 Build 19045）虽可本地编译、预览浮层（`--preview-ui`）及安装稀疏包，但微信「转发到其他应用」目标列表会为空。
- 本机已安装并运行 **Orca**（`orca` CLI 在 `PATH` 中，或位于 `%LOCALAPPDATA%\Programs\orca\resources\bin\orca.exe`）
- 如需本地编译与打包注册：
  - Rust `stable` 工具链（已由 [rust-toolchain.toml](rust-toolchain.toml) 固定）
  - Visual Studio 2022 Build Tools（MSVC C++）
  - Windows 10/11 SDK（含 `makeappx.exe` 与 `signtool.exe`）

---

## 编译与安装

### 1. 编译 Release 单文件

```powershell
cargo build --release
```

产物位于 `target\release\orca-drop.exe`。

### 2. 本地预览与命令行自测（无需注册系统包）

```powershell
# 查看当前发现的 Bot、已有 Item 与 Worktree 活跃 Agent
.\target\release\orca-drop.exe --list-sessions

# 用内置模拟文本和截图拉起真实浮层预览 UI
.\target\release\orca-drop.exe --preview-ui

# 模拟微信合并转发 ZIP 解析与落盘
.\target\release\orca-drop.exe --simulate-zip path\to\merged.zip --note "附言"
```

### 3. 注册为 Windows 共享目标（Sparse Package）

首次安装需要**以管理员身份运行 PowerShell**，以便将本地自签证书（`CN=OrcaDropDev`）信任到 `Cert:\LocalMachine\TrustedPeople`：

```powershell
# 先预演检查 SDK 工具与路径（不修改系统状态）
powershell -ExecutionPolicy Bypass -File .\packaging\install-sparse.ps1 -DryRun

# 正式部署至 %LOCALAPPDATA%\OrcaDrop\app 并注册 ShareTarget
powershell -ExecutionPolicy Bypass -File .\packaging\install-sparse.ps1
```

---

## 在微信 PC 4.x 中使用

1. 在微信 PC 4.x 中右键单条文字/截图，或多选聊天记录点击合并转发 → 选择 **「转发到其他应用」**。
2. 在系统共享列表中选择 **`Orca Drop`**。
3. 置顶浮层弹出并自动聚焦附言输入框：
   - 按 `Ctrl+K` 或点击顶部选择器搜索并选择目标会话 / 已有 Item（上次选择会自动记住）。
   - 选中「已有 Item」时，浮层会提示将通过 `--file` 随消息附带保留的原图附件。
   - 可在中部展开查看微信文本，或点击缩略图右上角 `×` 剔除不需要的截图。
   - 输入可选附言（留空也可直接发送），按 **`Ctrl+Enter`** 投递，按 **`Esc`** 取消退出。
4. 投递成功后自动弹出 Windows Toast 通知并退出进程；全部原图与标准化 `message.md` 保存在 `%LOCALAPPDATA%\OrcaDrop\inbox\<timestamp>\`。

---

## 卸载

```powershell
# 仅卸载 ShareTarget 注册（保留历史收件箱）
powershell -ExecutionPolicy Bypass -File .\packaging\uninstall-sparse.ps1

# 同步清理 %LOCALAPPDATA%\OrcaDrop\app 与本地自签开发证书（清理本机证书需管理员权限）
powershell -ExecutionPolicy Bypass -File .\packaging\uninstall-sparse.ps1 -RemoveFiles -RemoveCert
```

---

## 常见问题排查

- **微信「转发到其他应用」里看不到 `Orca Drop`（或列表为空）**
  - **先确认 Windows 版本**：运行 `winver` 核对系统构建号是否达到 **Windows 11 Build 26100.7015+**（Windows 11 24H2+）。微信 PC 4.2 的 `WinWeixinShare\shareSender.exe` 强依赖 WinRT `TransferTargetWatcher` API，Windows 10（如 Build 19045）上列表为空属于系统 API 门槛限制，并非 `Orca Drop` 注册失败。
  - 确认已成功执行 `install-sparse.ps1`，可用 `Get-AppxPackage -Name OrcaDrop` 核查。
  - 若修改过清单，请确保 `packaging\AppxManifest.xml` 的 `DisplayName` 严禁包含 `微信` 或 `WeChat` 字样（会被微信 PC 过滤隐藏）。
- **浮层提示找不到 `orca` 或拉不到会话**
  - 先在普通 PowerShell 运行 `orca bot list --json` 确认本机 Orca 正在运行。
  - 若 `orca.exe` 不在 `PATH`，可在 `%LOCALAPPDATA%\OrcaDrop\config.json` 中配置 `"orca_bin": "C:\\path\\to\\orca.exe"`。
- **查看 ShareTarget 激活诊断日志**
  - 日志位于 `%LOCALAPPDATA%\OrcaDrop\logs\orca-drop.log`。
