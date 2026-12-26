//! Keep one current write per conversation. Retries borrow the editor or the
//! bounded parked draft cache; a request tag never owns a second copy of text.
use super::{CoreState, DraftKey, InputMode, TdWorker, actions, send_request, tag};
use crate::SavedDraft;
use serde_json::Value;
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};

const MAX_WRITES: usize = 16;
const CONFLICT: &str = "云端草稿已更改，已保留本地草稿并暂停同步。继续编辑将同步本地版本";

#[derive(Clone, Copy)]
struct Write {
    key: DraftKey,
    generation: u64,
    fingerprint: u64,
    retryable: bool,
    submitted: bool,
}

#[derive(Default)]
pub(super) struct DraftSync {
    fingerprint: u64,
    pub(super) deadline: Option<Instant>,
    pending: VecDeque<Write>,
    failed: VecDeque<Write>,
    pub(super) cloud_update_seen: bool,
    pub(super) retry_due: bool,
    // Only track edits already submitted and then recovered, never the
    // original message text that pre-fills an ordinary edit field.
    restored_edit: Option<(DraftKey, i64, u64)>,
}

fn fingerprint(draft: (&str, Option<i64>)) -> u64 {
    let mut hash = DefaultHasher::new();
    draft.hash(&mut hash);
    hash.finish()
}

fn reply_to(mode: InputMode) -> Option<i64> {
    if let InputMode::Reply(id) = mode {
        Some(id)
    } else {
        None
    }
}

impl CoreState {
    pub(super) fn current_draft_key(&self) -> Option<DraftKey> {
        Some((self.store.active_chat?, self.store.message_scope))
    }

    // Lower ranks are safe to evict first. VecDeque iteration breaks ties by age.
    pub(crate) fn draft_retention(&self, key: DraftKey) -> u8 {
        if let Some(write) = self.sync.draft.failed.iter().find(|w| w.key == key) {
            if write.submitted {
                3
            } else if !write.retryable {
                2
            } else {
                1
            }
        } else {
            u8::from(self.unsynced(key))
        }
    }

    pub(super) fn unsynced(&self, key: DraftKey) -> bool {
        let sync = &self.sync.draft;
        (self.current_draft_key() == Some(key) && sync.deadline.is_some())
            || sync
                .pending
                .iter()
                .chain(&sync.failed)
                .any(|w| w.key == key)
    }

    // Restored or conflicting drafts have no trustworthy cloud baseline.
    // Keep them local until the user actually changes the text.
    pub(super) fn hold_local_draft(&mut self, key: DraftKey, submitted: bool) {
        self.forget_draft_write(key);
        self.reset_draft_snapshot();
        let sync = &mut self.sync.draft;
        if sync.failed.len() == MAX_WRITES {
            sync.failed.pop_front();
        }
        sync.failed.push_back(Write {
            key,
            generation: 0,
            fingerprint: sync.fingerprint,
            retryable: false,
            submitted,
        });
    }

    pub(super) fn submission_unknown(&self, key: DraftKey) -> bool {
        self.sync.draft.failed.iter().any(|w| {
            w.key == key && w.submitted && w.fingerprint == fingerprint(self.draft_for(key))
        })
    }

    pub(super) fn track_recovered_edit(&mut self, key: DraftKey, message: i64) {
        self.sync.draft.restored_edit = Some((key, message, fingerprint((&self.draft, None))));
    }

    pub(super) fn editing_recovered(&self) -> bool {
        self.sync
            .draft
            .restored_edit
            .is_some_and(|(key, message, _)| {
                self.current_draft_key() == Some(key) && self.input_mode == InputMode::Edit(message)
            })
    }

    fn observe_recovered_edit(&mut self, now: Instant) {
        if let Some((key, message, previous)) = self.sync.draft.restored_edit {
            if !self.editing_recovered() {
                self.sync.draft.restored_edit = None;
                self.sync.recovery.changed(now);
            } else if fingerprint((&self.draft, None)) != previous {
                self.track_recovered_edit(key, message);
                self.sync.recovery.changed(now + Duration::from_millis(400));
            }
        }
    }

    fn composer_draft(&self) -> (&str, Option<i64>) {
        self.draft_source()
            .map_or(("", None), |(mode, text, _)| (text, reply_to(mode)))
    }

    fn draft_for(&self, key: DraftKey) -> (&str, Option<i64>) {
        if self.current_draft_key() == Some(key) {
            return self.composer_draft();
        }
        self.drafts
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(("", None), |(_, d)| (&d.text, reply_to(d.mode)))
    }

