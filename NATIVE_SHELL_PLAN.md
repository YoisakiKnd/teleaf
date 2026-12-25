# Teleaf 多端原生架构重构方案（`teleaf-core` + 保留 TUI + Pure Rust `longbridge/nsh`）

> 本文是分阶段设计方案，不代表已发布功能。桌面公测版的实际构建和平台限制见[原生前端指南](crates/teleaf-nsh/README.md)，验证记录见[界面审计](crates/teleaf-nsh/FRONTEND_REVIEW.md)。

---

## 1. 背景、目标与非目标

### 1.1 核心动机
Telegram Desktop 及常见桌面 fork 的常驻内存占用偏高（常见 300–600+ MiB）。Teleaf 通过 TUI 形态已经验证了「**TDLib + 有界状态投影 + 按需解码 + 零轮询重绘**」可以把日常聊天压到极低内存。

本次重构的目标是将这一套轻量级 Rust 核心复用到 **全原生图形端**，在不牺牲低内存基因的前提下直接覆盖桌面与移动五端，同时 **无损保留现有 TUI**。

### 1.2 目标范围
1. **保留现有 TUI（`teleaf`）**：继续使用当前精细打磨的 Ratatui + `ratatui-image` 前端（Kitty/Sixel/iTerm2/Halfblocks 内联图、时间线动图槽位、拖选复制、PTY 测试套件、Homebrew/Scoop 发布），**零功能降级、零发布破坏**。
2. **新增 Pure Rust Native Shell 前端（`teleaf-nsh`）**：基于 [longbridge/nsh](https://github.com/longbridge/nsh) 的 **Pure Rust 模式**（不启用 QuickJS / TSX，不引入 WebView / Electron / Chromium），通过原生控件树直接支持 **5 个平台**：
   - 桌面三端：**macOS**（AppKit）、**Windows**（Win32 + Direct2D）、**Linux**（GTK 4）
   - 移动两端：**iOS**（UIKit）、**Android**（Android Views）
3. **统一业务核心（`teleaf-core`）**：TUI 与 Native Shell 共用同一套 TDLib 通道、状态投影、同步状态机、草稿/已读/搜索/话题/代理/媒体下载预算，避免逻辑分叉。

### 1.3 明确非目标
- **不做 Web 端**：浏览器无法通过 `libloading` 加载本地 `libtdjson`，不引入 `tdweb`/WASM 分支。
- **短期不用 `nsh-platform-tui` 替换现有 TUI**：`nsh-platform-tui` 不具备 Teleaf 现有的 Kitty/Sixel/SlicedImage 终端图形管线与极限终端交互能力；保留现有 TUI 可避免体验倒退。
- **绝不放宽内存纪律**：不保留 TDLib 原始 JSON、不做周期轮询重绘、不放开 500 条 / 6 MiB 消息窗口上限、不把整套消息历史复制到 UI 状态层。

---

## 2. 总体架构与 Cargo Workspace 布局

### 2.1 采用「非虚拟根 Workspace」保证现有 CI 与发布零破坏

当前 `.github/workflows/release.yml` 直接从根 `Cargo.toml` 读取 `[package].version` 并通过 `cargo build --locked --release` 生成 `target/release/teleaf`。为避免破坏现有 `check.yml`、`release.yml`、`scripts/package-release.py`、`scripts/test-packaging.py` 以及 Homebrew/Scoop 流水线，**根 `Cargo.toml` 保留为 `teleaf`（TUI 二进制包），同时声明 `[workspace]` 包含新 crate**：

```text
teleaf/
├── Cargo.toml                     # 根包 = teleaf (TUI)，同时作为 Workspace 根
├── Cargo.lock                     # Workspace 统一锁文件
├── src/                           # 仅保留 TUI 前端与入口（ui/*, interaction, terminal, selection, text, theme, cli, main）
├── crates/
│   ├── teleaf-core/               # 纯 Rust 业务核心（零 ratatui / crossterm / nsh 依赖）
│   │   ├── Cargo.toml
│   │   ├── build.rs               # 迁移自根 build.rs，统一注入 TELEAF_APP_API_ID / TELEAF_APP_API_HASH
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── engine.rs          # CoreEngine：统一命令处理、定时器截止点、事件驱动唤醒
│   │       ├── state.rs           # CoreState（从原 App 剥离出的纯业务状态）
│   │       ├── command.rs         # 平台无关语义命令枚举（替代 ui::Action 与 KeyCode）
│   │       ├── delta.rs           # 增量变更标记 CoreDelta / DirtyFlags（供 TUI 与 nsh Signal 消费）
│   │       ├── host.rs            # PlatformHost / TdBackend / NotifySink / MediaDecoder trait
│   │       ├── tdlib.rs           # 支持 tdlib-dynamic（桌面）与 tdlib-static（iOS）
│   │       ├── store.rs (+ rich.rs, bots.rs)
│   │       ├── sync.rs
│   │       ├── actions.rs
│   │       ├── auth.rs
│   │       ├── parity.rs
│   │       ├── operations.rs
│   │       ├── proxy.rs
│   │       ├── quick_message.rs
│   │       ├── menu.rs
│   │       ├── stickers.rs
│   │       ├── attachments.rs
│   │       ├── media_core.rs      # 下载配额、8 MiB 解码池、代次取消、缩放参数（无 ratatui-image）
│   │       ├── animation_core.rs  # 帧调度与预算管理（解码后端通过 trait 注入）
│   │       ├── notifications_core.rs # 策略、去重、隐私遮罩、队列（传输后端通过 trait 注入）
│   │       ├── markdown.rs
│   │       ├── instant_view.rs
│   │       ├── completion.rs
│   │       ├── calendar.rs
│   │       ├── config.rs          # 支持注入 data_dir（桌面默认沿用 tg-tui，移动端用沙盒目录）
│   │       ├── qr.rs
│   │       ├── resample.rs
│   │       └── demo.rs
│   └── teleaf-nsh/                # Pure Rust Native Shell 前端（macOS/Windows/Linux/iOS/Android）
│       ├── Cargo.toml
│       ├── nsh.json               # Native Shell 五端构建配置（Pure Rust 模式）
│       └── src/
│           ├── main.rs / lib.rs   # 桌面入口 + 移动端入口
│           ├── bridge.rs          # CoreEngine ↔ nsh Signal 细粒度增量桥接 + Waker 调度
│           ├── platform/          # 桌面/iOS/Android PlatformHost 实现（通知、剪贴板、文件、打开链接、生命周期）
│           ├── theme.rs           # 语义化浅/深色配色 token（跟随系统主题）
│           ├── layout.rs          # 响应式断点：宽屏三栏 / 中屏两栏 / 移动单栏导航栈
│           └── views/             # auth, chat_list, timeline, message_row, composer, media_viewer,
│                                  # chat_info, quick_switcher, search, stickers, attachments,
│                                  # proxy, settings, instant_view, modals
├── packaging/
│   ├── tdlib.json                 # 后续扩展 ios-xcframework / android-arm64-v8a / android-x86_64 条目
│   └── licenses/                  # 保留 MIT + 随包第三方运行库许可证
└── scripts/                       # 现有 TUI 测试、内存压测与打包脚本保持兼容
```

### 2.2 模块依赖方向

```mermaid
flowchart TD
    TUI["teleaf (Root TUI Bin)\nRatatui + Crossterm + ratatui-image"] --> CORE["crates/teleaf-core\nZero UI Dependencies"]
    NSH["crates/teleaf-nsh\nPure Rust longbridge/nsh\nmacOS / Win / Linux / iOS / Android"] --> CORE
    CORE --> TD_DYN["Desktop TDLib\nlibloading (libtdjson)"]
    CORE --> TD_IOS["iOS TDLib\nStatic C Symbols (.xcframework)"]
    CORE --> TD_AND["Android TDLib\nBundled JNI libtdjson.so"]
```

**硬约束**：`crates/teleaf-core/Cargo.toml` 严禁依赖 `ratatui`、`crossterm`、`ratatui-image`、`nsh-*`、`arboard`、`zbus`、`windows` 等任何前端或单平台 GUI crate。平台能力全部通过 `PlatformHost` trait 或显式 feature-gated 适配器注入。

---

## 3. 现有 46 个源文件精确迁徙清单

基于代码库现状（~43.2k 行），按耦合度逐一明确去向：

| 类别 | 源文件 | 目标位置 | 改造要点 |
| --- | --- | --- | --- |
| **直接迁入 Core** | `tdlib.rs`, `store.rs`, `store/rich.rs`, `store/bots.rs`, `actions.rs`, `markdown.rs`, `instant_view.rs`, `calendar.rs`, `qr.rs`, `resample.rs`, `demo.rs` | `teleaf-core` | 几乎零耦合；`tdlib.rs` 增加 `tdlib-static` 条件编译路径；`store.rs` 等单元测试随模块迁移。 |
| **微调后迁入 Core** | `config.rs`, `completion.rs`, `parity.rs`, `sync.rs`, `operations.rs`, `quick_message.rs`, `menu.rs` | `teleaf-core` | 1) 将挂在 `impl App` 上的方法迁到 `impl CoreEngine` / `impl CoreState`；2) `config.rs` 接管 `build.rs` 凭据并允许传入自定义 `data_dir`；3) 移除测试里对 `crate::ui::tests::fixture()` 的直接依赖，改用 `CoreEngine::test_fixture()`。 |
| **剥离 `KeyCode` 后迁入 Core** | `auth.rs`, `proxy.rs`, `attachments.rs`, `stickers.rs` | `teleaf-core` | 将 `crossterm::event::KeyCode` 参数替换为领域方法（如 `AuthCommand::SetField/Submit/Back/RequestQr`、`ProxyCommand::Add/Toggle/Ping/Delete`、`AttachmentCommand::AddPaths/TogglePhotoMode/SetCaption/Send`、`StickerCommand::Search/SelectTab/Send`）。TUI 层负责把键盘事件翻译为这些语义命令。 |
| **拆分 Core + 宿主适配** | `main.rs` | `teleaf-core` + `teleaf (TUI)` | 将 `struct App` 拆为 `CoreState`（业务）+ `TuiState`（`hit_targets`、`scrollbars`、`timeline_rows`、`timeline_heights`、`composer_width`、`drag`、`mouse_press`、`selection`）；事件循环拆出 `CoreEngine::poll_step(now)` 与 `next_deadline()`。 |
| **拆分 Core + 编码器** | `media.rs` | `teleaf-core::media_core` + `teleaf::media_tui` | 保留 8 MiB 解码池、缩放/裁剪 `View`、代次取消、空闲 30s 回收在 `teleaf-core`；仅把 `ratatui_image::{Picker, Protocol, SlicedProtocol}` 及 12 MiB 编码池留在 TUI；`teleaf-nsh` 直接消费解码后的 RGBA 或原文件路径。 |
| **拆分 Core + 解码器** | `animation.rs` | `teleaf-core::animation_core` + 宿主解码器 | 帧缓冲预算（单预览 8 MiB/60 帧、内联 4 槽合计 ≤8 MiB）与时钟推进留 Core；桌面端 GIF / TGS / WebM 贴纸内建解码、MP4 使用系统视频控件；只有终端启用 `terminal-ffmpeg`；移动端接入平台原生解码器或纯 Rust GIF/WebP 解码，禁止移动端 `Command::new("ffmpeg")`。 |
| **拆分策略 + 传输** | `notifications.rs`, `notifications/{native,linux,transport}.rs` | `teleaf-core::notifications_core` + 宿主传输 | 去重（256）、展示表（128）、隐私遮罩、TDLib 更新解析留 Core；OSC/BEL 留 TUI；WinRT/D-Bus 归桌面共享适配器；新增 macOS `UNUserNotificationCenter`、iOS `UNUserNotificationCenter`、Android `NotificationManager`。 |
| **宿主适配** | `clipboard.rs`, `clipboard/{windows,dib}.rs` | 桌面共享适配器 / `PlatformHost` | 桌面端保留 `arboard` + Windows CF_DIB/CF_DIBV5 兼容，移除对 `crate::terminal::present` 的硬耦合（改为宿主传入能力标记）；移动端走系统剪贴板。 |
| **留在根 TUI 包** | `ui/*.rs` (8 文件), `interaction.rs`, `terminal.rs`, `selection.rs`, `text.rs`, `theme.rs`, `cli.rs` | `teleaf` (Root TUI) | 保持全部现有行为与 PTY 回归不退化；`interaction.rs` 中纯业务操作转发给 `CoreEngine::dispatch(Command)`。 |

