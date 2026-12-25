//! Bounded TDLib state for shared media, batch actions, reactions and storage.
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{CoreState, InputMode, QUICK_REACTIONS, TdWorker, actions, send_request};

const GLOBAL_LIMIT: usize = 32;
const GLOBAL_WINDOW: usize = GLOBAL_LIMIT * 3;
const BATCH_IN_FLIGHT: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaFilter {
    #[default]
    All,
    Photo,
    Video,
    Document,
    Audio,
    Voice,
    Animation,
    Link,
    UnreadMention,
    Pinned,
}

impl MediaFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Photo => "图片",
            Self::Video => "视频",
            Self::Audio => "音乐",
            Self::Animation => "动图",
            Self::UnreadMention => "未读提及",
            Self::Pinned => "置顶",
            Self::Document => "文件",
            Self::Link => "链接",
            Self::Voice => "语音",
        }
    }

    pub fn tdlib_type(self) -> &'static str {
        match self {
            Self::All => "searchMessagesFilterEmpty",
            Self::Photo => "searchMessagesFilterPhoto",
            Self::Video => "searchMessagesFilterVideo",
            Self::Audio => "searchMessagesFilterAudio",
            Self::Animation => "searchMessagesFilterAnimation",
            Self::UnreadMention => "searchMessagesFilterUnreadMention",
            Self::Pinned => "searchMessagesFilterPinned",
            Self::Document => "searchMessagesFilterDocument",
            Self::Link => "searchMessagesFilterUrl",
            Self::Voice => "searchMessagesFilterVoiceNote",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Photo,
            Self::Photo => Self::Video,
            Self::Video => Self::Document,
            Self::Document => Self::Audio,
            Self::Audio => Self::Voice,
            Self::Voice => Self::Animation,
            Self::Animation => Self::Link,
            Self::Link => Self::UnreadMention,
            Self::UnreadMention => Self::Pinned,
            Self::Pinned => Self::All,
        }
    }
}

struct GlobalHit {
    chat: i64,
    message: i64,
    title: String,
    preview: String,
}

#[derive(Default)]
struct GlobalSearch {
    // Title lookups may finish after another page of this query arrives.
    query_generation: u64,
    failed: bool,
    next_offset: String,
    offset: String,
    loading: bool,
    query: String,
    generation: u64,
    deadline: Option<Instant>,
    results: Vec<GlobalHit>,
    pending_chats: Vec<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Permission {
    Unsent,
    Pending,
    Denied,
    Allowed,
    OnlySelf,
}

enum BatchKind {
    Forward,
    Delete,
    Copy { text: String, multi: bool },
}

struct Batch {
    chat: i64,
    generation: u64,
    kind: BatchKind,
    requires_revoke: bool,
    items: Vec<(i64, Permission)>,
}

impl Batch {
    fn checking(&self) -> bool {
        self.items
            .iter()
            .any(|(_, p)| matches!(p, Permission::Unsent | Permission::Pending))
    }
}

struct BatchResult {
    generation: u64,
    pending: u8,
    rejected: usize,
    skipped: usize,
}

#[derive(Clone, PartialEq, Eq)]
pub enum ReactionChoice {
    Emoji(String),
    Custom(i64),
}

impl ReactionChoice {
    pub fn label(&self) -> &str {
        match self {
            Self::Emoji(emoji) => emoji,
            Self::Custom(_) => "自定义",
        }
    }

    fn request_type(&self) -> Value {
        match self {
            Self::Emoji(emoji) => json!({"@type":"reactionTypeEmoji","emoji":emoji}),
            Self::Custom(id) => {
                json!({"@type":"reactionTypeCustomEmoji","custom_emoji_id":id.to_string()})
            }
        }
    }
}

struct AvailableReactions {
    chat: i64,
    message: i64,
    generation: u64,
    choices: Option<Vec<ReactionChoice>>,
}

#[derive(Default)]
pub struct Parity {
    pub filter: MediaFilter,
    global: GlobalSearch,
    batch: Option<Batch>,
    batch_result: Option<BatchResult>,
    reactions: Option<AvailableReactions>,
    reaction_submission: Option<(i64, u64)>,
    pub reaction_page: usize,
    pub storage_size: Option<u64>,
    pub storage_confirmation: bool,
    storage_requested: bool,
    storage_generation: Option<u64>,
    cleanup_generation: Option<u64>,
}

impl Parity {
    pub fn cleaning_storage(&self) -> bool {
        self.cleanup_generation.is_some()
    }

