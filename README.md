> [!IMPORTANT]
> **产品包分拆说明（自 `v0.5.0` 起）**
> - **Homebrew（`YoisakiKnd/tap`）与 Scoop（`YoisakiKnd/scoop-bucket`）现已拆分为 `teleaf` 与 `teleaf-tui` 两个独立软件包发布：**
>   - **`teleaf`**：**NSH 原生桌面图形客户端**（归档 `teleaf-<版本>-*` / `.dmg`，可执行文件 `Teleaf.app` / `teleaf` / `teleaf.exe`）。
>   - **`teleaf-tui`**：**独立终端 TUI 客户端**（归档 `teleaf-tui-<版本>-*`，可执行文件 `teleaf-tui` / `teleaf-tui.exe`）。
> - **账号数据无缝互通**：两个版本共享同一套 `teleaf-core` 内核与本机账号目录（默认 `tg-tui`），旧版用户升级或跨版本切换均无需重新登录（请勿同时用两个进程打开同一个账号目录；需并存时可用 `TG_DATA_DIR` 指定独立目录）。

# Teleaf

**轻量的 Telegram 客户端，提供原生桌面图形版（`teleaf`）与独立终端版（`teleaf-tui`）。**

支持鼠标与全键盘流、聊天文件夹规则编辑、`@` 成员检索 / `@bot` 行内查询 / `/` 机器人命令菜单、聊天内图片和动态贴纸预览、安全隐私中心与多账号切换，以及 macOS、Linux、Windows 原生桌面通知。遵循严格的有界内存预算与零空闲轮询设计。