---

## 4. `teleaf-core` 核心接口契约

为了防止后续 `teleaf-tui` 和 `teleaf-nsh` 各自绕过 Core 写重复业务代码，核心接口按以下契约固定：

### 4.1 `PlatformHost` 抽象（隔离 OS 差异）
```rust
pub trait WakeHandle: Send + Sync + 'static {
    /// 当 TDLib 收到更新、媒体解码完成或异步任务返回时调用，唤醒宿主 UI 主线程。
    fn wake(&self);
}

pub trait PlatformHost: Send + Sync + 'static {
    /// 账号数据根目录：桌面默认沿用 tg-tui（兼容旧登录），iOS/Android 传入应用沙盒目录。
    fn data_dir(&self) -> Result<std::path::PathBuf, String>;
    /// 打开外部链接（HTTP(S)/mailto/tel/tg）。
    fn open_url(&self, url: &str) -> Result<(), String>;
    /// 用系统应用打开已下载本地文件（桌面预览/移动端分享或系统查看器）。
    fn open_file(&self, path: &std::path::Path) -> Result<(), String>;
    /// 读写剪贴板文本/图片/文件。
    fn read_clipboard(&self) -> Result<ClipboardPayload, String>;
    fn write_clipboard_text(&self, text: &str) -> Result<(), String>;
    /// 发送/撤回系统原生通知。
    fn send_notification(&self, cmd: NotifyCommand);
    /// 触发 UI 主线程唤醒。
    fn waker(&self) -> std::sync::Arc<dyn WakeHandle>;
}
```

