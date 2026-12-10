# Orca Drop 项目开发计划

## 1. 项目概述与目标边界

**Orca Drop** 是一个面向 Windows 11 的极简原生桥接工具。它注册为系统级 `ShareTarget`（共享目标），用于接收 Windows PC 微信（4.x）通过「转发到其他应用」发出的纯文字与截图内容（含单条转发及多选合并转发的 ZIP 压缩包），拉起轻量置顶浮层供用户补充附言并选择目标 Orca 会话，最终标准化落盘并投递到本机 Orca。

> **系统版本实测前置约束**：微信 PC 4.2 的「转发到其他应用」插件 `WinWeixinShare\shareSender.exe` 依赖微软 WinRT `TransferTargetWatcher` API，实测硬性要求 **Windows 11 Build 26100.7015+**（Windows 11 24H2 及以上）。在 Windows 10（如 Build 19045）上该微信入口列表为空，属于微信与系统 API 门槛限制，非 `Orca Drop` 注册问题。当前仓库版本已完整实现 Win11 `ShareTarget` + 轻量 WebView2 浮层与 Orca 投递，留待 Windows 11 24H2+ 环境直接安装验收。

### 1.1 做什么（In Scope）

- **系统共享接收**：通过 Windows Sparse Package（稀疏包）注册 `windows.shareTarget`，在微信 PC 4.x「转发到其他应用」列表中以 `Orca Drop` 出现。
- **载荷捕获与清洗**：兼容 `Text`、`Bitmap`、`StorageItems` 三类共享数据格式；自动识别并解包微信多选合并转发生成的 ZIP，依据文件头魔数修正缺失或错配的图片后缀。
- **本地收件箱落盘**：将规范化后的截图原图与结构化 `message.md` 持久化到 `%LOCALAPPDATA%\OrcaDrop\inbox\<timestamp>\`，保留可追溯的本机绝对路径。
- **极简浮层交互**：使用 `tao` + `wry`（复用系统自带 Edge WebView2）弹出约 `480×420` 置顶浮层，支持统一检索并选择 **Bot 会话（含新建/已有/Home）** 与 **活跃 Worktree Agent 会话**，支持预览文本、剔除不需要的截图、填写附言并一键发送。
- **零常驻运行**：按需由系统 ShareTarget 拉起，投递完成弹出 Windows Toast 通知后立即退出进程，平时 **0 MB 常驻内存**。
- **可复用安装交付**：提供基于 `MakeAppx` / `SignTool` / `Add-AppxPackage` 的本地打包、自签名安装与卸载脚本。

### 1.2 不做什么（Out of Scope）

- **不逆向/不注入微信客户端**：不读取微信内存、不 Hook 微信进程、不解密微信本地数据库，完全走 Windows 官方 ShareTarget 通道。
- **不做后台守护进程或托盘常驻**：不驻留后台轮询微信，不常驻系统托盘图标。
- **不做复杂文件/音视频转码与云端同步**：首版聚焦纯文字与常见图片截图（PNG/JPEG/WebP/GIF/BMP），不处理视频、语音转写、Office 文档解析或跨机同步。
- **不替代 Orca 聊天界面**：仅负责「捕获 → 附言 → 路由投递」最后一公里，不提供对话历史浏览或流式回复渲染。
- **不捆绑浏览器内核**：严禁引入 Electron 或打包 Chromium，完全依赖 Windows 10/11 内置 Edge WebView2 运行时。

---

## 2. 总体架构与数据流图

系统遵循「**按需唤醒 → 立即拷贝载荷并释放分享源 → 浮层交互 → 落盘并调用 Orca CLI 投递 → Toast 反馈并退出**」的短生命周期单进程模型。

```mermaid
flowchart TD
    WX["Windows PC 微信 4.x<br/>转发到其他应用"] -->|WinRT ShareTarget 激活| ACT["WinRT 激活入口<br/>AppInstance::GetActivatedEventArgs"]
    ACT -->|提取 Text / Bitmap / StorageItems| EXT["载荷解析与规范化模块<br/>ZIP 解包 + 魔数后缀修正"]
    EXT -->|ReportCompleted 释放微信分享框| STAGE["临时暂存区<br/>内存摘要 + 预览路径"]

    subgraph OVERLAY["轻量原生浮层 (tao + wry / Edge WebView2)"]
        UI_SESS["顶部: 统一 Session 选择器<br/>新建 Bot / Bot 会话 / Worktree Agent"]
        UI_PREV["中部: 文字折叠预览 + 截图缩略图剔除"]
        UI_NOTE["底部: 附言输入框 (自动聚焦 / Ctrl+Enter 发送)"]
    end

    STAGE --> OVERLAY
    DISCOVER["Orca 会话发现模块<br/>并行调用 orca bot list / chats / worktree ps"] -->|JSON 聚合与上次选择记忆| UI_SESS

    OVERLAY -->|用户提交: 目标路由 + 附言 + 保留图片| PERSIST["本地收件箱落盘<br/>%LOCALAPPDATA%\\OrcaDrop\\inbox\\timestamp"]
    PERSIST -->|写入 message.md 与原图| DELIVER["Orca CLI 投递模块<br/>orca orchestration send / bot item add"]
    DELIVER -->|成功 / 失败| TOAST["Windows Toast 通知"]
    TOAST --> EXIT["进程退出 (0 MB 常驻)"]