[最新正式版下载](https://github.com/YoisakiKnd/teleaf/releases/latest) · [桌面版指南](crates/teleaf-nsh/README.md) · [终端使用指南](docs/USAGE.md) · [终端配置](docs/CONFIGURATION.md) · [更新记录](CHANGELOG.md)

## 核心功能

- **聊天与行内生态**：会话分组与自定义文件夹编辑、`@` 成员检索（支持无用户名成员按姓名提及）、`@bot` 行内查询（列表 / 3 列网格）、`/` 机器人命令菜单、历史搜索、回复、编辑、转发、投票创建、定时/在线发送与消息内联翻译。
- **富媒体**：聊天内图片、相册拼图、动态贴纸（TGS / WebM / GIF）、语音迷你播放条、音乐卡片与圆形视频消息、可缩放拖拽的大图预览。
- **社交与安全**：个人资料与头像编辑、通讯录与新建群组/频道/论坛、群成员管理与入群审批、活跃设备管理、隐私可见性规则、两步验证（2FA）、本地 PBKDF2 密码锁与最多 4 账号单实例热切换。
- **按需加载与零轮询**：仅准备可见媒体，严格限制缓存与队列容量；无后台周期重绘。

---

## 安装与版本差异

自 `v0.5.0` 起，请根据使用场景选择安装 **`teleaf`（原生桌面图形版）** 或 **`teleaf-tui`（独立终端 TUI 版）**：

### 版本差异对比（`teleaf` vs `teleaf-tui`）

| 对比维度 | 原生桌面版 `teleaf` | 终端 TUI 版 `teleaf-tui` |
| --- | --- | --- |
| **适用场景** | 日常桌面主力聊天，追求原生窗口交互与高清富媒体体验 | 终端重度键盘流、SSH 远程连接、`tmux` / `screen` 或无桌面环境 |
| **界面与系统依赖** | 原生 GUI 窗口（macOS AppKit / Windows Win32 / Linux GTK 4.14+） | 纯终端字符/图形协议渲染，零 GUI 运行库依赖 |
| **Homebrew 包名** | `brew install --cask YoisakiKnd/tap/teleaf`（macOS 应用包）或 `brew install YoisakiKnd/tap/teleaf`（macOS / Linux） | `brew install YoisakiKnd/tap/teleaf-tui`（macOS / Linux） |
| **Scoop 包名** | `scoop install teleaf/teleaf`（注册 `teleaf.exe` 与开始菜单快捷方式 `Teleaf`） | `scoop install teleaf/teleaf-tui`（注册命令行 `teleaf-tui.exe`） |
| **Release 归档与命令** | `teleaf-<版本>-<平台>`（含 macOS `.dmg`）→ `Teleaf.app` / `teleaf` / `teleaf.exe` | `teleaf-tui-<版本>-<平台>` → `teleaf-tui` / `teleaf-tui.exe` |
| **媒体与贴纸渲染** | 原生高清图像、相册拼图、内建 GIF / APNG / WebP / TGS / WebM（含透明通道）解码、内嵌连续音频播放条与圆形视频 | 自动探测 Kitty / Ghostty、iTerm2、Sixel 协议，不支持时回退字符半块（视频贴纸按需调用 `ffmpeg`） |
| **系统通知与剪贴板** | 系统原生通知中心（点击横幅直达对应会话、同步未读角标）、原生文件对话框与剪贴板截图直贴 | 优先终端 `OSC 99/777/9`（支持 SSH / `tmux` 透传），桌面支持 WinRT / D-Bus、`notify_command` 与 `OSC 52` 复制 |
| **功能覆盖与账号目录** | 完整支持行内生态（`@` / `@bot` / `/`）、投票、定时/在线发送、内联翻译，并提供图形化个人资料/群管面板、文件夹规则编辑器、隐私安全中心、本地密码锁与最多 4 账号热切换 | 共享同一 `teleaf-core` 内核（支持行内生态、分组浏览、搜索、投票、代理管理、附件发送与加密草稿恢复）；与桌面版共用本机 `tg-tui` 账号目录，切换无需重登 |

> [!TIP]
> **旧版升级建议**：`v0.5.0` 之前通过 Homebrew 或 Scoop 安装过 `teleaf` 的用户，直接执行 `brew upgrade` / `scoop update teleaf` 将平滑升级至原生桌面版 `teleaf`；若希望继续使用纯终端界面，请改用 `brew install YoisakiKnd/tap/teleaf-tui` 或 `scoop install teleaf/teleaf-tui`，原登录会话自动保留。

---

### 1. 安装原生桌面版（`teleaf`）

#### macOS / Linux · Homebrew

```sh
brew tap YoisakiKnd/tap
# macOS 图形应用包（推荐，安装 Teleaf.app 到 /Applications 并链接 teleaf 命令）
brew install --cask YoisakiKnd/tap/teleaf
# 或使用 Formula 安装（Linux 与 macOS 通用）
brew install YoisakiKnd/tap/teleaf
teleaf
```

#### Windows · Scoop

```powershell
scoop bucket add teleaf https://github.com/YoisakiKnd/scoop-bucket
scoop install teleaf/teleaf
teleaf
```

#### 直接下载 `teleaf`

在 [Releases](https://github.com/YoisakiKnd/teleaf/releases/latest) 下载 **`teleaf-<版本>-<平台>`** 开头的压缩包（或 macOS `.dmg` 镜像），核对同页 `SHA256SUMS` 后完整解压：
- **macOS 15+**：打开 `Teleaf.app`（支持 Apple Silicon 与 Intel）
- **Windows 10 / 11 x64**：运行 `teleaf.exe`
- **Linux（GTK 4.14+，Ubuntu 24.04 基线）**：运行 `./teleaf`（x64 / ARM64；可运行包内 `./install-desktop-entry.sh` 注册系统应用菜单图标）

原生桌面版的详细分栏、手势与快捷键说明见 [桌面版指南](crates/teleaf-nsh/README.md)。

---

### 2. 安装终端版（`teleaf-tui`）

#### macOS / Linux · Homebrew

```sh
brew tap YoisakiKnd/tap
brew install YoisakiKnd/tap/teleaf-tui
teleaf-tui
```

#### Windows · Scoop

```powershell
scoop bucket add teleaf https://github.com/YoisakiKnd/scoop-bucket
scoop install teleaf/teleaf-tui
teleaf-tui
```

#### 直接下载 `teleaf-tui`

在 [Releases](https://github.com/YoisakiKnd/teleaf/releases/latest) 下载 **`teleaf-tui-<版本>-<平台>`** 开头的压缩包，按同页 `SHA256SUMS` 校验后完整解压，运行 `teleaf-tui` / `teleaf-tui.exe`。

请保留完整解压目录（包括 `tdlib/`）。发行包已附带所需运行库，无需自己编译 TDLib 或安装 Rust、Python。

### 支持系统与架构矩阵

| 系统 | 原生桌面版（`teleaf-*`） | 终端版（`teleaf-tui-*`） |
| --- | --- | --- |
| macOS 15+ | Apple Silicon、Intel（`.tar.gz` / `.dmg`） | Apple Silicon、Intel（`.tar.gz`） |
| Linux · Ubuntu 24.04 glibc 基线 | x64、ARM64（需系统提供 GTK 4.14+，如 `libgtk-4-1`） | x64、ARM64（无 GUI 依赖） |
| Windows 10 / 11 | x64（`.zip`） | x64（`.zip`） |

Alpine/musl 和 Windows ARM64 暂无预编译包。从源码运行见 [开发指南](docs/DEVELOPMENT.md#从源码运行)。

---

## 首次使用

1. 运行 `teleaf`（原生桌面版）或 `teleaf-tui`（终端版），按提示输入手机号、验证码和两步验证密码（或扫码登录）。
2. **发行包内置 Teleaf 项目 API 凭据，无需自行注册 Telegram 应用。** 登录状态保存在本机，升级后继续使用。
3. 可先体验离线演示，演示消息不会发送到 Telegram：

```sh
teleaf --demo      # 原生桌面版离线演示
teleaf-tui --demo  # 终端版离线演示
```

需要隔离测试第二个目录时，可通过环境变量 `TG_DATA_DIR` 指向新的绝对路径。

## 终端版（`teleaf-tui`）常用操作

鼠标可直接选择会话、滚动记录、点击图片和操作按钮；右键消息打开菜单。

| 操作 | 快捷键 |
| --- | --- |
| 选择会话 / 消息，打开 | `↑↓` 或 `j/k`，`Enter` |
| 切换会话与消息面板 / 聊天分组 | `Tab` / `[`、`]` |
| 写消息 / 发送 / 换行 | `i` / `Enter` / `Alt+Enter` |
| 回复 / 编辑 / 搜索 | `r` / `e` / `/` |
| 图片 / 文件 / 贴纸 | `p` / `a` / `t`（浏览时） |
| 附件浏览器 / 粘贴剪贴板 | `Ctrl+O` / `F7` |
| 快速收藏 / 复读选中消息 | `S` / `D`（大写） |
| 取消当前操作 / 回到最新消息 | `Esc` / `End` |
| 帮助 / 设置 / 鼠标开关 | `F1` / `F4` / `F6` |
| 退出 | `Ctrl+Q`，或浏览时按 `q` |

输入时，字母快捷键会正常输入文字。完整快捷键、文字选择和消息操作见 [使用指南](docs/USAGE.md)。

### 终端版发送图片、图片协议与通知

- **发送图片和文件**：打开附件浏览器，或直接把文件拖入终端、粘贴本地路径；复制截图或文件后按 **F7** 进入附件确认页（**F5** 切换图片 / 原文件，**F8** 发送）。详见 [配置说明](docs/CONFIGURATION.md#多平台与终端适配)。
- **终端图片显示**：自动检测 Kitty / Ghostty、iTerm2、Sixel 协议，不支持时回退字符预览；手动指定字符模式可运行 `TG_IMAGE_PROTOCOL=halfblocks teleaf-tui`。
- **通知自检**：原生桌面版可在「设置 -> 消息提醒 -> 发送测试通知」或命令行运行 `teleaf --test-notification`（Windows 自动校验并修复应用标识与快捷方式）；终端版可无需登录运行 `teleaf-tui --test-notification` 发送样例通知并显示所选通道。详见 [通知配置](docs/CONFIGURATION.md#桌面消息通知)。

## 升级与排查

- **Homebrew**：`brew update`，然后 `brew upgrade teleaf`（或 `brew upgrade --cask teleaf` / `brew upgrade teleaf-tui`）。旧 `YoisakiKnd/teleaf` tap 用户先执行 `brew update` 应用迁移规则；当前分发仓库为 [homebrew-tap](https://github.com/YoisakiKnd/homebrew-tap)。
- **Scoop**：`scoop update`，然后 `scoop update teleaf`（或 `scoop update teleaf-tui`）。
- **检查版本和运行库**：`teleaf --version`、`teleaf --check`（终端版为 `teleaf-tui --version`、`teleaf-tui --check`）。
- **反馈问题**：[GitHub Issues](https://github.com/YoisakiKnd/teleaf/issues)。请附系统、客户端版本（`teleaf` 或 `teleaf-tui`）和复现步骤，并遮挡账号与消息内容。

账号数据沿用本机 `tg-tui` 目录，升级或从旧终端版切换到原生桌面版均不会丢失已登录数据。旧版数据库密钥恢复、重新登录和旧 Scoop 源迁移见 [使用指南](docs/USAGE.md#登录与账号数据)。

## 当前范围

**v0.5.1 正式版**：提供共享 `teleaf-core` 的原生桌面版（`teleaf`）与独立终端版（`teleaf-tui`）。支持 `@` 成员检索与 `@bot` 行内查询、`/` 机器人命令菜单、聊天文件夹规则编辑、个人资料与群组管理、活跃设备与隐私规则、2FA 与本地 PBKDF2 密码锁、最多 4 账号单实例热切换、投票创建、定时/在线发送、内联翻译、文字草稿同步与异常恢复，以及点击系统通知直达会话。

本机麦克风语音录制与语音/视频通话实时音频流暂未开放（收到语音来电时仅显示提醒并支持拒接）。工程内存预算与实测记录见 [内存预算](MEMORY_BUDGET.md)。

## 开发与许可

[开发与测试](docs/DEVELOPMENT.md) · [发布与包管理](RELEASING.md)

Teleaf 使用 [MIT 许可证](LICENSE)。随包分发的第三方运行库许可证位于 `LICENSES/`。