### 4.2 `CoreEngine` 驱动模型（适配所有 GUI 主循环与 TUI 循环）
```rust
pub struct CoreEngine {
    pub state: CoreState,
    worker: TdWorker,
    host: Arc<dyn PlatformHost>,
}

impl CoreEngine {
    pub fn new(demo: bool, host: Arc<dyn PlatformHost>) -> Self;
    /// 前端把用户意图翻译为平台无关命令提交给 Core。
    pub fn dispatch(&mut self, cmd: Command, now: Instant) -> CoreDelta;
    /// 排空 TDLib 事件、媒体解码结果、通知错误、到期定时器（草稿/typing/已读/代理超时）。
    /// 不阻塞、不轮询。
    pub fn tick(&mut self, now: Instant) -> CoreDelta;
    /// 返回下一次需要被唤醒的时间点（草稿防抖、typing 过期、300ms 视口已读稳定、动画帧、在线状态）。
    /// 宿主 UI 主循环只在此截止点安排单次 timer，彻底零空转。
    pub fn next_deadline(&self) -> Option<Instant>;
    /// 生命周期钩子：切后台/失焦时立即刷盘草稿、停止动画、回收离屏缓存。
    pub fn on_lifecycle(&mut self, event: LifecycleEvent, now: Instant) -> CoreDelta;
}
```