    pub fn querying_storage(&self) -> bool {
        self.storage_generation.is_some()
    }
}

impl CoreState {
    pub fn global_search_deadline(&self) -> Option<Instant> {
        self.parity.global.deadline
    }

    pub fn global_message_mode(&self) -> bool {
        self.quick_switcher
            .as_ref()
            .is_some_and(|sw| sw.global_messages)
    }

    pub fn quick_entries(&self) -> Vec<(i64, String, String, bool)> {
        if self.global_message_mode() {
            self.parity
                .global
                .results
                .iter()
                .enumerate()
                .map(|(index, hit)| (index as i64, hit.title.clone(), hit.preview.clone(), false))
                .collect()
        } else {
            let query = self
                .quick_switcher
                .as_ref()
                .map_or("", |sw| sw.query.trim());
            let mut entries = self.store.quick_switch_entries(query);
            if "收藏夹 saved messages".contains(&query.to_lowercase()) {
                entries.insert(
                    0,
                    (
                        0,
                        "收藏夹 (Saved Messages)".into(),
                        "保存自己的消息与文件".into(),
                        false,
                    ),
                );
                entries.truncate(32);
            }
            entries
        }
    }

    pub fn clear_global_search(&mut self) {
        self.parity.global = GlobalSearch::default();
    }

    pub fn global_search_status(&self) -> Option<&'static str> {
        let g = &self.parity.global;
        if !self.global_message_mode() || g.query.is_empty() {
            return None;
        }
        if g.deadline.is_some() || g.loading {
            Some("正在搜索…")
        } else if g.failed {
            Some("搜索失败，请稍后重试")
        } else {
            None
        }
    }

    pub fn global_has_more(&self) -> bool {
        let g = &self.parity.global;
        !g.loading
            && !g.next_offset.is_empty()
            && self
                .quick_switcher
                .as_ref()
                .is_some_and(|sw| sw.global_messages && sw.query.trim() == g.query)
    }
    pub fn more_global(&mut self, worker: &TdWorker) -> bool {
        if !self.global_has_more() {
            return false;
        }
        self.parity.global.generation = self.next_sync_generation();
        self.parity.global.offset = self.parity.global.next_offset.clone();
        self.request_global(worker);
        true
    }
    fn request_global(&mut self, worker: &TdWorker) {
        let g = &self.parity.global;
        let request = json!({"@type":"searchMessages","query":g.query,"offset":g.offset,"limit":GLOBAL_LIMIT,"filter":{"@type":"searchMessagesFilterEmpty"},"@extra":format!("global-messages:{}",g.generation)});
        self.parity.global.loading = send_request(self, worker, request);
        self.parity.global.failed = !self.parity.global.loading;
    }
    pub fn service_global_search(&mut self, worker: &TdWorker, now: Instant) -> bool {
        if !self.global_message_mode() {
            self.clear_global_search();
            return false;
        }
        let query = self.quick_switcher.as_ref().expect("switcher").query.trim();
        let mut changed = false;
        if query != self.parity.global.query {
            let has_query = !query.is_empty();
            changed = !self.parity.global.results.is_empty();
            self.parity.global = GlobalSearch::default();
            self.parity.global.query = query.chars().take(128).collect();
            self.parity.global.generation = self.next_sync_generation();
            self.parity.global.query_generation = self.parity.global.generation;
            self.parity.global.deadline = has_query.then_some(now + Duration::from_millis(250));
        }
        if self.parity.global.deadline.is_some_and(|at| at <= now) {
            self.parity.global.deadline = None;
            self.request_global(worker);
            changed = true;
        }
        while let Some(chat) = self.parity.global.pending_chats.pop() {
            let request = json!({"@type":"getChat","chat_id":chat,
                "@extra":format!("global-chat:{}:{chat}", self.parity.global.query_generation)});
            if !send_request(self, worker, request) {
                self.parity.global.pending_chats.clear();
                changed = true;
                break;
            }
        }
        changed
    }