```

### 关键时序约束

1. **快速释放分享源**：进程由 `ShareTarget` 激活后，应先在后台线程快速完成 `DataPackageView` 数据读取与临时拷贝，随即调用 `ShareOperation::ReportCompleted()`，防止微信或 Windows 共享宿主页卡死等待，同时保持 `orca-drop.exe` 主窗口存活供用户从容编辑附言。
2. **并行预热会话列表**：窗口初始化与载荷提取同时，异步并行执行 Orca CLI 会话发现命令，力争在浮层首帧展示后 300ms 内完成候选列表渲染。
3. **原子落盘再投递**：先将最终保留的图片与 `message.md` 写入收件箱目录，再执行投递命令；若投递失败，浮层保留输入内容并展示明确错误提示，允许用户切换目标或重试，不丢失已捕获的微信内容。

---

## 3. 技术选型与体积极简约束

### 3.1 核心技术栈

| 层次 | 选型 | 理由 |
| --- | --- | --- |
| 开发语言 | **Rust**（`stable` 工具链，由 `rust-toolchain.toml` 锁定） | 零 GC、无外部运行时依赖、极佳的体积控制与内存安全 |
| Windows API / WinRT | `windows`（`windows-rs`） | 官方维护，直接覆盖 `ApplicationModel::Activation`、`DataTransfer`、Toast 通知与 Win32 窗口控制，且支持按 Feature 精细裁剪 |
| 窗口与 UI 容器 | `tao` + `wry` | 轻量原生窗口 + 复用 Windows 10/11 系统自带 Edge WebView2；完美兼容 Windows 中文 IME（微软拼音、搜狗、小狼毫等），零浏览器内核体积负担 |
| 前端界面 | 原生 HTML / CSS / Vanilla JS（`include_str!` 静态内嵌） | 无需 Node.js / Vite 构建链路，零额外打包膨胀，单文件自包含 |
| ZIP 解包 | `zip`（关闭默认特性，仅启用 `deflate`） | 纯 Rust 实现，体积极小，满足微信合并转发 ZIP 解压需求 |
| 序列化与时间 | `serde` / `serde_json` + 轻量时间库（如 `time` 或标准库格式化） | 解析 Orca CLI JSON 输出与本地配置，避免引入重型依赖 |
| 打包注册 | Windows Sparse Package（`AppxManifest.xml` + `MakeAppx` / `SignTool`） | 保持普通 Win32 可执行文件形态（可自由调用本机 `orca` CLI 与读写 `%LOCALAPPDATA%`），同时获得完整 UWP/WinRT `ShareTarget` 身份 |

### 3.2 体积极简约束与 Release 编译配置

- **体积目标**：Release 单可执行文件 `orca-drop.exe` 控制在 **3 ~ 5 MB**（含内嵌前端静态资源，不含 WebView2 运行时）。
- **依赖裁剪纪律**：
  - 不引入 `tokio` 全量运行时（纯 `std::thread` + `mpsc` 即可满足并行 CLI 探测与异步提取）。
  - 不引入 `image` 全量编解码库（缩略图直接由 WebView2 通过自定义协议或本地文件路径原生解码渲染，魔数识别仅需读取文件前 16 字节）。
  - `windows` crate 仅开启实际用到的最小 feature 集（如 `ApplicationModel_Activation`、`ApplicationModel_DataTransfer`、`ApplicationModel_DataTransfer_ShareTarget`、`Storage`、`Storage_Streams`、`UI_Notifications`、`Data_Xml_Dom`、`Win32_UI_WindowsAndMessaging` 等）。
  - Release 模式使用 `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` 隐藏控制台黑框。

建议的 `Cargo.toml` Release 优化配置：

```toml
[profile.release]
opt-level = "z"       # 优先优化二进制体积
lto = true            # 启用全程序链接时优化
codegen-units = 1     # 单代码生成单元以最大化死代码消除
panic = "abort"       # 移除 unwind 表，显著减小体积
strip = true          # 剥离符号表与调试信息
```

---

## 4. Windows ShareTarget（Sparse Package）设计与微信 PC 载荷解析规范

### 4.1 Sparse Package（稀疏包）注册设计

普通未打包的 Win32 程序无法出现在 Windows 共享目标列表中。采用 **Sparse Package** 可在不将应用关进严格沙箱的前提下赋予 `orca-drop.exe` 包身份（Package Identity），从而同时满足「接收系统 ShareTarget」与「直接调用本机 `orca` CLI」两个条件。

`AppxManifest.xml` 核心要素：

- **命名空间与外部内容许可**：
  - 声明 `xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"`、`xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10"`、`xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"`。
  - 在 `<Properties>` 中设置 `<uap10:AllowExternalContent>true</uap10:AllowExternalContent>`。
  - 在 `<Capabilities>` 中声明 `<rescap:Capability Name="runFullTrust" />`。