### 4.3 增量变更标记 `CoreDelta`（拒绝全量重绘与全量克隆）
```rust
bitflags::bitflags! {
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub struct CoreDelta: u32 {
        const AUTH          = 1 << 0;
        const CONNECTION    = 1 << 1;
        const CHAT_LIST     = 1 << 2;
        const ACTIVE_CHAT   = 1 << 3;
        const TIMELINE      = 1 << 4; // 当前消息窗口变化
        const COMPOSER      = 1 << 5; // 草稿/回复/编辑/补全变化
        const MEDIA_READY   = 1 << 6; // 可见图片/缩略图/动图帧就绪
        const CHAT_INFO     = 1 << 7;
        const OVERLAY       = 1 << 8; // 快速切换/搜索/贴纸/附件/代理/即时阅读/弹窗
        const NOTICE        = 1 << 9; // 顶部状态或错误提示
        const SETTINGS      = 1 << 10;
    }
}
```
- **TUI**：`!delta.is_empty()` 即触发一次 Ratatui `render`。
- **`teleaf-nsh`**：仅对置位的 bit 递增对应 Signal 版本号（例如 `TIMELINE` 置位只刷新时间线 `List`，不重算左侧会话列表与输入框）。

### 4.4 `TdWorker` 双加载模式与唤醒集成
- **桌面三端（`feature = "tdlib-dynamic"`，默认）**：沿用现有 `libloading` 加载 `libtdjson.{dylib,so}` / `tdjson.dll`。
- **iOS（`feature = "tdlib-static"`）**：直接通过 `unsafe extern "C"` 链接编译进 App 的静态 `tdjson` 符号（`td_create_client_id` / `td_send` / `td_receive` / `td_execute`），无 `dlopen`。
- **事件唤醒**：`TdWorker` 接收线程每次成功 `tx.send(TdEvent)` 后立即调用 `host.waker().wake()`，彻底摆脱固定 100ms 轮询延迟。

### 4.5 数据目录防双开锁
桌面端 TUI 与 Native Shell 默认复用 `tg-tui` 数据目录可免重复登录，但 TDLib SQLite 数据库不支持双进程同时写入。在 `teleaf-core` 启动初始化 TDLib 前，必须对 `<data_dir>/teleaf.lock` 加非阻塞排他文件锁；冲突时明确提示“已有另一个 Teleaf 实例正在使用此账号目录（可设置 `TG_DATA_DIR` 使用独立目录）”，严禁损坏数据库。

---

## 5. `teleaf-nsh`（Pure Rust Native Shell）前端设计

### 5.1 为什么坚持 Pure Rust 模式
- 零 QuickJS 运行时开销（省下 JS 堆、字节码与桥接对象拷贝）。
- 直接借用 `CoreState` 中的只读投影结构（`Chat`、`Message`、`MessageInfo`、`TextEntity`、`Reaction`、`ForumTopic`、`PollInfo`），不需要 JSON 序列化/反序列化跨语言传递。
- 与 `teleaf-core` 同属一个 Cargo Workspace，类型检查一次编译通过。

### 5.2 响应式多端布局策略（一套 Rust 代码覆盖 5 端）

