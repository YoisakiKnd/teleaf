//! Keep the source draft until TDLib accepts the request. A queued worker
//! command is not an acknowledgement. After acceptance TDLib owns retries.
use super::{CoreState, DraftKey, InputMode, TdWorker, Value, json, send_request};
use crate::{SavedDraft, attachments::Picker, interaction};

#[derive(Default)]
pub(super) struct Outbox {
    entries: Vec<Entry>,
    text_limit: Option<usize>,
    caption_limit: Option<usize>,
}
struct Entry {
    key: DraftKey,
    tag: String,
    draft: Source,
    failed: bool,
}

enum Source {
    Composer(SavedDraft),
    Attachments(Box<Picker>),
}

impl Source {
    fn bytes(&self) -> usize {
        match self {
            Self::Composer(d) => d.text.len() + d.quote.as_ref().map_or(0, String::len),
            Self::Attachments(p) => picker_bytes(p),
        }
    }
}

fn picker_bytes(p: &Picker) -> usize {
    p.caption.len()
        + p.selected
            .iter()
            .map(|path| path.as_os_str().len())
            .sum::<usize>()
}

impl CoreState {
    pub(super) fn pending_texts(&self) -> impl Iterator<Item = (DraftKey, &SavedDraft)> {
        self.sync
            .outbox
            .entries
            .iter()
            .rev()
            .filter_map(|e| match &e.draft {
                Source::Composer(draft) => Some((e.key, draft)),
                Source::Attachments(_) => None,
            })
    }

    pub(super) fn observe_length_limit(&mut self, v: &Value) {
        let Some(limit) = crate::store::integer(v.pointer("/value/value"))
            .try_into()
            .ok()
            .filter(|n| (1..=65536).contains(n))
        else {
            return;
        };
        match v["name"].as_str() {
            Some("message_text_length_max") => self.sync.outbox.text_limit = Some(limit),
            Some("message_caption_length_max") => self.sync.outbox.caption_limit = Some(limit),
            _ => (),
        }
    }

    pub(crate) fn enqueue_composer(&mut self, worker: &TdWorker, mut request: Value) -> bool {
        if !matches!(
            self.input_mode,
            InputMode::Send | InputMode::Reply(_) | InputMode::Edit(_)
        ) {
            return send_request(self, worker, request);
        }
        let Some(chat) = self.store.active_chat else {
            return false;
        };
        let outbox = &self.sync.outbox;
        let (text, limit) = if request["@type"] == "editMessageCaption" {
            (
                &request["caption"]["text"],
                outbox.caption_limit.unwrap_or(1024),
            )
        } else {
            (
                &request["input_message_content"]["text"]["text"],
                outbox.text_limit.unwrap_or(4096),
            )
        };
        let len = text.as_str().unwrap_or_default().chars().count();
        if len > limit {
            self.notice = Some(format!("内容过长（{len}/{limit} 字符），请缩短或分条发送"));
            self.notice_error = true;
            return false;
        }
        if self.demo {
            return send_request(self, worker, request);
        }
        if !self.outbox_room(self.draft.len() + self.reply_quote.as_ref().map_or(0, String::len)) {
            return false;
        }
        let tag = format!("composer:{}", self.next_sync_generation());
        request["@extra"] = json!(tag);
        if !send_request(self, worker, request) {
            return false;
        }
        self.sync.outbox.entries.push(Entry {
            key: (chat, self.store.message_scope),
            tag,
            failed: false,
            draft: Source::Composer(SavedDraft {
                mode: self.input_mode,
                text: std::mem::take(&mut self.draft),
                cursor: self.draft_cursor,
                quote: self.reply_quote.clone(),
            }),
        });
        self.sync.recovery.changed(std::time::Instant::now());
        true
    }

    fn outbox_room(&mut self, bytes: usize) -> bool {
        let entries = &self.sync.outbox.entries;
        if entries.len() < 16
            && bytes + entries.iter().map(|e| e.draft.bytes()).sum::<usize>() <= 512 * 1024
        {
            return true;
        }
        self.notice = Some("待确认或待恢复的消息过多，请稍后再发或先恢复失败草稿".into());
        self.notice_error = true;
        false
    }