- **微信 PC 品牌词过滤红线**：
  - `<DisplayName>`、`<uap:VisualElements DisplayName="...">` 及 `<uap:ShareTarget>` 相关名称**统一且严格使用 `Orca Drop`**。
  - **严禁**在任何展示名称、描述或包名中出现 `微信`、`WeChat` 等字样，否则微信 PC 4.x 的「转发到其他应用」列表会主动过滤隐藏该目标。
- **ShareTarget 扩展声明**：
  - `<Application Id="OrcaDrop" Executable="orca-drop.exe" EntryPoint="Windows.FullTrustApplication">`
  - 注册 `<uap:Extension Category="windows.shareTarget">`，同时声明：
    - `<uap:DataFormat>Text</uap:DataFormat>`
    - `<uap:DataFormat>Bitmap</uap:DataFormat>`
    - `<uap:DataFormat>StorageItems</uap:DataFormat>`
    - `<uap:SupportedFileTypes><uap:SupportsAnyFileType /></uap:SupportedFileTypes>`（关键：微信合并转发可能输出 `.zip`、无后缀临时文件或错误后缀图片，必须允许任意文件类型进入后再由程序过滤）。

### 4.2 WinRT 激活与调试回退

- **正常 ShareTarget 启动**：调用 `Windows::ApplicationModel::AppInstance::GetActivatedEventArgs()`，检查 `Kind() == ActivationKind::ShareTarget`，转换为 `ShareTargetActivatedEventArgs` 获取 `ShareOperation`。
- **生命周期处理**：
  1. `share_op.ReportStarted()`
  2. 异步读取 `share_op.Data()`（`DataPackageView`）的全部可用格式，将文本与二进制文件拷贝至本次会话的临时暂存区。
  3. 数据提取完成后尽快调用 `share_op.ReportDataRetrieved()`（并在验证微信兼容行为后按需调用 `ReportCompleted()`，确保不阻塞微信主窗口）。
- **本地开发 Mock 启动**：当非 ShareTarget 激活（直接命令行运行）时，支持 `--mock` 或 `--text "..." --file <path>...` 调试参数，方便 M2 阶段脱离微信快速调试 UI 与投递链路。

### 4.3 微信 PC 4.x 载荷解析与魔数规范化

微信 PC「转发到其他应用」在不同选中组合下会输出多种载荷形态，解析模块必须按以下规则统一归一化为 `CapturedPayload { texts: Vec<String>, images: Vec<CapturedImage>, warnings: Vec<String> }`：

| 场景 | 微信传入的 `DataFormat` | 解析策略 |
| --- | --- | --- |
| 单条纯文字 / 合并文字 | `Text` | 调用 `GetTextAsync()` 提取 UTF-8 文本，保留换行并去除首尾多余空白 |
| 单张截图 / 剪贴板位图 | `Bitmap` | 通过 `GetBitmapAsync()` 读取 `IRandomAccessStreamWithContentType`，写入临时文件后按魔数定后缀（若为无头 DIB/BMP 则保存 `.bmp` 或 `.png`） |
| 单图或多图文件 | `StorageItems` | 遍历 `IStorageItem`（仅处理 `StorageFile`），拷贝字节到本地并按魔数修正后缀 |
| 多选合并转发（文字 + 多图） | `StorageItems`（通常为 `.zip`）+ 可选 `Text` | 检测文件头为 ZIP（`50 4B 03 04`）或 `.zip` 后缀时执行安全解包：文本类条目（`.txt` / `.md` / 聊天记录文本）合并进 `texts`，图片类条目按魔数修正后缀进入 `images` |

#### 图片文件头魔数识别表

微信导出的图片常出现无后缀或后缀与实际编码不一致（例如实为 JPEG/WebP 却无后缀或标为 `.png`），落盘前统一读取前 16 字节校验并重命名：

| 格式 | 文件头特征（Hex） | 修正后标准后缀 |
| --- | --- | --- |
| PNG | `89 50 4E 47 0D 0A 1A 0A` | `.png` |
| JPEG | `FF D8 FF` | `.jpg` |
| WebP | `52 49 46 46 ?? ?? ?? ?? 57 45 42 50`（`RIFF....WEBP`） | `.webp` |
| GIF | `47 49 46 38 37 61` / `47 49 46 38 39 61` | `.gif` |
| BMP | `42 4D` | `.bmp` |

#### 解包安全与去重保护

- **Zip-Slip 防护**：忽略包含 `..` 或绝对路径前缀的条目，仅提取安全文件名并重命名为序号化文件（如 `img-01.png`、`img-02.jpg`）。
- **配额上限**：单个 ZIP 最多解压 50 个文件、总解压体积上限 200 MB，防止异常包拖垮浮层。
- **格式同时存在去重**：若微信同时提供 `StorageItems` 与 `Bitmap`（指向同一张截图），以 `StorageItems` 原图优先，避免重复显示两张相同图片。

---

## 5. Orca CLI 集成方案

所有外部 `orca` 子进程调用在 Windows 上均必须配置 `creation_flags(0x0800_0000)`（`CREATE_NO_WINDOW`），防止弹出闪烁的命令行黑窗，并统一设置超时（发现类 5 秒，投递类 15 秒）与 UTF-8 输出解析。