| 断点 | 目标形态 | 布局结构 | 交互规范 |
| --- | --- | --- | --- |
| **宽屏（≥1080dp）** | macOS / Windows / Linux 桌面 | 三栏自适应：`会话列表 (280–340dp)` \| `主聊天区` \| `可选右侧详情栏 (320dp)` | 完整快捷键（`Ctrl/Cmd+K`、`Ctrl/Cmd+F`、`Esc` 等）、鼠标悬停操作、右键上下文菜单、拖放文件发送 |
| **中屏（640–1080dp）** | 桌面窄窗 / iPad 分屏 | 两栏：`会话列表` \| `主聊天区`，会话详情/贴纸/搜索以浮层或侧抽屉打开 | 同桌面交互，自动隐藏次要按钮文案保密度 |
| **窄屏（<640dp）** | iOS / Android 手机 | 单栏导航栈：`会话列表页` ↔ `聊天页` ↔ `详情/话题/设置页`；底部安全区 + `KeyboardAvoidingView` | 触摸优先：长按消息出操作表（回复/复制/回应/转发/多选/删除）、左/右滑返回、系统相册与文件选择器 |

### 5.3 核心视图与内存安全设计
1. **虚拟化聊天时间线（最关键组件）**
   - 使用 `nsh` 的 `List` 组件（启用视口裁剪 + 动态行高测量 + 顶部翻页锚定 `maintainVisibleContentPosition` / `onLoadMoreAtStart`）。
   - 数据源直接映射 `CoreState.store.active_messages()`（最多 500 条），向上滚到阈值派发 `Command::LoadOlderHistory`，向下滚到阈值派发 `Command::LoadNewerHistory`。
   - 仅将当前可见行 ID 列表通过 `Command::ReportVisibleMessages(ids)` 回传给 Core，复用现有的 300ms 视口稳定期标已读、可见媒体按需下载和可见动图槽位分配。
2. **媒体与图片渲染**
   - 仅可见消息的图片单元格挂载图像视图；离开视口立即取消未完成解码并释放原生图片句柄。
   - 点击图片进入全屏 `MediaViewer`（支持缩放、平移、相册左右切换、另存为）；关闭预览立即触发 `CoreEngine` 释放大图解码缓存。
   - **移动端动图与视频**：GIF/静态 WebP 走 `teleaf-core` 的纯 Rust 有界解码；TGS/WebM/MP4 在第一期显示缩略图 + 外部/系统播放器打开，后续按独立内存预算渐进补齐内联播放。
3. **富文本、引用与表情回应**
   - 直接消费 `MessageInfo.entities`（`Bold`/`Italic`/`Code`/`Pre`/`Strike`/`Spoiler`/`Url`/`Mention`），点击链接或 `@mention` 直接走 `Command::OpenLink` / `Command::OpenMention`；剧透点击切换 `revealed_spoilers`。
   - 消息下方渲染 `Reaction` 胶囊（普通与自定义 emoji），点击派发 `Command::ToggleReaction`。
4. **输入框与草稿**
   - 使用 `nsh` 多行 `TextInput`（自动增高 1–6 行），原生支持中日韩 IME 组合输入与系统剪贴板粘贴（桌面支持粘贴剪贴板图片直接进附件确认页）。
   - 文本变更派发 `Command::EditDraft`，由 `teleaf-core` 统一做 1.5s 防抖与 TDLib 云端草稿同步。

---

## 6. 移动端（iOS / Android）专项工程设计

### 6.1 TDLib 构建与产物管理
扩展 `packaging/tdlib.json` 与 `scripts/install-tdlib.py`，补充移动平台产物及 SHA-256 校验：
- **iOS**：构建/拉取 `tdjson.xcframework`（含 `ios-arm64` 真机与 `ios-arm64_x86_64-simulator` 模拟器静态库 + OpenSSL/zlib 静态依赖），在 `crates/teleaf-core/build.rs` 针对 `target_os = "ios"` 输出 `cargo:rustc-link-lib=static=...`。
- **Android**：提供 `arm64-v8a`（主力真机）与 `x86_64`（模拟器）的 `libtdjson.so` 及 `libc++_shared.so`，打入 `jniLibs/`，运行时由 Android linker 直接加载。

### 6.2 移动端生命周期与低内存收拢
当 iOS `applicationDidEnterBackground` / Android `onStop` 触发时，调用 `CoreEngine::on_lifecycle(LifecycleEvent::Background)`：
1. 立即同步提交当前未落盘草稿；
2. 立即停止全部动图播放器并清空解码帧池；
3. 清空 8 MiB 图片解码缓存并收缩临时容器容量；
4. 暂停非手动触发的缩略图下载。
当系统触发低内存警告（`didReceiveMemoryWarning` / `onTrimMemory`）时，额外将非活跃会话缓存收紧，保住前台不闪退。