    pub fn global_hit_key(&self, index: usize) -> Option<(i64, i64)> {
        self.parity
            .global
            .results
            .get(index)
            .map(|hit| (hit.chat, hit.message))
    }

    pub fn open_global_hit(&mut self, worker: &TdWorker, chat: i64, target: i64) -> bool {
        if !self
            .quick_switcher
            .as_ref()
            .is_some_and(|sw| sw.global_messages && sw.query.trim() == self.parity.global.query)
            || !self
                .parity
                .global
                .results
                .iter()
                .any(|hit| (hit.chat, hit.message) == (chat, target))
        {
            return false;
        }
        self.close_overlays();
        self.selected_chat = Some(chat);
        for request in self.open_selected() {
            if request["@type"] != "getChatHistory" {
                send_request(self, worker, request);
            }
        }
        self.jump_to(worker, target)
    }

    pub fn start_batch(&mut self, worker: &TdWorker, forward: bool) {
        let Some(chat) = self.store.active_chat else {
            return;
        };
        self.delete_revoke = true;
        self.parity.batch = Some(Batch {
            chat,
            generation: self.next_sync_generation(),
            kind: if forward {
                BatchKind::Forward
            } else {
                BatchKind::Delete
            },
            requires_revoke: false,
            items: self
                .multi_select
                .iter()
                .take(100)
                .map(|&id| (id, Permission::Unsent))
                .collect(),
        });
        self.service_batch(worker);
    }

    pub fn cancel_batch(&mut self) {
        self.parity.batch = None;
    }

    // A native multi-selection and a terminal drag can both span messages.
    // Bind permission checks to that exact snapshot, never the current cursor.
    pub fn start_checked_copy(
        &mut self,
        worker: &TdWorker,
        ids: Vec<i64>,
        text: String,
        multi: bool,
    ) {
        let Some(chat) = self.store.active_chat else {
            return;
        };
        if ids.is_empty() || ids.len() > 100 || text.len() > 1024 * 1024 || self.protected_chat() {
            self.notice = Some("内容受保护或选区过大，未复制".into());
            self.notice_error = true;
            return;
        }
        if self
            .parity
            .batch
            .as_ref()
            .is_some_and(|b| !matches!(b.kind, BatchKind::Copy { .. }))
        {
            self.notice = Some("请先完成当前批量操作".into());
            return;
        }
        let state = if self.demo {
            Permission::Allowed
        } else {
            Permission::Unsent
        };
        self.parity.batch = Some(Batch {
            chat,
            generation: self.next_sync_generation(),
            kind: BatchKind::Copy { text, multi },
            requires_revoke: false,
            items: ids.into_iter().map(|id| (id, state)).collect(),
        });
        if self.demo {
            self.finish_checked_copy();
        } else {
            self.notice = Some("正在检查复制权限…".into());
            self.notice_error = false;
            self.service_batch(worker);
        }
    }

    pub fn cancel_checked_copy(&mut self) {
        if self
            .parity
            .batch
            .as_ref()
            .is_some_and(|b| matches!(b.kind, BatchKind::Copy { .. }))
        {
            self.cancel_batch();
        }
    }

    fn finish_checked_copy(&mut self) {
        let Some(batch) = self.parity.batch.take() else {
            return;
        };
        let BatchKind::Copy { text, multi } = batch.kind else {
            unreachable!()
        };
        if Some(batch.chat) != self.store.active_chat
            || self.protected_chat()
            || batch.items.iter().any(|(id, p)| {
                *p != Permission::Allowed
                    || !self
                        .active_messages()
                        .iter()
                        .any(|m| m.id == *id && !m.copy_restricted())
            })
        {
            self.notice_error = true;
            self.notice = Some("选区包含受保护或不可用的消息，未复制".into());
            return;
        }
        let result = self.host.write_clipboard_text(&text);
        self.notice_error = result.is_err();
        self.notice = Some(match result {
            Ok(()) => {
                if multi {
                    self.multi_select.clear();
                }
                format!("已复制 {} 条消息文字", batch.items.len())
            }
            Err(e) => format!("复制失败：{e}"),
        });
    }