### 5.1 会话发现（Bot 会话 + Worktree Agent 会话）

浮层打开时，后台线程池并行执行以下命令并聚合为统一的 `SessionTarget` 列表：

1. **发现 Bot 列表**：
   ```powershell
   orca bot list --json
   ```
   提取每个 Bot 的 `name`（以及展示名称、状态等元数据）。

2. **发现各 Bot 已有会话**：
   对每个可用 Bot 并行执行：
   ```powershell
   orca bot chats --bot <name> --json
   ```
   提取已有会话的 `id`、标题/摘要、最近活跃时间，同时为每个 Bot 自动构造：
   - **新建 Bot 会话** 入口（`--chat new`）
   - **Bot Home Chat** 入口（省略 `--chat`）

3. **发现活跃 Worktree Agent 终端**：
   ```powershell
   orca worktree ps --json
   ```
   从返回结果中提取每个工作树的 `repo`、`displayName`、`branch`，以及 `agents[]` 内的：
   - `address`（投递路由地址）
   - `agentType`（如 `claude` / `codex` / `antigravity` 等）
   - `conversationName`（会话标题）
   - `state`（运行/空闲状态，用于 UI 状态徽标展示）
   - `prompt`（最近提示词摘要，便于用户快速辨认会话上下文）

### 5.2 本地收件箱落盘规范

用户点击发送后，立即创建本地收件箱目录：

```text
%LOCALAPPDATA%\OrcaDrop\inbox\<YYYYMMDD-HHMMSS-mmm>\
├── message.md          # 标准化投递正文
├── img-01.png          # 经魔数修正后缀后的原图（仅含用户未剔除的图片）
├── img-02.jpg
└── meta.json           # 可选调试元数据（来源格式、目标会话、投递结果）
```

`message.md` 标准格式模板：

```markdown
## 用户附言

<用户在浮层底部输入的附言；若留空则省略本节>

## 来自微信的文本内容

<微信转发的纯文本或解包提取的文本；若无文本则省略本节>

## 附件截图（共 N 张）

1. `C:\Users\<user>\AppData\Local\OrcaDrop\inbox\20261210-123045-123\img-01.png`
2. `C:\Users\<user>\AppData\Local\OrcaDrop\inbox\20261210-123045-123\img-02.jpg`
```

> 使用本机绝对路径确保目标 Bot 或 Worktree Agent 均可直接通过文件读取/视觉工具访问原图，不依赖相对工作目录。

### 5.3 投递路由与命令矩阵

主题 `<title>` 生成规则：优先取用户附言首行前 32 字；附言为空则取微信文本首行前 32 字；若仅含截图则生成 `微信截图 (N 张)`。

| 目标类型 | 投递命令 | 说明 |
| --- | --- | --- |
| **Bot 已有会话** | `orca orchestration send --to bot:<name> --chat <id> --type handoff --from orca-drop --subject <title> --body-file <message.md>` | 直达指定 Bot 的已有对话线程 |
| **Bot 新建会话** | `orca orchestration send --to bot:<name> --chat new --type handoff --from orca-drop --subject <title> --body-file <message.md>` | 为该内容新开一个干净的 Bot 会话 |
| **Bot Home Chat** | `orca orchestration send --to bot:<name> --type handoff --from orca-drop --subject <title> --body-file <message.md>` | 省略 `--chat`，投递到 Bot 默认主会话 |
| **Bot 可选 Item 附件模式** | `orca orchestration send --to bot:<name> --item <n> --file <img1> [--file <img2> ...] --type handoff --from orca-drop --subject <title> --body-file <message.md> --json` | 仅针对**已存在**的 Item `<n>`（可通过 `orca bot item list --bot <name> --json` 发现）；见第 5.5 节 M0 实测限制 |
| **Worktree 活跃 Agent 会话** | `orca orchestration send --to <agent.address> --type handoff --from orca-drop --subject <title> --body-file <message.md> --json` | 投递至 `orca worktree ps --json` 返回的 `agent.address`（`orca_session_id:<uuid>` 或 `term_<id>`）；不可用 `orca terminal send` 投递 `orca_session_id:` |

### 5.5 M0 外部进程实测结论（已锁定）

在清除全部 `ORCA_*` 环境变量（包括 `ORCA_TERMINAL_HANDLE`、`ORCA_AGENT_SESSION_ID`、`ORCA_STRUCTURED_SESSION` 等）的外部独立进程环境中，已完成本机 Orca CLI（`C:\Users\zhulei\AppData\Local\Programs\orca\resources\bin\orca.exe`，版本 `1.4.302`）实测，锁定以下契约与限制：