### 6.3 离线推送（分期接入）
移动端切后台后 TDLib 长连接会被系统挂起，属于 OS 限制而非框架问题：
- **Phase 4a（先跑通完整前后台聊天体验）**：前台实时同步 + 切回前台快速增量补齐；本地前台通知走原生通知中心。
- **Phase 4b（独立推送里程碑）**：接入 TDLib `registerDevice`（iOS `deviceTokenApplePush` / Android `deviceTokenFirebaseCloudMessaging`），收到静默推送后唤醒处理 `processPushNotification` 并弹本地通知（遵循 Teleaf 既有隐私遮罩与静音规则）。

---

## 7. 内存预算与实测红线（扩展 `MEMORY_BUDGET.md`）

在延续现有内部有界缓存（500 条 / 6 MiB 窗口、8 MiB 图片解码池、128 通知显示、16 暂存草稿）的前提下，为 `teleaf-nsh` 设立明确工程目标（以 release 构建、单账号首次同步结束为口径；需真机实测建基线，不可空口承诺）：

| 平台与形态 | 静置目标 | 普通文字聊天 | 聊天内图片/贴纸 | 打开大图瞬时峰值 | 后台收拢目标 |
| --- | ---: | ---: | ---: | ---: | ---: |
| **TUI（`teleaf`，现有基线）** | 40–70 MiB | 50–90 MiB | 60–110 MiB | 100–160 MiB | — |
| **桌面 Native Shell（macOS/Win/Linux）** | **55–90 MiB** | **70–110 MiB** | **80–140 MiB** | **120–180 MiB** | — |
| **移动 Native Shell（iOS / Android）** | **45–80 MiB** | **60–100 MiB** | **70–120 MiB** | **100–150 MiB** | **< 50 MiB** |

**性能与泄漏红线**：
- 同步完成且无动图播放时，空闲 CPU 平均 < 单核 1%。
- 反复切换会话 50 次、开关大图预览 20 次、打开/关闭弹窗 30 次后，内存须回落至基线附近（重点验证 `nsh` 文本输入框与虚拟列表项销毁时无原生 View 引用泄漏）。

---

## 8. 分阶段实施路线图与验收 Gate

> **执行原则**：按 Phase 严格串行推进；每个 Phase 结束必须全部通过对应的 **Gate** 后才能进入下一个 Phase。

### Phase 0：最小可行性 PoC Gate（1–2 天，不改主干业务代码）
**目标**：在投入数周重构前，先验证 `longbridge/nsh` Pure Rust 在当前环境下对聊天核心能力的真实支撑度。
- **验证清单**：
  1. 在隔离目录（或临时分支 `crates/teleaf-nsh-poc`）跑通 Pure Rust `longbridge/nsh` 的 `cargo run`（macOS）与目标端构建命令。
  2. 构造 500 条动态行高假消息的虚拟 `List`，验证：**向上翻页顶部插入不跳动**（`maintainVisibleContentPosition` / `onLoadMoreAtStart`）、快速滚轮/惯性滑动无明显掉帧。
  3. 验证多行 `TextInput` 的 **中文 IME 组合输入**、Enter 发送 / Shift+Enter 换行、销毁后无内存泄漏。
  4. 验证本地 PNG/JPEG/WebP 加载、缩放展示及离开视口后的内存回收。
  5. 记录空壳 + 500 条假消息 release 构建的实测 physical footprint / RSS。
- **Exit Gate**：上述 5 项实测均无不可绕过的阻塞缺陷（若有 `nsh` 上游缺陷，先记录 workaround 或决定是否切换/修补，再启动 Phase 1）。

---

### Phase 1：Cargo Workspace 化与 `teleaf-core` 零回退抽离
**目标**：彻底拆开 TUI 与业务核心，现有 `teleaf` TUI 保持 100% 行为等价与发布兼容。

- **Step 1.1 — 建立非虚拟 Workspace 与零依赖核心迁徙**
  - 更新根 `Cargo.toml` 增加 `[workspace]`，创建 `crates/teleaf-core/Cargo.toml`。
  - 迁移 `build.rs` 到 `crates/teleaf-core/build.rs`（验证 `TELEAF_APP_API_ID` / `TELEAF_APP_API_HASH` 仍生效）。
  - 迁入 `tdlib.rs`、`store.rs`（含 `rich.rs`/`bots.rs`）、`actions.rs`、`markdown.rs`、`instant_view.rs`、`calendar.rs`、`qr.rs`、`resample.rs`、`demo.rs`、`config.rs`（支持注入 `data_dir`）。