    pub(crate) fn forget_draft_write(&mut self, key: DraftKey) {
        self.sync.draft.pending.retain(|w| w.key != key);
        self.sync.draft.failed.retain(|w| w.key != key);
        self.sync.recovery.changed(Instant::now());
    }

    pub fn reset_draft_snapshot(&mut self) {
        self.observe_recovered_edit(Instant::now());
        // Navigation establishes a new debounce baseline, not a successful save.
        self.sync.draft.fingerprint = fingerprint(self.composer_draft());
        self.sync.draft.deadline = None;
        if self
            .sync
            .draft
            .failed
            .iter()
            .any(|w| !w.retryable && Some(w.key) == self.current_draft_key())
        {
            self.notice = Some("草稿仅保留在本地，继续编辑后再同步".into());
            self.notice_error = true;
        }
    }

    pub fn draft_pending(&self) -> bool {
        self.sync
            .draft
            .pending
            .iter()
            .any(|w| Some(w.key) == self.current_draft_key())
    }

    pub fn observe_draft(&mut self, now: Instant) {
        self.observe_recovered_edit(now);
        if (self.demo && !self.demo_drafts) || self.store.active_chat.is_none() {
            return;
        }
        let next = fingerprint(self.composer_draft());
        if next != self.sync.draft.fingerprint {
            self.sync.draft.fingerprint = next;
            self.sync.draft.deadline = Some(now + Duration::from_millis(1500));
            self.sync.recovery.changed(now + Duration::from_millis(400));
        }
    }

    pub fn flush_draft(&mut self, now: Instant, force: bool) -> Option<Value> {
        let key = self.current_draft_key()?;
        if self.demo && !self.demo_drafts {
            return None;
        }
        if force {
            self.observe_draft(now);
        }
        let sync = &self.sync.draft;
        let due = sync.deadline.is_some_and(|t| force || t <= now);
        let retry = force
            && self.sync.online != Some(false)
            && sync
                .failed
                .iter()
                .any(|w| w.key == key && w.retryable && w.fingerprint == sync.fingerprint);
        if !due && !retry {
            return None;
        }
        self.sync.draft.deadline = None;
        Some(self.prepare_draft(key))
    }

    fn prepare_draft(&mut self, key: DraftKey) -> Value {
        let generation = self.next_sync_generation();
        let draft = self.draft_for(key);
        let mut request = actions::set_draft(key.0, draft.0, draft.1);
        if let Some(scope) = key.1 {
            request["topic_id"] = scope.json();
        }
        tag(&mut request, generation);
        let write = Write {
            key,
            generation,
            fingerprint: fingerprint(draft),
            retryable: true,
            submitted: false,
        };
        self.forget_draft_write(key);
        let pending = &mut self.sync.draft.pending;
        if pending.len() == MAX_WRITES {
            pending.pop_front();
        }
        pending.push_back(write);
        request
    }

    pub(super) fn receive_draft(&mut self, value: &Value, chat: i64, generation: u64) -> bool {
        let sync = &mut self.sync.draft;
        let Some(index) = sync
            .pending
            .iter()
            .position(|w| w.key.0 == chat && w.generation == generation)
        else {
            return false;
        };
        let mut write = sync.pending.remove(index).unwrap();
        self.sync.recovery.changed(Instant::now());
        if value["@type"] != "error" {
            return false;
        }
        write.retryable &= super::transient_failure(value);
        if sync.failed.len() == MAX_WRITES {
            sync.failed.pop_front();
        }
        sync.failed.push_back(write);
        if self.current_draft_key() == Some(write.key) {
            self.sync_error(value, "草稿同步失败，已保留本地输入");
            return true;
        }
        false
    }

    pub(crate) fn resume_drafts(&mut self) -> bool {
        let sync = &mut self.sync.draft;
        sync.retry_due = self.sync.online != Some(false) && sync.failed.iter().any(|w| w.retryable);
        sync.retry_due
    }