1. **统一 JSON 外壳**：所有 `--json` 输出遵循 `{ "id": string, "ok": bool, "result"?: T, "error"?: { "code": string, "message": string, "data"?: any }, "_meta"?: { "runtimeId": string } }`。
2. **发现命令真实字段与去重规则**：
   - `orca bot list --json` → `result.bots[]` 含 `id`、`name`、`agent`、`paused`、`linked`、`specialty`、`chats: { count, home }`；`result.unreachable[]` 含不可达远端环境。
   - `orca bot chats --bot <name> --json` → `result.chats[]` 含 `id`、`title`、`lastActivityAt`、`lastAsked`、`lastSaid`、`home`、`homeOf`、`self`、`closed`。需过滤 `closed == true`，并用 `home == true` 区分 Home Chat 避免重复展示。
   - `orca bot item list --bot <name> --json`（M2 增强版实测锁定）→ 外部无会话进程必须传 `--bot <name>`（不传 `--bot` 报 `invalid_argument`，且不支持 `--for` 标志）；默认仅返回打开状态的 Item（`needs_you`/`in_progress`/`waiting`/`planned`，不含已关闭项），`result` 包含 `botId`、`botName`、`items[]`（每项含 `uid`、`number`、`title`、`description`、`status`、`chat: { id, kind, title }`、`lastActivityAt`、`closedAt`）。
   - `orca worktree ps --json` → `result.worktrees[]` 含 `workspaceKind`、`worktreeId`、`repo`、`path`、`branch`（如 `refs/heads/dev`，展示时需剥离 `refs/heads/`）、`displayName`、`bot`、`botHome`、`isArchived`、`status`、`agents[]`。
   - **去重关键发现**：`orca worktree ps --json` 也会返回 Bot 专属工作区（`workspaceKind: "folder-workspace"`, `bot: "<name>"`, `botHome: true`）。构建「Worktree Agent 会话」列表时**必须排除 `bot != null || botHome == true`** 的条目，防止 Bot 会话重复出现。
   - `agents[]` 条目包含 `paneKey`、`address`（`orca_session_id:<uuid>` 或 `term_<id>`）、`orcaSessionId`、`state`（`working`/`done` 等）、`agentType`、`prompt`、`taskTitle`、`displayName`、`conversationName`、`updatedAt`、`children`。
3. **外部进程投递约束**：
   - **必须显式传 `--from orca-drop`**：外部无 `ORCA_TERMINAL_HANDLE` 进程若省略 `--from`，CLI 会直接报错 `no_active_sender_terminal`；传入 `--from orca-drop` 后可通过调用方校验并路由至 Bot 与 Worktree Agent（`orca_session_id:...` / `term_...`）。
   - **不可用 `orca terminal send` 投递 `orca_session_id:`**：实测返回 `terminal_unsupported_for_agent_session`，CLI 明确提示改用 `orca orchestration send`。
   - **`orca bot item add` 不可从外部进程调用**：实测报错 `invalid_argument: Only a bot writes items, from one of its own chats.`；同时 `--file <path>` 强依赖 `--to bot:<name> --item <n>`（缺 `--item` 报 `invalid_argument`）。
   - **已锁定投递策略**：默认投递统一使用 `--body-file <message.md>`（内嵌本机收件箱中修正后缀后的截图绝对路径）；若用户显式选择已有 Bot Item（可通过外部可正常调用的 `orca bot item list --bot <name> --json` 发现），再启用 `--item <n> --file <img...>` 原生附件模式。
   - **实测范围说明**：M0 探针未向主人正在使用的真实会话发送干扰测试消息，真实端到端消息送达在 M4（或经授权的独立测试会话）中闭环验证。

### 5.4 错误处理与降级策略

- **`orca` 不在 `PATH` 中**：启动发现时先查 `PATH`，若缺失则检查常见默认安装路径并允许通过 `%LOCALAPPDATA%\OrcaDrop\config.json` 配置 `orca_bin` 覆盖；仍找不到时在浮层顶部展示可操作提示。
- **部分发现命令失败**：`bot` 与 `worktree` 两条发现链路彼此隔离——例如没有配置任何 Bot 时，Worktree Agent 列表仍可正常展示，反之亦然。
- **投递失败不丢数据**：记录完整 `stderr` 与退出码，在浮层底部内联展示错误摘要并提供「重试」与「打开收件箱目录」按钮；仅在确认投递成功时弹出成功 Toast 并退出进程。
- **配置持久化**：在 `%LOCALAPPDATA%\OrcaDrop\config.json` 记录最近一次成功投递的 `last_target`（含类型、标识与显示名），下次唤醒自动选中（若目标仍存在）。

---

## 6. 浮层 UI / 交互与快捷键规格

### 6.1 窗口形态与行为

- **尺寸与定位**：默认 `500 × 480`（逻辑像素，支持高 DPI 自动缩放），居中显示于当前显示器，窗口设为置顶（Always-on-Top）、不可最大化，采用 Raycast / Spotlight 极简风格。
- **焦点策略**：浮层呈现后立即调用 Windows 前台激活并自动将键盘焦点置于底部「附言输入框」，用户触发微信「转发到其他应用 → Orca Drop」后可直接打字，无需移动鼠标。
- **主题风格**：跟随系统浅色/深色主题（`prefers-color-scheme`），呈现接近 Windows 11 原生 Fluent 风格的紧凑卡片布局。

### 6.2 界面三段式布局