    pub fn service_batch(&mut self, worker: &TdWorker) -> bool {
        let Some(batch) = &mut self.parity.batch else {
            return false;
        };
        let remaining = BATCH_IN_FLIGHT.saturating_sub(
            batch
                .items
                .iter()
                .filter(|(_, state)| *state == Permission::Pending)
                .count(),
        );
        let mut changed = false;
        for (message, state) in batch
            .items
            .iter_mut()
            .filter(|(_, state)| *state == Permission::Unsent)
            .take(remaining)
        {
            let sent = worker.request(
                json!({"@type":"getMessageProperties","chat_id":batch.chat,"message_id":message,
                "@extra":format!("batch-permission:{}:{}:{message}",batch.chat,batch.generation)}),
            );
            if let Err(error) = sent {
                if matches!(batch.kind, BatchKind::Copy { .. }) {
                    self.cancel_batch();
                    self.notice = Some(format!("复制权限检查失败，未复制：{error}"));
                    self.notice_error = true;
                    return true;
                }
                break;
            }
            *state = Permission::Pending;
            changed = true;
        }
        changed
    }

    pub fn batch_checking(&self) -> bool {
        self.parity.batch.as_ref().is_some_and(Batch::checking)
    }

    pub fn can_toggle_revoke(&self) -> bool {
        if !self.confirm_delete_many {
            return self.delete_toggle;
        }
        self.parity.batch.as_ref().is_some_and(|b| {
            matches!(b.kind, BatchKind::Delete)
                && !b.checking()
                && !b.requires_revoke
                && b.items.iter().any(|(_, p)| *p == Permission::Allowed)
        })
    }

    pub fn batch_prompt(&self) -> Option<String> {
        let batch = self.parity.batch.as_ref()?;
        if matches!(batch.kind, BatchKind::Copy { .. }) {
            return None;
        }
        if batch.checking() {
            return Some("正在检查所选消息的权限…".into());
        }
        let denied = batch
            .items
            .iter()
            .filter(|(_, p)| *p == Permission::Denied)
            .count();
        let local = batch
            .items
            .iter()
            .filter(|(_, p)| *p == Permission::OnlySelf)
            .count();
        Some(if matches!(batch.kind, BatchKind::Forward) {
            if denied == 0 {
                "全部可转发 · 确认转发".into()
            } else {
                format!("{denied} 条无法转发，将跳过 · 确认转发")
            }
        } else {
            format!("{local} 条仅为自己删除 · {denied} 条无法删除将跳过")
        })
    }

    pub(crate) fn batch_submitted(&self) -> bool {
        self.parity.batch_result.is_some()
    }

    pub fn confirm_batch(&mut self, worker: &TdWorker) {
        let Some(batch) = self.parity.batch.as_ref() else {
            return;
        };
        if matches!(batch.kind, BatchKind::Copy { .. })
            || batch.checking()
            || Some(batch.chat) != self.store.active_chat
        {
            return;
        }
        let mut primary: Vec<_> = batch
            .items
            .iter()
            .filter_map(|&(id, p)| (p == Permission::Allowed).then_some(id))
            .collect();
        let mut local: Vec<_> = batch
            .items
            .iter()
            .filter_map(|&(id, p)| (p == Permission::OnlySelf).then_some(id))
            .collect();
        primary.sort_unstable();
        local.sort_unstable();
        let skipped = batch.items.len() - primary.len() - local.len();
        let mut requests = Vec::new();
        if matches!(batch.kind, BatchKind::Forward) {
            let Some(to) = self.selected_chat else { return };
            if !primary.is_empty() {
                requests.push(actions::forward_many_with_options(
                    batch.chat,
                    primary,
                    to,
                    self.forward.copy,
                    self.forward.strip,
                ));
            }
        } else {
            if !primary.is_empty() {
                requests.push(actions::delete_many(
                    batch.chat,
                    primary,
                    self.delete_revoke || batch.requires_revoke,
                ));
            }
            if !local.is_empty() {
                requests.push(actions::delete_many(batch.chat, local, false));
            }
        }
        if self.parity.batch_result.is_some() {
            self.notice = Some("上一项批量操作正在提交".into());
            return;
        }
        let generation = batch.generation;
        let count = requests.len();
        let mut pending = 0;
        let mut rejected = 0;
        for mut request in requests {
            request["@extra"] = json!(format!("batch-result:{generation}"));
            if send_request(self, worker, request) {
                pending += 1;
            } else {
                rejected += 1;
            }
        }
        if pending > 0 {
            self.close_overlays();
            self.multi_select.clear();
            self.parity.batch_result = Some(BatchResult {
                generation,
                pending,
                rejected,
                skipped,
            });
        } else {
            if count == 0 {
                self.close_overlays();
            }
            self.notice_error = true;
            self.notice = Some(if count == 0 {
                format!("{skipped} 条消息均无法处理")
            } else {
                "批量请求提交失败".into()
            });
        }
    }