    pub(crate) fn retry_drafts(&mut self, worker: &TdWorker) -> bool {
        let sync = &mut self.sync.draft;
        if !sync.retry_due
            || self.sync.online == Some(false)
            || self.auth.state != "authorizationStateReady"
        {
            return false;
        }
        sync.retry_due = false;
        // One pass per recovery edge. A rejected enqueue goes back to failed,
        // not into this pass. Never issue sendMessage from this path.
        let failed: Vec<_> = sync
            .failed
            .iter()
            .copied()
            .filter(|w| w.retryable)
            .collect();
        for write in failed {
            if self.sync.draft.pending.len() == MAX_WRITES {
                break;
            }
            if (self.current_draft_key() == Some(write.key) && self.sync.draft.deadline.is_some())
                || fingerprint(self.draft_for(write.key)) != write.fingerprint
            {
                continue;
            }
            let request = self.prepare_draft(write.key);
            if !send_request(self, worker, request) {
                return true;
            }
        }
        false
    }

    pub(super) fn accept_cloud_draft(&mut self, key: DraftKey, value: &Value) {
        if self.demo {
            return;
        }
        let active = self.current_draft_key() == Some(key);
        let reply = value
            .pointer("/reply_to/message_id")
            .and_then(Value::as_i64)
            .filter(|id| *id > 0);
        // A voice/video draft or malformed input is not a remote deletion.
        let input = &value["input_message_text"];
        let content = if value.is_null() || (input.is_null() && reply.is_some()) {
            Some(String::new())
        } else if input["text"]["text"].is_string()
            && (input["@type"].is_null() || input["@type"] == "inputMessageText")
        {
            crate::markdown::draft_source(&input["text"])
        } else {
            None
        };
        if let Some(text) = content.as_deref() {
            self.confirm_recovered_draft(key, text, reply);
        }
        let sync = &mut self.sync.draft;
        let cloud = content.as_deref().map(|s| fingerprint((s, reply)));
        // A cloud update may arrive before the local debounce fires. Don't
        // publish over that update, but don't mistake our own previous echo
        // for a conflict with the next edit either.
        if active
            && sync.deadline.is_some()
            && cloud != Some(sync.fingerprint)
            && !sync
                .pending
                .iter()
                .chain(&sync.failed)
                .any(|w| w.key == key && cloud == Some(w.fingerprint))
        {
            self.hold_local_draft(key, false);
            self.notice = Some(CONFLICT.into());
            self.notice_error = true;
            return;
        }
        // An identical cloud update can settle a failed write without a
        // second request. Keep the editor's own Markdown, quote and cursor.
        if let Some(index) = sync
            .failed
            .iter()
            .position(|w| !w.submitted && w.key == key && Some(w.fingerprint) == cloud)
        {
            sync.failed.remove(index);
            self.sync.recovery.changed(Instant::now());
            return;
        }
        if let Some(write) = sync
            .pending
            .iter_mut()
            .chain(&mut sync.failed)
            .find(|w| w.key == key)
        {
            // The other client may have written while this one was offline.
            // Never turn a reconnect into a silent last-writer-wins overwrite.
            if cloud != Some(write.fingerprint) {
                write.retryable = false;
                if active {
                    self.notice = Some(CONFLICT.into());
                    self.notice_error = true;
                }
            }
            return;
        }
        let Some(content) = content else {
            if active {
                self.notice =
                    Some("云端草稿格式无法安全还原，已保留本地输入，请在原客户端检查".into());
                self.notice_error = true;
            }
            return;
        };
        let mode = reply.map_or(
            if content.is_empty() {
                InputMode::Off
            } else {
                InputMode::Send
            },
            InputMode::Reply,
        );
        if !active {
            // Exiting a forum topic does not issue getChat. Remember a new
            // parent draft even if its composer was empty when we entered.
            let parent = self.store.active_chat == Some(key.0) && key.1.is_none();
            let parked = self.drafts.iter().position(|(k, _)| *k == key);
            if (!parent && parked.is_none()) || self.draft_for(key) == (content.as_str(), reply) {
                return;
            }
            if let Some(index) = parked {
                self.drafts.remove(index);
            }
            if mode != InputMode::Off {
                self.cache_draft(
                    key,
                    SavedDraft {
                        quote: None,
                        mode,
                        text: content,
                        cursor: usize::MAX,
                    },
                );
            }
            return;
        }
        if self.composer_focus
            || self.sync.draft.deadline.is_some()
            || self.suspended_input.is_some()
            || !matches!(
                self.input_mode,
                InputMode::Off | InputMode::Send | InputMode::Reply(_)
            )
        {
            return;
        }
        if reply.is_none() || reply_to(self.input_mode) != reply {
            self.reply_quote = None;
        }
        self.draft = content;
        self.draft_cursor = usize::MAX;
        self.input_mode = mode;
        self.reset_draft_snapshot();
    }
}