- **Step 1.2 — 抽离 `PlatformHost` 并消除领域模块的 `crossterm` 依赖**
  - 在 `teleaf-core` 定义 `PlatformHost`、`WakeHandle`、`ClipboardPayload`、`NotifyCommand`、`AnimationDecoder`。
  - 改造 `auth.rs`、`proxy.rs`、`attachments.rs`、`stickers.rs`，去除 `crossterm::event::KeyCode`，暴露语义命令方法。
  - 拆分 `notifications.rs`（Core 策略与队列 vs 桌面/TUI 传输）与 `animation.rs`（Core 帧调度 vs 解码器）。
- **Step 1.3 — 拆解上帝对象 `App` 与 10 处 `impl App`**
  - 将 `src/main.rs` 的 `App` 拆为 `teleaf_core::CoreState` + `CoreEngine`（`dispatch(Command)` / `tick(now)` / `next_deadline()`）和 `teleaf::TuiState`。
  - 将 `sync.rs`、`parity.rs`、`operations.rs`、`quick_message.rs`、`menu.rs`、`completion.rs` 从 `impl App` 迁移到 `teleaf-core`。
  - 拆分 `media.rs`：下载与 8 MiB 解码池进 `teleaf-core::media_core`，`ratatui-image` 编码层留根包 `teleaf`。
  - 增加数据目录排他文件锁（`<data_dir>/teleaf.lock`）。