    pub fn request_reactions(&mut self, worker: &TdWorker, message: i64) {
        let Some(chat) = self.store.active_chat else {
            return;
        };
        let generation = self.next_sync_generation();
        self.parity.reaction_page = 0;
        self.parity.reactions = Some(AvailableReactions {
            chat,
            message,
            generation,
            choices: None,
        });
        send_request(
            self,
            worker,
            json!({"@type":"getMessageAvailableReactions","chat_id":chat,
            "message_id":message,"row_size":8,"@extra":format!("reactions:{chat}:{message}:{generation}")}),
        );
    }

    pub fn clear_reactions(&mut self) {
        self.parity.reactions = None;
        self.parity.reaction_page = 0;
    }

    pub fn reaction_choices(&self) -> Vec<ReactionChoice> {
        self.parity
            .reactions
            .as_ref()
            .and_then(|state| state.choices.clone())
            .unwrap_or_else(|| {
                QUICK_REACTIONS
                    .iter()
                    .map(|emoji| ReactionChoice::Emoji((*emoji).into()))
                    .collect()
            })
    }

    pub fn pick_reaction(&mut self, worker: &TdWorker, index: usize) -> bool {
        let (Some(_), InputMode::React(message)) = (self.store.active_chat, self.input_mode) else {
            return false;
        };
        let Some(choice) = self
            .reaction_choices()
            .into_iter()
            .nth(self.parity.reaction_page * 8 + index)
        else {
            return false;
        };
        if self.toggle_reaction(worker, message, choice) {
            crate::interaction::finish_input(self);
            true
        } else {
            false
        }
    }
    pub fn toggle_reaction_at(&mut self, worker: &TdWorker, message: i64, index: usize) -> bool {
        let Some(r) = self
            .active_messages()
            .iter()
            .find(|m| m.id == message)
            .and_then(|m| m.info.extras().reactions.get(index))
        else {
            return false;
        };
        self.toggle_reaction(
            worker,
            message,
            r.custom_emoji_id.map_or_else(
                || ReactionChoice::Emoji(r.emoji.clone()),
                ReactionChoice::Custom,
            ),
        )
    }
    pub fn toggle_reaction(
        &mut self,
        worker: &TdWorker,
        message: i64,
        choice: ReactionChoice,
    ) -> bool {
        let Some(chat) = self.store.active_chat else {
            return false;
        };
        let chosen = self
            .store
            .messages
            .iter()
            .chain(&self.store.search_results)
            .find(|m| m.id == message)
            .is_some_and(|m| {
                m.info.extras().reactions.iter().any(|r| {
                    r.chosen
                        && match &choice {
                            ReactionChoice::Emoji(s) => {
                                r.custom_emoji_id.is_none() && r.emoji == *s
                            }
                            ReactionChoice::Custom(id) => r.custom_emoji_id == Some(*id),
                        }
                })
            });
        let mut request = if chosen {
            actions::remove_reaction(chat, message, String::new())
        } else {
            actions::react(chat, message, String::new())
        };
        request["reaction_type"] = choice.request_type();
        let generation = self.tag_reaction_submission(chat, &mut request);
        if send_request(self, worker, request) {
            self.parity.reaction_submission = Some((chat, generation));
            if self.demo {
                let (emoji, custom_emoji_id) = match choice {
                    ReactionChoice::Emoji(s) => (s, None),
                    ReactionChoice::Custom(id) => (String::new(), Some(id)),
                };
                for msg in self
                    .store
                    .messages
                    .iter_mut()
                    .chain(&mut self.store.search_results)
                    .filter(|m| m.id == message)
                {
                    let reactions = &mut msg.info.extras_mut().reactions;
                    if let Some(r) = reactions.iter_mut().find(|r| {
                        r.custom_emoji_id == custom_emoji_id
                            && (custom_emoji_id.is_some() || r.emoji == emoji)
                    }) {
                        r.chosen = !chosen;
                        r.count = if chosen {
                            r.count.saturating_sub(1)
                        } else {
                            r.count.saturating_add(1)
                        };
                    } else if !chosen && reactions.len() < 24 {
                        reactions.push(crate::store::Reaction {
                            emoji: emoji.clone(),
                            custom_emoji_id,
                            chosen: true,
                            count: 1,
                        });
                    }
                    reactions.retain(|r| r.count > 0);
                    msg.info.prune_extras();
                }
                self.invalidate_timeline();
            }
            true
        } else {
            false
        }
    }