```text
┌────────────────────────────────────────────────────────┐
│  Orca Drop                                       [ × ] │
├────────────────────────────────────────────────────────┤
│  目标会话: [ 🔍 搜索或选择目标会话...             ▾ ]  │
│  ┌──────────────────────────────────────────────────┐  │
│  │ ✨ 新建 Bot 会话                                 │  │
│  │   + 新建会话 · <bot-name>                        │  │
│  │ 🤖 Bot 会话                                      │  │
│  │   • <bot-name> / Home Chat                       │  │
│  │   • <bot-name> / <chat-title>                    │  │
│  │ 🛠️ Worktree Agent 会话                           │  │
│  │   • [repo/branch] <agentType> · <convName> [状态]│  │
│  └──────────────────────────────────────────────────┘  │
├────────────────────────────────────────────────────────┤
│  微信文本 (3 行)                             [展开/收起]│
│  "客户反馈登录页在 125% 缩放下按钮被截断..."           │
│                                                        │
│  截图附件 (3)                                          │
│  [🖼 img-01 (×)]  [🖼 img-02 (×)]  [🖼 img-03 (×)]      │
├────────────────────────────────────────────────────────┤
│  ┌──────────────────────────────────────────────────┐  │
│  │ 补充说明（可选，留空可直接发送）...               │  │
│  │                                                  │  │
│  └──────────────────────────────────────────────────┘  │
│  Esc 取消                         [ Ctrl+Enter 发送 ]  │
└────────────────────────────────────────────────────────┘
```

### 6.3 关键交互细节

- **统一 Session 选择器**：
  - 严格分为四个展示分组：**「✨ 新建 Bot 会话」**、**「🤖 Bot 会话」**、**「📌 已有 Item（支持挂原图附件）」**、**「🛠️ Worktree 活跃 Agent」**；选中已有 Item 时在顶部醒目标注将随消息通过 `--file` 附带的原图数量。
  - 输入关键词实时模糊过滤（匹配 Bot 名、会话标题、repo 名、branch 名、`agentType`、`conversationName`、`prompt`）。
  - 自动记住并预选上次使用的目标（若上次选中的是具体已失效会话，则平滑回退到同一 Bot 的新建会话或列表首项）。
  - 发现中展示轻量骨架屏/加载态，支持手动点击刷新按钮重新拉取会话列表。
- **内容预览区**：
  - 微信文字默认折叠展示前 3 行，点击可展开查看全文（支持滚动）；若无文字载荷则自动隐藏该区块，为缩略图和输入框腾出空间。
  - 截图缩略图横向滚动条，单张缩略图右上角提供 `×` 按钮，点击即可从本次投递中剔除（不影响其他图片，并提供「恢复全部」快捷入口以防误删）。
  - 文本与图片全部为空时禁用发送按钮并提示。
- **附言输入框与快捷键**：
  - 允许附言留空直接发送（只要存在微信文本或至少一张保留的截图）。
  - 完美兼容中文 IME 组合态（`compositionstart` / `compositionend` 期间不误触发快捷键）。

| 快捷键 | 行为 |
| --- | --- |
| `Ctrl + Enter` | 立即投递到当前选中的 Orca 会话 |
| `Esc` | 若下拉选择器处于展开态则先关闭下拉；否则直接取消并退出进程（不落盘或清理临时文件） |
| `Ctrl + K` | 聚焦并展开顶部 Session 选择器搜索框 |
| `↑` / `↓` / `Enter`（选择器内） | 在分组列表中上下切换并确认选择，确认后自动将焦点还给底部附言输入框 |

---

## 7. 建议的仓库目录结构与核心模块职责划分

```text
orca-drop/
├── Cargo.toml                  # 依赖清单与 Release 体积优化配置
├── Cargo.lock                  # 锁定构建依赖版本（提交到仓库）
├── rust-toolchain.toml         # 固定 Rust stable 工具链及 rustfmt / clippy
├── .gitignore                  # 忽略构建产物、签名证书与本地临时文件
├── docs/
│   └── PLAN.md                 # 本文档：项目架构、规范与里程碑计划
├── packaging/
│   ├── AppxManifest.xml        # Windows Sparse Package 清单（ShareTarget 注册）
│   ├── Assets/                 # 应用图标（Square44x44 / Square150x150 / StoreLogo）
│   ├── install-sparse.ps1      # MakeAppx + 自签证书 + SignTool + Add-AppxPackage 注册脚本
│   └── uninstall-sparse.ps1    # Remove-AppxPackage 卸载脚本
├── src/
│   ├── main.rs                 # 程序入口：ShareTarget 激活、CLI 调试与 --preview-ui / --smoke-ui-ms
│   ├── share.rs                # WinRT ShareTarget 激活、DataPackageView 提取与 ReportCompleted
│   ├── payload.rs              # 文本/图片/ZIP 解包（防 Zip Slip）、魔数后缀修正、收件箱落盘与剔除重建
│   ├── orca.rs                 # Orca CLI 强类型会话/Item 发现与 4 类路由真实投递执行器
│   ├── config.rs               # %LOCALAPPDATA%\OrcaDrop\config.json 上次目标记忆与配置读写
│   ├── notify.rs               # Windows 原生 WinRT Toast 通知（失败静默兜底）
│   ├── ui.rs                   # tao + wry WebView2 置顶浮层、自定义安全协议与异步 IPC 编排
│   └── ui_assets/              # 编译期 include_str! 内嵌的 index.html / style.css / app.js
└── README.md                   # 安装、使用与排查文档
```