    pub(crate) fn check_attachment_submission(&mut self) -> bool {
        let Some(p) = self.attachments.as_mut() else {
            return false;
        };
        p.caption_limit = self.sync.outbox.caption_limit.unwrap_or(1024);
        let bytes = picker_bytes(p);
        if self.demo || self.outbox_room(bytes) {
            return true;
        }
        self.attachments.as_mut().unwrap().error = self.notice.clone();
        false
    }

    pub(crate) fn retain_attachment(&mut self, chat: i64, tag: String, mut picker: Picker) {
        if self.demo {
            return;
        }
        // Retain the actual selection (including temporary clipboard sources),
        // not a snapshot of a potentially very large directory listing.
        picker.entries = Vec::new();
        picker.path = String::new();
        picker.consume_path_draft = false;
        self.sync.outbox.entries.push(Entry {
            key: (chat, self.store.message_scope),
            tag,
            failed: false,
            draft: Source::Attachments(Box::new(picker)),
        });
    }

    pub(crate) fn attachment_budget(&self) -> (u64, usize) {
        let images = self
            .sync
            .outbox
            .entries
            .iter()
            .filter_map(|e| match &e.draft {
                Source::Attachments(p) => Some(p.as_ref()),
                _ => None,
            })
            .chain(self.attachments.iter())
            .flat_map(|p| &p.clipboard_images);
        self.clipboard.budget_with(images)
    }

    pub(super) fn failed_index(&self) -> Option<usize> {
        let key = (self.store.active_chat?, self.store.message_scope);
        self.sync
            .outbox
            .entries
            .iter()
            .position(|e| e.failed && e.key == key)
    }

    pub fn has_failed_draft(&self) -> bool {
        self.failed_index().is_some() || self.has_recovery()
    }

    pub fn recover_failed_draft(&mut self) -> bool {
        let Some(i) = self.failed_index() else {
            return self.restore_checkpoint();
        };
        if self.has_overlay() {
            return false;
        }
        if matches!(self.sync.outbox.entries[i].draft, Source::Attachments(_)) {
            let Source::Attachments(mut picker) = self.sync.outbox.entries.remove(i).draft else {
                unreachable!()
            };
            picker.navigate(picker.directory.clone());
            picker.error = Some("上次提交失败，请检查附件和说明后重新发送".into());
            self.attachments = Some(*picker);
            return true;
        }
        if !self.draft.is_empty()
            || !matches!(self.input_mode, InputMode::Off | InputMode::Send)
            || self.suspended_input.is_some()
        {
            self.notice_error = true;
            self.notice = Some("请先处理当前草稿，再恢复失败消息".into());
            return false;
        }
        let Source::Composer(draft) = self.sync.outbox.entries.remove(i).draft else {
            unreachable!()
        };
        self.sync.recovery.changed(std::time::Instant::now());
        interaction::begin_input(self, draft.mode);
        self.draft = draft.text;
        self.draft_cursor = draft.cursor;
        self.reply_quote = draft.quote;
        if let InputMode::Edit(id) = draft.mode
            && let Some(key) = self.current_draft_key()
        {
            self.track_recovered_edit(key, id);
        }
        self.notice = Some("已恢复失败草稿，请检查后重新提交".into());
        self.notice_error = false;
        self.observe_draft(std::time::Instant::now());
        true
    }

    pub(super) fn composer_response(&mut self, v: &Value, tag: &str) -> bool {
        let entries = &mut self.sync.outbox.entries;
        let Some(i) = entries.iter().position(|e| !e.failed && e.tag == tag) else {
            return false;
        };
        self.sync.recovery.changed(std::time::Instant::now());
        if matches!(v["@type"].as_str(), Some("message" | "messages")) {
            entries.remove(i);
            return false;
        }
        entries[i].failed = true;
        let (chat, scope) = entries[i].key;
        let op = match &entries[i].draft {
            Source::Composer(d) if matches!(d.mode, InputMode::Edit(_)) => "编辑失败",
            Source::Attachments(_) => "附件发送失败",
            _ => "发送失败",
        };
        let here = Some(chat) == self.store.active_chat && scope == self.store.message_scope;
        let restored = here
            && !self.has_overlay()
            && self.draft.is_empty()
            && self.failed_index() == Some(i)
            && self.recover_failed_draft();
        let hint = if restored {
            "已恢复草稿"
        } else if here {
            "请在输入框恢复草稿（终端 F12）"
        } else {
            "请回原会话恢复草稿"
        };
        self.sync_error(v, &format!("{op}，{hint}"));
        true
    }
}
