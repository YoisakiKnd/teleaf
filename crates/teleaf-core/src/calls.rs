//! 1v1 Voice Call TDLib signaling state machine, on-demand CallBackend trait, and Stories viewer.
use crate::{
    CoreState, TdWorker, actions, send_request,
    store::{Sender, integer},
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Instant};

pub const MAX_ACTIVE_STORIES: usize = 16;

fn bounded_str(v: Option<&Value>, limit: usize) -> String {
    v.and_then(Value::as_str)
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// On-demand VoIP audio capture/playback & transport backend.
/// Created only when a call enters `Ready` and dropped immediately on hangup.
pub trait CallBackend: Send {
    fn start(&mut self, call_id: i32, is_outgoing: bool) -> Result<(), String>;
    fn set_muted(&mut self, muted: bool);
    fn on_signaling_data(&mut self, data_base64: &str);
    fn stop(&mut self);
}

pub type CallBackendFactory = Arc<dyn Fn() -> Box<dyn CallBackend> + Send + Sync>;

/// Default lightweight no-op signaling backend when native VoIP library isn't linked.
pub struct SignalingOnlyCallBackend {
    pub active_call: Option<i32>,
    pub muted: bool,
}

impl CallBackend for SignalingOnlyCallBackend {
    fn start(&mut self, call_id: i32, _is_outgoing: bool) -> Result<(), String> {
        self.active_call = Some(call_id);
        Ok(())
    }
    fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }
    fn on_signaling_data(&mut self, _data_base64: &str) {}
    fn stop(&mut self) {
        self.active_call = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallPhase {
    Pending,
    ExchangingKeys,
    Ready,
    HangingUp,
    Discarded,
    Error,
}

impl CallPhase {
    pub const fn label(self, outgoing: bool) -> &'static str {
        match self {
            Self::Pending => {
                if outgoing {
                    "正在呼叫…"
                } else {
                    "来电振铃…"
                }
            }
            Self::ExchangingKeys => "正在建立端到端加密…",
            Self::Ready => "通话中",
            Self::HangingUp => "正在挂断…",
            Self::Discarded => "通话已结束",
            Self::Error => "通话连接失败",
        }
    }

    fn from_tdlib(state: &Value) -> Self {
        match state["@type"].as_str().unwrap_or_default() {
            "callStatePending" => Self::Pending,
            "callStateExchangingKeys" => Self::ExchangingKeys,
            "callStateReady" => Self::Ready,
            "callStateHangingUp" => Self::HangingUp,
            "callStateDiscarded" => Self::Discarded,
            "callStateError" => Self::Error,
            _ => Self::Pending,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveCall {
    pub id: i32,
    pub user_id: i64,
    pub peer_name: String,
    pub is_outgoing: bool,
    pub is_video: bool,
    pub phase: CallPhase,
    pub muted: bool,
    pub started_at: Option<Instant>,
    pub discard_reason: String,
}

impl ActiveCall {
    pub fn duration_secs(&self, now: Instant) -> u64 {
        self.started_at
            .map(|t| now.saturating_duration_since(t).as_secs())
            .unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryItem {
    pub story_id: i32,
    pub sender_chat_id: i64,
    pub date: i64,
    pub caption: String,
    pub is_video: bool,
    pub file_id: Option<i32>,
    pub media_path: Option<String>,
    pub viewed: bool,
}

fn completed_local_path(file: &Value) -> Option<String> {
    if file["local"]["is_downloading_completed"] != true {
        return None;
    }
    let path = file["local"]["path"].as_str()?.trim();
    (!path.is_empty()).then(|| path.to_owned())
}

fn parse_story_media(story: &Value) -> (bool, Option<i32>, Option<String>) {
    let content = &story["content"];
    match content["@type"].as_str().unwrap_or_default() {
        "storyContentPhoto" => {
            if let Some(file) = content["photo"]["sizes"]
                .as_array()
                .and_then(|s| s.last())
                .map(|sz| &sz["photo"])
            {
                let fid = i32::try_from(integer(file.get("id")))
                    .ok()
                    .filter(|&id| id > 0);
                return (false, fid, completed_local_path(file));
            }
            (false, None, None)
        }
        "storyContentVideo" => {
            let thumb_file = &content["video"]["thumbnail"]["file"];
            let fid = i32::try_from(integer(thumb_file.get("id")))
                .ok()
                .filter(|&id| id > 0);
            (true, fid, completed_local_path(thumb_file))
        }
        _ => (false, None, None),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoryViewer {
    pub chat_id: i64,
    pub stories: Vec<StoryItem>,
    pub current: usize,
    pub loading: bool,
}

#[derive(Default)]
pub struct CallAndStoryState {
    pub active_call: Option<ActiveCall>,
    backend: Option<Box<dyn CallBackend>>,
    backend_factory: Option<CallBackendFactory>,
    pub story_viewer: Option<StoryViewer>,
    pending_stories: Option<(String, i64)>,
}

impl CallAndStoryState {
    pub fn set_backend_factory(&mut self, factory: CallBackendFactory) {
        self.backend_factory = Some(factory);
    }

    pub fn has_audio_backend(&self) -> bool {
        self.backend_factory.is_some()
    }

    pub fn has_live_backend(&self) -> bool {
        self.backend.is_some()
    }

    fn ensure_backend(&mut self, call_id: i32, is_outgoing: bool) {
        if self.backend.is_some() {
            return;
        }
        let mut backend: Box<dyn CallBackend> = match &self.backend_factory {
            Some(f) => f(),
            None => Box::new(SignalingOnlyCallBackend {
                active_call: None,
                muted: false,
            }),
        };
        let _ = backend.start(call_id, is_outgoing);
        self.backend = Some(backend);
    }

    fn drop_backend(&mut self) {
        if let Some(mut b) = self.backend.take() {
            b.stop();
        }
    }
}

impl CoreState {
    pub fn start_voice_call(&mut self, worker: &TdWorker, user_id: i64) {
        if self.calls.active_call.is_some() {
            self.notice = Some("当前已有正在进行的通话".into());
            self.notice_error = true;
            return;
        }
        let peer_name = self
            .store
            .sender_name(Sender::User(user_id))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("用户 {user_id}"));
        if self.demo {
            self.calls.active_call = Some(ActiveCall {
                id: 9001,
                user_id,
                peer_name,
                is_outgoing: true,
                is_video: false,
                phase: CallPhase::Ready,
                muted: false,
                started_at: Some(Instant::now()),
                discard_reason: String::new(),
            });
            self.calls.ensure_backend(9001, true);
            self.notice = Some("演示语音通话已接通".into());
            self.notice_error = false;
            return;
        }
        if send_request(self, worker, actions::create_call(user_id, false)) {
            self.calls.active_call = Some(ActiveCall {
                id: 0,
                user_id,
                peer_name,
                is_outgoing: true,
                is_video: false,
                phase: CallPhase::Pending,
                muted: false,
                started_at: None,
                discard_reason: String::new(),
            });
            self.notice = Some("正在发起语音通话…".into());
            self.notice_error = false;
        }
    }

    pub fn accept_voice_call(&mut self, worker: &TdWorker) {
        let Some(call) = &mut self.calls.active_call else {
            return;
        };
        if call.phase != CallPhase::Pending || call.is_outgoing {
            return;
        }
        let call_id = call.id;
        if self.demo {
            call.phase = CallPhase::Ready;
            call.started_at = Some(Instant::now());
            self.calls.ensure_backend(call_id, false);
            return;
        }
        if send_request(self, worker, actions::accept_call(call_id))
            && let Some(call) = &mut self.calls.active_call
        {
            call.phase = CallPhase::ExchangingKeys;
        }
    }

    pub fn discard_voice_call(&mut self, worker: &TdWorker) {
        let Some(call) = self.calls.active_call.take() else {
            return;
        };
        let duration = call.duration_secs(Instant::now()) as i32;
        self.calls.drop_backend();
        if !self.demo && call.id > 0 {
            send_request(
                self,
                worker,
                actions::discard_call(call.id, false, duration, call.is_video),
            );
        }
        self.notice = Some("通话已挂断".into());
        self.notice_error = false;
    }

    pub fn toggle_call_mute(&mut self) {
        if let Some(call) = &mut self.calls.active_call {
            call.muted = !call.muted;
            let muted = call.muted;
            if let Some(backend) = &mut self.calls.backend {
                backend.set_muted(muted);
            }
        }
    }

    pub fn send_call_signaling(&mut self, worker: &TdWorker, data_base64: &str) {
        let Some(call_id) = self.calls.active_call.as_ref().map(|c| c.id) else {
            return;
        };
        if call_id > 0 {
            send_request(
                self,
                worker,
                actions::send_call_signaling_data(call_id, data_base64),
            );
        }
    }

    pub fn observe_call_update(&mut self, value: &Value) -> bool {
        match value["@type"].as_str().unwrap_or_default() {
            "updateCall" => {
                let call = &value["call"];
                let call_id = integer(call.get("id")) as i32;
                let user_id = integer(call.get("user_id"));
                let is_outgoing = call["is_outgoing"] == true;
                let is_video = call["is_video"] == true;
                let phase = CallPhase::from_tdlib(&call["state"]);
                if matches!(phase, CallPhase::Discarded | CallPhase::Error) {
                    self.calls.drop_backend();
                    self.calls.active_call = None;
                    return true;
                }
                let peer_name = self
                    .store
                    .sender_name(Sender::User(user_id))
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("用户 {user_id}"));
                let prev_started = self
                    .calls
                    .active_call
                    .as_ref()
                    .filter(|c| c.id == call_id || c.id == 0)
                    .and_then(|c| c.started_at);
                let prev_muted = self.calls.active_call.as_ref().is_some_and(|c| c.muted);
                let started_at = if phase == CallPhase::Ready {
                    self.calls.ensure_backend(call_id, is_outgoing);
                    prev_started.or_else(|| Some(Instant::now()))
                } else {
                    prev_started
                };
                self.calls.active_call = Some(ActiveCall {
                    id: call_id,
                    user_id,
                    peer_name,
                    is_outgoing,
                    is_video,
                    phase,
                    muted: prev_muted,
                    started_at,
                    discard_reason: String::new(),
                });
                true
            }
            "updateNewCallSignalingData" => {
                let call_id = integer(value.get("call_id")) as i32;
                if self
                    .calls
                    .active_call
                    .as_ref()
                    .is_some_and(|c| c.id == call_id)
                    && let Some(data) = value["data"].as_str()
                    && let Some(backend) = &mut self.calls.backend
                {
                    backend.on_signaling_data(data);
                }
                false
            }
            _ => false,
        }
    }

    pub fn open_chat_stories(&mut self, worker: &TdWorker, chat_id: i64) {
        self.close_overlays();
        if self.demo {
            self.calls.story_viewer = Some(StoryViewer {
                chat_id,
                stories: vec![StoryItem {
                    story_id: 1,
                    sender_chat_id: chat_id,
                    date: crate::store::unix_now(),
                    caption: "演示故事：欢迎体验 Teleaf v0.5.0 故事查看器 🌿".into(),
                    is_video: false,
                    file_id: None,
                    media_path: None,
                    viewed: true,
                }],
                current: 0,
                loading: false,
            });
            return;
        }
        self.calls.story_viewer = Some(StoryViewer {
            chat_id,
            stories: Vec::new(),
            current: 0,
            loading: true,
        });
        let generation = self.next_sync_generation();
        let extra = format!("stories:{chat_id}:{generation}");
        if send_request(
            self,
            worker,
            json!({"@type": "getChatActiveStories", "chat_id": chat_id, "@extra": extra}),
        ) {
            self.calls.pending_stories = Some((extra, chat_id));
        }
    }

    pub fn step_story(&mut self, worker: &TdWorker, delta: isize) {
        let Some(viewer) = &mut self.calls.story_viewer else {
            return;
        };
        if viewer.stories.is_empty() {
            return;
        }
        let prev = viewer.stories[viewer.current].clone();
        let next = viewer
            .current
            .saturating_add_signed(delta)
            .min(viewer.stories.len() - 1);
        if next != viewer.current {
            viewer.current = next;
            let cur = viewer.stories[next].clone();
            viewer.stories[next].viewed = true;
            if !self.demo {
                send_request(
                    self,
                    worker,
                    actions::close_story(prev.sender_chat_id, prev.story_id),
                );
                send_request(
                    self,
                    worker,
                    actions::open_story(cur.sender_chat_id, cur.story_id),
                );
                if cur.file_id.is_none() {
                    send_request(
                        self,
                        worker,
                        actions::get_story(cur.sender_chat_id, cur.story_id),
                    );
                } else if let Some(fid) = cur.file_id
                    && cur.media_path.is_none()
                {
                    send_request(
                        self,
                        worker,
                        json!({"@type":"downloadFile","file_id":fid,"priority":16,"synchronous":false}),
                    );
                }
            }
        }
    }

    pub fn close_story_viewer(&mut self, worker: &TdWorker) {
        if let Some(viewer) = self.calls.story_viewer.take()
            && let Some(cur) = viewer.stories.get(viewer.current)
            && !self.demo
        {
            send_request(
                self,
                worker,
                actions::close_story(cur.sender_chat_id, cur.story_id),
            );
        }
    }

    pub fn observe_story_file(&mut self, value: &Value) -> bool {
        let Some(viewer) = &mut self.calls.story_viewer else {
            return false;
        };
        let file = match value["@type"].as_str() {
            Some("updateFile") => &value["file"],
            Some("file") => value,
            _ => return false,
        };
        let Ok(fid) = i32::try_from(integer(file.get("id"))) else {
            return false;
        };
        if fid <= 0 {
            return false;
        }
        let Some(path) = completed_local_path(file) else {
            return false;
        };
        let mut changed = false;
        for story in &mut viewer.stories {
            if story.file_id == Some(fid) && story.media_path.as_deref() != Some(path.as_str()) {
                story.media_path = Some(path.clone());
                changed = true;
            }
        }
        changed
    }

    pub fn receive_stories(&mut self, value: &Value) -> Option<(Option<Value>, bool)> {
        let extra = value["@extra"].as_str()?;
        if let Some(rest) = extra.strip_prefix("story-detail:") {
            let mut parts = rest.split(':');
            let chat_id: i64 = parts.next()?.parse().ok()?;
            let story_id: i32 = parts.next()?.parse().ok()?;
            let Some(viewer) = &mut self.calls.story_viewer else {
                return Some((None, false));
            };
            if viewer.chat_id != chat_id || value["@type"] != "story" {
                return Some((None, false));
            }
            let Some(item) = viewer.stories.iter_mut().find(|s| s.story_id == story_id) else {
                return Some((None, false));
            };
            let caption = bounded_str(value.pointer("/caption/text"), 200);
            if !caption.is_empty() {
                item.caption = caption;
            }
            let (is_video, file_id, media_path) = parse_story_media(value);
            item.is_video = is_video;
            item.file_id = file_id;
            item.media_path = media_path;
            let next_req = match (item.file_id, item.media_path.is_some()) {
                (Some(fid), false) => Some(
                    json!({"@type":"downloadFile","file_id":fid,"priority":16,"synchronous":false}),
                ),
                _ => None,
            };
            return Some((next_req, true));
        }
        if !extra.starts_with("stories:") {
            return None;
        }
        let Some((_, chat_id)) = self.calls.pending_stories.take_if(|(tag, _)| tag == extra) else {
            return Some((None, false));
        };
        let Some(viewer) = &mut self.calls.story_viewer else {
            return Some((None, false));
        };
        if viewer.chat_id != chat_id {
            return Some((None, false));
        };
        viewer.loading = false;
        if value["@type"] == "chatActiveStories" {
            viewer.stories = value["stories"]
                .as_array()
                .into_iter()
                .flatten()
                .take(MAX_ACTIVE_STORIES)
                .filter_map(|info| {
                    let story_id = integer(info.get("story_id").or_else(|| info.get("id"))) as i32;
                    if story_id <= 0 {
                        return None;
                    }
                    let (is_video, file_id, media_path) = parse_story_media(info);
                    Some(StoryItem {
                        story_id,
                        sender_chat_id: chat_id,
                        date: integer(info.get("date")),
                        caption: bounded_str(info.pointer("/caption/text"), 200),
                        is_video,
                        file_id,
                        media_path,
                        viewed: false,
                    })
                })
                .collect();
            if let Some(first) = viewer.stories.first() {
                if first.file_id.is_none() {
                    return Some((
                        Some(actions::get_story(first.sender_chat_id, first.story_id)),
                        true,
                    ));
                }
                return Some((
                    Some(actions::open_story(first.sender_chat_id, first.story_id)),
                    true,
                ));
            }
        }
        Some((None, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        auth::AuthFlow,
        host::TestHost,
        tdlib::{TdCommand, TdEvent},
    };

    #[test]
    fn voice_call_state_machine_loads_backend_only_when_ready_and_drops_on_discard() {
        let mut s = CoreState::new(AuthFlow::empty(), Arc::new(TestHost::default()));
        s.auth.state = "authorizationStateReady".into();
        let (worker, rx) = TdWorker::test_pair();
        s.start_voice_call(&worker, 88);
        assert!(s.calls.active_call.is_some());
        assert!(!s.calls.has_live_backend());
        let sent: Vec<Value> = rx
            .try_iter()
            .filter_map(|c| match c {
                TdCommand::Request(v) => Some(v),
                _ => None,
            })
            .collect();
        assert_eq!(sent[0]["@type"], "createCall");

        // Transition to Ready -> backend instantiated on demand!
        s.apply(TdEvent::Update(json!({
            "@type": "updateCall",
            "call": {
                "id": 55,
                "user_id": 88,
                "is_outgoing": true,
                "is_video": false,
                "state": {"@type": "callStateReady"}
            }
        })));
        assert!(s.calls.has_live_backend());
        assert_eq!(
            s.calls.active_call.as_ref().unwrap().phase,
            CallPhase::Ready
        );

        // Toggle mute
        s.toggle_call_mute();
        assert!(s.calls.active_call.as_ref().unwrap().muted);

        // Discard -> backend dropped immediately!
        s.discard_voice_call(&worker);
        assert!(s.calls.active_call.is_none());
        assert!(!s.calls.has_live_backend());
    }
}
