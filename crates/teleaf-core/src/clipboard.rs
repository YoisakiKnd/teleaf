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
    submitted: Vec<Upload>,
    upload_id: u64,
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
        let files = self
            .submitted
            .iter()
            .flat_map(|upload| &upload.files)
            .chain(queue);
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

    pub fn observe_upload(&mut self, value: &serde_json::Value) {
        let kind = value["@type"].as_str();
        if let Some(tag) = value["@extra"].as_str()
            && let Some(index) = self.submitted.iter().position(|upload| upload.tag == tag)
        {
            let upload = &mut self.submitted[index];
            let messages: &[serde_json::Value] = match kind {
                Some("message") => std::slice::from_ref(value),
                Some("messages") => value["messages"].as_array().map_or(&[], Vec::as_slice),
                _ => &[],
            };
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
                    upload.chat = chat;
                    upload.pending.push((
                        id,
                        message["sending_state"]["@type"] == "messageSendingStateFailed",
                    ));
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
            && let Some(index) = self
                .submitted
                .iter()
                .position(|u| u.chat == chat && u.pending.iter().any(|(id, _)| *id == old))
        {
            let mut upload = self.submitted.remove(index);
            let new = value["message"]["id"].as_i64().unwrap_or(old);
            for pending in &mut upload.pending {
                if pending.0 == old {
                    *pending = (new, true);
                }
            }
            self.submitted.push(upload);
            self.prune_failed();
        } else if kind == Some("updateMessageSendSucceeded")
            && let (Some(chat), Some(id)) = (
                value["message"]["chat_id"].as_i64(),
                value["old_message_id"].as_i64(),
            )
        {
            self.complete(chat, id);
        } else if kind == Some("updateDeleteMessages")
            && let (Some(chat), Some(ids)) =
                (value["chat_id"].as_i64(), value["message_ids"].as_array())
        {
            for id in ids.iter().filter_map(|v| v.as_i64()) {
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
}
