//! NSH owns both the session and the lifetime of its single sleeping task.
use crate::host::NativeHost;
use futures_lite::future::or;
use nsh_core::prelude::*;
use std::{path::PathBuf, sync::Arc, time::Instant};
use teleaf_core::{Action, Command, CoreDelta as D, CoreEngine, CoreState, LifecycleEvent};

const PANELS: [D; 13] = [
    D::AUTH,
    D::CONNECTION,
    D::CHAT_LIST,
    D::ACTIVE_CHAT,
    D::TIMELINE,
    D::COMPOSER,
    D::MEDIA_READY,
    D::CHAT_INFO,
    D::OVERLAY,
    D::NOTICE,
    D::SETTINGS,
    D::AVATARS,
    D::FILES,
];

#[derive(Clone, Copy)]
pub struct CoreBridge {
    owner: Owner,
    engine: Stored<CoreEngine>,
    rearm: Stored<async_channel::Sender<()>>,
    revisions: [Signal<u64>; PANELS.len()],
    background: Stored<bool>,
    pub(crate) error: Signal<Option<String>>,
    pub(crate) tiles_paused: Signal<bool>,
    #[cfg(test)]
    pub(crate) ticks: Stored<u64>,
}
impl CoreBridge {
    pub fn start(demo: bool, directory: Option<PathBuf>) -> Result<Self, String> {
        Self::with_host(demo, NativeHost::new(directory))
    }
    pub(crate) fn with_host(
        demo: bool,
        (host, rx): (NativeHost, async_channel::Receiver<()>),
    ) -> Result<Self, String> {
        let (rearm, changed) = async_channel::bounded(1);
        if !demo && let Ok(dir) = teleaf_core::PlatformHost::data_dir(&host) {
            teleaf_core::diagnostics::install_crash_hook(dir, env!("CARGO_PKG_VERSION"));
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            use teleaf_core::PlatformHost;
            let cache = nsh_core::cache_dir().unwrap_or(host.data_dir()?.join("cache"));
            teleaf_core::staging::set_mobile_cache(cache)?;
        }
        let engine = CoreEngine::new(demo, Arc::new(host))?;
        let bridge = Self {
            owner: Owner::current(),
            engine: stored(engine),
            rearm: stored(rearm),
            revisions: PANELS.map(|_| signal(0)),
            background: stored(false),
            error: signal(None),
            tiles_paused: signal(false),
            #[cfg(test)]
            ticks: stored(0),
        };
        let push_rx = crate::push_bridge::receiver();
        spawn(async move {
            while let Ok(event) = push_rx.recv().await {
                if let Some(cmd) = event.into_command() {
                    bridge.dispatch(cmd);
                }
            }
        });
        spawn(async move {
            loop {
                let deadline = bridge.engine.with(|e| e.next_deadline());
                // Dropping the losing Delay cancels it. An async-channel send
                // uses NSH's task Waker, not a platform thread or frame clock.
                // A moved draft deadline only replaces the timer. It must
                // not force a TDLib drain on every character typed.
                let due = async {
                    match deadline {
                        Some(at) => timer_until(at).await,
                        None => std::future::pending().await,
                    }
                    Ok(Some(true))
                };
                let worker = async { rx.recv().await.map(|_| Some(false)) };
                let reschedule = async { changed.recv().await.map(|_| None) };
                let timer = match or(or(worker, due), reschedule).await {
                    Ok(Some(timer)) => timer,
                    Ok(None) => continue,
                    Err(_) => break,
                };
                #[cfg(test)]
                bridge.ticks.with(|n| *n += 1);
                let delta = bridge.engine.with(|e| {
                    if timer {
                        e.on_timer(Instant::now())
                    } else {
                        e.tick(Instant::now())
                    }
                });
                bridge.publish(delta);
            }
        });
        Ok(bridge)
    }
    fn publish(self, delta: D) {
        batch(|| {
            for (mask, rev) in PANELS.into_iter().zip(self.revisions) {
                if delta.contains(mask) {
                    rev.update(|n| *n = n.wrapping_add(1))
                }
            }
        });
    }
    fn change(self, f: impl FnOnce(&mut CoreEngine, Instant) -> D) {
        let (delta, rearm) = self.engine.with(|engine| {
            let old = engine.next_deadline();
            let d = f(engine, Instant::now());
            (d, old != engine.next_deadline())
        });
        if rearm {
            let _ = self.rearm.with(|tx| tx.try_send(()));
        }
        self.publish(delta);
    }
    /// Run an async task (e.g. OS file/save dialog) under the session's root
    /// owner so closing the triggering menu or rebuilding a dynamic branch
    /// does not cancel it prematurely.
    pub fn spawn<T: 'static>(self, future: impl std::future::Future<Output = T> + 'static) {
        self.owner.run(|| {
            drop(spawn(future));
        });
    }

    pub fn dispatch(self, cmd: Command) {
        if !self.background.get()
            && matches!(
                cmd,
                Command::OpenStickers
                    | Command::InspectStickerSet
                    | Command::ExecuteMenu(Action::StickerPack)
                    | Command::PerformAction(Action::StickerPack)
                    | Command::SelectStickerTab(_)
                    | Command::SelectChat(_)
                    | Command::OpenMediaPreview(_)
                    | Command::OpenSharedPhoto(_)
                    | Command::LoadOlderHistory
                    | Command::LoadNewerHistory
                    | Command::JumpToMessage(_)
                    | Command::ScrollToBottom
            )
        {
            self.tiles_paused.set(false);
        }
        self.change(|e, now| e.dispatch(cmd, now));
    }
    pub(crate) fn bind_lifecycle(self) {
        use nsh_core::platform::Lifecycle;
        // Resuming via Inactive is normal on both mobile platforms.
        let background = stored(false);
        effect(move || match lifecycle() {
            Lifecycle::Background => {
                background.replace(true);
                self.lifecycle(LifecycleEvent::Background);
            }
            Lifecycle::Inactive => self.lifecycle(LifecycleEvent::FocusLost),
            Lifecycle::Active => self.lifecycle(if background.replace(false) {
                LifecycleEvent::Foreground
            } else {
                LifecycleEvent::FocusGained
            }),
        });
        on_host_event("low-memory", move |_| {
            self.lifecycle(LifecycleEvent::LowMemory)
        });
        #[cfg(any(target_os = "ios", target_os = "android", test))]
        self.observe_pressure();
    }

    // Both NSH mobile backends clear the shared image budget on OS memory
    // warnings. NSH 0.10.1 has no Lifecycle::LowMemory. Register an unleased
    // zero-byte cache entry to receive those evictions (and LRU pressure).
    // The callback may run on any thread; only the owner touches CoreEngine.
    #[cfg(any(target_os = "ios", target_os = "android", test))]
    fn observe_pressure(self) {
        use nsh_core::image::{MemoryCache, budget};
        let (tx, rx) = async_channel::bounded(1);
        let marker = MemoryCache::with_on_evict(budget(), move |_: &(), _: &()| {
            let _ = tx.try_send(());
        });
        effect(move || {
            self.watch(D::MEDIA_READY);
            // Never reinsert in a loop while leased entries exceed the limit.
            if !marker.contains(&()) && budget().used() <= budget().limit() {
                drop(marker.insert((), (), 0));
            }
        });
        spawn(async move {
            while rx.recv().await.is_ok() {
                self.lifecycle(LifecycleEvent::LowMemory);
            }
        });
    }

    pub fn lifecycle(self, event: LifecycleEvent) {
        batch(|| {
            match event {
                LifecycleEvent::Background => {
                    self.background.replace(true);
                    self.tiles_paused.set(true);
                }
                LifecycleEvent::LowMemory => {
                    self.tiles_paused.set(true);
                }
                LifecycleEvent::Foreground => {
                    self.background.replace(false);
                    self.tiles_paused.set(false);
                }
                LifecycleEvent::FocusGained => {
                    if !self.background.get() {
                        self.tiles_paused.set(false);
                    }
                }
                LifecycleEvent::FocusLost => (),
            }
            self.change(|e, now| e.on_lifecycle(event, now));
        });
    }
    pub fn action(self, action: Action) {
        self.dispatch(Command::PerformAction(action));
    }

    pub fn send_test_notification(self) {
        let is_demo = self.read(D::default(), |s| s.demo);
        if is_demo {
            self.dispatch(Command::ReportNotificationStatus(Ok(
                "已发送测试通知（离线演示模式）".into(),
            )));
            return;
        }
        #[cfg(target_os = "windows")]
        {
            let data_dir = teleaf_core::config::Config::data_dir().ok();
            let (tx, rx) = async_channel::bounded(1);
            let _ = std::thread::Builder::new()
                .name("teleaf-test-notify".into())
                .spawn(move || {
                    let res = crate::win_notify::send_test_notification(data_dir.as_deref())
                        .map(|backend| format!("已发送测试通知（{backend}）"));
                    let _ = tx.try_send(res);
                });
            self.spawn(async move {
                if let Ok(status) = rx.recv().await {
                    self.dispatch(Command::ReportNotificationStatus(status));
                }
            });
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.spawn(async move {
                let _ = nsh_core::prelude::request_notification_permission().await;
                let item = nsh_core::notifications::Notification::new(
                    "0:0",
                    "Teleaf 通知测试",
                    "系统通知已连接。",
                );
                let shown = nsh_core::prelude::show_notification(item).await;
                let status = if shown {
                    Ok("已发送测试通知".into())
                } else {
                    Err("系统未显示通知，请检查操作系统的通知权限设置".into())
                };
                self.dispatch(Command::ReportNotificationStatus(status));
            });
        }
    }

    pub fn check_for_updates(self) {
        let (is_demo, proxy_url) =
            self.read(D::default(), |s| (s.demo, s.proxy.active_curl_proxy_url()));
        self.dispatch(Command::CheckForUpdates);
        if is_demo {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        let current = env!("CARGO_PKG_VERSION").to_owned();
        let _ = std::thread::Builder::new()
            .name("teleaf-update-check".into())
            .spawn(move || {
                let status = fetch_latest_release_status(&current, proxy_url.as_deref());
                let _ = tx.try_send(status);
            });
        self.spawn(async move {
            if let Ok(status) = rx.recv().await {
                self.dispatch(Command::FinishUpdateCheck(status));
            }
        });
    }
    pub fn watch(self, mask: D) {
        for (flag, rev) in PANELS.into_iter().zip(self.revisions) {
            if mask.contains(flag) {
                rev.get();
            }
        }
    }
    pub fn read<R>(self, mask: D, f: impl FnOnce(&CoreState) -> R) -> R {
        self.watch(mask);
        self.engine.with(|e| f(e.state()))
    }
    pub(crate) fn avatar_ready(self, id: i32) -> bool {
        self.watch(D::AVATARS);
        self.engine.with(|e| e.avatar(id).is_some())
    }
    pub(crate) fn avatar(self, id: i32) -> Option<nsh_core::element::ImageSrc> {
        self.engine.with(|e| {
            e.avatar(id).map(|img| {
                nsh_core::element::ImageSrc::rgba(img.width(), img.height(), img.as_raw().clone())
            })
        })
    }
    pub fn media<R>(self, f: impl FnOnce(&CoreEngine) -> R) -> R {
        self.watch(D::MEDIA_READY);
        self.engine.with(|e| f(e))
    }

    /// Retain only a visible cell's small display buffer. A saturated queue
    /// retries on the next decoder completion, never via a timer.
    pub(crate) fn tile_source(
        self,
        key: teleaf_core::media::ImageKey,
        path: String,
    ) -> Signal<Option<nsh_core::element::ImageSrc>> {
        let submitted = stored(false);
        let source = signal(None);
        effect(move || {
            // The core discards pending work on background/pressure. A paste
            // can finish while the OS picker or screenshot UI covers us.
            // Never count a suppressed request as a completed submission.
            if self.tiles_paused.get() {
                submitted.replace(false);
                if source.get_untracked().is_some() {
                    source.set(None);
                }
                return;
            }
            if source.get().is_some() {
                return;
            }
            if let Some(src) = self.media(|e| {
                e.decoded_image(key).map(|img| {
                    nsh_core::element::ImageSrc::rgba(
                        img.width(),
                        img.height(),
                        img.as_raw().clone(),
                    )
                })
            }) {
                source.set(Some(src));
            } else if !submitted.get() {
                submitted.replace(self.request_tile(key, &path));
            }
        });
        source
    }
    /// Use the preview epoch so closing the tray cancels queued work.
    fn request_tile(self, key: teleaf_core::media::ImageKey, path: &str) -> bool {
        self.engine.with(|e| e.request_image(key, path).is_ok())
    }
}

fn fetch_latest_release_status(
    current: &str,
    proxy_url: Option<&str>,
) -> teleaf_core::diagnostics::UpdateStatus {
    use teleaf_core::diagnostics::{RELEASES_API_URL, UpdateStatus, evaluate_release_json};
    let mut cmd = std::process::Command::new("curl");
    if let Some(proxy) = proxy_url {
        cmd.args(["--proxy", proxy]);
    }
    let output = cmd
        .args([
            "-fsSL",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: Teleaf",
            RELEASES_API_URL,
        ])
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let body = String::from_utf8_lossy(&out.stdout);
            evaluate_release_json(current, &body)
        }
        Ok(out) => UpdateStatus::Error(format!(
            "网络请求返回错误（退出码 {:?}）",
            out.status.code()
        )),
        Err(err) => UpdateStatus::Error(format!("无法启动更新检查：{err}")),
    }
}
