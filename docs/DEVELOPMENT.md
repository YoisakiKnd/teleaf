# 开发指南

[返回 README](../README.md) · [发布流程](../RELEASING.md) · [内存预算](../MEMORY_BUDGET.md)

## 环境

需要 Rust 工具链和 Python 3.9+。macOS 打包继续用 `install_name_tool` 和 `codesign` 处理运行库和主程序。Linux 通知测试通过 `dbus-daemon` 创建独立总线，使用合成通知。

## 从源码运行

工作区由根目录的终端版 `teleaf`、共享业务层 `crates/teleaf-core` 和原生前端 `crates/teleaf-nsh` 组成。普通 Cargo 命令默认只构建终端和核心，不要求 GTK。桌面版使用 `cargo run --locked --release -p teleaf-nsh -- --demo` 离线体验，去掉 `--demo` 后使用 TDLib。Linux 构建桌面版需 GTK 4.14+ 开发文件和 pkg-config。完整检查使用 `cargo test --locked --workspace`。详见[原生前端指南](../crates/teleaf-nsh/README.md)。

需 Rust 工具链和 Python 3.9+。macOS 源码版的预编译 TDLib 仍依赖 Homebrew OpenSSL；发布包则已将其随附。

```sh
# 仅 macOS 源码运行需要这一步
brew install openssl@3
# macOS / Linux；Windows 使用 python scripts/install-tdlib.py
python3 scripts/install-tdlib.py
cargo run --release
```

下载脚本支持 macOS/Linux/Windows 的 x64 和 ARM64，固定 TDLib 1.8.61 并校验 SHA-256，只安装动态运行库，不解压头文件和静态库。Linux 源码版还需系统提供 TDLib 所依赖的 libc++/OpenSSL 等运行库；Ubuntu 24.04 可安装 `libc++1-18 libc++abi1-18 libssl3t64`。已有 `sh scripts/install-tdlib.sh` 命令仍可使用。自备 TDLib 可以设置 `TDLIB_PATH`。

自动发布、Homebrew 配方和 Scoop 清单生成方式见 [RELEASING.md](../RELEASING.md)。

## 源码版登录

