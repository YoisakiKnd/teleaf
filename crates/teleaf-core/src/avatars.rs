//! Native avatars have their own download slots, single decoder and pixel budget.
use crate::{WakeHandle, store::Store, tdlib::TdWorker};
use image::{RgbaImage, imageops::FilterType};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{Arc, mpsc},
};

const LIMIT: usize = 64;
const VISIBLE: usize = 128;
const DOWNLOADS: usize = 4;
#[derive(Default)]
pub(crate) struct Avatars {
    visible: Vec<i32>,
    pending: Vec<i32>,
    failed: VecDeque<i32>,
    frames: VecDeque<(i32, RgbaImage)>,
    decoding: Option<(i32, mpsc::Receiver<Option<RgbaImage>>)>,
    dirty: bool,
}
impl Avatars {
    pub fn get(&self, id: i32) -> Option<&RgbaImage> {
        self.frames.iter().find(|f| f.0 == id).map(|f| &f.1)
    }
    pub fn len(&self) -> usize {
        self.frames.len()
    }
    pub fn report(&mut self, ids: Vec<i32>) {
        self.visible.clear();
        for id in ids.into_iter().take(VISIBLE) {
            if id > 0 && !self.visible.contains(&id) {
                self.visible.push(id);
            }
        }
        // Refresh recency on viewport changes, not on every paint.
        for id in self.visible.iter().take(LIMIT) {
            if let Some(i) = self.frames.iter().position(|f| f.0 == *id) {
                let frame = self.frames.remove(i).unwrap();
                self.frames.push_back(frame);
            }
        }
        self.dirty = true;
    }
    pub fn clear(&mut self) {
        // Keep outstanding TDLib reservations until their terminal responses.
        self.visible = Vec::new();
        self.frames = VecDeque::new();
        self.failed.clear();
        self.decoding = None;
        self.dirty = false;
    }
    fn fail(&mut self, id: i32) {
        if self.failed.len() == VISIBLE {
            self.failed.pop_front();
        }
        self.failed.push_back(id);
    }
    pub fn observe(&mut self, value: &Value) -> bool {
        if let Some(id) = value["@extra"]
            .as_str()
            .and_then(|v| v.strip_prefix("avatar:"))
            .and_then(|s| s.parse::<i32>().ok())
        {
            self.pending.retain(|i| *i != id);
            self.dirty = true;
            if value["@type"] == "error" || value["local"]["is_downloading_completed"] != true {
                self.fail(id);
                return true;
            }
        }
        let file = if value["@type"] == "updateFile" {
            &value["file"]
        } else {
            value
        };
        if let Some(id) = file["id"].as_i64().and_then(|id| i32::try_from(id).ok())
            && file["local"]["is_downloading_completed"] == true
        {
            self.failed.retain(|i| *i != id);
            self.dirty |= self.visible.contains(&id);
        }
        false
    }
    pub fn pump(&mut self, store: &Store, worker: &TdWorker, wake: Arc<dyn WakeHandle>) -> bool {
        let mut changed = false;
        if let Some((id, rx)) = &self.decoding {
            match rx.try_recv() {
                Ok(result) => {
                    let id = *id;
                    self.decoding = None;
                    self.dirty = true;
                    if let Some(image) = result {
                        if self.visible.iter().take(LIMIT).any(|v| *v == id) {
                            if self.frames.len() >= LIMIT {
                                self.frames.pop_front();
                            }
                            self.frames.push_back((id, image));
                            changed = true;
                        }
                    } else {
                        self.fail(id);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    let id = *id;
                    self.decoding = None;
                    self.dirty = true;
                    self.fail(id);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if !std::mem::take(&mut self.dirty) {
            return changed;
        }
        for i in 0..self.visible.len() {
            let id = self.visible[i];
            if self.get(id).is_some() || self.pending.contains(&id) || self.failed.contains(&id) {
                continue;
            }
            let Some(file) = store.avatar_file(id) else {
                continue;
            };
            if let Some(path) = &file.path {
                if i >= LIMIT || self.decoding.is_some() {
                    continue;
                }
                let path = path.clone();
                let wake = wake.clone();
                let (tx, rx) = mpsc::sync_channel(1);
                if std::thread::Builder::new()
                    .name("avatar".into())
                    .spawn(move || {
                        if tx.send(decode(&path)).is_ok() {
                            wake.wake();
                        }
                    })
                    .is_ok()
                {
                    self.decoding = Some((id, rx));
                } else {
                    self.fail(id);
                }
            } else if self.pending.len() < DOWNLOADS {
                let mut req = crate::actions::download(id);
                // TDLib waits for completion asynchronously; the UI never blocks.
                req["synchronous"] = true.into();
                req["@extra"] = format!("avatar:{id}").into();
                if worker.request(req).is_ok() {
                    self.pending.push(id);
                } else {
                    self.fail(id);
                }
            }
        }
        changed
    }
}
fn decode(path: &str) -> Option<RgbaImage> {
    if std::fs::metadata(path).ok()?.len() > 2 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    Some(
        reader
            .decode()
            .ok()?
            .resize_to_fill(96, 96, FilterType::Triangle)
            .into_rgba8(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{host::NoopWaker, store::Sender, tdlib::TdCommand};
    use serde_json::json;
    #[test]
    fn photo_replacement_deletion_and_shared_file_updates() {
        let mut store = Store::default();
        store.add_chat(&json!({"id":1,"photo":{"small":{"id":8}},"positions":[{"list":{"@type":"chatListMain"},"order":"1"}]}));
        assert_eq!(store.chat_avatar(1).unwrap().file_id, 8);
        assert!(
            store.apply(&json!({"@type":"updateChatPhoto","chat_id":1,"photo":{"small":{"id":9}}}))
        );
        assert!(store.apply(
            &json!({"@type":"updateUser","user":{"id":4,"profile_photo":{"small":{"id":9}}}})
        ));
        for (id, changed) in [(8, false), (9, true), (9, false)] {
            assert_eq!(store.apply(&json!({"@type":"updateFile","file":{"id":id,"local":{"path":"/avatar.png","is_downloading_completed":true}}})),changed);
        }
        assert_eq!(
            store.chat_avatar(1).unwrap().path.as_deref(),
            Some("/avatar.png")
        );
        assert_eq!(store.sender_avatar(Sender::User(4)), store.chat_avatar(1));
        store.apply(&json!({"@type":"updateChatPhoto","chat_id":1,"photo":null}));
        store.apply(&json!({"@type":"updateUser","user":{"id":4}}));
        assert!(store.chat_avatar(1).is_none() && store.sender_avatar(Sender::User(4)).is_none());
    }
    #[test]
    fn viewport_limits_and_independent_terminal_downloads() {
        let mut store = Store::default();
        let mut avatars = Avatars::default();
        for id in 1..=150 {
            store.apply_user(&json!({"profile_photo":{"small":{"id":id}}}), id, true);
        }
        let (worker, requests) = TdWorker::test_pair();
        avatars.report((1..=150).collect());
        assert_eq!(avatars.visible.len(), 128);
        avatars.pump(&store, &worker, Arc::new(NoopWaker));
        for id in 1..=4 {
            let TdCommand::Request(r) = requests.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(r["@type"], "downloadFile");
            assert_eq!(r["file_id"], id);
            assert_eq!(r["priority"], 16);
            assert_eq!(r["synchronous"], true);
        }
        avatars.report(vec![150, 150]);
        avatars.pump(&store, &worker, Arc::new(NoopWaker));
        assert!(requests.try_recv().is_err());
        assert!(avatars.observe(&json!({"@type":"error","@extra":"avatar:1"})));
        avatars.pump(&store, &worker, Arc::new(NoopWaker));
        let TdCommand::Request(r) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(r["file_id"], 150);
        avatars.clear();
        assert_eq!(avatars.pending.len(), 4);
        assert!(avatars.visible.is_empty());
    }
    #[test]
    fn full_cache_promotes_visible_ids_before_evicting() {
        let (worker, _) = TdWorker::test_pair();
        let mut avatars = Avatars::default();
        for id in 1..=64 {
            avatars.frames.push_back((id, RgbaImage::new(96, 96)));
        }
        avatars.report(vec![1, 65]);
        let (tx, rx) = mpsc::sync_channel(1);
        avatars.decoding = Some((65, rx));
        tx.send(Some(RgbaImage::new(96, 96))).unwrap();
        assert!(avatars.pump(&Store::default(), &worker, Arc::new(NoopWaker)));
        assert!(avatars.get(1).is_some() && avatars.get(2).is_none() && avatars.get(65).is_some());
        assert_eq!(
            avatars
                .frames
                .iter()
                .map(|(_, img)| img.len())
                .sum::<usize>(),
            2_359_296
        );
        avatars.clear();
        assert_eq!(avatars.len(), 0);
    }
}