---

## 8. 分阶段实施里程碑

### M0：环境校验与 Orca CLI 外部投递探针（已完成）

**目标**：在写任何 WinRT / UI 代码之前，先通过命令行实测摸清本机 Orca CLI 的准确 JSON 结构、外部独立进程调用权限与全部投递路由参数，消除后续返工风险。

- **核心任务**：
  1. 校验本机 Rust 工具链（`stable` + `rustfmt` + `clippy`）、Windows SDK 工具（`MakeAppx.exe`、`SignTool.exe`）与 Edge WebView2 运行时可用性。
  2. 实测采集 `orca bot list --json`、`orca bot chats --bot <name> --json`、`orca worktree ps --json` 的真实 JSON 样本并记录字段契约。
  3. **重点实测**：在普通外部 PowerShell 独立进程（非 Orca 派发 worker 环境）中，验证 `orca orchestration send` 向以下目标投递的准确参数与权限表现：
     - Bot 已有会话（`--to bot:<name> --chat <id>`）
     - Bot 新建会话（`--to bot:<name> --chat new`）
     - Bot Home Chat（省略 `--chat`）
     - Bot Item 附件模式（`orca bot item add` + `--item <n> --file <img...>`）
     - Worktree 活跃 Agent 会话（`--to <agent.address>`，确认 `--from orca-drop`、`--type`、`--body-file` 是否被接受以及是否受权限/认证限制）
- **验收标准**：
  - 输出一份实测确认的 CLI 契约记录（字段结构 + 每种目标的可执行投递命令模板 + 预期退出码与输出）。
  - 确认外部独立进程投递 Bot 与 Worktree Agent 均能真实送达对应会话。
- **主要风险与对策**：
  - *风险*：外部独立进程调用 `orca orchestration send` 投递 Worktree Agent 可能需要特定 `--from` 格式、身份参数或不同的命令入口。
  - *对策*：在 M0 阶段第一时间暴露并实测打通，必要时向 Orca CLI 侧确认正确调用约定后再进入 M2 编码。

### M1：Sparse Package 注册与微信载荷捕获原型（已完成）

**目标**：打通最小可运行的 `orca-drop.exe` + Sparse Package 链路，验证在微信 PC 4.x「转发到其他应用」中可见并能完整捕获文字、单图及合并转发 ZIP。

- **核心任务**：
  1. 初始化 Cargo 工程骨架与 `assets/AppxManifest.xml`（严格使用 `Orca Drop` 命名，开启 `AllowExternalContent` 与 `windows.shareTarget`）。
  2. 实现 `src/share/`：WinRT `ShareTarget` 激活、`Text`/`Bitmap`/`StorageItems` 读取、ZIP 解包与魔数后缀修正、`ReportCompleted` 释放分享源。
  3. 编写首版本地注册测试命令，将捕获到的原始格式与规范化结果输出到收件箱目录和调试日志。