    fn tag_reaction_submission(&mut self, chat: i64, request: &mut Value) -> u64 {
        let generation = self.next_sync_generation();
        request["@extra"] = json!(format!("apply-reaction:{chat}:{generation}"));
        generation
    }

    pub fn reset_storage_view(&mut self) {
        self.parity.storage_requested = false;
        self.parity.storage_generation = None;
        self.parity.storage_confirmation = false;
    }

    pub fn service_storage(&mut self, worker: &TdWorker) -> bool {
        if !self.show_settings {
            self.reset_storage_view();
            return false;
        }
        if self.parity.storage_requested
            || self.parity.cleanup_generation.is_some()
            || self.auth.state != "authorizationStateReady"
        {
            return false;
        }
        let generation = self.next_sync_generation();
        let sent = send_request(
            self,
            worker,
            json!({"@type":"getStorageStatisticsFast",
            "@extra":format!("storage-stat:{generation}")}),
        );
        if sent {
            self.parity.storage_requested = true;
            self.parity.storage_generation = Some(generation);
        }
        !sent
    }

    pub fn confirm_storage_cleanup(&mut self, worker: &TdWorker) {
        if !std::mem::take(&mut self.parity.storage_confirmation)
            || self.parity.cleanup_generation.is_some()
        {
            return;
        }
        let generation = self.next_sync_generation();
        if send_request(
            self,
            worker,
            json!({"@type":"optimizeStorage","size":0,"ttl":0,"count":0,
            "immunity_delay":60,"file_types":[],"chat_ids":[],"exclude_chat_ids":[],
            "return_deleted_file_statistics":false,"chat_limit":0,"@extra":format!("storage-clean:{generation}")}),
        ) {
            self.clipboard.clear_sent();
            self.parity.storage_generation = None;
            self.parity.cleanup_generation = Some(generation);
            self.notice = Some("正在清理 TDLib 缓存…".into());
        }
    }

