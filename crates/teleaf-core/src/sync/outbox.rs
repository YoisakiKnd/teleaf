//! Keep the source draft until TDLib accepts the request. A queued worker
//! command is not an acknowledgement. After acceptance TDLib owns retries.
use super::{CoreState, DraftKey, InputMode, TdWorker, Value, json, send_request};
use crate::{SavedDraft, attachments::Picker, interaction, store::MessageScope};
use std::sync::atomic::{AtomicUsize, Ordering};

static FAILURE_ID: AtomicUsize = AtomicUsize::new(1);
const MAX_PENDING: usize = 16;
const OUTBOX_BYTES: usize = 512 * 1024;
const RESERVE_BYTES: usize = 16 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct FailedSubmission {
    pub id: usize,
    pub label: String,
    pub here: bool,
    pub can_copy: bool,
}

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
    failed: Option<usize>,
    discussion_origin: Option<(i64, i64)>,
}

enum Source {
    Composer(SavedDraft),
    Attachments(Box<Picker>),
}

impl Source {
    fn authored_text(&self) -> Option<&str> {
        let text = match self {
            // An edit can contain protected text prefilled from an existing message.
            Self::Composer(d) if matches!(d.mode, InputMode::Edit(_)) => return None,
            Self::Composer(d) => &d.text,
            Self::Attachments(p) => &p.caption,
        };
        (!text.is_empty()).then_some(text)
    }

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
    fn discussion_origin(&self) -> Option<(i64, i64)> {
        let thread = self.active_thread.as_ref()?;
        (thread.discussion_chat == self.store.active_chat
            && matches!(self.store.message_scope, Some(MessageScope::Discussion(_))))
        .then_some((thread.source_chat, thread.post_id))
    }

    pub(super) fn pending_texts(&self) -> impl Iterator<Item = (DraftKey, &SavedDraft)> {
        // Give unacknowledged sends precedence over known failures if the
        // bounded crash checkpoint cannot fit all retained sources.
        let entries = &self.sync.outbox.entries;
        entries
            .iter()
            .rev()
            .filter(|e| e.failed.is_none())
            .chain(entries.iter().rev().filter(|e| e.failed.is_some()))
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
            failed: None,
            discussion_origin: self.discussion_origin(),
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
        let total = bytes + entries.iter().map(|e| e.draft.bytes()).sum::<usize>();
        // Reserve a single reusable lane inside the byte budget. Only a confirmed
        // rejection in another scope can unlock it; never exceed 16 in flight.
        let regular = entries.len() < MAX_PENDING && total <= OUTBOX_BYTES - RESERVE_BYTES;
        let reserve = entries.len() <= MAX_PENDING
            && bytes <= RESERVE_BYTES
            && total <= OUTBOX_BYTES
            && entries
                .iter()
                .any(|e| e.failed.is_some() && Some(e.key) != self.current_draft_key());
        if regular || reserve {
            return true;
        }
        self.notice = Some(if self.has_failed_submissions() {
            "发送队列已满，请先处理发送失败记录（终端 Shift+F12）".into()
        } else {
            "待确认消息过多，请稍后再发".into()
        });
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
            failed: None,
            discussion_origin: self.discussion_origin(),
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

    pub fn failed_submissions(&self) -> impl Iterator<Item = FailedSubmission> + '_ {
        self.sync.outbox.entries.iter().filter_map(|entry| {
            let id = entry.failed?;
            let (chat, scope) = entry.key;
            let title = self
                .store
                .chat(chat)
                .map(|c| {
                    c.title
                        .chars()
                        .filter(|ch| !ch.is_control())
                        .take(36)
                        .collect::<String>()
                })
                .unwrap_or_else(|| format!("会话 {chat}"));
            let scope_label = match scope {
                Some(MessageScope::Forum(topic)) => format!(" · 话题 {topic}"),
                Some(MessageScope::Discussion(root)) => format!(" · 评论串 {root}"),
                None => String::new(),
            };
            let kind = match &entry.draft {
                Source::Composer(d) if matches!(d.mode, InputMode::Edit(_)) => "编辑".to_owned(),
                Source::Composer(d) => format!("文字 {} 字", d.text.chars().count()),
                Source::Attachments(p) => format!("附件 × {}", p.selected.len()),
            };
            Some(FailedSubmission {
                id,
                label: format!("{title}{scope_label} · {kind}"),
                here: self.current_draft_key() == Some(entry.key),
                can_copy: entry.draft.authored_text().is_some(),
            })
        })
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn demo_rejection(&mut self, chat: i64, text: &str) {
        if !self.demo || !self.outbox_room(text.len()) {
            return;
        }
        self.sync.outbox.entries.push(Entry {
            key: (chat, None),
            tag: String::new(),
            discussion_origin: None,
            failed: Some(FAILURE_ID.fetch_add(1, Ordering::Relaxed)),
            draft: Source::Composer(SavedDraft {
                mode: InputMode::Send,
                text: text.to_owned(),
                cursor: text.len(),
                quote: None,
            }),
        });
    }

    pub fn has_failed_submissions(&self) -> bool {
        self.sync.outbox.entries.iter().any(|e| e.failed.is_some())
    }

    // Only explicit rejections have a handle. Never manipulate a pending send,
    // or a different item that moved into the same row during an async update.
    fn failure_position(&self, id: usize) -> Option<usize> {
        self.sync
            .outbox
            .entries
            .iter()
            .position(|e| e.failed == Some(id))
    }

    pub(crate) fn review_failed(&mut self, worker: &TdWorker, id: usize) {
        let Some(i) = self.failure_position(id) else {
            return;
        };
        if self.has_overlay() {
            return;
        }
        let entry = &self.sync.outbox.entries[i];
        let (chat, scope) = entry.key;
        if self.current_draft_key() == Some(entry.key) {
            self.restore_submission(i);
            return;
        }
        if self.suspended_input.is_some()
            || !matches!(
                self.input_mode,
                InputMode::Send | InputMode::Reply(_) | InputMode::Off
            )
        {
            self.notice = Some("请先完成当前编辑，再前往失败会话".into());
            self.notice_error = true;
            return;
        }
        let origin = entry.discussion_origin;
        let target = origin.map_or(chat, |(source, _)| source);
        if self.store.chat(target).is_none()
            || (matches!(scope, Some(MessageScope::Discussion(_))) && origin.is_none())
        {
            self.notice_error = true;
            self.notice = Some("原会话不可用，未删除失败记录".into());
            return;
        }
        // Navigation and restoration are separate user actions. The destination
        // may itself contain a draft, or the topic may no longer be accessible.
        self.select_chat(worker, target);
        match scope {
            Some(MessageScope::Forum(topic)) => {
                let title = self
                    .store
                    .chat(chat)
                    .and_then(|c| c.topics.iter().find(|t| t.thread_id == topic))
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| format!("话题 {topic}"));
                self.open_forum_topic(worker, chat, topic, title);
            }
            Some(MessageScope::Discussion(root)) => {
                if let Some((source_chat, post_id)) = origin {
                    self.active_thread = Some(crate::ThreadView {
                        source_chat,
                        post_id,
                        thread_id: root,
                        discussion_chat: None,
                        title: "评论串".into(),
                    });
                    self.sync.navigation = Some(super::Navigation::OpenDiscussion { chat, root });
                    self.service_navigation(worker);
                }
            }
            None => (),
        }
    }

