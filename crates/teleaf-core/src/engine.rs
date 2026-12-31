//! Single-owner, wake-driven session. All projections and pixels are borrowed.
use crate::{
    Command, CoreDelta as D, CoreState, LifecycleEvent, PlatformHost, TdWorker,
    animation::{InlinePool, Player, SharedPixels},
    auth::AuthFlow,
    lock::SessionLock,
    media::{self, DecodeJob, DecodeOutcome, ImageDecoderPool, ImageKey, View},
    send_request,
    store::MediaKind,
    track_presence,
};
use image::RgbaImage;
use std::{collections::VecDeque, sync::Arc, time::Instant};

pub struct CoreEngine {
    state: CoreState,
    worker: TdWorker,
    decoder: ImageDecoderPool,
    // Drop after the worker, and never release it during an auth restart.
    session_lock: Option<SessionLock>,
    host: Arc<dyn PlatformHost>,
    frames: VecDeque<(ImageKey, RgbaImage)>,
    pending: Vec<ImageKey>,
    failed: VecDeque<ImageKey>,
    animation: Player,
    inline: InlinePool,
    background: bool,
    chat_generation: u64,
    preview_generation: u64,
}
impl CoreEngine {
    pub fn new(demo: bool, host: Arc<dyn PlatformHost>) -> Result<Self, String> {
        let (mut state, session_lock, worker) = CoreState::start_session(demo, host.clone())?;
        state.inline_search = true;
        state.video_backend = crate::animation::VideoBackend::Native;
        Ok(Self {
            state,
            worker,
            session_lock,
            decoder: ImageDecoderPool::new(Some(host.waker())),
            inline: InlinePool::native_with_waker(host.waker()),
            animation: Player::native_with_waker(host.waker()),
            host,
            frames: VecDeque::new(),
            pending: Vec::new(),
            failed: VecDeque::new(),
            background: false,
            chat_generation: 0,
            preview_generation: 0,
        })
    }
    pub fn state(&self) -> &CoreState {
        &self.state
    }
    pub fn owns_session_lock(&self) -> bool {
        self.session_lock.is_some()
    }
    pub fn decoded_image(&self, key: ImageKey) -> Option<&RgbaImage> {
        self.frames
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, image)| image)
    }
    pub fn decoded_images(&self) -> impl Iterator<Item = (ImageKey, &RgbaImage)> {
        self.frames.iter().map(|(key, img)| (*key, img))
    }
    pub fn avatar(&self, id: i32) -> Option<&RgbaImage> {
        self.state.avatars.get(id)
    }
    pub fn avatar_count(&self) -> usize {
        self.state.avatars.len()
    }
    pub fn native_inline_video(&self, id: i32) -> Option<&str> {
        if self.background || !self.state.window_focused || self.state.preview_message.is_some() {
            return None;
        }
        self.inline.native_video(id)
    }
    pub fn inline_frame_index(&self, id: i32) -> Option<usize> {
        self.inline.frame_index(id)
    }
    pub fn animation_frame_index(&self) -> Option<usize> {
        self.animation.frame_index()
    }
    pub fn inline_frame(&self, id: i32) -> Option<(&[u8], (u32, u32))> {
        self.inline.frame_rgba(id)
    }
    pub fn shared_animation_frame(&self, file: Option<i32>) -> Option<(SharedPixels, (u32, u32))> {
        match file {
            Some(id) => self.inline.shared_frame(id),
            None => self.animation.shared_frame(),
        }
    }
    fn pump_avatars(&mut self) -> D {
        if !self.background
            && self
                .state
                .avatars
                .pump(&self.state.store, &self.worker, self.host.waker())
        {
            // Avatar frames have a separate cache; the timeline and gallery
            // don't need to upload their (much larger) images again.
            D::AVATARS
        } else {
            D::default()
        }
    }
    pub fn animation_frame(&self) -> Option<(&[u8], (u32, u32))> {
        self.animation.frame_rgba()
    }
    pub fn animation_hint(&self) -> &'static str {
        self.animation.hint()
    }
    pub fn animation_failed(&self) -> bool {
        self.animation.failed()
    }
    pub fn native_animation_video(&self) -> Option<(i32, &str)> {
        self.animation.native_video()
    }
    pub fn animation_playing(&self) -> bool {
        self.animation.playing()
    }
    /// Request a fitted image at host pixel dimensions. Acknowledged by a media wake.
    pub fn request_image(&mut self, key: ImageKey, path: &str) -> Result<(), media::SubmitError> {
        if self.background || self.pending.contains(&key) || self.decoded_image(key).is_some() {
            return Ok(());
        }
        self.decoder.try_submit(DecodeJob {
            key,
            path: path.to_owned(),
            context: (),
        })?;
        self.pending.push(key);
        Ok(())
    }
    pub fn dispatch(&mut self, cmd: Command, now: Instant) -> D {
        if self.background && matches!(cmd, Command::ReportVisibleAvatars(_)) {
            return D::default();
        }
        if matches!(cmd, Command::TogglePreviewAnimation) {
            return if self.animation.toggle(now) {
                D::MEDIA_READY
            } else {
                D::default()
            };
        }
        let mut delta = self.state.dispatch(&self.worker, cmd, now);
        if self.state.restart_if_needed(&mut self.worker, now) {
            self.clear_media();
            delta = D::ALL;
        }
        self.state.sync_notification_view();
        delta |= self.flush_notifications();
        self.update_media();
        if !self.background {
            self.state.service_downloads(&self.worker);
        }
        delta | self.pump_avatars()
    }
    // A frame deadline alone shouldn't rescan the message window for
    // download candidates, draft changes, emoji, avatars and presence.
    // Worker notifications always enter tick, including simultaneous wakes.
    pub fn on_timer(&mut self, now: Instant) -> D {
        if !self.background
            && self
                .state
                .next_sync_deadline(true)
                .is_none_or(|at| at > now)
            && self.state.presence_deadline.is_none_or(|at| at > now)
        {
            return if self.animation.poll(now) | self.inline.poll(now) {
                D::MEDIA_READY
            } else {
                D::default()
            };
        }
        self.tick(now)
    }
    pub fn tick(&mut self, now: Instant) -> D {
        let mut delta = self.state.service(&self.worker, now, !self.background);
        if self.state.restart_if_needed(&mut self.worker, now) {
            self.clear_media();
            delta = D::ALL;
        }
        if self.state.report_viewport(&self.worker, now) {
            delta |= D::CHAT_LIST | D::TIMELINE | D::NOTICE;
        }
        if delta.contains(D::CHAT_LIST) || delta.contains(D::ACTIVE_CHAT) {
            let store = &self.state.store;
            if let Some(chat) = store.active_chat.and_then(|id| store.chat(id)) {
                track_presence(&mut self.state.presence_deadline, store.chat_status(chat));
            }
        }
        self.sync_epochs();
        while let Ok((key, result)) = self.decoder.try_recv() {
            if self.background {
                continue;
            }
            if let Some(i) = self.pending.iter().position(|k| *k == key) {
                self.pending.swap_remove(i);
            }
            match result {
                DecodeOutcome::Ready(Ok(image)) => {
                    if image.len() > media::DECODED_BUDGET {
                        continue;
                    }
                    while self.frames.len() >= 16
                        || self.frames.iter().map(|(_, i)| i.len()).sum::<usize>() + image.len()
                            > media::DECODED_BUDGET
                    {
                        self.frames.pop_front();
                    }
                    self.frames.push_back((key, image));
                    delta |= D::MEDIA_READY;
                }
                DecodeOutcome::Missing(path)
                    if self.state.recover_missing_image(&self.worker, key.0, &path) =>
                {
                    delta |= D::FILES | D::MEDIA_READY | D::NOTICE;
                }
                DecodeOutcome::Missing(_) => {
                    if self.failed.len() >= 128 {
                        self.failed.pop_front();
                    }
                    self.failed.push_back(key);
                    delta |= D::MEDIA_READY;
                }
                DecodeOutcome::Ready(Err(error)) => {
                    if self.failed.len() >= 128 {
                        self.failed.pop_front();
                    }
                    self.failed.push_back(key);
                    if key.3.preview {
                        self.state.notice = Some(error);
                        self.state.notice_error = true;
                        delta |= D::NOTICE;
                    }
                    delta |= D::MEDIA_READY;
                }
                // Even a cancelled job frees a queue slot. A visible tile denied
                // by the bounded queue needs this edge to retry, without polling.
                DecodeOutcome::Superseded | DecodeOutcome::Cancelled => delta |= D::MEDIA_READY,
            }
        }
        self.update_media();
        if !self.background && (self.animation.poll(now) | self.inline.poll(now)) {
            delta |= D::MEDIA_READY;
        }
        delta |= self.flush_notifications();
        delta | self.pump_avatars()
    }
    pub fn next_deadline(&self) -> Option<Instant> {
        // Worker events still wake the host for incoming updates. Do not
        // arm viewport, presence or animation timers on a hidden surface.
        if self.background {
            return None;
        }
        [
            self.state.next_sync_deadline(true),
            self.state.presence_deadline,
            self.animation.deadline(),
            self.inline.deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    pub fn on_lifecycle(&mut self, event: LifecycleEvent, now: Instant) -> D {
        use LifecycleEvent::*;
        if matches!(event, Background | LowMemory) {
            self.state.avatars.clear();
        }
        match event {
            Background => {
                self.background = true;
                self.state.set_window_focus(false, now);
                if let Some(req) = self.state.flush_draft(now, true) {
                    send_request(&mut self.state, &self.worker, req);
                }
                self.state.checkpoint_drafts(now, true);
                self.clear_media();
                self.state.shrink_transient();
                D::COMPOSER | D::MEDIA_READY | D::AVATARS | D::NOTICE
            }
            LowMemory => {
                self.clear_media();
                self.frames.shrink_to_fit();
                self.failed.shrink_to_fit();
                self.pending.shrink_to_fit();
                self.state.shrink_transient();
                D::MEDIA_READY | D::AVATARS
            }
            Foreground | FocusGained | FocusLost => {
                if event == Foreground {
                    self.background = false;
                    if self.state.resume_drafts() {
                        // Drain pending cloud updates before considering any retry.
                        self.host.waker().wake();
                    }
                }
                let focused = event != FocusLost && !self.background;
                self.state.set_window_focus(focused, now);
                if focused {
                    self.update_media();
                    self.state.service_downloads(&self.worker);
                } else {
                    self.animation.stop();
                    self.inline.stop_all();
                }
                let notify_delta = self.flush_notifications();
                D::MEDIA_READY | D::ACTIVE_CHAT | notify_delta
            }
        }
    }
    fn flush_notifications(&mut self) -> D {
        for cmd in self.state.notifications.drain() {
            self.host.send_notification(cmd);
        }
        if let Some(error) = self.host.take_notification_error() {
            self.state.diagnostics.last_notification_status = Some(Err(error.clone()));
            self.state.notice = Some(error);
            self.state.notice_error = true;
            return D::NOTICE | D::SETTINGS;
        }
        D::default()
    }
    fn clear_media(&mut self) {
        self.animation.stop();
        self.inline.stop_all();
        self.decoder.switch_chat();
        self.frames.clear();
        self.failed.clear();
        self.pending.clear();
        while self.decoder.try_recv().is_ok() {}
    }
    fn sync_epochs(&mut self) {
        if self.chat_generation != self.state.chat_generation {
            self.chat_generation = self.state.chat_generation;
            self.state.presence_deadline = None;
            let store = &self.state.store;
            if let Some(chat) = store.active_chat.and_then(|id| store.chat(id)) {
                track_presence(&mut self.state.presence_deadline, store.chat_status(chat));
            }
            self.clear_media();
        }
        if self.preview_generation != self.state.preview_generation {
            self.preview_generation = self.state.preview_generation;
            self.decoder.close_preview();
            self.animation.stop();
            self.frames.retain(|(k, _)| !k.3.preview);
            self.failed.retain(|k| !k.3.preview);
            self.pending.retain(|k| !k.3.preview);
        }
    }
    fn update_media(&mut self) {
        self.sync_epochs();
        if self.background {
            return;
        }
        // Twelve 384² posters fit inside the shared 8 MiB budget. Keeping
        // fewer entries than we request creates a perpetual eviction loop.
        let state = &self.state;
        let media = state
            .preview_message
            .and_then(|id| {
                state
                    .preview_messages()
                    .iter()
                    .find(|m| m.id == id && !state.media_hidden(m))
            })
            .and_then(|m| m.media.as_ref());
        self.inline.begin_frame();
        if state.window_focused
            && state.preview_message.is_none()
            && !state.visible_media.is_empty()
        {
            for (file, path) in state
                .store
                .messages
                .iter()
                .filter(|m| !state.media_hidden(m))
                .filter_map(|m| m.media.as_ref())
                .filter(|m| {
                    m.kind == MediaKind::Animation
                        && m.timeline_id()
                            .is_some_and(|id| state.visible_media.contains(&id))
                })
                .filter_map(|m| {
                    let (file, path) = m.detail_file();
                    path.map(|path| (file, path))
                })
                .take(crate::animation::MAX_INLINE_SLOTS)
            {
                self.inline.request(file, path, (256, 192));
            }
        }
        self.inline.finish_frame();
        if let Some(media) = media {
            let (file, path) = media.detail_file();
            let Some(path) = path else {
                self.animation.stop();
                return;
            };
            if media.kind == MediaKind::Animation && state.window_focused {
                self.animation.request(file, path, (384, 288));
            } else if matches!(media.kind, MediaKind::Photo | MediaKind::Sticker) {
                self.animation.stop();
                let key = (file, 1440, 1440, state.preview_view.preview_frame());
                if !self.failed.contains(&key)
                    && !self.pending.contains(&key)
                    && self.decoded_image(key).is_none()
                {
                    let path = path.to_owned();
                    let _ = self.request_image(key, &path);
                }
            } else {
                self.animation.stop();
            }
        } else {
            // The picker and the viewer are mutually exclusive. Reuse the
            // preview worker for one visible tile instead of spawning per cell.
            if let Some(detail) = state.visible_sticker_animation()
                && let Some(path) = detail.path.as_deref()
            {
                self.animation.request(detail.file_id, path, (136, 136));
            } else {
                self.animation.stop();
            }
            for i in 0..self.state.visible_media.len().min(12) {
                let id = self.state.visible_media[i];
                let key = (
                    id,
                    384,
                    384,
                    View {
                        inline: true,
                        ..View::default()
                    },
                );
                if self.pending.contains(&key)
                    || self.failed.contains(&key)
                    || self.decoded_image(key).is_some()
                {
                    continue;
                }
                if let Some(path) = self
                    .state
                    .active_messages()
                    .iter()
                    .filter(|m| !self.state.media_hidden(m))
                    .filter_map(|m| m.media.as_ref())
                    .find(|m| m.file_id == id && m.timeline_id() == Some(id))
                    .and_then(|m| m.path.clone())
                {
                    let _ = self.request_image(key, &path);
                }
            }
        }
    }
}
impl Drop for CoreEngine {
    fn drop(&mut self) {
        self.state.finish_session(&self.worker, Instant::now());
        self.worker.finish();
    }
}

impl CoreState {
    /// Start a session for a host with its own media backend. Keep the lock until worker shutdown.
    pub fn start_session(
        demo: bool,
        host: Arc<dyn PlatformHost>,
    ) -> Result<(Self, Option<SessionLock>, TdWorker), String> {
        let (state, session_lock, worker) = if demo {
            let mut state = CoreState::new(AuthFlow::empty(), host.clone());
            state.demo = true;
            // Use the offline worker to exercise draft deadlines without writing an account.
            state.demo_drafts = true;
            (state, None, TdWorker::spawn_demo_with_waker(host.waker()))
        } else {
            let dir = host.data_dir()?;
            let lock = SessionLock::acquire(&dir)?;
            let mut state = CoreState::new(AuthFlow::new_at(&dir), host.clone());
            state.configure_directory(dir);
            (state, Some(lock), TdWorker::spawn_with_waker(host.waker()))
        };
        Ok((state, session_lock, worker))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{ClipboardPayload, NoopWaker, NotifyCommand, WakeHandle};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    #[derive(Default)]
    struct ErrorHost {
        err: Mutex<Option<String>>,
    }

    impl PlatformHost for ErrorHost {
        fn data_dir(&self) -> Result<PathBuf, String> {
            Err("no test directory".into())
        }
        fn open_url(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn open_file(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn read_clipboard(&self) -> Result<ClipboardPayload, String> {
            Err("empty".into())
        }
        fn write_clipboard_text(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn send_notification(&self, _: NotifyCommand) {}
        fn take_notification_error(&self) -> Option<String> {
            self.err.lock().unwrap().take()
        }
        fn waker(&self) -> Arc<dyn WakeHandle> {
            Arc::new(NoopWaker)
        }
    }

    #[test]
    fn host_notification_errors_and_test_status_surface_in_notices_and_diagnostics() {
        let host = Arc::new(ErrorHost {
            err: Mutex::new(Some(
                "桌面通知不可用：Windows 阻止了 Teleaf 弹出通知".into(),
            )),
        });
        let mut engine = CoreEngine::new(true, host).unwrap();
        let delta = engine.tick(Instant::now());
        assert!(delta.contains(D::NOTICE | D::SETTINGS));
        assert!(engine.state().notice_error);
        assert_eq!(
            engine.state().notice.as_deref(),
            Some("桌面通知不可用：Windows 阻止了 Teleaf 弹出通知")
        );
        assert_eq!(
            engine.state().diagnostics.last_notification_status,
            Some(Err("桌面通知不可用：Windows 阻止了 Teleaf 弹出通知".into()))
        );

        let ok_delta = engine.dispatch(
            Command::ReportNotificationStatus(Ok("已发送测试通知（Windows Toast）".into())),
            Instant::now(),
        );
        assert!(ok_delta.contains(D::NOTICE | D::SETTINGS));
        assert!(!engine.state().notice_error);
        assert_eq!(
            engine.state().notice.as_deref(),
            Some("已发送测试通知（Windows Toast）")
        );
        assert_eq!(
            engine.state().diagnostics.last_notification_status,
            Some(Ok("已发送测试通知（Windows Toast）".into()))
        );
    }
}