未内置项目 API 凭据的源码构建会显示手动设置页。可以在 [Telegram API 页面](https://my.telegram.org/apps) 创建自己的 Desktop 应用，填写 API ID / Hash；已有账号配置继续有效。项目凭据的构建方式和优先级见 [发布指南](../RELEASING.md#项目-api-凭据)。不要提交凭据或账号数据。

macOS 构建只生成主程序。发行包将主程序、TDLib 与它的动态依赖、许可证和文档放在同一套目录中。

## TDLib

安装脚本借鉴 [`tgt`](https://github.com/FedericoBruzzone/tgt) 的预编译库分发方式，使用 [`tdlib-rs` v1.4.0](https://github.com/FedericoBruzzone/tdlib-rs/releases/tag/v1.4.0) 的 TDLib 1.8.61，支持 macOS arm64/x86_64，并检查固定 SHA-256。库下载到 `target/tdlib/`；`cargo clean` 后需重新安装。

源码下载脚本使用的 macOS TDLib 依赖 Homebrew 的 `openssl@3`；Teleaf Release 包已随附运行库。若启动提示缺少 `libssl.3.dylib` 或 `libcrypto.3.dylib`，运行 `brew install openssl@3`。自备库可以按 [官方构建说明](https://tdlib.github.io/td/build.html)安装 TDLib，再设置 `TDLIB_PATH`。加载顺序：显式的 `TDLIB_PATH`、可执行文件旁的 `tdlib/`、项目的 `target/tdlib/`、系统库。版本与实际路径在设置页显示。

现代和旧版启动参数都关闭私密聊天并设置存储优化。现代运行库也在打开数据库前收到 `use_storage_optimizer` 选项，授权就绪后设置 `disable_top_chats=true` 停用常用会话统计。

旧版库（如 TDLib 1.8.0）可能触发 `406 UPDATE_APP_TO_LOGIN`。预编译库能加载不代表服务端一定接受账号登录，需要真实账号验证。

## 本地检查

```sh
cargo fmt --check
cargo test --offline
python3 scripts/test-packaging.py
cargo clippy --offline --all-targets -- -D warnings
cargo build --offline
python3 scripts/test-mouse-pty.py
python3 scripts/test-keyboard-without-mouse-pty.py
python3 scripts/test-login-recovery-pty.py
python3 scripts/test-chat-pty.py
python3 scripts/test-quick-messages-pty.py
python3 scripts/test-kitty-pty.py
python3 scripts/test-attachments-pty.py
python3 scripts/test-terminal-profiles-pty.py
python3 scripts/test-sixel-pty.py
```

测试涵盖配置保存、密钥迁移和权限、登录与粘贴、消息操作、中文/emoji 换行、媒体回退，以及各页面在不同窗口尺寸下的渲染。页面文本预览会写入 `target/ui-previews/`。鼠标回归测试覆盖面板滚动、历史阅读锚点、草稿恢复、Unicode 光标、弹窗隔离及确认按钮防误触，以及跨消息选择、双击替换、拖动滚动条、缩放/平移、图片解码缓存和快速缩放队列。PTY 检查用于 macOS/Linux，会启动独立临时数据目录，不读取现有登录会话；验证真实终端输入解析、鼠标开关、静置和鼠标移动无输出，以及正常退出。`test-keyboard-without-mouse-pty.py` 额外检查关闭鼠标后的登录输入、遮挡显示、聊天输入以及设置页 Tab / Shift+Tab / Enter 操作。

可导出离线夹具的实际字符、颜色和字宽，生成 32 个页面 × 4 个窗口尺寸的 SVG / HTML 预览；此导出代码仅编入测试，不进入客户端：

```sh
NO_COLOR= TERM=xterm-256color COLORTERM=truecolor TG_UI_PREVIEW=1 cargo test all_pages_render_on_wide_and_small_terminals
python3 scripts/render-ui-previews.py target/ui-previews
```

用浏览器打开 `target/ui-previews/index.html`，可切换页面和尺寸。设置 `TG_THEME=light` 可重新生成浅色版本。预览使用合成数据，不代表真实终端的字体、图片协议或 GPU 显示效果。

恢复登录 PTY 测试使用 TDLib 创建真正加密的临时数据库，检查正确密钥、错误密钥、缺少配置、鼠标确认重新登录、旧数据库和文件不变、旧配置备份及重启后目录保持；需要先安装 TDLib。测试不填写真实手机号或验证码。

可以先在离线演示中检查鼠标和页面，无需 API 凭据、TDLib 或账号配置：

```sh
cargo run -- --demo
```

演示包含工作、朋友、归档分组、图片和贴纸；演示消息不会发送到 Telegram。`test-chat-pty.py` 通过真实终端输入解析检查分组/会话点击、聊天内图片回退、放大预览、回复、操作菜单和发送按钮，以及鼠标报告模式、滚轮和静置无重绘。它使用离线数据，不代表真实账号已经完成服务端验证。

`test-quick-messages-pty.py` 在 110×40 和 80×24 的离线终端中检查 `S` / `D`、消息菜单、收藏夹 ID 复用和未发送草稿保留。单元测试还覆盖右键菜单点击、图片/文件/贴纸复制请求、权限差异、过期结果、取消、空结果及收藏夹发送失败。这些检查不向真实 Telegram 账号发送消息；实际账号的收藏与复读仍需手动验证。

`test-kitty-pty.py` 模拟 Ghostty 的图片能力与字体尺寸响应，检查原生图片、高清版本、画布预算、同步帧边界，以及缩放/平移和返回聊天后的输出静止。它验证输出字节流，不验证 Ghostty 的实际 GPU 画面；清晰度和闪烁仍需在真实终端查看。演示的大图现在提供独立的 1280×640 版本供检查。

`test-attachments-pty.py` 检查附件入口、多路径暂存、说明、F8 成组提交、取消、贴纸点击、贴纸包切换和搜索；`test-terminal-profiles-pty.py` 检查 Kitty/Sixel/iTerm2/字符协议输出、dumb 回退与关闭同步输出。均使用独立离线数据，不会给真实账号发送消息。

`test-clipboard-pty.py` 检查 F7、附件粘贴入口、SSH 回退、取消和静置零输出；不读取系统剪贴板。Rust 测试检查剪贴板 PNG 暂存、取消/移除清理、确认后源文件保留、回复/草稿及过期结果；macOS 另外使用私有剪贴板验证 PNG、TIFF、文件列表和文字，不修改用户剪贴板。Windows 和 Wayland/X11 的真实桌面剪贴板仍需对应平台实测。

运行 `cargo test --locked -p teleaf-core --lib -- sync::recovery::tests` 验证异常退出恢复。测试使用临时账号目录和模拟 TDLib，父进程在首份加密快照写完、下一次编辑尚未写入时强制终止子进程，检查重启后只手动恢复已提交的快照。另测未确认提交、错误账号及密钥、损坏文件、并发退出登录、草稿冲突和缓存预算。该测试不模拟断电，也不连接 Telegram。

运行 `cargo test --locked -p teleaf-core --lib -- sync::tests::wake` 验证休眠与重连处理。离线测试模拟前后台切换、历史请求迟到、跨批积压的消息更新、限流、草稿冲突和已读位置变化。真实账号验收需另测系统休眠与唤醒、切换网络、代理失效和恢复：检查原话题与阅读位置、其他设备更新的草稿和已读位置，确认没有自动重发消息。大间隔应可从补读边界继续翻页，即使最后一条消息已经先于历史到达。

真实账号登录、多设备草稿同步、服务端功能兼容性和性能目标仍需在目标终端实测。后续功能见 [计划](../PLAN.md)。

### Windows 原生回归验证

GitHub Actions 的 `windows-input` 作业运行 Windows 单元测试、Clippy 和 ConPTY 输入测试。开发者可在 Windows 上执行：

```powershell
cargo build --locked
python -m pip install pywinpty==3.0.5 pyte==0.8.2
python -X utf8 scripts/test-windows-terminal.py
```

pywinpty / pyte 只用于测试，不是 Teleaf 的运行依赖。测试使用临时数据和离线演示，覆盖登录输入遮挡、设置键盘焦点、关闭鼠标后的输入、F6、窗口调整与 Ctrl+Q 退出；不填写真实手机号或验证码。ConPTY 不等同于 Windows Terminal 的 GPU 显示验证。Sixel 协议和光标位置另有 Rust 单元测试及 Unix PTY 检查；图片输出后恢复后续文字位置，不增加周期刷新。

GitHub 的一次性 Windows CI 环境另外写入合成剪贴板样本，检查 `CF_DIB` 截图、损坏 PNG 的位图回退、F7 / 传递到程序的 Ctrl+V、关闭鼠标后粘贴、取消暂存清理、损坏或超大位图，以及多行文字。普通本地运行跳过这部分，不修改用户剪贴板。位图颜色、方向、行填充、调色板和掩码另有跨平台 Rust 解码回归。

Windows 默认使用 WinRT。其他平台优先走 OSC，写入主线程的终端后端。焦点上报随 TUI 启用和恢复，焦点变化本身不会刷新画面。Rust 测试覆盖通道选择、通知字节、透传、焦点撤回和 stdin 钩子。PTY 检查聚焦和失焦下的空闲输出。原生和自定义通道使用按需后台线程。

Windows 通知测试使用随机独立 AUMID，注册当前用户元数据并读取注册值，验证首次 `Setting` 返回 `0x80070490` 时允许后续 `Show`；测试结束删除自己的注册项。CI 使用合成消息、抑制弹窗，检查第一条 `Show` 后设置查询成功，并验证 `Remove`；普通本地单元测试不发送通知。实际桌面横幅和声音仍使用 `--test-notification` 验收。

快捷方式测试同时检查 STA 注册、释放对象后切换到 MTA，以及多次退出/重启 WinRT。通知工厂由当前工作线程持有，退出前释放，不使用生成的全局工厂缓存；COM 关闭可能使缓存指针失效，参见 [Microsoft 对工厂缓存生命周期的说明](https://devblogs.microsoft.com/oldnewthing/20211105-00/?p=105878)。这保留空闲线程退出和低占用设计。

## 媒体管线与性能验证

大于解码缓存预算的非交错 8 位 RGB/RGBA PNG 可按扫描行读取，先裁剪再滤波，不分配整张原图。带 EXIF 的 PNG、动画及高位深图片保留原解码路径。测试比较逐像素结果，并验证取消或文件截断后不缓存半成品。离线对照参数和结果见 [内存预算](../MEMORY_BUDGET.md)。

桌面端独立构建不启用 `terminal-ffmpeg`。即使工作区同时构建终端、Cargo 合并了特性，也不能从原生端查找或启动 FFmpeg。可在 PATH 最前放记录调用的测试替身，再运行 `cargo test --locked --workspace --lib -- animation_native webm_inline tgs_inline native_mp4`，应无调用记录。无界面测试验证控件生命周期、播放器命令和权限，不能证明系统实际使用了硬件解码。实机验收：

- 使用 GIF、动画 WebP、APNG、H.264 MP4 和 VP9 WebM，分别检查时间线、贴纸面板与查看器。透明 WebM 应保留透明度而非黑底；损坏的透明流不能作为不透明视频重试。检查失焦、翻页、重新遮罩、替换文件后旧画面是否消失。文件扩展名也要单独测试：macOS 27.0.1 的 AVFoundation 可读取本地 H.264 MP4 的首帧，但相同文件改名为 .dat 后及 VP9 WebM 样本均无法用 AVFoundation 打开；VP9 贴纸由内建解码器处理。
- 使用真实账号已下载的 Ogg/Opus 语音，检查播放、暂停、跳转、切换和已听状态。解码失败时不得自动启动外部程序，禁止保存的消息不提供外部打开。系统报告支持 MIME 不等于真实文件能播放。

解码缓存最多 2 张、总计 8 MiB。RGB、灰度等 8 位图片保留紧凑像素格式；高位深图片按预算转换。图片线程空闲 30 秒后清空解码缓存。原生图片不再一律压到 1024 像素：能放进预算的源图保留细节；大图先按缩放位置裁取原图区域，再缩小并缓存，避免先缩小整图后放大导致细节丢失。字符回退仍按 768 像素最长边及每格两个实际像素处理，避免按字体大小生成无用的大位图。

图片缩放按行执行 Triangle 抗锯齿，不再分配整张浮点中间图；放大/平移直接借用原图区域，不复制完整裁剪图。连续读取每行像素，RGB/灰度等常见格式只分派一次处理方式，减少每个像素的分支判断。加载新源图前先按预算释放旧解码缓存，减少两份源图同时驻留；终端编码缓存按实际适应后的画布估算。RGBA8 的缩小、放大、透明通道和区域裁剪均与 `image` 库 Triangle 输出做逐像素对照。预览源文件最多 32 MiB、1600 万像素、单边 32768 像素，超过限制可用外部程序打开。源文件解码仍需临时内存，缓存预算不等于整个加载过程的内存上限。

编码缓存以 12 份、12 MiB 估算容量为淘汰目标，优先淘汰离屏图片；当前可见图片和等待新视图时的上一帧保持在缓存中，避免容量不足时反复消失和加载。大图关闭时释放其解码和编码缓存，时间线缩略图继续可用。切换会话后按新视口收缩离屏编码，空闲 60 秒也执行一次相同的收缩。Kitty 缓存与待处理图片共使用最多 32 个标识，标识只有在对应帧释放后才能复用。任务和结果队列各最多 2 份。图片区域最大 160 列 × 60 行；原生协议聊天预览每边最多 960 像素，大图每边最多 2048 像素，总画布最多 150 万像素。高 DPI 下区域可能缩小，完整原图仍可用外部程序打开。

后台合并同一图片的待处理视图，快速拖动和缩放只处理最新视图；全屏预览时停止处理被遮住的聊天内图片。渲染采用同步输出协议，每帧完整后提交，避免 Ghostty 提前显示半帧；参见 [Ghostty 官方说明](https://ghostty.org/docs/help/synchronized-output)。文件下载进度和无关文件更新不再触发图片重绘。

图片、贴纸只自动下载当前屏幕可见的预览，自动下载最多同时进行 4 个；下载失败后停止自动重试，点击图片可手动重试。文件下载仍由用户操作触发。常见终端通过 Kitty、Sixel 或 iTerm2 协议显示图片，其他终端回退到字符预览。图片处理在后台进行，预览缓存、消息窗口和队列均有容量上限；界面仅在发生变化时重绘。

聊天顶部显示当前群/会话名称，长标题给操作按钮预留空间；窄窗口把部分操作收进更多菜单。消息显示成员姓名，匿名管理员和频道身份使用对应群/频道名称及署名。仅补查当前消息窗口中的缺失发送者，不加载完整群成员列表；姓名缓存最多 1024 项，搜索结果最多保留 100 条，TDLib 更新队列最多 64 条并通过背压保留更新顺序。

真实 TDLib 会话使用独立的发送线程，在 128 项请求队列上阻塞等待；只有一个接收线程调用 `td_receive`，按序发布更新。发送不必等待接收超时。正常结束会话时先按顺序提交已入队请求，再发 `close`，最多等 2 秒确认；这不保证云端已经收到请求。异常丢弃会话不继续发送积压请求，TDLib 主动关闭也会唤醒并停止发送线程。演示模式不启动这两个线程。

日常使用推荐优化构建（首次编译较慢）：

```sh
cargo run --release
```

可重复测量离线图片场景，或只读查看一个已运行的进程：

```sh
python3 scripts/measure-memory.py --binary target/release/teleaf
# Kitty 协议、高 DPI 字符尺寸、4000×3000 合成大图、反复缩放/平移
python3 scripts/measure-memory.py --binary target/release/teleaf --protocol kitty --cell-size 20x40 --large-image
python3 scripts/measure-memory.py --pid 进程号
```

macOS 输出物理内存 footprint 和启动以来的峰值；Linux 输出 RSS 和峰值 RSS，两者统计口径不同。离线场景使用独立临时目录，不加载账号。已登录实例还包含 TDLib 的同步状态和缓存，不能用离线结果代表账号总占用；缓存预算也不代表进程总内存上限。

### 重复操作与静置采样

`psutil` 只安装到测试用 Python 环境，不是客户端依赖。下列命令分别运行隔离的 Unix 终端演示、NSH 无界面组件测试，以及对一个已有进程的 24 小时只读观测。Windows 使用最后一种方式，替换示例 PID。

```sh
python3 -m pip install psutil==7.2.2
cargo build --release --locked -p teleaf
python3 scripts/measure-stability.py --cycles 150 --seconds 90 > demo.jsonl
TELEAF_SOAK_CYCLES=2000 cargo test --release --locked -p teleaf-nsh --lib repeated_media_session -- --nocapture
python3 scripts/measure-stability.py --pid 12345 --interval 60 --seconds 86400 > idle.jsonl
```

终端每轮打开图片、缩放、关闭，每十轮及最后一轮打开搜索和附件面板、切换焦点与聊天，最后静置并核对正常退出和临时文件清理。NSH 在同一窗口和引擎内重复预览、切换聊天与前后台，检查后台帧、头像缓存、截止时间、挂载节点数及返回群聊后的空闲 tick。不要把累计布局工作量当作存活节点数。

`--pid` 不读取消息、注入操作或关闭进程，输出 RSS、累计 CPU 秒、两次采样间的单核 CPU 百分比、线程、Unix 文件描述符或 Windows 句柄。macOS 离线终端场景另测 physical footprint。比较相同负载和相同测量口径，区分首次预热、持续增长、回到空闲后的回落；实际登录同步、播放器与系统休眠仍需分别验收。

### 图片优化历史对照

上一轮逐行缩放优化（解码 12 MiB、编码 16 MiB 预算）在 2026-10-03 的 macOS ARM64、release 构建、180×44 字符窗口、20×40 字符像素、Kitty 协议输出的离线场景中，用同一张 4000×3000 RGB PNG 对照优化前后：

| 场景 | 优化前峰值 footprint | 逐行缩放后峰值 footprint |
| --- | ---: | ---: |
| 打开大图 | 157.7 MiB | 90.2 MiB |
| 反复缩放/平移后 | 195.5 MiB | 97.8 MiB |
| 返回聊天后 | 195.5 MiB | 98.9 MiB |

该场景总峰值约减少 49%，返回聊天时累计 CPU 时间从 0.86 秒降到 0.75 秒。这些是一次隔离演示对照的数据，不含登录账号的 TDLib 占用，也不含 Ghostty 的图片/GPU 内存；协议输出测试不能代替真实终端的画面检查。测量脚本额外输出进程累计 `cpu_seconds`，可在相同操作下比较处理成本，不代表某一帧的加载耗时。

要强制测试字符预览：

```sh
TG_IMAGE_PROTOCOL=halfblocks cargo run
```


## 项目记录

- [功能路线](../PLAN.md)
- [内存预算与实测记录](../MEMORY_BUDGET.md)
- [历史界面评审](../FRONTEND_REVIEW.md)

运行时性能目标、协议测试和真实桌面的验证范围分别记录，离线演示占用不能代表已登录账号的总内存。