- **Exit Gate（全部必过）**：
  - `cargo fmt --check`
  - `cargo test --workspace --locked`（原 100+ 单测全部通过，`teleaf-core` 独立可测且无任何 `ratatui`/`crossterm` 依赖）
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo build --locked --release` 生成的 `target/release/teleaf` 正常通过：
    - `python3 scripts/test-keyboard-without-mouse-pty.py`
    - `python3 scripts/test-clipboard-pty.py`
    - `python3 scripts/test-chat-pty.py`
    - `python3 scripts/test-mouse-pty.py`
    - `python3 scripts/test-attachments-pty.py`
    - `python3 scripts/test-packaging.py`
  - `python3 scripts/measure-memory.py --binary target/release/teleaf` 确认 TUI 内存基线无退化。

---

### Phase 2：`teleaf-nsh` 核心聊天 MVP（桌面三端先跑通）
**目标**：用 Pure Rust `nsh` 跑通完整日常聊天闭环（先 `--demo`，再真实 TDLib 登录），覆盖 macOS / Windows / Linux。

- **交付内容**：
  1. `bridge.rs`：实现 `WakeHandle` 唤醒 `nsh` 主线程循环 + `next_deadline()` 单次定时器调度 + 按 `CoreDelta` 局部更新 Signal。
  2. 桌面 `PlatformHost` 实现：复用 Windows WinRT 与 Linux D-Bus 通知，**新增 macOS `UNUserNotificationCenter` 原生通知**；接入 `arboard`/DIB 剪贴板与系统文件选择器。
  3. 核心页面（桌面宽/窄屏响应式布局）：
     - 登录 / QR 登录 / 数据库密钥恢复向导（对接 `AuthFlow`）。
     - 左侧会话列表（聊天文件夹切换、置顶 `★`、静音灰标、未读数、`@` 提及角标、草稿/typing 预览、时间）。
     - 右侧虚拟化消息时间线（日期分隔、未读分隔线、置顶横幅、发送者、转发来源、引用块、富文本/剧透/链接、表情回应、媒体缩略图与下载进度条、发送状态/失败重试）。
     - 底部多行输入框（发送、回复、编辑、草稿防抖同步、Emoji/贴纸与附件入口）。
     - 图片大图查看器（缩放、平移、相册翻页、另存为）。
- **Exit Gate**：
  - macOS、Linux、Windows 三端编译运行通过，能使用 `--demo` 与真实账号完成登录、浏览历史、收发文字与图片。
  - 在三端记录首次实测内存基线并写入 `MEMORY_BUDGET.md`（桌面静置与普通聊天满足第 7 节红线，静置 CPU < 1%）。

---

### Phase 3：桌面端全功能对齐（对齐 `DESKTOP_PARITY_PLAN.md`）
**目标**：把 Teleaf 已经接好后端的桌面级功能全部接入 `teleaf-nsh`，使其成为可替代 Telegram Desktop 的主力客户端。

- **交付内容**：
  - 快速切换会话与全局消息搜索（`Ctrl/Cmd+K`）。
  - 会话内搜索 + 共享媒体筛选（全部/图片/文件/链接/语音）+ 跨窗口上下文跳转。
  - 消息多选批量操作（批量复制/转发/删除权限预检确认流）。
  - 会话详情侧栏 / 窄屏抽屉（资料、在线状态、成员数、静音/置顶/归档/标未读/退出/屏蔽）。
  - 话题（Forum Topics）选择器与频道评论串（Discussion Thread）。
  - 贴纸与 GIF 面板（最近/收藏/贴纸包/搜索）、附件队列确认页（多选、压缩开关、剧透开关、说明文字、剪贴板截图粘贴）。
  - Bot 内联键盘、投票弹窗、Instant View 即时阅读器、链接/提及选择器。
  - 设置页（主题、通知开关、代理管理 SOCKS5/HTTP/MTProto 测速、存储占用统计与 `optimizeStorage` 清理）。
- **Exit Gate**：
  - 覆盖所有核心命令流的 `teleaf-core` 集成测试通过；
  - 连续高强度操作（切会话 50 次 / 开关预览 20 次 / 搜索跳转 20 次）后内存回落、无明显增长趋势。

---

### Phase 4：iOS / Android 移动端落地
**目标**：把同一套 `teleaf-nsh` UI 与 `teleaf-core` 跑通真机 iOS 与 Android。

- **Step 4.1 — TDLib 移动端产物与链接**
  - 补齐 `packaging/tdlib.json` 与构建脚本的 `ios-xcframework`、`android-arm64-v8a`、`android-x86_64`。
  - 验证 `teleaf-core` 的 `tdlib-static`（iOS）与动态 `.so`（Android）在真机完成 TDLib 初始化与登录同步。
- **Step 4.2 — 移动端 `PlatformHost` 与交互适配**
  - 注入 App 沙盒 `data_dir`；接入系统剪贴板、系统相册/文件选择器、系统分享/打开文件与链接、前台本地通知。
  - 窄屏导航栈（列表 ↔ 聊天 ↔ 详情/设置）、`KeyboardAvoidingView`、底部安全区、长按消息操作表（ActionSheet）、手势返回。
  - 接入前后台切换与低内存警告钩子（`LifecycleEvent::Background` / `LowMemory`）。
- **Step 4.3 — 后台离线推送（独立子阶段）**
  - 接入 APNs / FCM 与 TDLib `registerDevice` / `processPushNotification`，支持点击通知直达目标会话。
- **Exit Gate**：
  - iOS 真机与 Android 真机完成登录、长聊天滚动、图片收发、切后台恢复测试；
  - 真机实测前台与后台内存达到第 7 节预算目标。

---

### Phase 5：CI、打包与多渠道发布整合
- **保留原有 `teleaf`（TUI）发布契约（严格遵守 `AGENTS.md`）**：
  - 稳定版继续同步 `YoisakiKnd/teleaf` Release、`YoisakiKnd/scoop-bucket`（`bucket/teleaf.json`）、`YoisakiKnd/homebrew-tap`（`Formula/teleaf.rb`）；不主动改动 `Mythos-404/eimer`；保持 `tap_migrations.json` 与 `MIT` 许可证元数据。
- **新增 `teleaf-nsh` 打包矩阵**：
  - macOS（`.app`/`.dmg`，签名/公证）、Windows（便携 `.zip` / 安装包，附带 `tdjson.dll` 及第三方许可证）、Linux（AppImage / tarball）、iOS（Xcode 归档 / TestFlight）、Android（APK / AAB）。
  - 所有含内置 TDLib 的发行包必须随附 `packaging/licenses/` 第三方运行库许可证。

---

## 9. 给执行 Agent（`pi` / `gpt-6.3-astra high`）的操作守则

在将本方案交给 `pi` 分阶段执行时，请遵守以下工程纪律：

1. **严格按 Phase 顺序执行，禁止跳步**：先过 Phase 0（PoC），再做 Phase 1（`teleaf-core` 抽离并跑全现有 Gate），再写 Phase 2–4。绝不在 `App` 尚未解耦时直接往 `src/main.rs` 里堆第二套前端代码。
2. **小步提交、每步自证**：每个 Sub-step 完成后立即运行 `cargo fmt --check`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets -- -D warnings`；涉及 TUI 改动时必须补跑 PTY 回归。
3. **死守边界与零复制**：
   - `teleaf-core` 绝不引入 `ratatui` / `crossterm` / `nsh-*` 依赖。
   - `teleaf-nsh` 绝不复制完整会话列表或消息历史到独立 Vec 副本，绝不新增周期轮询 timer。
4. **凭据与数据安全**：不提交 `TELEAF_APP_API_ID` / `TELEAF_APP_API_HASH`、不把手机号/验证码/密码/消息正文打入日志、不改动用户真实账号目录。
5. **实测优先于猜测**：每完成一个阶段，实际测量并记录内存（physical footprint / RSS）和空闲 CPU，用数据验证是否守住预算，而不是仅凭代码推理下结论。
