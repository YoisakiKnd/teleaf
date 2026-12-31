# Teleaf 安装与发布

仓库名为 **teleaf**。自 `v0.5.0` 起，**`teleaf` 代表基于 NSH 的原生桌面图形客户端**（安装包 `teleaf-<版本>-*`，可执行文件 `Teleaf.app` / `teleaf` / `teleaf.exe`），**终端 TUI 版本独立为 `teleaf-tui`**（安装包 `teleaf-tui-<版本>-*`，可执行文件 `teleaf-tui` / `teleaf-tui.exe`）；账号数据目录保留 `tg-tui`，兼容已有登录。

## 发布流程

### 原生桌面版（`teleaf`）与终端版（`teleaf-tui`）

标签触发的 **Release packages** 同时调用 **Native desktop release** 构建原生桌面版（`teleaf-*`）并在矩阵任务中构建终端版（`teleaf-tui-*`）。两组各五个平台的产物全部成功后，核验运行库、凭据、SHA-256 与版本，连同自动生成的 `teleaf.rb`、`teleaf-cask.rb`、`teleaf-tui.rb`、`teleaf.json`、`teleaf-tui.json` 发布到同一个 Release。发布前同步三个 Cargo 包版本、`Cargo.lock` 与 `nsh.json`，在 `CHANGELOG.md` 新建对应版本章节作为发布说明。

**公测版先验证后打标签**：在 main 上手动运行 **Release packages**，将 `prerelease` 填为与 Cargo 版本匹配且尚不存在的预发布标签，例如 `v0.5.0-beta.2`。与标签构建一样，两个前端都使用项目应用凭据。所有平台通过校验后才创建标签和 GitHub Pre-release。留空只生成 Actions artifacts。此入口不能发布稳定版。

### 原生桌面预演（不发布）

手动运行 **Native desktop release**（`native-preview.yml`），在 Linux、macOS（各 x64 / ARM64）和 Windows x64 原生构建机上测试并打包图形版。仅上传 Actions artifacts，不打标签、不使用项目 API Secrets、不更新稳定版、Homebrew 或 Scoop。版本读取自 `crates/teleaf-nsh/Cargo.toml`，并与 `nsh.json` 保持一致。图形版归档使用 `teleaf-` 前缀，终端 TUI 发布包使用 `teleaf-tui-` 前缀。

本机先运行 `cargo build --locked --release -p teleaf-nsh`，再运行 `python3 scripts/package-release.py --native --binary target/release/teleaf-nsh --version <版本> --output target/native-preview`（Windows 添加 .exe）。保留完整目录并核对 .sha256。运行包内程序的 `teleaf --check` 验证 TDLib 路径和版本，再用 `teleaf --demo` 进行离线操作。macOS 包为 `Teleaf.app`，执行文件在 `Contents/MacOS/teleaf`。

Linux 预演会从压缩包解出程序，在独立 Xvfb 中启动 i3，检查整屏、左右分屏、上下再分屏和恢复。正式发布前仍需检查 Wayland 平铺、真实账号登录与收发、各平台通知、签名和运行库许可。通过预演不等同于正式发布；以下稳定版同步要求照常适用。

### 项目 API 凭据

在 Telegram 为 **Teleaf** 注册一个自己的应用，由发布者提供 API ID / Hash，使用安装包的用户无需逐个创建应用。在主仓库 **Settings → Secrets and variables → Actions → New repository secret** 设置：

- `TELEAF_APP_API_ID`：应用的正整数 API ID。
- `TELEAF_APP_API_HASH`：配套的 32 位十六进制 API Hash。

五个平台的 Release 工作流会将这组凭据编译进安装包。标签发布时必须配置两项 Secrets，缺少任意一项会在构建前停止，以免发行仍要求用户注册应用的安装包；手动打包验证和源码构建允许不配置。首次运行自动生成本地配置并进入登录，用户仍需本人手机号、验证码和两步验证密码。Secrets 避免在源码中明文提交，但随客户端分发的应用凭据可从二进制提取，不应当作账号密码、Bot Token 或登录会话使用。

源码构建可在构建环境设置同名变量；无项目凭据时保留手动表单。只填写一个变量或格式错误会使构建失败，错误信息不包含实际凭据。运行时读取优先级为：已有 `config.json` → `TG_API_ID` / `TG_API_HASH` → 安装包项目凭据；每组必须来自同一来源，不混用 ID / Hash。已有账号升级后继续使用已保存的凭据和数据库密钥。