    pub(crate) fn copy_failed(&mut self, id: usize) {
        let Some(i) = self.failure_position(id) else {
            return;
        };
        let Some(text) = self.sync.outbox.entries[i].draft.authored_text() else {
            return;
        };
        let result = self.host.write_clipboard_text(text);
        self.notice_error = result.is_err();
        self.notice = Some(result.map_or_else(|e| e, |()| "已复制未发送的文字".into()));
    }

    pub(crate) fn discard_failed(&mut self, id: usize) {
        if let Some(i) = self.failure_position(id) {
            self.sync.outbox.entries.remove(i);
            self.sync.recovery.changed(std::time::Instant::now());
            self.notice = Some("已丢弃一条失败记录，当前输入未修改".into());
            self.notice_error = false;
        }
    }

    pub(super) fn failed_index(&self) -> Option<usize> {
        let key = (self.store.active_chat?, self.store.message_scope);
        self.sync
            .outbox
            .entries
            .iter()
            .position(|e| e.failed.is_some() && e.key == key)
    }

    pub fn has_failed_draft(&self) -> bool {
        self.failed_index().is_some() || self.has_recovery()
    }

    pub fn recover_failed_draft(&mut self) -> bool {
        let Some(i) = self.failed_index() else {
            return self.restore_checkpoint();
        };
        self.restore_submission(i)
    }

    fn restore_submission(&mut self, i: usize) -> bool {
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
        let Some(i) = entries
            .iter()
            .position(|e| e.failed.is_none() && e.tag == tag)
        else {
            return false;
        };
        self.sync.recovery.changed(std::time::Instant::now());
        if matches!(v["@type"].as_str(), Some("message" | "messages")) {
            entries.remove(i);
            return false;
        }
        entries[i].failed = Some(FAILURE_ID.fetch_add(1, Ordering::Relaxed));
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
            "请在发送失败记录中处理（终端 Shift+F12）"
        };
        self.sync_error(v, &format!("{op}，{hint}"));
        true
    }
}
