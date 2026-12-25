use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::InputMode;
pub use crate::host::ClipboardPayload as Content;
pub use crate::staging::TemporaryImage;
type ResultMessage = (i64, InputMode, Result<Content, String>);
#[derive(Default)]
pub struct State {
    pending: Option<Receiver<ResultMessage>>,
    busy: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    completed: std::collections::VecDeque<(i64, i64)>,
    failed_sends: std::collections::VecDeque<(i64, i64, i64)>,
    submitted: Vec<Upload>,
    sent: std::collections::VecDeque<SentSource>,
    upload_id: u64,
}
struct SentSource {
    chat: i64,
    message: i64,
    file: i32,
    source: Arc<TemporaryImage>,
}

struct Upload {
    tag: String,
    chat: i64,
    files: Vec<Arc<TemporaryImage>>,
    pending: Vec<(i64, bool)>,
}

impl State {
    #[cfg(any(test, feature = "test-support"))]
    pub fn queued(chat: i64, mode: InputMode, content: Content) -> Self {
        let (sender, receiver) = mpsc::sync_channel(1);
        sender
            .send((chat, mode, Ok(content)))
            .unwrap_or_else(|_| panic!("test channel"));
        let mut state = Self::default();
        state.pending = Some(receiver);
        state
    }

    pub fn start(
        &mut self,
        chat: i64,
        mode: InputMode,
        host: Arc<dyn crate::host::PlatformHost>,
    ) -> bool {
        if self.pending.is_some() || self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        self.pending = Some(receiver);
        self.cancelled = Arc::default();
        let cancelled = Arc::clone(&self.cancelled);
        let busy = Arc::clone(&self.busy);
        std::thread::spawn(move || {
            let result = host.read_clipboard_until(&cancelled);
            busy.store(false, Ordering::Release);
            let _ = sender.send((chat, mode, result));
            host.waker().wake();
        });
        true
    }
    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.pending = None;
    }
    pub fn poll(&mut self) -> Option<ResultMessage> {
        match self.pending.as_ref()?.try_recv() {
            Ok(result) => {
                self.pending = None;
                Some(result)
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }
    pub fn budget(&self, queue: &[Arc<TemporaryImage>]) -> (u64, usize) {
        self.budget_with(queue.iter())
    }

    pub(crate) fn budget_with<'a>(
        &'a self,
        queue: impl Iterator<Item = &'a Arc<TemporaryImage>>,
    ) -> (u64, usize) {
        // Until acknowledgement the retry picker and upload may share a source.
        let mut seen = std::collections::HashSet::new();
        let files = self
            .submitted
            .iter()
            .flat_map(|upload| &upload.files)
            .chain(self.sent.iter().map(|s| &s.source))
            .chain(queue)
            .filter(|image| seen.insert(Arc::as_ptr(image)));
        crate::staging::remaining_budget(files.map(Arc::as_ref))
    }

    pub fn can_stage(&self, queue: &[Arc<TemporaryImage>], image: &TemporaryImage) -> bool {
        let (bytes, count) = self.budget(queue);
        count > 0 && image.bytes <= bytes
    }

    pub fn upload_tag(&mut self) -> String {
        self.upload_id = self.upload_id.wrapping_add(1);
        format!("attachment:{}", self.upload_id)
    }

    pub fn submitted(&mut self, tag: String, files: Vec<Arc<TemporaryImage>>) {
        self.submitted.push(Upload {
            tag,
            files,
            chat: 0,
            pending: Vec::new(),
        });
    }

    pub(crate) fn clear_sent(&mut self) {
        self.sent.clear();
    }

    // TDLib can keep the upload's original local path even after it has a
    // remote file ID. Lease only our own submitted files still referenced by
    // the final message. No pixel copies, and never adopt an arbitrary path.
    fn keep_sent(&mut self, message: &serde_json::Value) {
        let (Some(chat), Some(id)) = (message["chat_id"].as_i64(), message["id"].as_i64()) else {
            return;
        };
        let content = &message["content"];
        if !message["sending_state"].is_null()
            || !message["self_destruct_type"].is_null()
            || content["is_secret"] == true
            || message["is_outgoing"] != true
        {
            return;
        }
        let Some(media) = crate::store::media_ref(content) else {
            return;
        };
        for (file, location) in [(media.file_id, media.path.as_deref()), media.detail_file()] {
            let Some(path) = location else {
                continue;
            };
            if file <= 0
                || self
                    .sent
                    .iter()
                    .any(|s| (s.chat, s.message, s.file) == (chat, id, file))
            {
                continue;
            }
            let Some(source) = self
                .submitted
                .iter()
                .filter(|u| u.chat == 0 || u.chat == chat)
                .flat_map(|u| &u.files)
                .chain(self.sent.iter().map(|s| &s.source))
                .find(|source| source.matches_path(path))
            else {
                continue;
            };
            self.sent.push_back(SentSource {
                chat,
                message: id,
                file,
                source: source.clone(),
            });
        }
        while self.sent.len() > 16
            || self.sent.iter().map(|s| s.source.bytes).sum::<u64>() > 32 * 1024 * 1024
        {
            self.sent.pop_front();
        }
    }

    fn refresh_sent(&mut self, value: &serde_json::Value) {
        match value["@type"].as_str() {
            Some("updateFile" | "file") => {
                let file = value.get("file").unwrap_or(value);
                if file["local"]["is_downloading_completed"] == true
                    && let Some(path) = file["local"]["path"].as_str().filter(|p| !p.is_empty())
                {
                    self.sent
                        .retain(|s| file["id"] != s.file || s.source.matches_path(path));
                }
            }
            Some("updateMessageContent") => {
                let content = &value["new_content"];
                let media =
                    crate::store::media_ref(content).filter(|_| content["is_secret"] != true);
                self.sent.retain(|s| {
                    value["chat_id"] != s.chat
                        || value["message_id"] != s.message
                        || media.as_ref().is_some_and(|m| {
                            [(m.file_id, m.path.as_deref()), m.detail_file()]
                                .iter()
                                .any(|(id, path)| {
                                    *id == s.file && path.is_some_and(|p| s.source.matches_path(p))
                                })
                        })
                });
            }
            _ => {}
        }
    }

    pub fn observe_upload(&mut self, value: &serde_json::Value) {
        let kind = value["@type"].as_str();
        if !self.sent.is_empty() {
            self.refresh_sent(value);
        }
        if let Some(tag) = value["@extra"].as_str()
            && let Some(index) = self.submitted.iter().position(|upload| upload.tag == tag)
        {
            let messages: &[serde_json::Value] = match kind {
                Some("message") => std::slice::from_ref(value),
                Some("messages") => value["messages"].as_array().map_or(&[], Vec::as_slice),
                _ => &[],
            };
            for message in messages {
                self.keep_sent(message);
            }
            let upload = &mut self.submitted[index];
            for message in messages {
                if matches!(
                    message["sending_state"]["@type"].as_str(),
                    Some("messageSendingStatePending" | "messageSendingStateFailed")
                ) && let (Some(chat), Some(id)) =
                    (message["chat_id"].as_i64(), message["id"].as_i64())
                {
                    if self.completed.contains(&(chat, id)) {
                        continue;
                    }
                    let (id, failed) = if let Some(pos) = self
                        .failed_sends
                        .iter()
                        .position(|(c, old, _)| *c == chat && *old == id)
                    {
                        let (_, _, new) = self.failed_sends.remove(pos).unwrap();
                        (new, true)
                    } else {
                        (
                            id,
                            message["sending_state"]["@type"] == "messageSendingStateFailed",
                        )
                    };
                    if self.completed.contains(&(chat, id)) {
                        continue;
                    }
                    upload.chat = chat;
                    upload.pending.push((id, failed));
                }
            }
            if upload.pending.is_empty() {
                self.submitted.remove(index);
            }
            self.prune_failed();
        } else if kind == Some("updateMessageSendFailed")
            && let (Some(chat), Some(old)) = (
                value["message"]["chat_id"].as_i64(),
                value["old_message_id"].as_i64(),
            )
        {
            let new = value["message"]["id"].as_i64().unwrap_or(old);
            if let Some(index) = self
                .submitted
                .iter()
                .position(|u| u.chat == chat && u.pending.iter().any(|(id, _)| *id == old))
            {
                let mut upload = self.submitted.remove(index);
                for pending in &mut upload.pending {
                    if pending.0 == old {
                        *pending = (new, true);
                    }
                }
                self.submitted.push(upload);
                self.prune_failed();
            } else {
                if self.failed_sends.len() >= 256 {
                    self.failed_sends.pop_front();
                }
                self.failed_sends.push_back((chat, old, new));
            }
        } else if kind == Some("updateMessageSendSucceeded")
            && let (Some(chat), Some(id)) = (
                value["message"]["chat_id"].as_i64(),
                value["old_message_id"].as_i64(),
            )
        {
            self.keep_sent(&value["message"]);
            self.complete(chat, id);
        } else if kind == Some("updateDeleteMessages")
            && let (Some(chat), Some(ids)) =
                (value["chat_id"].as_i64(), value["message_ids"].as_array())
        {
            for id in ids.iter().filter_map(|v| v.as_i64()) {
                self.sent.retain(|s| (s.chat, s.message) != (chat, id));
                self.complete(chat, id);
            }
        }
    }
    // Only evict albums whose remaining items have all failed. Keep active
    // uploads under the separate staging budget, even during retry storms.
    fn prune_failed(&mut self) {
        let (mut count, mut bytes) = (0, 0);
        for index in (0..self.submitted.len()).rev() {
            let upload = &self.submitted[index];
            if upload.pending.is_empty() || upload.pending.iter().any(|(_, failed)| !failed) {
                continue;
            }
            count += 1;
            bytes += upload.files.iter().map(|file| file.bytes).sum::<u64>();
            if count > 64 || (count > 1 && bytes > 128 * 1024 * 1024) {
                self.submitted.remove(index);
            }
        }
    }
    fn complete(&mut self, chat: i64, id: i64) {
        if self.completed.len() >= 1024 {
            self.completed.pop_front();
        }
        self.completed.push_back((chat, id));
        self.submitted.retain_mut(|upload| {
            if upload.chat == chat && !upload.pending.is_empty() {
                upload.pending.retain(|(pending, _)| *pending != id);
                return !upload.pending.is_empty();
            }
            true
        });
        self.prune_failed();
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
pub(crate) fn test_image() -> TemporaryImage {
    crate::staging::stage_image(1, 1, &[255, 0, 0, 255]).unwrap()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::staging::stage_image;
    fn document(id: i64, path: &std::path::Path) -> serde_json::Value {
        serde_json::json!({"@type":"message","chat_id":7,"id":id,"is_outgoing":true,"content":{"@type":"messageDocument","document":{"document":{"id":id,"local":{"is_downloading_completed":true,"path":path}}}}})
    }

    #[test]
    fn sent_sources_handle_early_album_success_retry_and_path_replacement() {
        use serde_json::json;
        let mut state = State::default();
        let a = test_image();
        let b = test_image();
        let (first, second) = (a.path.clone(), b.path.clone());
        let bytes = a.bytes + b.bytes;
        state.submitted("album".into(), vec![Arc::new(a), Arc::new(b)]);
        let sent = document(11, &first.canonicalize().unwrap());
        assert!(
            state.submitted[0].files[0]
                .matches_path(first.canonicalize().unwrap().to_str().unwrap())
        );
        state.observe_upload(
            &json!({"@type":"updateMessageSendSucceeded","old_message_id":1,"message":sent}),
        );
        state.observe_upload(&json!({"@type":"messages","@extra":"album","messages":[{"chat_id":7,"id":1,"sending_state":{"@type":"messageSendingStatePending"}},{"chat_id":7,"id":2,"sending_state":{"@type":"messageSendingStatePending"}}]}));
        assert_eq!(state.budget(&[]).0, crate::staging::MAX_BYTES - bytes);
        state.observe_upload(&json!({"@type":"updateMessageSendFailed","old_message_id":2,"message":{"id":3,"chat_id":7}}));
        assert!(first.exists() && second.exists());
        state.observe_upload(&json!({"@type":"updateMessageSendSucceeded","old_message_id":3,"message":document(12,&second)}));
        assert!(state.submitted.is_empty());
        state.observe_upload(&json!({"@type":"updateMessageContent","chat_id":7,"message_id":11,"new_content":sent["content"]}));
        state.observe_upload(
            &json!({"@type":"updateDeleteMessages","chat_id":8,"message_ids":[11,12]}),
        );
        assert!(first.exists() && second.exists());
        state.observe_upload(&json!({"@type":"updateFile","file":{"id":11,"local":{"is_downloading_completed":true,"path":"tdlib/copy"}}}));
        assert!(!first.exists() && second.exists());
        state.clear_sent();
        assert!(!second.exists());
    }

    #[test]
    fn sent_sources_are_bounded_and_never_adopt_unrelated_or_secret_files() {
        let mut state = State::default();
        let mut paths = vec![];
        let other = test_image();
        for id in 1..=102 {
            let mut image = test_image();
            image.bytes = if id <= 50 { 1 } else { 8 * 1024 * 1024 };
            let path = image.path.clone();
            let mut message = document(id, if id == 101 { &other.path } else { &path });
            if id == 102 {
                message["self_destruct_type"] =
                    serde_json::json!({"@type":"messageSelfDestructTypeImmediately"});
            }
            message["@extra"] = "sent".into();
            state.submitted("sent".into(), vec![Arc::new(image)]);
            state.observe_upload(&message);
            if id == 50 {
                assert_eq!(state.sent.len(), 16);
            }
            paths.push(path);
        }
        assert_eq!(paths.iter().filter(|p| p.exists()).count(), 4);
        assert!(paths[96..100].iter().all(|p| p.exists()));
        drop(state);
        assert!(paths.iter().all(|p| !p.exists()));
        assert!(other.path.exists());
    }

    #[test]
    fn retry_and_early_album_completion_keep_only_live_files() {
        use serde_json::json;
        let mut state = State::default();
        let image = test_image();
        let path = image.path.clone();
        state.submitted("album".into(), vec![Arc::new(image)]);
        state.observe_upload(&json!({"@type":"updateMessageSendSucceeded","old_message_id":1,"message":{"chat_id":7}}));
        state.observe_upload(&json!({"@type":"messages","@extra":"album","messages":[{"chat_id":7,"id":1,"sending_state":{"@type":"messageSendingStatePending"}},{"chat_id":7,"id":2,"sending_state":{"@type":"messageSendingStatePending"}}]}));
        state.observe_upload(
            &json!({"@type":"updateMessageSendFailed","old_message_id":2,"message":{"chat_id":7}}),
        );
        assert!(path.exists());
        state
            .observe_upload(&json!({"@type":"updateDeleteMessages","chat_id":7,"message_ids":[2]}));
        assert!(!path.exists());
    }
    #[test]
    fn cancelled_read_drops_late_temporary_files_and_staging_is_bounded() {
        let mut state = State::default();
        let (sender, receiver) = mpsc::sync_channel(1);
        state.pending = Some(receiver);
        state.cancel();
        let image = test_image();
        let path = image.path.clone();
        drop(sender.send((1, InputMode::Off, Ok(Content::Image(image)))));
        assert!(!path.exists());
        let mut image = test_image();
        image.bytes = 256 * 1024 * 1024 + 1;
        assert!(!state.can_stage(&[], &image));
    }

    #[test]
    fn clipboard_pixels_stage_losslessly_and_files_live_through_submission() {
        let pixels = [255, 0, 0, 255, 0, 0, 255, 128];
        let image = stage_image(2, 1, &pixels).unwrap();
        let path = image.path.clone();
        assert_eq!(image::open(&path).unwrap().into_rgba8().as_raw(), &pixels);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let mut state = State::default();
        assert!(state.can_stage(&[], &image));
        state.submitted("attachment:1".into(), vec![Arc::new(image)]);
        assert!(path.exists());
        drop(state);
        assert!(!path.exists());
        assert!(stage_image(20_000, 20_000, &[]).is_err());
        assert!(stage_image(2, 1, &[0; 4]).is_err());
    }

    #[test]
    fn early_send_failed_before_extra_response_remaps_and_releases_on_delete() {
        use serde_json::json;
        let mut state = State::default();
        let image = test_image();
        let path = image.path.clone();
        state.submitted("early-fail".into(), vec![Arc::new(image)]);
        state.observe_upload(&json!({
            "@type": "updateMessageSendFailed",
            "old_message_id": 10,
            "message": {"chat_id": 7, "id": 11}
        }));
        state.observe_upload(&json!({
            "@type": "message",
            "@extra": "early-fail",
            "chat_id": 7,
            "id": 10,
            "sending_state": {"@type": "messageSendingStatePending"}
        }));
        assert!(path.exists());
        state.observe_upload(
            &json!({"@type": "updateDeleteMessages", "chat_id": 7, "message_ids": [11]}),
        );
        assert!(!path.exists());
    }
}