Telegram 官网注册错误仍需在官网解决；已有应用无需再次创建。不能使用官方代码中的受限示例凭据代替 Teleaf 自己的应用。参见 [创建应用](https://core.telegram.org/api/obtaining_api_id) 和 [API 条款](https://core.telegram.org/api/terms)。

### 打包与同步

1. 使用 `YoisakiKnd/teleaf` 仓库，将当前源码连同 `.github/`、`packaging/` 和 `scripts/` 推送到默认分支。`target/`、本地账号数据和 `.env` 不提交。
2. 在 Actions 页面手动运行 **Release packages**，留空 `prerelease`，先检查五个平台能否构建和加载 TDLib，不发布 Release 或修改包清单。
3. 确认 `Cargo.toml` 的版本后，推送对应标签，例如 `v0.1.6`。标签必须与 Cargo 版本完全一致。
4. 标签触发构建、运行库打包和加载检查；全部成功后创建 GitHub Release，发布原生桌面版（`teleaf-*`）与终端版（`teleaf-tui-*`）各平台压缩包、macOS `.dmg`、`SHA256SUMS`、Homebrew 配方/Cask（`teleaf.rb`、`teleaf-cask.rb`、`teleaf-tui.rb`）和 Scoop 清单（`teleaf.json`、`teleaf-tui.json`）。
5. [homebrew-tap](https://github.com/YoisakiKnd/homebrew-tap) 每小时读取主仓库最新稳定 Release，核对各平台的 URL、`SHA256SUMS`、GitHub 资产摘要、版本和 MIT 元数据，将随包配方同步为 `Formula/teleaf.rb`、`Casks/teleaf.rb`（原生桌面版）与 `Formula/teleaf-tui.rb`（终端版）；更新后在 macOS / Linux、ARM64 / x64 上运行 Homebrew 安装和测试。[scoop-bucket](https://github.com/YoisakiKnd/scoop-bucket) 同样每小时核验两个 Windows 安装包并同步 Release 附带的 `bucket/teleaf.json` 与 `bucket/teleaf-tui.json`。主仓库不再保留有效配方，也不再由发布任务写回 `Formula/`；保留 `tap_migrations.json` 供旧 tap 用户迁移。

主仓库、Homebrew tap 和 Scoop bucket 分别使用自己的 `GITHUB_TOKEN` 写入本仓库，无需个人访问令牌或跨仓库推送权限。Homebrew 同步工作流另有本仓库 `actions: write` 权限，在机器人提交配方后触发安装验证。默认分支需要允许 Actions 提交清单；如果分支保护拒绝自动推送，可以将已核验的 Release 配方提交到 `homebrew-tap/Formula/teleaf.rb`、Scoop 清单提交到 `scoop-bucket/bucket/teleaf.json`。

GitHub 定时任务可能延迟，长期无活动的公开仓库也可能被停用定时任务。每次稳定发布后应立即同步并确认结果，可在两个分发仓库的 **Actions → Sync Teleaf release → Run workflow** 手动运行。Homebrew 的工作流文件为 `sync-teleaf.yml`，Scoop 为 `sync.yml`。校验失败时保留上一次的配方/清单，不覆盖为未经校验的数据。

带 `-` 的版本标签作为 prerelease 发布，不更新默认分支上的稳定安装清单。包清单和 SHA256SUMS 始终从该次实际构建产物生成，源码中不写虚假的哈希或尚不存在的仓库 URL。

## Scoop 发布约定

2026-10-04 起按用户的新要求，稳定版本只推送主仓库 `YoisakiKnd/teleaf` 并更新 `YoisakiKnd/scoop-bucket` 的 `bucket/teleaf.json`，不再为 `Mythos-404/eimer` 创建或更新 PR。已提交的历史 PR 保留，由维护者自行处理。这项约定同时保存在 `AGENTS.md`。

Scoop 清单必须与该次实际发布的 Windows ZIP 版本、下载地址、SHA-256 和 MIT 许可证一致，核验成功后再同步。

`v0.1.0` 首次收录 PR：[Mythos-404/eimer#1](https://github.com/Mythos-404/eimer/pull/1)。

`v0.1.1` 已发布并同步自有 bucket（提交 `8bbe829`）；eimer 更新 PR：[Mythos-404/eimer#2](https://github.com/Mythos-404/eimer/pull/2)，提交时等待维护者合并。两份清单与 Release 的 `teleaf.json` 相同，Windows ZIP 的 SHA-256 为 `6b390f50c6da83fcc76323add9ea2b3c83eac1d56c82e86a53c9a440b0cb411a`。Homebrew 配方由发布工作流同步（提交 `f4302e0`）。

自有 bucket 自动同步，必要时可手动触发同步工作流；本机 GitHub CLI 可核验清单和同步结果。

项目许可证为 MIT，清单使用 `license: MIT`。第三方运行库保留自己的许可文本。新的发布包自动包含根目录 `LICENSE`；`v0.1.0` 的既有安装包保持原始哈希，MIT 文本作为额外 Release 资产提供。

## 0.1.2 发布验证

2026-10-04 已发布 [v0.1.2](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.1.2)，标签对应 `1b3d1ec`。主仓库原生 CI [37167271185](https://github.com/YoisakiKnd/teleaf/actions/runs/37167271185) 通过：Unix 105 / Windows 106 项单元测试，Windows ConPTY 登录、关闭鼠标后的输入、窗口调整和退出，以及 Clippy 与终端回归。

正式发布 [37167430406](https://github.com/YoisakiKnd/teleaf/actions/runs/37167430406) 五个平台均通过原生构建、测试、运行库加载和打包；发布前运行实际 Linux x64 安装包验证内置 API 凭据能进入手机号页面且保留已有配置。下载后的五份安装包、SHA256SUMS、GitHub 资产摘要及许可证均已核验；实际 macOS ARM 安装包也通过相同登录启动验证。测试未提交真实手机号或验证码。

Homebrew 配方更新至 0.1.2（`bbf5f73`）；自有 Scoop [同步任务 37167698846](https://github.com/YoisakiKnd/scoop-teleaf/actions/runs/37167698846) 成功（`3da39a1`）。两份包清单与 Release 资产一致。Windows ZIP SHA-256：`e8e7e83787ca3481af73ef83bd0ffc284db9853cf6041938f935a3bb2e7ec63d`。按新约定，没有为 eimer 创建或更新 PR。

Windows Terminal 的实际 GPU 图片显示仍需终端实机验证；ConPTY 原生输入和 Sixel 编码/协议测试不能代替该项。

## 0.1.3 发布验证

2026-10-06（北京时间）已发布 [v0.1.3](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.1.3)，标签对应 `3ade5bedda203e221f0cf39b93ab069d9751ada4`。包含发送后保留输入焦点、Windows 原生通知、按需读取剪贴板图片/文件、侧栏箭头、媒体文字回退和搜索/弹窗操作修复，详见 `CHANGELOG.md`。

[主仓库 CI 37349909101](https://github.com/YoisakiKnd/teleaf/actions/runs/37349909101) 与 [标签 CI 37349913624](https://github.com/YoisakiKnd/teleaf/actions/runs/37349913624) 均通过，包含 Linux 终端回归、剪贴板入口和 Windows ConPTY 输入。[正式发布 37349913664](https://github.com/YoisakiKnd/teleaf/actions/runs/37349913664) 五个平台全部通过：Linux 各 124 项、macOS 各 125 项、Windows 126 项单元测试，以及 Clippy、打包检查和 TDLib 运行库加载。macOS 测试使用私有剪贴板验证图片、文件和文字；Windows 覆盖原生通知 XML 与快捷方式标识。

发布前用实际 Linux x64 安装包验证项目凭据能直接进入手机号页面并保留已有配置。下载正式资产后核验五个平台安装包、SHA256SUMS、GitHub 资产摘要、可执行文件、TDLib 和许可证；实际 macOS ARM 安装包也通过相同登录启动验证。测试没有提交真实手机号或验证码。

Homebrew 配方由发布任务同步（`58db450`）；自有 Scoop [同步任务 37350532043](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/37350532043) 成功（清单提交 `08d80fd`）。两份包清单与 Release 附带清单逐字节一致，版本、下载地址、哈希及 MIT 元数据均已核验。Windows ZIP SHA-256：`d93a8735a991bb1f34430da743b2b24aaf595082ff554b9e1a8abeb0d23b36d4`。没有为 eimer 创建或更新 PR。

Scoop 仓库已更名为 `YoisakiKnd/scoop-bucket`，旧 `scoop-teleaf` 地址重定向到同一仓库；新安装命令使用新地址。Windows 实际通知弹窗、声音、勿扰模式和终端 GPU 图片显示仍需桌面实机验证，CI 与 ConPTY 不能代替这些检查。可先运行 `teleaf --test-notification` 做无需登录的静音通知测试。

## 0.1.4 发布验证

2026-10-06 已发布 [v0.1.4](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.1.4)，最终标签对应 `b91ecacb195336aa0b3a4aa7bb8024d35e9f660c`。本版补齐 macOS / Linux 桌面通知，统一通知开关和测试命令，并重写 README 首页，将使用、配置和开发说明拆分到 `docs/`，完整文档随包分发。

[分支 CI 37398631178](https://github.com/YoisakiKnd/teleaf/actions/runs/37398631178)、[标签 CI 37398634129](https://github.com/YoisakiKnd/teleaf/actions/runs/37398634129) 及 [正式发布 37398633984](https://github.com/YoisakiKnd/teleaf/actions/runs/37398633984) 均通过。五个平台各 127 项单元测试，以及 Clippy、打包检查和 TDLib 加载通过；Linux 使用私有 D-Bus 验证替换、撤回、线程重连和服务重启后的编号重置，macOS 验证随包助手内容，Windows 覆盖 XML/快捷方式身份及 ConPTY 输入。

首次构建在共享 Intel CI 上触发已有图片测试的 2 秒等待超时，未生成 Release。将测试总等待上限改为 20 秒、保留全部显示断言后，更新尚未发布的标签并重跑五个平台；最终安装包仅来自全部通过的构建。

发布前用实际 Linux x64 安装包验证内置项目凭据能直接进入手机号页且保留已有配置。正式 macOS ARM 包在本机通过相同启动检查，以及通知助手签名、内容自检与系统服务连接检查。源码助手的隔离测试命名空间撤回接口也通过。以上检查没有提交手机号或验证码，也没有弹通知或申请通知权限。

正式下载的五份压缩包、SHA256SUMS、GitHub 资产摘要、TDLib、许可证和新版文档均已核验；README 与三个指南的文字内容与仓库一致（Windows 使用 CRLF 行尾）。Homebrew 配方由发布任务同步（`dde0688`）；自有 Scoop [同步任务 37399219572](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/37399219572) 成功（清单提交 `de23701`）。两份安装清单与 Release 附带文件逐字节相同，版本、URL、MIT 元数据和哈希一致。Windows ZIP SHA-256：`be4dde6cd2f1be1dcb902018da10b09aee4a13b997b9a768778d96b1cff37b2a`。没有为 eimer 创建或更新 PR。

实际横幅、声音、通知权限拒绝后的桌面行为及专注/勿扰模式仍需对应平台实测；可运行 `teleaf --test-notification` 检查静音提醒，macOS 首次显示时需允许系统通知权限。详细配置见 [通知指南](docs/CONFIGURATION.md#桌面消息通知)。本轮没有重新测量真实账号内存；通知线程、队列和后台组件的生命周期限制见配置指南。

## 0.1.5 发布验证

2026-10-06 已发布 [v0.1.5](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.1.5)，标签对应 `e46814fd80e464e3493a80604f0e7ae5b0fb4459`。本版补齐原生 Windows 的 CF_DIB 截图粘贴及错误提示；位图回退在解码前检查大小，RGB 截图直接编码 PNG，减少整图拷贝。README 和使用指南说明终端文字粘贴与 F7 图片粘贴的区别。

[分支 CI 37404445767](https://github.com/YoisakiKnd/teleaf/actions/runs/37404445767)、[标签 CI 37404705255](https://github.com/YoisakiKnd/teleaf/actions/runs/37404705255) 和 [发布任务 37404705217](https://github.com/YoisakiKnd/teleaf/actions/runs/37404705217) 全部通过。五个平台各 131 项 Rust 测试、7 项打包测试、Clippy 和随包 TDLib 加载检查成功，实际 Linux x64 发布包通过内置凭据登录启动门禁；未提交手机号或验证码。

Windows CI 在一次性桌面写入合成剪贴板，ConPTY 验证 CF_DIB 截图、损坏 PNG 的位图回退、F7 / 直接传给程序的 Ctrl+V、关闭鼠标后粘贴、取消暂存清理、损坏和超大位图，以及多行文字。首次端到端测试在演示会话尚未加载时按 Enter；改为等待会话和消息出现后重跑成功，保留完整粘贴断言。普通本地运行跳过剪贴板写入测试。真实终端的默认粘贴键绑定及用户截图工具仍可按使用指南自行验收。

已下载五个平台的正式归档，核验 SHA256SUMS、GitHub 资产摘要、程序、TDLib、许可证和更新后的文档。Homebrew 配方已同步（`84600af`）；自有 Scoop [同步任务 37405233893](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/37405233893) 成功（清单提交 `e6c652c`）。两份安装清单与 Release 附带文件逐字节相同。Windows ZIP SHA-256：`edb15ac378e90e7e62f1085f553392af93e34de51275db5f5c23e3cf738ffcbb`。

## 0.1.6 发布验证

2026-10-06 已发布 [v0.1.6](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.1.6)，标签对应 `6f2bac62b790b3b2884709c5a0fe7e9c2de029d1`。修复 Windows 首次通知设置查询返回 `0x80070490`，补齐当前用户的应用身份元数据和进程标识；快捷方式在 STA 注册，通知工厂随 MTA 工作线程释放，保留空闲 30 秒退出机制。错误提示增加具体阶段和系统禁用原因。

[分支 CI 37415491797](https://github.com/YoisakiKnd/teleaf/actions/runs/37415491797) 和 [标签 CI 37415732079](https://github.com/YoisakiKnd/teleaf/actions/runs/37415732079) 均通过。Windows 原生回归使用独立随机 AUMID，复现首次 `Setting` 的“找不到元素”，验证注册元数据、第一条实际 `Show` 后设置可查询，以及通知撤回；CI 合成提醒抑制弹窗。快捷方式身份、多次 COM 初始化/退出、133 项单元测试、Clippy 和 ConPTY 键鼠/剪贴板测试全部通过。测试同时暴露并修复了关闭 COM 后继续使用全局工厂缓存的访问异常；失败的修复尝试没有发布安装包。

[发布任务 37415732061](https://github.com/YoisakiKnd/teleaf/actions/runs/37415732061) 最终五个平台全部成功：Windows 133 项，macOS / Linux 各 131 项单元测试，7 项打包测试、Clippy 和 TDLib 1.8.61 加载通过。首次 macOS Intel 构建的一项既有图片缓存测试超过 4 秒等待上限；在新 CI 机器重跑后通过，源码及全部断言保持不变。发布前使用实际 Linux x64 安装包验证内置项目凭据直接进入手机号页并保留已有配置；没有提交真实手机号或验证码。

已下载五个平台正式归档，核对 SHA256SUMS、GitHub 资产摘要、程序、TDLib、MIT 和第三方许可证，以及 README、CHANGELOG 和三个指南的内容。Homebrew 配方同步提交为 `92fa629`；自有 Scoop [同步任务 37416631841](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/37416631841) 成功，清单提交为 `50f550b`。两份安装清单与 Release 附带文件逐字节一致，版本、URL、MIT 元数据和哈希均已核验。Windows ZIP SHA-256：`f34df11d0868a1b963127a2ad4b97298c3d9b1ad20062370d04c826fe6579b44`。没有为 eimer 创建或更新 PR。

用户报告的环境为 Windows 11、Teleaf 0.1.5；升级后可重新运行 `teleaf --test-notification`。CI 验证原生 API，不代替用户桌面的实际横幅、声音、通知权限和勿扰模式验收。本轮没有重新测量真实账号内存。

## 0.2.0 发布验证

2026-11-21（北京时间）已发布 [v0.2.0](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.2.0)，最终标签对应 `5a8e3182cac14fb9a12a9f8e951e2bfb65a0e97c`。本版完成面向 Telegram Desktop 日常使用基准的 UI 升级与 TDLib 后端接入：涵盖 `Ctrl+K` 快速切换与 `Tab` 全局跨会话消息搜索（含未加载会话标题补查）、会话列表丰富元数据与正在输入状态、富文本/剧透/链接与自定义 emoji 回应回显、置顶横幅、转发来源、未读分隔线与双向有界上下文翻页、延迟视口已读上报、大文件独立配额下载控制、会话详情侧栏/弹窗与静音/置顶回滚、多选批量操作权限预检、`/` 共享媒体筛选以及设置页缓存统计与清理，详见 `CHANGELOG.md` 与 `DESKTOP_PARITY_PLAN.md`。

首次五平台构建（`44920184594`）中 Linux x64 / ARM64 和 Windows x64 均通过，但两个 macOS 构建器因新版 Cargo 的 `target/<profile>/build/teleaf/<hash>/out` 路径层级变化导致 `Teleaf Notifications.app` 路径失配，未生成 Release。修复 `build.rs` 与 `src/notifications/macos.rs` 并更新尚未发布的 `v0.2.0` 标签后，[分支 CI 44924374554](https://github.com/YoisakiKnd/teleaf/actions/runs/44924374554)、[标签 CI 44924383404](https://github.com/YoisakiKnd/teleaf/actions/runs/44924383404) 与 [正式发布 44924383416](https://github.com/YoisakiKnd/teleaf/actions/runs/44924383416) 五个平台全部通过（`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、168–169 项单元测试、7 项打包测试、TDLib 1.8.61 加载及发布前内置凭据登录验证；Windows CI 通过 ConPTY 键鼠/剪贴板与原生通知回归）。

已核对 `v0.2.0` Release 的五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 及 MIT 元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 44926891936](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/44926891936) 更新 `Formula/teleaf.rb`（提交 `e0a6a324c1bdced49bd10d1d56a951881f117b42`）并通过 [配方安装测试 44926914034](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/44926914034)；自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 44926919749](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/44926919749) 更新 `bucket/teleaf.json`（提交 `6281df52e5eff3d048d2a5ed5ae6ea4969dce5fe`）。两份清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库继续不保存有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.2.0-macos-aarch64.tar.gz` SHA-256：`b1a7f242f174dd0fb698f78ba609eb2d4c58d51585c122dc68a37fd004460a1f`
- `teleaf-0.2.0-macos-x86_64.tar.gz` SHA-256：`f2eb9f6eafbdf7917ea336e2a723290365a2013ec27ef726b92f7212dd897b92`
- `teleaf-0.2.0-linux-aarch64.tar.gz` SHA-256：`9fb874b6bcf75ed1f4ed72f58976478de9846ea87623bac13c5db056aecd081b`
- `teleaf-0.2.0-linux-x86_64.tar.gz` SHA-256：`57d8692eb6bc824ebe76987ebba840f088c80dc23f312859f4de8e98f8951d2c`
- `teleaf-0.2.0-windows-x86_64.zip` SHA-256：`7557b0e5e3ea32adf33ecf505e3303a6c02f4724c23579e33100d88c040f8cdf`

## 0.3.0 发布验证

2026-11-22（北京时间）已发布 [v0.3.0](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.3.0)，标签对应 `937ff4a0367a8002bfb28b71008c70d55bd67bc8`。本版补齐完整代理管理（`F9` / 设置页 `p`，支持 `SOCKS5`、`HTTP CONNECT`、`MTProto`、`TG_PROXY` / `ALL_PROXY` / `HTTPS_PROXY` / `HTTP_PROXY` 及 macOS 系统代理自动识别与 `TG_NO_PROXY=1` 跳过）、全面改进桌面通知内容与声音逻辑（修复 TDLib 字符串 `notification_sound_id` 与单条 `is_silent`、群聊发送者、话题/`@提及`/未读计数、剧透遮罩、换行规范、`show_preview=false` 隐私保护、`notificationTypeNewPushMessage` 与富媒体摘要）、链接预览与多链接/`@mention` 选择器、下载文件另存为、媒体相册分组与预览翻页、Bot 内联键盘以及 Forum Topics 话题列表与频道评论串，详见 `CHANGELOG.md` 与 `docs/USAGE.md`。

[分支 CI 45010906635](https://github.com/YoisakiKnd/teleaf/actions/runs/45010906635)、[标签 CI 45010906641](https://github.com/YoisakiKnd/teleaf/actions/runs/45010906641) 与 [正式发布 45010906698](https://github.com/YoisakiKnd/teleaf/actions/runs/45010906698) 五个平台一次全部通过（`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、182–183 项单元测试、7 项打包测试、TDLib 1.8.61 加载及发布前内置凭据登录验证；Windows CI 通过 ConPTY 键鼠/剪贴板与原生通知回归）。

已核对 `v0.3.0` Release 五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 与 MIT 许可证元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 45011634522](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45011634522) 更新 `Formula/teleaf.rb`（提交 `7f1940b9d052101d695909c665ef6b3fbf938297`）并通过 [配方安装测试 45011647143](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45011647143)；自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 45011699291](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/45011699291) 更新 `bucket/teleaf.json`（提交 `c736edfccaf8d41092c23f4603f622b806a6c4b6`）。两份安装清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库未重建有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.3.0-macos-aarch64.tar.gz` SHA-256：`7087ed9fbc20ebd2d6705eaff01d121635d096491c4d256997d128482edad7f7`
- `teleaf-0.3.0-macos-x86_64.tar.gz` SHA-256：`07e0f04dd544f024ad76b2681107760ee9fbad71cf308394434f6a69d40e270e`
- `teleaf-0.3.0-linux-aarch64.tar.gz` SHA-256：`b443d069a1d655645df6601d4df43f8a566ee3e726da055384f421960e6ef382`
- `teleaf-0.3.0-linux-x86_64.tar.gz` SHA-256：`c992691be4224114872485f87280999d403471bd032cc401f232ba707897a678`
- `teleaf-0.3.0-windows-x86_64.zip` SHA-256：`152e771a4aadce25c9f020e0f81be275dbb5d9c0203a51dc9f2ad7b1b5f918e6`

## 0.3.1 发布验证

2026-11-24（北京时间）已发布 [v0.3.1](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.3.1)，最终标签对应 `2825257f81e10cd7fd57d68d9a53e245b9cd0f80`。本版重构 Bot 内联键盘自适应网格渲染与 VS16 Emoji（`CellDiffOption::ForcedWidth`）宽字符排版并新增 `B` 键按钮选择器、补齐下划线/引用块/带语言标签代码块/Bot 命令/话题标签与媒体说明富文本渲染及零依赖有界 Markdown 发送解析器、重整底栏快捷键提示与输入框内置工具栏（统一 `o` 打开大图、为新弹窗补齐滚轮支持）、将连续相册折叠为单个可交互相册块，并新增链接预览卡片常驻可点击 URL 与基于 TDLib `getWebPageInstantView` 的 Telegraph / Instant View 站内阅读器，详见 `CHANGELOG.md` 与 `MEMORY_BUDGET.md`。

首次五平台构建（`45398312481`）中四个 Linux / macOS 平台通过，Windows 构建在 256 色 Git Bash 环境下暴露 `bot_keyboards_share_emoji_width_background_and_hit_areas` 检查了 `TestBackend` 经 `ForcedWidth(2)` diff 过滤后的缓冲区，未生成 Release。修正该测试改为校验真实渲染帧缓冲 `CompletedFrame::buffer`（本地已通过 `TERM=dumb`、`TERM=xterm-256color` 与 `COLORTERM=truecolor` 三种模式及 8 组 PTY 回归）并更新尚未发布的 `v0.3.1` 标签后，[分支 CI 45402354117](https://github.com/YoisakiKnd/teleaf/actions/runs/45402354117)、[标签 CI 45402376372](https://github.com/YoisakiKnd/teleaf/actions/runs/45402376372) 与 [正式发布 45402376307](https://github.com/YoisakiKnd/teleaf/actions/runs/45402376307) 五个平台全部通过（`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、204–206 项单元测试、7 项打包测试、TDLib 1.8.61 加载及发布前内置凭据登录验证；Windows CI 通过 ConPTY 键鼠/剪贴板与原生通知回归）。

已核对 `v0.3.1` Release 五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 与 MIT 许可证元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 45405950079](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45405950079) 更新 `Formula/teleaf.rb`（提交 `205577aea77bb9cb4d23649bdf322a7a500749bd`）；[配方安装测试 45405990686](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45405990686) 中 Linux ARM64、Linux x64 与 macOS x64 三项已通过，macOS ARM64 任务在 GitHub 公共队列排队期间已在本机 macOS ARM64 独立下载校验正式归档（SHA-256 精确一致，`--version` 输出 `Teleaf 0.3.1`，`--check` 正常加载随包 `TDLib 1.8.61`）。自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 45405962788](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/45405962788) 更新 `bucket/teleaf.json`（提交 `5487a2682380614eb91f081af4e72d36684ce50b`）。两份安装清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库未重建有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.3.1-macos-aarch64.tar.gz` SHA-256：`8c0ca720e41e4ada8430cb6af2f7e21ab655c3d63314f0e4d6207b63d29f7133`
- `teleaf-0.3.1-macos-x86_64.tar.gz` SHA-256：`b6effcf2ccce75b836d00c5cf2c34fd842c2c0894ca774d868d9f2584f854a44`
- `teleaf-0.3.1-linux-aarch64.tar.gz` SHA-256：`005d67ee6a1b06666379c91cd5a1dbcd0c80c72726a360d1c6478d196286ef15`
- `teleaf-0.3.1-linux-x86_64.tar.gz` SHA-256：`f973851865083beb96f3bc0c4884573b908388519b0edb1a038f4e2419929c2b`
- `teleaf-0.3.1-windows-x86_64.zip` SHA-256：`6ace0d322ef714c73b38895e483b946cf099c2e5d5c3b13f0459a4f0dcf6266f`

## 0.3.2 发布验证

2026-11-24（北京时间）已发布 [v0.3.2](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.3.2)，标签对应 `a3c5e457198d1dd667dbd481b9fad1571ce5a875`。本版重构跨平台通知并彻底移除 macOS `Teleaf Notifications.app` 与 Swift 助手打包（macOS / Linux 优先走终端原生 `OSC 99` / `OSC 777` / `OSC 9` + `tmux`/`screen` 透传、Windows 默认保留原生 WinRT、Linux 非 OSC 终端保留 D-Bus、macOS 非 OSC 终端退化 BEL、新增 `FocusGained`/`FocusLost` 焦点感知与 `notify_command`/`TG_NOTIFY_CMD` 安全钩子）；降低内存占用（关闭 `use_secret_chats`、补齐 `enable_storage_optimizer` / `use_storage_optimizer` 与 `disable_top_chats`、`Message` 装箱瘦身至 224 字节、8 位 RGB/灰度保持紧凑格式、关预览/切会话/空闲 60 秒按视口回收离屏图片缓存）；并修复底栏 VS16 Emoji 导致终端上滚错位、恢复常规终端 2 行默认输入区、增加堆叠 Bot 按钮 `[ ... ]` 边界与右下角紧凑 `↓ 回到底部` 浮标，详见 `CHANGELOG.md` 与 `MEMORY_BUDGET.md`。

[分支 CI 45423794181](https://github.com/YoisakiKnd/teleaf/actions/runs/45423794181)、[标签 CI 45423793987](https://github.com/YoisakiKnd/teleaf/actions/runs/45423793987) 与 [正式发布 45423794258](https://github.com/YoisakiKnd/teleaf/actions/runs/45423794258) 五个平台一次全部通过（`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、211–213 项单元测试、8 项打包测试、TDLib 1.8.61 加载及发布前内置凭据登录验证；Windows CI 通过 ConPTY 键鼠/剪贴板与原生 WinRT 通知回归）。

已核对 `v0.3.2` Release 五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 与 MIT 许可证元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 45507173971](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45507173971)（复核 [45524925904](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45524925904)）更新 `Formula/teleaf.rb`（提交 `3051b96c7fff494c7dcdea4e0abb837b1c596f1e`）并通过全部四平台 [配方安装测试 45507226760](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45507226760)；本机 macOS ARM64 另下载正式归档确认不含 `.app` 且 `--version` / `--check` 正常加载随包 `TDLib 1.8.61`。自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 45489697131](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/45489697131)（复核 [45524931247](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/45524931247)）更新 `bucket/teleaf.json`（提交 `641d00d32a50c1f0992694b0fe3d85336c809612`）。两份安装清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库未重建有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.3.2-macos-aarch64.tar.gz` SHA-256：`b74d060889cca3ae09da7a6960918497fa01e7faedcc89792358ff9490aa997e`
- `teleaf-0.3.2-macos-x86_64.tar.gz` SHA-256：`3720d9fd46302f4bc3d4c2cbe337724917f8c902a02a89f974cb42134a068191`
- `teleaf-0.3.2-linux-aarch64.tar.gz` SHA-256：`ce2a3c05e46312f85896f3fbfa166759096149c1bb6e54b89ce40f2b90ffb904`
- `teleaf-0.3.2-linux-x86_64.tar.gz` SHA-256：`29a32f82ee2fc4a3bb2edd299918e57b4eb215c216bc40ef61c5af2c4734233f`
- `teleaf-0.3.2-windows-x86_64.zip` SHA-256：`299a172569efa609c41a7cf874713a81beed2990850dd4bc99278c41dd2f1283`

## 0.3.3 发布验证

2026-11-27（北京时间）已发布 [v0.3.3](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.3.3)，标签对应 `b381a808a0da019abf9776bcae4fff68346bf634`。本版新增后台线程图片压缩（长边 `> 1600px` 等比缩放、白底合成透明通道、EXIF 方向修正、JPEG 85 编码及上传后自动清理暂存）与重构后的附件窗口（`[图片]` / `[文件]` / `[贴纸]` 分离、分段切换模式、大小与尺寸预估、剪贴板图片回车快速确认）；新增动图与 WebM 视频贴纸支持（时间线缩略图、原生多帧 GIF 及按需 `ffmpeg` 解帧播放、`8 MiB` 有界帧池、独立 Kitty 槽位、`Space` 暂停与关窗/切会话/失焦即刻释放）；新增实时在线状态（有界用户状态缓存、会话列表绿色 `●`、聊天标题栏/详情在线与群在线人数及精准到期刷新）；新增视口稳定触底自动清除 `@` 提及角标与 `Space` 手动清除入口；修复 `updateMessageEdited` 省略 `reply_markup` 时 Bot 内联按钮未清除及高度缓存未失效的问题；精简会话列表底部 `[更多会话]` 按钮（改为触底自动分页）与默认写消息框多余标题和 `[×]`，详见 `CHANGELOG.md`、`docs/USAGE.md` 与 `MEMORY_BUDGET.md`。

[分支 CI 45928622474](https://github.com/YoisakiKnd/teleaf/actions/runs/45928622474)、[标签 CI 45928622453](https://github.com/YoisakiKnd/teleaf/actions/runs/45928622453) 与 [正式发布 45928622475](https://github.com/YoisakiKnd/teleaf/actions/runs/45928622475) 五个平台一次全部通过（`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、224 项本机全量单元测试含 `TERM=xterm-256color` 与 macOS 私有剪贴板测试、8 项打包测试、9 组 macOS PTY 回归、TDLib 1.8.61 加载及发布前内置凭据登录验证；Windows CI 通过 ConPTY 键鼠/剪贴板与原生 WinRT 通知回归）。

已核对 `v0.3.3` Release 五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 与 MIT 许可证元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 45929510483](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45929510483) 更新 `Formula/teleaf.rb`（提交 `162b127f73cd2e26de2a42cd53f806a6f2f066f3`）并通过全部四平台 [配方安装测试 45929541958](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45929541958)；本机 macOS ARM64 另下载校验正式归档，`--version` 输出 `Teleaf 0.3.3`，`--check` 正常加载随包 `TDLib 1.8.61`。自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 45929517338](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/45929517338) 更新 `bucket/teleaf.json`（提交 `2a802ca85c9eb9f9d33340cca9b9fc72b945688d`）。两份安装清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库未重建有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.3.3-macos-aarch64.tar.gz` SHA-256：`38a5417746634e019083ed8321b38517f34c4b60bfd76206093f36059fbd2145`
- `teleaf-0.3.3-macos-x86_64.tar.gz` SHA-256：`cfddc233a041b49ab27a0976aa78caa0d19762f0c44a02d3d9791c459bee8ba2`
- `teleaf-0.3.3-linux-aarch64.tar.gz` SHA-256：`04b14660ccb6fbae205544f589e6ea988b7330c4a53631e83978e30d00942631`
- `teleaf-0.3.3-linux-x86_64.tar.gz` SHA-256：`07266889da0360563b21a63aadb57bccd6213260eec61b0d4394c298528b519c`
- `teleaf-0.3.3-windows-x86_64.zip` SHA-256：`2a037a77e8dc4af06ab8489a2055f9ba37a5f34ba22b9c27b52ab60c536eebb5`

## 0.3.4 发布验证

2026-11-27（北京时间）已发布 [v0.3.4](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.3.4)，标签对应 `6be06319df6f051a885bdbfa3d3688241efe29d7`。本版新增聊天时间线画面内动图实时渲染播放（有界 4 槽位 `InlinePool`、每槽 `<= 2 MiB` RGBA / 最多 36 帧、合计 `<= 8 MiB`、独立 Kitty 槽位 `34..=37`、支持 `SlicedProtocol` 滚动裁切，滚出画面/打开浮层/切换会话/终端失焦立即停播释放；`<= 6 MiB` 自动下载；跳过 `thumbnailFormatMpeg4`/`Webm`/`Tgs` 视频缩略图；macOS `ffmpeg` 探测兼容 Homebrew 路径）；贴纸面板升级为「贴纸 / GIF」面板（接入 `getSavedAnimations`、`inputMessageAnimation` 与 `removeSavedAnimation`，面板内仅当前高亮选中项下载并实时播放，未选中项保持静态缩略图）；并修复压缩图片放大查看变糊问题（压缩上限升至对齐 Telegram 高清规格的 `2560px`、`CatmullRom` 锐利重采样、JPEG 质量 `90`、`<= 1.5 MiB` JPEG 零转码透传，以及 `pending_preview_download` 补齐 `Photo` 原图下载），详见 `CHANGELOG.md`、`docs/USAGE.md` 与 `MEMORY_BUDGET.md`。

[分支 CI 45933605358](https://github.com/YoisakiKnd/teleaf/actions/runs/45933605358)、[标签 CI 45933605329](https://github.com/YoisakiKnd/teleaf/actions/runs/45933605329) 与 [正式发布 45933605325](https://github.com/YoisakiKnd/teleaf/actions/runs/45933605325) 五个平台一次全部通过（`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、228 项本机全量单元测试含 `TERM=xterm-256color` 与 macOS 私有剪贴板测试、8 项打包测试、9 组 macOS PTY 回归、TDLib 1.8.61 加载及发布前内置凭据登录验证；Windows CI 通过 ConPTY 键鼠/剪贴板与原生 WinRT 通知回归）。

已核对 `v0.3.4` Release 五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 与 MIT 许可证元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 45934778008](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45934778008) 更新 `Formula/teleaf.rb`（提交 `ee3134b25c8e30f8cfce8024fe094e8f7d067492`）并通过全部四平台 [配方安装测试 45934796570](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/45934796570)；本机 macOS ARM64 另下载校验正式归档，`--version` 输出 `Teleaf 0.3.4`，`--check` 正常加载随包 `TDLib 1.8.61`。自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 45934784447](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/45934784447) 更新 `bucket/teleaf.json`（提交 `fa702cec402e2c9bfd0f12a71cc558256f87a72e`）。两份安装清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库未重建有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.3.4-macos-aarch64.tar.gz` SHA-256：`238e1c9c32131866e6f297b0c35a9792021fadea2a7826732ea33ea131bf3735`
- `teleaf-0.3.4-macos-x86_64.tar.gz` SHA-256：`7813fc24e210de96355ef742c43e3192aa994cb2bbd76d69fc33fb3e04a33676`
- `teleaf-0.3.4-linux-aarch64.tar.gz` SHA-256：`4fa1f4bdb878cbea0bd4bb666ac1205005ab984581fc5c714b4d6a71262cded0`
- `teleaf-0.3.4-linux-x86_64.tar.gz` SHA-256：`ae0082937dd09fe398bd5663281871518db151b913f50e04f02154c957350a39`
- `teleaf-0.3.4-windows-x86_64.zip` SHA-256：`c8b152b1adabf8024b2028c5a3438dec03e2494d76cdd4684eea8d2d1d8347a1`

## 0.4.0 发布验证

2026-12-19（北京时间）已发布 [v0.4.0](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.4.0)，标签对应 `c40ed7277fe828f34aeddae4b8d6a6e9b48f4b24`。本版完成前端架构模块化（`src/ui/` 8 模块 + 统一 `ActiveOverlay` 调度）与共享单线瘦身视觉重构（`80×24` 有效消息视口由 13 行增至 19 行）、连续消息分组与语义色条、顶部内联搜索条与行级文本命中；系统修复 macOS / Rex 等终端非 Bracketed Paste 拖图与 POSIX 标点反转义、`Cmd+V`、修饰键穿透、长按连发、Windows/WSL 复制乱码、剪贴板/配额/分页/配置持久化等全库高危缺陷；并补齐 P0 / P1 日常主力能力（零依赖终端二维码登录、登出、15+ 富消息与服务消息、互动投票、置顶/编辑媒体说明/转发搜索与选项/相册整组/静音发/剧透图/收藏夹直达/归档/标未读/定时静音/退群入群/`t.me` 站内解析、搜索翻页/10 类筛选/按日期跳转/标签搜索、Bot 回复键盘、输入框 `@`/`/`/`:` 自动补全、引用局部回复、保存 GIF、贴纸包预览装卸、原生音视频发送与视频封面），详见 `CHANGELOG.md`。

[正式发布 50510699875](https://github.com/YoisakiKnd/teleaf/actions/runs/50510699875) 五个平台全部构建、测试并发布通过（`cargo fmt --check`、`cargo test --locked` 299–300 项单测、`cargo clippy --locked --all-targets -- -D warnings`、8 项打包测试、随包 TDLib 1.8.61 加载及发布前内置凭据登录验证；本机另通过 10 套 PTY/打包回归及 Release 内存实测 5.58–8.25 MiB）。分支 CI [50510689340](https://github.com/YoisakiKnd/teleaf/actions/runs/50510689340) 中 Linux 全部通过，Windows 端单测/Clippy/ConPTY 键鼠缩放与正常 `CF_DIB` 截图回退均通过，仅损坏位图无文本时的报错回退文案已在后续 `main` 提交补齐。

已核对 `v0.4.0` Release 五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 与 MIT 许可证元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 50512196586](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/50512196586) 更新 `Formula/teleaf.rb`（提交 `74830418dd566827e4048fd37605f315e06f4c95`）并通过全部四平台 [配方安装测试 50512214398](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/50512214398)。自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 50512204311](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/50512204311) 更新 `bucket/teleaf.json`（提交 `b54d74b2899e23b5b32bff1e80885cba8b52e32c`）。两份安装清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库未重建有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.4.0-macos-aarch64.tar.gz` SHA-256：`1bdc2b72551fb0c35edc2a2f2223d34bc4a86b4ef704a6fe4847d4a34a203b14`
- `teleaf-0.4.0-macos-x86_64.tar.gz` SHA-256：`1d687321762caed660ceeba4380a6731593edfe07ce14a6c4f23b91970cac455`
- `teleaf-0.4.0-linux-aarch64.tar.gz` SHA-256：`2646b9b55f6f9476ed316bdec299e6f8b07a24e591414fa2a5bb38ef90bcf9ea`
- `teleaf-0.4.0-linux-x86_64.tar.gz` SHA-256：`743e0973c1ee3d8d0a0e712c1e08234ddd7e19d6926c934249bfedd58e456e08`
- `teleaf-0.4.0-windows-x86_64.zip` SHA-256：`6ebf63ad6bd7e10e2b305e8e416a06327783bd60d2dfebb7ea4d1bf787dad7ef`

## 0.4.1 发布验证

2026-12-21（北京时间）已发布 [v0.4.1](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.4.1)，标签对应 `9cf49f3a659f788aedbd09f07fe66dbd52b79893`。本版修复 v0.4.0 贴纸/动图/图片排队下载误判失败回归（`observe_auto_download` 不再把排队中的 `is_downloading_active: false` 拉黑进 `failed_files`，切会话/重开贴纸面板/网络恢复自动清理临时失败集合）；贴纸选择器优先拉取 WebP 静态缩略图、新增有界 `custom_emojis` 缓存按需调用 `getCustomEmojiStickers` 将自定义 Emoji 回应中的 `✦` 解析为真实对应 Emoji，并在 `draw_line` 中对所有宽字符/Emoji 宽度差异启用 `ForcedWidth`；恢复宽敞输入框（空闲 3 行、输入默认 2 行正文共 4 行、最高 8 行），收窄左右侧栏并新增 `Ctrl+B` 与 `[◁]`/`[▷]` 侧栏折叠开关；同时加固 Windows 鼠标捕获初始化（显式启用 `ENABLE_VIRTUAL_TERMINAL_PROCESSING` 并在启动图形探测后补发并 flush 鼠标追踪序列），详见 `CHANGELOG.md`。

[分支 CI 50741520636](https://github.com/YoisakiKnd/teleaf/actions/runs/50741520636)、[标签 CI 50741521069](https://github.com/YoisakiKnd/teleaf/actions/runs/50741521069) 与 [正式发布 50741521070](https://github.com/YoisakiKnd/teleaf/actions/runs/50741521070) 五个平台一次全部通过（`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、300 项单元测试、打包与 PTY 回归、随包 TDLib 1.8.61 加载及发布前内置凭据登录验证；Windows CI 通过 ConPTY 键鼠/剪贴板与原生通知回归）。

已核对 `v0.4.1` Release 五个平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf.json` 与 MIT 许可证元数据。Homebrew 分发在 `YoisakiKnd/homebrew-tap` 通过 [同步任务 50744369124](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/50744369124) 更新 `Formula/teleaf.rb`（提交 `a7647d2e3be89e3fc7a0946da1a772f3fe4fe34b`）并通过全部四平台 [配方安装测试 50744393806](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/50744393806)。自有 Scoop 在 `YoisakiKnd/scoop-bucket` 通过 [同步任务 50744378816](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/50744378816) 更新 `bucket/teleaf.json`（提交 `e310235b221586b5203fa546cc90af062dc32af9`）。两份安装清单与 Release 附带文件逐字节一致，许可证均为 `MIT`。主仓库未重建有效 `Formula/teleaf.rb` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.4.1-macos-aarch64.tar.gz` SHA-256：`9a86ecd0b1e66e7cb6cf129da35ef8f38e487f4b89033ca56e03b6804f5f6a44`
- `teleaf-0.4.1-macos-x86_64.tar.gz` SHA-256：`9c4e0fadd606585daf1b48fbaed153c3f3bec062bf81d92d16cd215e42d6fe39`
- `teleaf-0.4.1-linux-aarch64.tar.gz` SHA-256：`7061f091cb8b126bf6bb88a537d5a10f721a9d3e3a8ca44ad839547ff18d4bc0`
- `teleaf-0.4.1-linux-x86_64.tar.gz` SHA-256：`26132a6582f60b97c748faa24e94d0a5c823bbf1a914b35190b98afe9bca4eb7`
- `teleaf-0.4.1-windows-x86_64.zip` SHA-256：`9aa14ff8e18b5c73c379ba77d0ad25f3d3ca4fc215565d196bf9d5f632a0a202`

## 0.5.0-beta.2 公测版发布验证

2026-12-23 发布[首个桌面公测版](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.5.0-beta.2)，标签指向 `70327412b1871d49a8f8a5db997192ce12bfd086`。[主分支 CI](https://github.com/YoisakiKnd/teleaf/actions/runs/51335829716) 通过。本机 Apple Silicon 上通过 381 项 Rust 测试、9 项打包测试、格式检查和 Clippy。此前的 `v0.5.0-beta.1` 只保留原标签，没有发布安装包。

- [原发布任务](https://github.com/YoisakiKnd/teleaf/actions/runs/51335833804) 成功构建 Linux x64 / ARM64、Windows x64 和 Intel Mac 的图形版与终端版。两种 Linux 图形包均通过 i3 整屏、分屏、四分之一屏和恢复检查。GitHub 未能分配 macOS ARM64 构建机，重试后仍取消了这两个任务，自动发布步骤跳过。
- [备用构建](https://github.com/YoisakiKnd/teleaf/actions/runs/51346931529) 固定检出同一提交，在 Intel Mac 上交叉编译两个 ARM64 程序，最低系统版本为 macOS 15。核对构建摘要后在 Apple Silicon 本机打包、临时签名并运行。解压后两个程序均通过签名检查和 `--check`，加载包内 TDLib 1.8.61。图形版通过离线启动检查。[Linux x64 登录检查](https://github.com/YoisakiKnd/teleaf/actions/runs/51346788567/job/158631814928) 与本机 ARM64 终端版均验证了首次启动进入手机号输入及保留已有配置，未提交手机号或验证码。
- 核对草稿的 23 个附件后手动公开为 Pre-release，并取消标签触发的重复打包。已从公开链接重新下载全部附件，核对 GitHub 摘要、[SHA256SUMS](https://github.com/YoisakiKnd/teleaf/releases/download/v0.5.0-beta.2/SHA256SUMS)、十份独立校验文件、程序架构、运行库和许可证。Windows 两份校验文件统一使用 LF，避免 macOS `shasum` 把回车识别为文件名的一部分。ZIP 内容未更改。
- 随包 `teleaf.rb` 和 `teleaf.json` 已核对终端版 URL、版本、哈希与 MIT 元数据。GitHub Latest 仍为 `v0.4.1`。发布后复核 [Homebrew](https://github.com/YoisakiKnd/homebrew-tap/blob/main/Formula/teleaf.rb) 与 [Scoop](https://github.com/YoisakiKnd/scoop-bucket/blob/main/bucket/teleaf.json) 仍与该稳定版附件逐字节一致，未向安装源推送公测版。

## 0.5.0 发布验证

2026-12-31（北京时间）已发布 [v0.5.0](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.5.0)，标签对应 `cfe5a322d846c6d0d5b5b2a0bd04fd17ee2bc623`（功能提交 `c2bf40f4055e4e617983fad49e7262ada886879d`）。本版为首个原生桌面与终端双端正式稳定版，并正式在 GitHub Releases、Homebrew（`YoisakiKnd/tap`）与 Scoop（`YoisakiKnd/scoop-bucket`）中拆分为 **`teleaf`（NSH 原生桌面图形客户端）** 与 **`teleaf-tui`（独立终端 TUI 客户端）** 两个独立软件包发布（详见 `README.md` 与 `CHANGELOG.md`）。

[分支 CI 52905132063](https://github.com/YoisakiKnd/teleaf/actions/runs/52905132063)、[标签 CI 52905132415](https://github.com/YoisakiKnd/teleaf/actions/runs/52905132415) 与 [正式发布 52905132414](https://github.com/YoisakiKnd/teleaf/actions/runs/52905132414) 全部十个双端平台矩阵（5 平台 `teleaf` 原生桌面版 + 5 平台 `teleaf-tui` 终端版，含 macOS `.dmg`、Linux GTK 4 / i3 平铺分屏冒烟测试、Windows ConPTY / `CF_DIB` 剪贴板 / WinRT 通知回归与发布前内置凭据登录启动门禁）全部通过。本机 macOS ARM64 另独立下载核验正式 `teleaf-0.5.0-macos-aarch64.tar.gz` 与 `teleaf-tui-0.5.0-macos-aarch64.tar.gz`（SHA-256 精确一致，`teleaf --version` / `--check` 与 `teleaf-tui --version` / `--check` 均正常加载随包 `TDLib 1.8.61`）。

已核对 `v0.5.0` Release 全部平台归档、GitHub 资产摘要、`SHA256SUMS`、`teleaf.rb`、`teleaf-cask.rb`、`teleaf-tui.rb`、`teleaf.json`、`teleaf-tui.json` 与 MIT 许可证元数据：
- **Homebrew 分发（`YoisakiKnd/homebrew-tap`）**：提交 `dca606f0b2a6e2cea93581ae81e29934209f1469` 拆分为 `Formula/teleaf.rb`、`Casks/teleaf.rb`（原生桌面版）与 `Formula/teleaf-tui.rb`（终端版），通过 [同步校验任务 52910293041](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/52910293041) 与全部四平台（`macos-15`、`macos-15-intel`、`ubuntu-24.04`、`ubuntu-24.04-arm`）[安装与测试任务 52910293111](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/52910293111)（含两个 Formula 的 `brew install` / `brew test` 及 macOS Cask `/Applications/Teleaf.app` 与 `teleaf` CLI 校验）。
- **Scoop 分发（`YoisakiKnd/scoop-bucket`）**：提交 `7de6ada24275266a4f412254745ecbe0fd009e9d` 拆分为 `bucket/teleaf.json`（原生桌面版 `teleaf.exe` + 开始菜单快捷方式 `Teleaf`）与 `bucket/teleaf-tui.json`（终端版 `teleaf-tui.exe`），通过 [同步校验任务 52910287765](https://github.com/YoisakiKnd/scoop-bucket/actions/runs/52910287765)。主仓库继续不保存有效 `Formula/` 并保留 `tap_migrations.json`，未在 `Mythos-404/eimer` 创建或更新 PR。

- `teleaf-0.5.0-macos-aarch64.tar.gz` SHA-256：`af8f76bab4514d2ac7761101bc90714077626f187ba9ddffb4ab32e74d9f4f5c`
- `teleaf-0.5.0-macos-aarch64.dmg` SHA-256：`3ab185fff31d5e64558b19a10c8fd719442ceed78e70397d944ac81f9231ec5a`
- `teleaf-0.5.0-macos-x86_64.tar.gz` SHA-256：`00fa85e0082a5ab28ba3e56e96cac88bcfcef7074a7890e3c56eb32e66f7a429`
- `teleaf-0.5.0-macos-x86_64.dmg` SHA-256：`6186dcd91c926cfd7c4a3ed226ac19d95253931354adb11d12d40b8f89628a66`
- `teleaf-0.5.0-linux-aarch64.tar.gz` SHA-256：`2bda5405d12c0884378c9d42265b3860f3e54becaf5e5155b299ff01cb575a8b`
- `teleaf-0.5.0-linux-x86_64.tar.gz` SHA-256：`1d0bac44a9143f724186bddc3c03c419899c4396e1f0d578ac9f5c1b0803c1e0`
- `teleaf-0.5.0-windows-x86_64.zip` SHA-256：`519368e07a480583d8ad6ae772cd24d13a660e8c34a0ac4e96d8b09be2d83ecb`
- `teleaf-tui-0.5.0-macos-aarch64.tar.gz` SHA-256：`28d0a43343c23308329ca1a9f5189ca8ed0032237ceea732f21b8fd034b5d2b7`
- `teleaf-tui-0.5.0-macos-x86_64.tar.gz` SHA-256：`081caa25d205121e28e31b2e45aebc9d69f58548f4f9724f42d9d7f064d273aa`
- `teleaf-tui-0.5.0-linux-aarch64.tar.gz` SHA-256：`ec9922795bb214ece130085e04aabc1f63ccb30fee417032ec5235a5ccf64d92`
- `teleaf-tui-0.5.0-linux-x86_64.tar.gz` SHA-256：`60bb155a4eec537f985c65e226bc639ab690207346cfcaf3462df7fa3a9f3b98`
- `teleaf-tui-0.5.0-windows-x86_64.zip` SHA-256：`f422ed4dd75ef381c6a078ff8fc1580f07891ad511a2661548d208eacb14d527`

## 用户安装

[v0.5.0](https://github.com/YoisakiKnd/teleaf/releases/tag/v0.5.0) 及双端安装清单已发布：

```sh
brew tap YoisakiKnd/tap
# 原生桌面版（macOS 推荐 --cask，Linux/macOS 亦可用 Formula）
brew install --cask YoisakiKnd/tap/teleaf
teleaf --check
# 独立终端 TUI 版
brew install YoisakiKnd/tap/teleaf-tui
teleaf-tui --check
```

```powershell
scoop bucket add teleaf https://github.com/YoisakiKnd/scoop-bucket
# 原生桌面版
scoop install teleaf/teleaf
teleaf --check
# 独立终端 TUI 版
scoop install teleaf/teleaf-tui
teleaf-tui --check
```

这是项目自己的安装源；尚未加入 Homebrew core 或 Scoop main。升级：`brew upgrade teleaf`；Windows 执行 `scoop update`、`scoop update teleaf`。账号配置放在程序目录之外，不被包管理器升级替换。

### 从旧 Homebrew tap 迁移

2026-10-10 起使用独立 `YoisakiKnd/homebrew-tap`，Homebrew 中的简称为 `YoisakiKnd/tap`。旧主仓库已移除配方并提供 [Homebrew 迁移映射](https://docs.brew.sh/Migrating-A-Formula-To-A-Tap)：

```sh
brew update
brew tap YoisakiKnd/tap
brew upgrade YoisakiKnd/tap/teleaf
brew info YoisakiKnd/tap/teleaf
```

`brew update` 根据旧 tap 的映射迁移安装来源。若旧 Homebrew 版本仍未更新来源，可执行 `brew reinstall YoisakiKnd/tap/teleaf`；账号配置位于安装目录外，会继续保留。用 `brew info` 确认新来源后，可移除不再使用的旧 tap：`brew untap YoisakiKnd/teleaf`。

### 2026-10-10 Homebrew 迁移验证

Homebrew 分发已迁入 [YoisakiKnd/homebrew-tap](https://github.com/YoisakiKnd/homebrew-tap)，提交 `c92db6de51ceb8661fce21d70e5b2a1d56349420`。继续使用正式版 `v0.1.6`，本次没有重新发布二进制。新 tap 的 `Formula/teleaf.rb` 与该 Release 附带配方逐字节一致；四个平台实际归档的 SHA-256 均与新获取的 GitHub 资产摘要及 `SHA256SUMS` 一致，许可证元数据为 MIT。原有 NakuruMusic 配方及其工作流保持原样。

[自动同步任务 38027935284](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/38027935284) 已通过：5 项同步回归测试通过，成功获取并核验最新稳定版；后续每小时检查新版本，校验完成后更新配方并触发安装验证。[安装任务 38027935226](https://github.com/YoisakiKnd/homebrew-tap/actions/runs/38027935226) 的 macOS ARM64、macOS x64、Linux ARM64、Linux x64 四项全部通过，实际执行新 tap 的 `brew install`、`brew test` 和可执行文件符号链接检查，验证程序版本及随包 TDLib 加载。

主仓库迁移提交为 `638e89031ad27d42a42fcec84a3ce8b3ff4724e6`：README 和发布说明使用新入口，旧 tap 提供 `tap_migrations.json`，发布工作流继续生成 Release 配方资产，由新 tap 同步。主仓库不再保存或自动回写安装配方。7 项本地打包测试、Ruby 配方语法及两仓库差异格式检查通过。此次仅迁移 Homebrew 分发，Scoop 继续使用已验证的 `v0.1.6` 清单。

## 发布包结构

```text
teleaf                       # Windows 为 teleaf.exe
*.dll                        # 仅 Windows，随附 MSVC 可再分发运行库
 tdlib/
   libtdjson.dylib / libtdjson.so / tdjson.dll
   OpenSSL、zlib、libc++ 等所需运行库
 LICENSES/
 LICENSE
 README.md
```

- macOS 15+：ARM64、x64。运行库依赖改为 `@loader_path`，主程序和动态库使用临时代码签名；尚未提供 Developer ID 签名和 Apple 公证。
- Linux：Ubuntu 24.04 的 glibc 基线，x64、ARM64；随附非系统依赖并写入 `$ORIGIN`，glibc 和系统加载器由系统提供。不是 musl/Alpine 通用包。
- Windows 10/11：x64。随附 TDLib 的 DLL 依赖和 MSVC 可再分发运行库；从 DLL 所在目录加载依赖，不要求用户设置 PATH。

Windows 原生桌面包（`--native`）不附带开发文档。用 MSVC dumpbin 递归检查导入表，主程序依赖的运行库放在 `teleaf-nsh.exe` 旁，仅 TDLib 依赖的运行库放在 `tdlib/`。项目及第三方许可证保存在 `tdlib/LICENSES/`。重新打包后应在未安装 VC++ 可再发行组件的 Windows 环境下复测 `--check` 和 `--demo`。

TDLib 上游发布包固定为 tdlib-rs `v1.4.0` 中的 TDLib `1.8.61`，平台和 SHA-256 记录在 `packaging/tdlib.json`。运行库许可证随包附带；项目自己的 `LICENSE` 存在时也会附带。更新 TDLib 时需同时更新版本、平台哈希、运行库依赖及加载测试。

## 本地打包验证

在相同系统和架构的构建机运行，不用跨编译的可执行文件代替本机加载检查：

```sh
cargo build --release --locked
python3 scripts/package-release.py --binary target/release/teleaf --version 0.1.6
python3 scripts/test-packaging.py
```

Windows 的 binary 参数为 `target/release/teleaf.exe`，打包机需要 Visual Studio C++ 的 MSVC Redist 目录。Linux 打包机需安装 `patchelf`、`libc++1-18`、`libc++abi1-18` 和 `libssl3t64`。macOS 打包机需要 `openssl@3`、`otool`、`install_name_tool` 和 `codesign`。

`package-release.py` 下载校验过的 TDLib、复制运行库、调整动态加载路径，再从项目目录外运行暂存包的 `teleaf --check`。检查失败则不生成归档。归档不包含 `config.json`、API 凭据、聊天数据库、下载缓存或编译产物目录。

五个平台的产物齐全后，可以独立生成包清单：

```sh
python3 scripts/generate-packages.py --repository YoisakiKnd/teleaf --version 0.1.6 --assets target/dist --output target/packages
```

输出真实配方、Scoop 清单和 SHA256SUMS。该命令拒绝缺失的平台产物和不合法的仓库/版本输入；生成器只写本地文件，不创建远程仓库或发布内容。

## 验证范围

`v0.1.1` 五个平台已通过[原生 CI 验证](https://github.com/YoisakiKnd/teleaf/actions/runs/37119341960)：101 项 Rust 单元测试、7 项打包测试、Clippy、Release 构建，以及暂存发布包的 `teleaf --check` 加载检查。Intel CI 的离线测试在生成 PNG 时触发一秒等待超时，改为有界的总截止时间后五平台通过；全部功能断言保留。Windows 首次发布时因 Python CP1252 无法输出中文失败，此前已显式使用 UTF-8，并加入旧编码环境下的下载和错误提示回归测试。

已重新下载 `v0.1.1` 全部五个平台的实际归档，逐一核对 `SHA256SUMS`、GitHub 资产摘要、主程序、TDLib、项目 MIT LICENSE 和第三方许可；Scoop 清单与 Homebrew 配方的版本、URL 和哈希全部一致。macOS ARM64 发布包在项目目录外独立解压，`--version` 返回 `Teleaf 0.1.1`，`--check` 加载随附 TDLib 1.8.61，未创建账号配置。

本地还验证了 macOS ARM64 归档、依赖重定位、解压后加载及模拟 Homebrew 的符号链接路径；正式发布的 macOS ARM64 包约 11.62 MiB，Homebrew 下载后的 SHA-256 和独立解压加载检查通过。更名后的离线快捷消息 PTY 回归通过，`--help` / `--version` / `--check` 未创建账号数据。

Homebrew 的 tap、配方解析、下载和校验通过，本机实际安装被 Homebrew 的 Command Line Tools 版本检查阻止，尚未完成 `brew test`。遇到同样的提示，请按 Homebrew 提示更新系统开发工具，或直接下载 Release 解压运行。Scoop 实际安装及 Windows 10 实机完整交互尚未验收；Windows CI 已验证发布包包含所需 DLL 并能加载 TDLib。

参照：[Homebrew tap](https://docs.brew.sh/Taps)、[Formula Cookbook](https://docs.brew.sh/Formula-Cookbook)、[Scoop manifest](https://github.com/ScoopInstaller/Scoop/wiki/App-Manifests)。