    pub fn receive_parity(&mut self, value: &Value) -> Option<bool> {
        let mut parts = value["@extra"].as_str()?.split(':');
        let route = parts.next()?;
        let kind = value["@type"].as_str().unwrap_or("");
        match route {
            "global-messages" => {
                let current = parts.next().and_then(|part| part.parse().ok())
                    == Some(self.parity.global.generation)
                    && self.quick_switcher.as_ref().is_some_and(|sw| {
                        sw.global_messages && sw.query.trim() == self.parity.global.query
                    });
                if !current || !self.parity.global.loading {
                    return Some(false);
                }
                self.parity.global.loading = false;
                if kind == "error" {
                    self.parity.global.failed = true;
                    self.sync_error(value, "全局消息搜索失败");
                } else if kind == "foundMessages" {
                    let g = &mut self.parity.global;
                    if !self.inline_search || g.offset.is_empty() {
                        g.results.clear();
                        g.pending_chats.clear();
                    }
                    let before = g.results.len();
                    for msg in value["messages"].as_array().into_iter().flatten() {
                        if g.results.len() == before + GLOBAL_LIMIT {
                            break;
                        }
                        let (Some(chat), Some(message)) =
                            (msg["chat_id"].as_i64(), msg["id"].as_i64())
                        else {
                            continue;
                        };
                        if chat == 0
                            || message <= 0
                            || g.results
                                .iter()
                                .any(|hit: &GlobalHit| (hit.chat, hit.message) == (chat, message))
                        {
                            continue;
                        }
                        let known = g.results.iter().find(|hit| hit.chat == chat);
                        if known.is_none()
                            && !self.store.has_chat_title(chat)
                            && g.pending_chats.len() < GLOBAL_WINDOW
                        {
                            g.pending_chats.push(chat);
                        }
                        g.results.push(GlobalHit {
                            chat,
                            message,
                            title: known
                                .map(|hit| hit.title.clone())
                                .unwrap_or_else(|| self.store.chat_title(chat)),
                            preview: crate::store::search_message_preview(msg),
                        });
                    }
                    let advanced = g.results.len() > before;
                    let excess = g.results.len().saturating_sub(GLOBAL_WINDOW);
                    g.results.drain(..excess);
                    g.next_offset = value["next_offset"]
                        .as_str()
                        .filter(|s| advanced && s.len() <= 4096 && *s != g.offset)
                        .unwrap_or_default()
                        .to_owned();
                    if let Some(sw) = &mut self.quick_switcher {
                        sw.selected = 0;
                        sw.scroll = 0;
                    }
                }
                Some(true)
            }
            "global-chat" => {
                let current = parts.next().and_then(|part| part.parse().ok())
                    == Some(self.parity.global.query_generation)
                    && self.quick_switcher.as_ref().is_some_and(|sw| {
                        sw.global_messages && sw.query.trim() == self.parity.global.query
                    });
                let chat = parts.next().and_then(|part| part.parse::<i64>().ok());
                if !current || kind != "chat" || chat.is_none() || value["id"].as_i64() != chat {
                    return Some(false);
                }
                let title: String = value["title"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(128)
                    .collect();
                if title.is_empty() {
                    return Some(false);
                }
                let chat = chat.expect("chat");
                let mut updated = false;
                for hit in &mut self.parity.global.results {
                    if hit.chat == chat && hit.title != title {
                        hit.title = title.clone();
                        updated = true;
                    }
                }
                Some(updated)
            }
            "batch-permission" => {
                let chat = parts.next().and_then(|part| part.parse().ok());
                let generation = parts.next().and_then(|part| part.parse().ok());
                let message = parts.next().and_then(|part| part.parse().ok());
                let Some(batch) = self.parity.batch.as_mut().filter(|batch| {
                    Some(batch.chat) == chat
                        && Some(batch.generation) == generation
                        && chat == self.store.active_chat
                }) else {
                    return Some(false);
                };
                let Some((_, state)) = batch
                    .items
                    .iter_mut()
                    .find(|(id, state)| Some(*id) == message && *state == Permission::Pending)
                else {
                    return Some(false);
                };
                *state = if kind != "messageProperties" {
                    Permission::Denied
                } else if !matches!(batch.kind, BatchKind::Delete) {
                    let field = if matches!(batch.kind, BatchKind::Forward) {
                        "can_be_forwarded"
                    } else {
                        "can_be_copied"
                    };
                    if value[field] == true
                        && (!matches!(batch.kind, BatchKind::Copy { .. })
                            || value["can_be_saved"] != false)
                    {
                        Permission::Allowed
                    } else {
                        Permission::Denied
                    }
                } else if value["can_be_deleted_for_all_users"] == true {
                    batch.requires_revoke |= value["can_be_deleted_only_for_self"] != true;
                    Permission::Allowed
                } else if value["can_be_deleted_only_for_self"] == true {
                    Permission::OnlySelf
                } else {
                    Permission::Denied
                };
                if matches!(batch.kind, BatchKind::Copy { .. }) && !batch.checking() {
                    self.finish_checked_copy();
                }
                Some(true)
            }
            "batch-result" => {
                let generation = parts.next().and_then(|part| part.parse().ok());
                let Some(result) = self
                    .parity
                    .batch_result
                    .as_mut()
                    .filter(|result| Some(result.generation) == generation)
                else {
                    return Some(false);
                };
                result.pending -= 1;
                result.rejected += usize::from(
                    kind == "error"
                        || (kind == "messages"
                            && value["messages"].as_array().is_none_or(|messages| {
                                messages.is_empty() || messages.iter().any(Value::is_null)
                            })),
                );
                if result.pending == 0 {
                    let result = self.parity.batch_result.take().expect("batch result");
                    self.notice_error = result.rejected > 0;
                    self.notice = Some(if result.skipped == 0 && result.rejected == 0 {
                        "批量操作已完成".into()
                    } else if result.rejected == 0 {
                        format!("批量操作完成 · 跳过 {} 条受限消息", result.skipped)
                    } else {
                        format!(
                            "批量操作结束 · 跳过 {} 条 · {} 项请求失败或部分失败",
                            result.skipped, result.rejected
                        )
                    });
                }
                if kind == "messages"
                    && let Some(messages) = value["messages"].as_array()
                {
                    for message in messages.iter().take(100).filter(|msg| msg.is_object()) {
                        self.store.apply(message);
                    }
                }
                Some(true)
            }
            "apply-reaction" => {
                let chat = parts.next().and_then(|part| part.parse().ok());
                let generation = parts.next().and_then(|part| part.parse().ok());
                if let Some((chat_id, request)) = self.parity.reaction_submission
                    && Some(chat_id) == chat
                    && Some(request) == generation
                {
                    self.parity.reaction_submission = None;
                    if self.store.active_chat == chat && kind == "error" {
                        self.sync_error(value, "回应失败");
                        return Some(true);
                    }
                }
                Some(false)
            }
            "reactions" => {
                let chat = parts.next().and_then(|part| part.parse().ok());
                let message = parts.next().and_then(|part| part.parse().ok());
                let generation = parts.next().and_then(|part| part.parse().ok());
                let Some(state) = self.parity.reactions.as_mut().filter(|state| {
                    Some(state.chat) == chat
                        && Some(state.message) == message
                        && Some(state.generation) == generation
                        && self.store.active_chat == chat
                        && self.input_mode == InputMode::React(state.message)
                }) else {
                    return Some(false);
                };
                if kind == "availableReactions" {
                    let mut choices = Vec::new();
                    for entry in ["top_reactions", "recent_reactions", "popular_reactions"]
                        .into_iter()
                        .flat_map(|key| value[key].as_array().into_iter().flatten())
                    {
                        if choices.len() == 24 {
                            break;
                        }
                        if entry["needs_premium"] == true {
                            continue;
                        }
                        let reaction = &entry["type"];
                        let choice = match reaction["@type"].as_str() {
                            Some("reactionTypeEmoji") => reaction["emoji"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map(|s| ReactionChoice::Emoji(s.chars().take(32).collect())),
                            Some("reactionTypeCustomEmoji") => reaction["custom_emoji_id"]
                                .as_i64()
                                .or_else(|| reaction["custom_emoji_id"].as_str()?.parse().ok())
                                .map(ReactionChoice::Custom),
                            _ => None,
                        };
                        if let Some(choice) = choice
                            && !choices.contains(&choice)
                        {
                            choices.push(choice);
                        }
                    }
                    self.parity.reaction_page = self
                        .parity
                        .reaction_page
                        .min(choices.len().saturating_sub(1) / 8);
                    state.choices = Some(choices);
                }
                Some(true)
            }
            "storage-stat" => {
                let generation = parts.next().and_then(|part| part.parse().ok());
                if generation.is_none()
                    || generation != self.parity.storage_generation
                    || !self.show_settings
                {
                    return Some(false);
                }
                self.parity.storage_generation = None;
                if kind == "error" {
                    self.sync_error(value, "无法读取缓存占用");
                } else {
                    self.parity.storage_size = value["files_size"].as_u64();
                }
                Some(true)
            }
            "storage-clean" => {
                let generation = parts.next().and_then(|part| part.parse().ok());
                if generation.is_none() || generation != self.parity.cleanup_generation {
                    return Some(false);
                }
                self.parity.cleanup_generation = None;
                if kind == "error" {
                    self.sync_error(value, "清理缓存失败");
                } else {
                    self.parity.storage_size = value["size"].as_u64();
                    self.notice = Some("TDLib 缓存清理完成".into());
                    self.notice_error = false;
                }
                Some(true)
            }
            _ => None,
        }
    }
}