- **验收标准**：
  - 微信 PC 4.x「转发到其他应用」列表中正常显示 `Orca Drop`（未被品牌词过滤）。
  - 分别测试单条文字、单张截图、多选合并转发（文字 + 多图 ZIP），均可在 `%LOCALAPPDATA%\OrcaDrop\inbox\<timestamp>\` 中看到完整文本与后缀正确、可正常打开的原图。
  - 转发后微信分享对话框及时关闭，无卡死或长时间转圈。
- **主要风险与对策**：
  - *风险*：Sparse Package 激活时 `GetActivatedEventArgs` 在不同 Windows 10/11 构建版本上的 COM 线程模型（STA/MTA）兼容性问题；微信合并转发 ZIP 内部可能包含非 UTF-8 文件名或特殊子目录结构。
  - *对策*：在 M1 阶段即用真实微信 4.x 样本捕获并归档测试样例，覆盖纯文字、单图、多图 ZIP、无后缀文件四类用例；ZIP 解压文件名做容错解码并统一按序号重命名。

### M2：浮层 UI、会话发现与端到端路由投递（已完成，待 M4 真机验收）

**目标**：实现完整的 `tao` + `wry` 浮层界面、Orca 全量会话发现、配置记忆、收件箱落盘、路由投递与 Windows Toast 通知。

- **核心任务**：
  1. 实现 `src/orca/`（并行发现 + 错误隔离 + 按 M0 契约投递）与 `src/storage/`（收件箱与 `config.json` 持久化）。
  2. 实现 `src/ui/`：`480×420` 置顶浮层、自定义协议加载本地截图缩略图、IPC 双向通信、Mock 命令行启动模式。
  3. 实现前端三段式交互：分组 Session 选择器（新建 Bot / Bot 会话 / Worktree Agent 会话 + 搜索过滤 + 记忆上次选择）、折叠文本预览、缩略图 `×` 剔除、自动聚焦附言框、`Ctrl+Enter` / `Esc` / `Ctrl+K` 快捷键与中文 IME 兼容处理。
  4. 接入 `src/notify.rs` 发送 Windows Toast 通知并在发送成功后自动退出进程。
- **验收标准**：
  - 通过 `--mock` 模式可在无微信环境下完整走通：自动聚焦输入框 → 中文输入法流畅输入 → 搜索并切换 Bot/Worktree 会话 → 剔除某张截图 → `Ctrl+Enter` 发送 → 收到 Toast 通知且进程自动退出。
  - 投递后在目标 Bot 会话与目标 Worktree Agent 会话中均收到完整的附言、微信文本及可访问的截图路径。
  - 投递失败时浮层不闪退、不丢输入，清晰显示错误信息并支持重试。
- **主要风险与对策**：
  - *风险*：Windows 前台窗口焦点抢占策略（`SetForegroundWindow` 限制）可能导致浮层弹出后输入框未自动获得键盘焦点。
  - *对策*：利用 ShareTarget 激活自带的前台激活权限窗口期立即创建并展示窗口，并在 WebView2 DOM Ready 后执行一次 `focus()` 双保险。

### M3：一键打包/安装脚本与体积性能打磨（已完成，待 M4 管理员真机安装）

**目标**：产出稳定、可重复执行的一键构建/安装/卸载流水线，将 Release 产物压至目标体积并消除所有视觉/体验瑕疵。

- **核心任务**：
  1. 编写 `scripts/build-package.ps1`、`scripts/install.ps1`、`scripts/uninstall.ps1`（封装 `cargo build --release`、`MakeAppx`、自签名证书创建与导入 `TrustedPeople`/`Root`、`SignTool`、`Add-AppxPackage -ExternalLocation`）。
  2. 按第 3.2 节启用完整 `[profile.release]` 优化并审计 `Cargo.toml` 依赖树与 `windows` crate features。
  3. 完善高 DPI 缩放（100% / 125% / 150% / 200%）、多显示器跟随鼠标定位、暗色/亮色系统主题适配及 `clippy` / `rustfmt` 静态检查。
- **验收标准**：
  - Release 单文件 `orca-drop.exe` 体积控制在 **3 ~ 5 MB** 范围内。
  - 全新环境执行 `install.ps1` 后无需手动配置即可在系统共享目标中生效；执行 `uninstall.ps1` 可干净卸载无残留注册项。
  - `cargo clippy --all-targets -- -D warnings` 与 `cargo fmt --check` 零警告通过。
- **主要风险与对策**：
  - *风险*：本机策略可能限制导入自签名根证书或执行未签名 PowerShell 脚本。
  - *对策*：安装脚本启动时明确检测管理员权限与 Windows SDK 路径，给出清晰的中文前置检查报错与指引。

### M4：微信 PC 4.x 真机全场景实测验收（待 Windows 11 24H2+ 环境执行）

**目标**：脱离 Mock，在满足 **Windows 11 Build 26100.7015+（24H2 及以上）** 的真实微信 PC 4.x 与本机 Orca 环境中直接安装并执行端到端回归验收。

> **现状记录**：已在 Windows 10（Build 19045）实测确认微信 PC 4.2 的 `WinWeixinShare\shareSender.exe` 依赖 WinRT `TransferTargetWatcher` API（硬性要求 Windows 11 Build 26100.7015+），故 Win10 上微信分享目标列表为空属于微信与系统 API 门槛限制，而非 `Orca Drop` 注册问题。当前 `ShareTarget` + 轻量 WebView2 浮层与 Orca 投递完整版本已合入 `main` 留存，待 Windows 11 24H2+ 环境直接执行 `packaging/install-sparse.ps1` 后完成以下验收矩阵。

- **核心任务**：
  1. 执行全场景实测矩阵：
     - 微信单条纯文字 → 投递至「新建 Bot 会话」
     - 微信单张截图 → 附言为空直接 `Ctrl+Enter` 投递至「Bot 已有会话」
     - 微信多选合并转发（文字 + 5 张截图 ZIP）→ 剔除其中 2 张 + 补充中文附言 → 投递至「Worktree 活跃 Agent 会话」
     - 微信转发后按 `Esc` 取消 → 验证进程干净退出且无垃圾投递
     - 投递完成 5 秒后在任务管理器核查无 `orca-drop.exe` 残留进程
  2. 记录实测发现的边界问题（如特殊图片编码、长文本换行、Worktree Agent 空闲/忙碌态表现）并闭环修复。
- **验收标准**：
  - 上述 5 类核心场景 100% 一次通过。
  - 闲置内存占用严格为 **0 MB**（无常驻进程）；单次唤起到浮层可输入耗时 < 1 秒。
  - 形成最终验收记录并可正式投入日常使用。
- **主要风险与对策**：
  - *风险*：微信 4.x 后续小版本更新可能微调合并转发的 ZIP 结构或 `DataPackage` 填充顺序。
  - *对策*：在 `src/share/payload.rs` 保留可选诊断日志开关（环境变量触发），便于未来微信版本变更时快速抓取载荷结构并热修。
