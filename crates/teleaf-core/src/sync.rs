//! Correlates TDLib responses with the current view and its outstanding requests.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::store::{ChatList, ChatPeer, MessageScope, chat_username};
use crate::{CoreState, InputMode, TdWorker, actions, send_request};

type Response = (Option<Value>, bool);
mod drafts;
use drafts::DraftSync;
mod outbox;
pub use outbox::FailedSubmission;
mod recovery;
mod resume;
pub fn internal_link(url: &str) -> bool {
    url.len() <= crate::text::MAX_WEB_URL_BYTES
        && !url.contains(|c: char| c.is_whitespace() || c.is_control())
        && ["tg://", "https://t.me/", "http://t.me/", "t.me/"]
            .iter()
            .any(|prefix| url.starts_with(prefix))
}
struct Resolution {
    tag: String,
    source: Option<i64>,
    url: String,
    album: Vec<i64>,
}

#[derive(Default)]
pub struct Sync {
    online: Option<bool>,
    resume: resume::Resume,
    pub(crate) draining: bool,
    resolution: Option<Resolution>,
    generation: u64,
    mention: Option<(Option<i64>, String)>,
    instant_view: Option<(String, String)>,
    callback: Option<String>,
    topics: Option<String>,
    thread_info: Option<String>,
    thread_history: Option<String>,
    navigation: Option<Navigation>,
    quick_query: String,
    quick_generation: u64,
    quick_ids: Vec<i64>,
    quick_fetch: VecDeque<i64>,
    list_hydration: Vec<(i64, u64)>,
    history: Option<String>,
    newer: Option<(String, i64)>,
    search: Option<String>,
    search_next: i64,
    search_failed: bool,
    search_filter: crate::parity::MediaFilter,
    jump: Option<String>,
    pinned: Option<String>,
    chat: Option<String>,
    open_session: Option<String>,
    enter_unread: bool,
    unread_context: Option<(String, i64)>,
    read: ReadSync,
    details_generation: u64,
    details_requested: bool,
    mention_clear: Option<(i64, u64)>,
    presence_request: Option<(i64, u64)>,
    presence_updated: bool,
    summary_peer: Option<ChatPeer>,
    chat_list_load: Option<String>,
    toggles: Vec<ChatToggle>,
    draft: DraftSync,
    outbox: outbox::Outbox,
    recovery: recovery::Recovery,
    media: Vec<FileOperation>,
    waiting: VecDeque<WaitingDownload>,
}

enum Navigation {
    OpenMention(i64),
    OpenPost(i64, i64),
    Date(i64, i64),
    SaveAlbum(i64, Vec<i64>),
    OpenDiscussion { chat: i64, root: i64 },
}

#[derive(Default)]
struct ReadSync {
    visible: Vec<i64>,
    deadline: Option<Instant>,
    reported: i64,
    retried: bool,
    pending: Option<(u64, i64)>,
    stable: bool,
    initialized: bool,
    at_bottom: bool,
}

impl ReadSync {
    fn defer_retry(&mut self, now: Instant) {
        if self.initialized && !self.retried && self.deadline.is_none() && !self.visible.is_empty()
        {
            self.retried = true;
            self.deadline = Some(now + Duration::from_secs(3));
        }
    }
}

// Local queue rejection has no TDLib error code. Permission errors and
// flood waits must not be replayed just because the network changed.
fn transient_failure(value: &Value) -> bool {
    matches!(
        value["code"].as_i64(),
        None | Some(-1 | 0 | 408 | 500..=599)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Mute,
    Pin(ChatList),
}

struct ChatToggle {
    chat: i64,
    setting: Toggle,
    generation: u64,
    previous: Option<bool>,
}

pub type DraftKey = (i64, Option<MessageScope>);

struct WaitingDownload {
    chat: u64,
    scope: Option<MessageScope>,
    message: i64,
    file: i32,
}

struct FileOperation {
    id: i32,
    generation: u64,
    cancel: bool,
    started: bool,
    stopped_during_cancel: bool,
    previous_download: Option<u64>,
}

fn tag(request: &mut Value, generation: u64) -> String {
    let tag = format!(
        "{}:{generation}",
        request["@extra"].as_str().expect("request tag")
    );
    request["@extra"] = json!(tag);
    tag
}

impl CoreState {
    pub fn next_sync_generation(&mut self) -> u64 {
        self.sync.generation = self.sync.generation.wrapping_add(1);
        self.sync.generation
    }

    pub fn close_quick_switcher(&mut self) {
        self.quick_switcher = None;
        self.clear_global_search();
        self.reset_quick_search();
        self.store.global_chat_results.shrink_to_fit();
        self.sync.quick_ids.shrink_to_fit();
        self.sync.quick_fetch.shrink_to_fit();
        self.sync.quick_query.shrink_to_fit();
    }

    pub fn reset_quick_search(&mut self) {
        self.store.global_chat_results.clear();
        self.sync.quick_ids.clear();
        self.sync.quick_fetch.clear();
        self.sync.quick_query.clear();
        self.sync.quick_generation = self.next_sync_generation();
    }

    pub fn service_quick_search(&mut self, worker: &TdWorker) -> bool {
        let query = self
            .quick_switcher
            .as_ref()
            .filter(|sw| !sw.global_messages)
            .map(|switcher| switcher.query.trim())
            .unwrap_or_default();
        let mut changed = false;
        if query != self.sync.quick_query {
            changed = !self.store.global_chat_results.is_empty();
            let query = query.to_owned();
            self.reset_quick_search();
            self.sync.quick_query = query;
            if !self.sync.quick_query.is_empty() {
                let mut request = actions::search_chats(self.sync.quick_query.clone());
                request["@extra"] =
                    json!(format!("quick-switch:{}:local", self.sync.quick_generation));
                changed |= !send_request(self, worker, request);
            }
        }
        while let Some(id) = self.sync.quick_fetch.pop_front() {
            let request = json!({"@type":"getChat","chat_id":id,
                "@extra":format!("quick-switch:{}:chat:{id}", self.sync.quick_generation)});
            if !send_request(self, worker, request) {
                self.sync.quick_fetch.clear();
                changed = true;
                break;
            }
        }
        changed
    }

    fn receive_quick_search(&mut self, value: &Value, parts: &[&str]) -> Response {
        let generation = parts.first().and_then(|part| part.parse::<u64>().ok());
        if generation != Some(self.sync.quick_generation)
            || !self.quick_switcher.as_ref().is_some_and(|sw| {
                !sw.global_messages
                    && sw.query.trim() == self.sync.quick_query
                    && !self.sync.quick_query.is_empty()
            })
        {
            return (None, false);
        }
        if let [_, "chat", id] = parts
            && let Ok(id) = id.parse::<i64>()
            && self.sync.quick_ids.contains(&id)
        {
            let changed = self.add_quick_result(id, value);
            return (None, changed);
        }
        let mut changed = false;
        if value["@type"] == "chats" {
            for id in value["chat_ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
            {
                if self.sync.quick_ids.len() == 32 {
                    break;
                }
                if !self.sync.quick_ids.contains(&id) {
                    self.sync.quick_ids.push(id);
                    if self.store.chat(id).is_some() {
                        changed |= self.add_quick_result(id, &Value::Null);
                    } else {
                        self.sync.quick_fetch.push_back(id);
                    }
                }
            }
        }
        let next = match parts {
            [_, "local"] => Some(("searchChatsOnServer", "server")),
            [_, "server"] => Some(("searchPublicChats", "public")),
            _ => None,
        };
        let request = next
            .filter(|_| self.sync.quick_ids.len() < 32)
            .map(|(kind, stage)| {
                let mut request = json!({"@type":kind, "query":self.sync.quick_query,
                "@extra":format!("quick-switch:{}:{stage}", self.sync.quick_generation)});
                if stage == "server" {
                    request["limit"] = json!(32 - self.sync.quick_ids.len());
                }
                request
            });
        (request, changed)
    }

    pub fn hydrate_positioned_chat(&mut self, value: &Value) -> Option<Value> {
        let chat = value["chat_id"].as_i64()?;
        if self.store.chat(chat).is_some()
            || self.sync.list_hydration.len() >= 128
            || self.sync.list_hydration.iter().any(|(id, _)| *id == chat)
        {
            return None;
        }
        let nonzero_order = |position: &Value| {
            let order = &position["order"];
            order
                .as_i64()
                .or_else(|| order.as_str()?.parse().ok())
                .is_some_and(|n| n > 0)
        };
        let listed = match value["@type"].as_str()? {
            "updateChatPosition" => nonzero_order(&value["position"]),
            "updateChatLastMessage" | "updateChatDraftMessage" => value["positions"]
                .as_array()
                .is_some_and(|positions| positions.iter().any(nonzero_order)),
            _ => false,
        };
        if !listed {
            return None;
        }
        let generation = self.next_sync_generation();
        self.sync.list_hydration.push((chat, generation));
        Some(json!({"@type":"getChat","chat_id":chat,
            "@extra":format!("list-chat:{chat}:{generation}")}))
    }

    fn add_quick_result(&mut self, id: i64, value: &Value) -> bool {
        if self
            .store
            .global_chat_results
            .iter()
            .any(|item| item.id == id)
        {
            return false;
        }
        let Some(summary) = self.store.remote_chat_summary(id, value) else {
            return false;
        };
        self.store.global_chat_results.push(summary);
        self.store
            .global_chat_results
            .sort_by_key(|item| self.sync.quick_ids.iter().position(|id| *id == item.id));
        true
    }

    pub fn reset_chat_requests(&mut self) {
        self.sync.waiting.clear();
        self.sync.resolution = None;
        self.sync.mention = None;
        self.sync.callback = None;
        self.sync.topics = None;
        self.sync.thread_info = None;
        self.sync.thread_history = None;
        self.sync.navigation = None;
    }

    pub fn search_mention(&mut self, worker: &TdWorker, handle: &str) {
        let mut request = actions::search_public_chat(handle);
        let extra = tag(&mut request, self.next_sync_generation());
        self.sync.mention = Some((self.store.active_chat, extra));
        if send_request(self, worker, request) {
            self.notice = Some(format!("正在查找 {handle}…"));
            self.notice_error = false;
        }
    }

    pub fn request_callback(&mut self, worker: &TdWorker, message: i64, data: &str) -> bool {
        let Some(chat) = self.store.active_chat else {
            return false;
        };
        if self.sync.callback.is_some() {
            return false;
        }
        let mut request = actions::callback_query(chat, message, data);
        self.sync.callback = Some(tag(&mut request, self.next_sync_generation()));
        send_request(self, worker, request)
    }

    pub fn request_forum_topics(&mut self, worker: &TdWorker, chat: i64) {
        let mut request = actions::get_forum_topics(chat);
        self.sync.topics = Some(tag(&mut request, self.next_sync_generation()));
        send_request(self, worker, request);
    }

    pub fn scope_outgoing_request(&self, request: &mut Value) {
        if let Some(scope) = self.store.message_scope
            && matches!(
                request["@type"].as_str(),
                Some(
                    "sendMessage"
                        | "sendMessageAlbum"
                        | "searchChatMessages"
                        | "setChatDraftMessage"
                )
            )
        {
            request["topic_id"] = scope.json();
        }
    }

    pub(crate) fn reset_history_sync(&mut self) {
        self.text_check = None;
        self.sync.resume = Default::default();
        self.sync.history = None;
        self.sync.thread_history = None;
        self.sync.newer = None;
        self.sync.jump = None;
        self.sync.search = None;
        self.sync.read = ReadSync::default();
        self.cancel_unread_context();
        self.history_loading = false;
    }

    fn reset_scoped_timeline(&mut self) {
        self.sync.waiting.clear();
        self.reset_history_sync();
        self.cancel_batch();
        self.revealed_spoilers.clear();
        self.revealed_media.clear();
        self.close_preview();
        self.chat_generation = self.chat_generation.wrapping_add(1);
        self.sync.mention = None;
        self.sync.thread_info = None;
        self.sync.callback = None;
        self.selected_message = None;
        self.timeline_anchor = None;
        self.invalidate_timeline();
        self.quote_back = None;
        self.pending_messages = 0;
        self.clear_selection();
        self.clear_message_search();
        self.multi_select.clear();
        self.message_check = None;
        self.reset_draft_snapshot();
        self.focus_messages = true;
    }

    pub fn scoped_history_request(&mut self, chat: i64, from: i64) -> Value {
        self.sync.resume.history_started(from);
        let scope = self.store.message_scope.expect("scoped history");
        let mut request = actions::scoped_history(chat, scope, from);
        self.sync.thread_history = Some(tag(&mut request, self.next_sync_generation()));
        self.history_loading = true;
        request
    }

    pub fn open_forum_topic(&mut self, worker: &TdWorker, chat: i64, topic: i64, title: String) {
        if self.store.active_chat != Some(chat) || self.store.chat(chat).is_none() {
            return;
        }
        if let Some(request) = self.flush_draft(Instant::now(), true) {
            send_request(self, worker, request);
        }
        self.save_draft();
        self.active_thread = None;
        self.store
            .set_message_scope(Some(MessageScope::Forum(topic)));
        self.restore_draft(chat);
        self.store
            .chat_mut_by_id(chat)
            .expect("forum chat")
            .active_topic = Some((topic, title));
        self.reset_scoped_timeline();
        let request = self.scoped_history_request(chat, 0);
        send_request(self, worker, request);
    }

    pub fn exit_forum_topic(&mut self, worker: &TdWorker) {
        let Some(chat) = self.store.active_chat else {
            return;
        };
        if !matches!(self.store.message_scope, Some(MessageScope::Forum(_))) {
            return;
        }
        if let Some(request) = self.flush_draft(Instant::now(), true) {
            send_request(self, worker, request);
        }
        self.save_draft();
        self.store.set_message_scope(None);
        self.restore_draft(chat);
        self.reset_scoped_timeline();
        let request = self.history_request(chat, 0);
        send_request(self, worker, request);
    }

    pub fn open_discussion(&mut self, worker: &TdWorker, post_id: i64) -> bool {
        let Some(source_chat) = self.store.active_chat else {
            return false;
        };
        if self
            .active_thread
            .as_ref()
            .is_some_and(|thread| thread.discussion_chat.is_some())
        {
            return false;
        }
        let Some(post) = self
            .active_messages()
            .iter()
            .find(|message| message.id == post_id)
        else {
            return false;
        };
        let title = post.snippet(0, 48);
        self.active_thread = Some(crate::ThreadView {
            source_chat,
            post_id,
            thread_id: post.info.thread_id,
            discussion_chat: None,
            title: if title.is_empty() {
                "评论串".into()
            } else {
                title
            },
        });
        let mut request = actions::get_message_thread(source_chat, post_id);
        self.sync.thread_info = Some(tag(&mut request, self.next_sync_generation()));
        if send_request(self, worker, request) {
            self.notice = Some("正在加载评论串…".into());
            self.notice_error = false;
        }
        true
    }

    pub fn exit_discussion(&mut self, worker: &TdWorker) {
        let Some(thread) = self.active_thread.clone() else {
            return;
        };
        self.sync.thread_info = None;
        self.sync.thread_history = None;
        self.sync.navigation = None;
        if thread.discussion_chat.is_none() {
            self.active_thread = None;
            return;
        }
        self.selected_chat = Some(thread.source_chat);
        for request in self.open_selected() {
            if request["@type"] != "getChatHistory" {
                send_request(self, worker, request);
            }
        }
        self.jump_to(worker, thread.post_id);
    }

    pub fn open_forward_origin(&mut self, worker: &TdWorker, id: i64) {
        let Some((chat, post)) = self
            .store
            .messages
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.info.extras().forward_target)
        else {
            self.notice = Some("这条转发没有提供可跳转的原消息".into());
            return;
        };
        if self.store.active_chat == Some(chat) && self.store.message_scope.is_none() {
            crate::interaction::jump_reference(self, worker, post);
        } else {
            self.sync.navigation = Some(Navigation::OpenPost(chat, post));
            self.service_navigation(worker);
        }
    }

    pub fn service_navigation(&mut self, worker: &TdWorker) -> bool {
        match self.sync.navigation.take() {
            Some(Navigation::Date(chat, id)) => {
                self.store.active_chat == Some(chat) && self.jump_to(worker, id)
            }
            Some(Navigation::OpenPost(chat, id)) => {
                self.close_overlays();
                self.selected_chat = Some(chat);
                for r in self.open_selected() {
                    if r["@type"] != "getChatHistory" {
                        send_request(self, worker, r);
                    }
                }
                self.jump_to(worker, id)
            }
            Some(Navigation::SaveAlbum(to, mut ids)) => {
                ids.sort_unstable();
                send_request(
                    self,
                    worker,
                    actions::forward_many(self.store.active_chat.unwrap(), ids, to),
                )
            }
            Some(Navigation::OpenMention(chat)) => {
                self.close_overlays();
                self.selected_chat = Some(chat);
                for request in self.open_selected() {
                    send_request(self, worker, request);
                }
                true
            }
            Some(Navigation::OpenDiscussion { chat, root }) => {
                let Some(thread) = self.active_thread.as_ref().filter(|thread| {
                    Some(thread.source_chat) == self.store.active_chat
                        && thread.discussion_chat.is_none()
                }) else {
                    return false;
                };
                let source = thread.source_chat;
                if let Some(request) = self.flush_draft(Instant::now(), true) {
                    send_request(self, worker, request);
                }
                self.save_draft();
                self.close_overlays();
                self.reset_chat_requests();
                self.sync.pinned = None;
                self.sync.chat = None;
                self.sync.open_session = None;
                self.sync.details_requested = false;
                self.sync.details_generation = self.next_sync_generation();
                self.store.open(chat);
                self.store
                    .set_message_scope(Some(MessageScope::Discussion(root)));
                self.restore_draft(chat);
                self.reset_scoped_timeline();
                if let Some(thread) = &mut self.active_thread {
                    thread.discussion_chat = Some(chat);
                    thread.thread_id = root;
                }
                if source != chat {
                    send_request(
                        self,
                        worker,
                        json!({"@type":"closeChat","chat_id":source,"@extra":"close-session"}),
                    );
                    let mut open = json!({"@type":"openChat","chat_id":chat,"@extra":format!("open-session:{chat}")});
                    self.sync.open_session = Some(tag(&mut open, self.next_sync_generation()));
                    send_request(self, worker, open);
                }
                let request = self.scoped_history_request(chat, 0);
                send_request(self, worker, request);
                true
            }
            None => false,
        }
    }

    fn receive_chat_feature(&mut self, value: &Value, extra: &str) -> Option<Response> {
        let mut parts = extra.split(':');
        let route = parts.next()?;
        let kind = value["@type"].as_str().unwrap_or_default();
        if route == "mention" {
            let Some((source, _)) = self.sync.mention.take_if(|(_, pending)| pending == extra)
            else {
                return Some((None, false));
            };
            if source != self.store.active_chat {
                return Some((None, false));
            }
            if kind == "chat"
                && let Some(chat) = value["id"].as_i64().filter(|id| *id != 0)
            {
                if self.store.chat(chat).is_none() {
                    self.store.add_chat(value);
                } else {
                    self.store.merge_open_chat(chat, value, true);
                }
                self.sync.navigation = Some(Navigation::OpenMention(chat));
                self.notice = Some("已找到提及的会话".into());
                self.notice_error = false;
            } else {
                self.sync_error(value, "找不到提及的会话");
            }
            return Some((None, true));
        }
        if !matches!(
            route,
            "callback" | "topics" | "thread-info" | "thread-history"
        ) {
            return None;
        }
        let chat = parts.next().and_then(|id| id.parse::<i64>().ok());
        if chat.is_none() || chat != self.store.active_chat {
            return Some((None, false));
        }
        let pending = match route {
            "callback" => &mut self.sync.callback,
            "topics" => &mut self.sync.topics,
            "thread-info" => &mut self.sync.thread_info,
            _ => &mut self.sync.thread_history,
        };
        if pending.as_deref() != Some(extra) {
            return Some((None, false));
        }
        *pending = None;
        let chat = chat.expect("active chat");
        match route {
            "callback" if kind == "callbackQueryAnswer" => {
                let text = value["text"].as_str().unwrap_or_default();
                let text: String = text
                    .chars()
                    .map(|ch| if ch.is_control() { ' ' } else { ch })
                    .take(160)
                    .collect();
                let url = value["url"].as_str().filter(|url| valid_callback_url(url));
                let alert = value["show_alert"] == true;
                let prefix = if alert { "Bot 提醒：" } else { "" };
                self.notice = Some(match (text.trim(), url) {
                    ("", None) => "Bot 已响应".into(),
                    ("", Some(url)) => format!("{prefix}Bot 返回链接：{url}"),
                    (text, None) => format!("{prefix}{text}"),
                    (text, Some(url)) => format!("{prefix}{text} · 链接：{url}"),
                });
                self.notice_error = alert;
            }
            "callback" => self.sync_error(value, "Bot 按钮操作失败"),
            "topics" if !self.show_topics => return Some((None, false)),
            "topics" if kind == "forumTopics" => {
                self.store.update_topics(chat, value);
                self.topic_cursor = 0;
            }
            "topics" => self.sync_error(value, "无法读取话题列表"),
            "thread-info" => {
                let post = parts.next().and_then(|post| post.parse::<i64>().ok());
                if !self.active_thread.as_ref().is_some_and(|thread| {
                    thread.source_chat == chat
                        && Some(thread.post_id) == post
                        && thread.discussion_chat.is_none()
                }) {
                    return Some((None, false));
                }
                if kind == "messageThreadInfo"
                    && let (Some(discussion), Some(root)) = (
                        value["chat_id"].as_i64().filter(|id| *id != 0),
                        value["message_thread_id"].as_i64().filter(|id| *id > 0),
                    )
                {
                    self.sync.navigation = Some(Navigation::OpenDiscussion {
                        chat: discussion,
                        root,
                    });
                } else {
                    self.active_thread = None;
                    self.sync_error(value, "无法打开评论串");
                }
            }
            "thread-history" => {
                self.sync.resume.history_finished(value);
                self.history_loading = false;
                if kind == "messages"
                    && let Some(messages) = value["messages"].as_array()
                {
                    self.store.merge_scoped_history(messages);
                    self.invalidate_timeline();
                    if self
                        .selected_message
                        .is_none_or(|id| !self.store.messages.iter().any(|msg| msg.id == id))
                    {
                        self.selected_message =
                            self.store.messages.last().map(|message| message.id);
                    }
                    self.notice = None;
                    self.notice_error = false;
                } else {
                    self.sync_error(value, "无法加载话题或评论历史");
                }
            }
            _ => unreachable!(),
        }
        Some((None, true))
    }

    pub fn sync_open(&mut self, id: i64, requests: &mut Vec<Value>) {
        self.reset_history_sync();
        self.sync.pinned = None;
        self.sync.chat = None;
        self.sync.open_session = None;
        let mut open =
            json!({"@type":"openChat", "chat_id":id, "@extra":format!("open-session:{id}")});
        self.sync.open_session = Some(tag(&mut open, self.next_sync_generation()));
        requests.push(open);
        self.sync.enter_unread = !self.demo;
        self.sync.draft.cloud_update_seen = false;
        self.sync.details_generation = self.next_sync_generation();
        self.sync.details_requested = false;
        self.sync.summary_peer = None;
        self.reset_draft_snapshot();
        let mut request =
            json!({"@type":"getChat","chat_id":id,"@extra":format!("open-chat:{id}")});
        self.sync.chat = Some(tag(&mut request, self.next_sync_generation()));
        if !self.demo || self.store.chat(id).is_none() {
            requests.push(request);
        }
        if !self.demo {
            requests.push(self.pinned_request(id));
        }
        if self.show_chat_info {
            requests.extend(self.chat_info_requests());
        }
        requests.push(self.history_request(id, 0));
    }

    pub fn history_request(&mut self, chat: i64, from: i64) -> Value {
        self.sync.resume.history_started(from);
        let mut request = actions::history(chat, from);
        self.sync.history = Some(tag(&mut request, self.next_sync_generation()));
        self.history_loading = true;
        request
    }

    pub fn load_newer(&mut self, worker: &TdWorker) -> bool {
        if !self.store.context_window
            || self.show_search
            || self.history_loading
            || self.sync.jump.is_some()
        {
            return false;
        }
        let (Some(chat), Some(from)) = (self.store.active_chat, self.store.newer_cursor()) else {
            return false;
        };
        let mut request = self.store.message_scope.map_or_else(
            || actions::history(chat, from),
            |scope| actions::scoped_history(chat, scope, from),
        );
        request["offset"] = json!(-50);
        request["@extra"] = json!(format!("newer:{chat}"));
        let tag = tag(&mut request, self.next_sync_generation());
        if send_request(self, worker, request) {
            self.sync.newer = Some((tag, from));
            self.history_loading = true;
        }
        true
    }

    fn receive_newer(&mut self, value: &Value, extra: &str) -> Response {
        let Some((_, from)) = self.sync.newer.take_if(|(pending, _)| pending == extra) else {
            return (None, false);
        };
        self.history_loading = false;
        if let Some(messages) = value["messages"].as_array() {
            let advanced = self.store.extend_context(messages, from);
            if advanced {
                if self.timeline_anchor.is_none() {
                    self.timeline_anchor = Some((from, 0));
                }
                self.invalidate_timeline();
                if self
                    .selected_message
                    .is_none_or(|id| !self.store.messages.iter().any(|msg| msg.id == id))
                {
                    self.selected_message = self.store.messages.first().map(|msg| msg.id);
                }
            }
        } else if value["@type"] == "error" {
            self.sync_error(value, "无法加载较新消息");
        }
        (None, true)
    }

    /// Native search has its own editor. Never suspend the message composer,
    /// erase an edit, or change the read anchor just to issue a query.
    pub fn search_chat(
        &mut self,
        worker: &TdWorker,
        query: String,
        filter: crate::parity::MediaFilter,
    ) {
        let Some(chat) = self.store.active_chat else {
            return;
        };
        let query: String = query.trim().chars().take(256).collect();
        self.clear_message_search();
        self.parity.filter = filter;
        let mut request = if let Some(raw) = query.strip_prefix("/date ") {
            let Some(date) = crate::calendar::day_end(raw.trim()) else {
                self.notice = Some("请输入有效日期 YYYY-MM-DD".into());
                self.notice_error = true;
                return;
            };
            actions::get_chat_message_by_date(chat, date)
        } else {
            if query.is_empty() && filter == crate::parity::MediaFilter::All {
                return;
            }
            let mut r = actions::search(chat, query.clone());
            r["filter"] = json!({"@type":filter.tdlib_type()});
            self.scope_outgoing_request(&mut r);
            self.show_search = true;
            self.search_query = query;
            self.invalidate_timeline();
            r
        };
        self.tag_search(&mut request);
        send_request(self, worker, request);
    }

    pub fn search_pending(&self) -> bool {
        self.sync.search.is_some()
    }

    pub fn search_failed(&self) -> bool {
        self.sync.search_failed
    }

    pub fn tag_search(&mut self, request: &mut Value) {
        self.sync.search_next = 0;
        self.sync.search_failed = false;
        self.sync.search_filter = self.parity.filter;
        self.sync.search = Some(tag(request, self.next_sync_generation()));
        self.sync.jump = None;
        if self.sync.newer.take().is_some() {
            self.history_loading = false;
        }
        self.cancel_unread_context();
    }

    pub fn search_has_more(&self) -> bool {
        self.show_search && self.sync.search.is_none() && self.sync.search_next > 0
    }
    pub fn more_search(&mut self, worker: &TdWorker) {
        if !self.search_has_more() {
            return;
        }
        let Some(chat) = self.store.active_chat else {
            return;
        };
        let mut r = actions::search(chat, self.search_query.clone());
        r["from_message_id"] = json!(self.sync.search_next);
        r["filter"] = json!({"@type":self.sync.search_filter.tdlib_type()});
        self.scope_outgoing_request(&mut r);
        self.sync.search = Some(tag(&mut r, self.next_sync_generation()));
        self.sync.search_failed = false;
        send_request(self, worker, r);
    }
    pub fn clear_message_search(&mut self) {
        if self.shared_preview {
            self.close_preview();
        }
        if self.show_search
            && self.inline_search
            && self.sync.search_filter == crate::parity::MediaFilter::Photo
        {
            self.preview_generation = self.preview_generation.wrapping_add(1);
        }
        self.sync.search_failed = false;
        self.sync.search_next = 0;
        if matches!(self.sync.navigation, Some(Navigation::Date(..))) {
            self.sync.navigation = None;
        }
        if self.show_search {
            self.sync.jump = None;
            self.invalidate_timeline();
            if self.sync.resume.due {
                self.host.waker().wake();
            }
        }
        self.show_search = false;
        self.store.search_results = Vec::new();
        self.search_query = String::new();
        self.sync.search = None;
    }

    pub fn jump_to(&mut self, worker: &TdWorker, target: i64) -> bool {
        self.clear_message_search();
        self.reveal_target(worker, target)
    }

    pub fn step_search(&mut self, worker: &TdWorker, target: i64) {
        if self.inline_search
            && self.show_search
            && self.store.search_results.iter().any(|m| m.id == target)
        {
            self.reveal_target(worker, target);
        }
    }

    fn reveal_target(&mut self, worker: &TdWorker, target: i64) -> bool {
        let Some(chat) = self.store.active_chat else {
            return false;
        };
        self.sync.jump = None;
        if self.sync.newer.take().is_some() {
            self.history_loading = false;
        }
        self.cancel_unread_context();
        self.clear_selection();
        self.focus_messages = true;
        self.composer_focus = false;
        if self
            .store
            .messages
            .iter()
            .any(|message| message.id == target)
        {
            self.reveal_jump(target);
        } else {
            self.sync.resume = Default::default();
            let mut request = actions::jump_to_message(chat, target);
            if let Some(scope) = self.store.message_scope {
                let extra = request["@extra"].clone();
                request = actions::scoped_history(chat, scope, target);
                request["offset"] = json!(-20);
                request["@extra"] = extra;
            }
            self.sync.history = None;
            self.sync.thread_history = None;
            self.history_loading = false;
            self.sync.jump = Some(tag(&mut request, self.next_sync_generation()));
            send_request(self, worker, request);
        }
        true
    }

    fn reveal_jump(&mut self, target: i64) {
        self.selected_message = Some(target);
        self.reveal_message = true;
        self.invalidate_timeline();
    }

    pub fn return_to_latest(&mut self, worker: &TdWorker) {
        self.sync.jump = None;
        if self.sync.newer.take().is_some() {
            self.history_loading = false;
        }
        self.cancel_unread_context();
        if self.store.context_window
            && let Some(chat) = self.store.active_chat
        {
            self.store.context_window = false;
            self.store.forward_gap = None;
            self.store.history_exhausted = false;
            self.store.messages.clear();
            self.invalidate_timeline();
            let request = if self.store.message_scope.is_some() {
                self.scoped_history_request(chat, 0)
            } else {
                self.history_request(chat, 0)
            };
            send_request(self, worker, request);
        }
    }

    fn pinned_request(&mut self, chat: i64) -> Value {
        let mut request = actions::search(chat, String::new());
        request["limit"] = json!(1);
        request["filter"] = json!({"@type":"searchMessagesFilterPinned"});
        request["@extra"] = json!(format!("pinned:{chat}"));
        self.sync.pinned = Some(tag(&mut request, self.next_sync_generation()));
        request
    }

    fn receive_jump(&mut self, value: &Value, chat: i64, target: i64) -> Response {
        self.sync.jump = None;
        let found = match value["@type"].as_str() {
            Some("messages") => value["messages"]
                .as_array()
                .is_some_and(|messages| self.store.replace_context(messages, target)),
            Some("message") => self
                .store
                .replace_context(std::slice::from_ref(value), target),
            _ => false,
        };
        if found {
            self.sync.history = None;
            self.history_loading = false;
            self.timeline_anchor = Some((target, 0));
            self.reveal_jump(target);
            return (None, true);
        }
        if value["@type"] == "messages" {
            // History may omit the anchor. Ask for the exact message once.
            let mut request = json!({"@type":"getMessage","chat_id":chat,"message_id":target,
                "@extra":format!("jump:{chat}:{target}")});
            self.sync.jump = Some(tag(&mut request, self.next_sync_generation()));
            return (Some(request), false);
        }
        self.sync_error(value, "无法定位消息");
        (None, true)
    }

    pub fn sync_error(&mut self, value: &Value, label: &str) {
        let reason: String = value["message"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect();
        self.notice = Some(if reason.is_empty() {
            label.to_owned()
        } else {
            format!("{label}：{reason}")
        });
        self.notice_error = true;
    }

    fn pending_instant_view(&mut self) -> Option<Value> {
        if self.sync.instant_view.is_some() {
            return None;
        }
        let reader = self.instant_view.as_ref()?;
        if !matches!(reader.state, crate::instant_view::State::Loading) {
            return None;
        }
        let url = reader.url.clone();
        let mut request = actions::get_instant_view(&url);
        let extra = tag(&mut request, self.next_sync_generation());
        self.sync.instant_view = Some((extra, url));
        Some(request)
    }

    pub fn open_instant_view(&mut self, worker: &TdWorker, url: String) -> bool {
        if !crate::text::web_url(&url) {
            return false;
        }
        self.close_overlays();
        self.notice = None;
        self.notice_error = false;
        self.instant_view = Some(crate::instant_view::Reader::new(url));
        if let Some(request) = self.pending_instant_view() {
            send_request(self, worker, request);
        }
        true
    }

    pub fn fail_instant_view(&mut self) {
        self.sync.instant_view = None;
        if let Some(reader) = &mut self.instant_view
            && matches!(reader.state, crate::instant_view::State::Loading)
        {
            reader.state = crate::instant_view::State::Failed;
        }
    }

    pub fn receive_instant_view(&mut self, value: &Value, extra: &str) -> Response {
        use crate::instant_view::{InstantViewArticle, State};

        if !self
            .sync
            .instant_view
            .as_ref()
            .is_some_and(|(tag, _)| tag == extra)
        {
            return (None, false);
        }
        let (_, url) = self.sync.instant_view.take().unwrap();
        let Some(reader) = self.instant_view.as_mut() else {
            return (None, false);
        };
        if reader.url != url {
            return (self.pending_instant_view(), false);
        }
        reader.state = InstantViewArticle::parse(value).map_or(State::Failed, State::Ready);
        (None, true)
    }

    pub fn resolve_saved(&mut self, worker: &TdWorker, album: Vec<i64>) {
        self.resolve(worker, String::new(), album, json!({"@type":"getMe"}));
    }
    pub fn start_link(&mut self, worker: &TdWorker, url: String, r: Value) {
        self.resolve(worker, url, vec![], r)
    }
    fn resolve(&mut self, worker: &TdWorker, url: String, album: Vec<i64>, mut r: Value) {
        let tag = format!("resolve:{}", self.next_sync_generation());
        r["@extra"] = json!(tag);
        if send_request(self, worker, r) {
            self.sync.resolution = Some(Resolution {
                tag,
                source: self.store.active_chat,
                url,
                album,
            })
        }
    }
    fn resolved(&mut self, v: &Value, extra: &str) -> Response {
        let Some(mut pending) = self.sync.resolution.take_if(|r| r.tag == extra) else {
            return (None, false);
        };
        if pending.source != self.store.active_chat {
            return (None, false);
        }
        let id = v["id"].as_i64().unwrap_or_default();
        let url = &pending.url;
        let mut request = match v["@type"].as_str().unwrap_or_default() {
            "user" if id > 0 => json!({"@type":"createPrivateChat","user_id":id,"force":true}),
            "internalLinkTypePublicChat" => {
                actions::search_public_chat(v["chat_username"].as_str().unwrap_or_default())
            }
            "internalLinkTypeMessage" => json!({"@type":"getMessageLinkInfo","url":url}),
            "internalLinkTypeChatInvite" => actions::check_chat_invite_link(url),
            "chatInviteLinkInfo" => {
                let chat = v["chat_id"].as_i64().unwrap_or_default();
                if chat != 0 {
                    self.sync.navigation = Some(Navigation::OpenMention(chat))
                } else {
                    let title: String = v["title"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(128)
                        .collect();
                    self.prompt(
                        crate::operations::Dialog::Invite(pending.url),
                        format!("确认加入 {title}？"),
                    )
                }
                return (None, true);
            }
            "messageLinkInfo"
                if let (Some(chat), Some(post)) =
                    (v["chat_id"].as_i64(), v["message"]["id"].as_i64()) =>
            {
                self.sync.navigation = Some(Navigation::OpenPost(chat, post));
                return (None, true);
            }
            "chat" if id != 0 => {
                self.store.merge_open_chat(id, v, true);
                self.sync.navigation = Some(if pending.album.is_empty() {
                    Navigation::OpenMention(id)
                } else {
                    Navigation::SaveAlbum(id, pending.album)
                });
                return (None, true);
            }
            "error" => {
                self.sync_error(v, "操作失败");
                return (None, true);
            }
            _ => {
                if !url.is_empty() {
                    crate::interaction::external_link(self, url);
                }
                return (None, true);
            }
        };
        pending.tag = format!("resolve:{}", self.next_sync_generation());
        request["@extra"] = json!(pending.tag);
        self.sync.resolution = Some(pending);
        (Some(request), true)
    }
    pub fn receive_sync(&mut self, value: &Value) -> Option<Response> {
        self.invalidate_catchup(value);
        if value["@type"] == "updateOption" {
            self.observe_length_limit(value);
        }
        if let Some(extra) = value["@extra"].as_str() {
            if extra.starts_with("catchup:") {
                return Some(self.receive_catchup(value, extra));
            }
            if extra.starts_with("draft-owner:") {
                return Some((None, self.receive_draft_owner(value, extra)));
            }
            if extra.starts_with("composer:") || (!self.demo && extra.starts_with("attachment:")) {
                return Some((None, self.composer_response(value, extra)));
            }
            if extra.starts_with("resolve:") {
                return Some(self.resolved(value, extra));
            }
            if extra.starts_with("keyboard:") {
                if let Some(chat) = self
                    .store
                    .active_chat
                    .and_then(|id| self.store.chat_mut_by_id(id))
                    && extra == format!("keyboard:{}:{}", chat.id, chat.markup_id)
                    && value["id"] == chat.markup_id
                    && value["chat_id"] == chat.id
                {
                    chat.apply_markup(chat.markup_id, &value["reply_markup"]);
                    self.focus_force_reply();
                    return Some((None, true));
                }
                return Some((None, false));
            }
            if extra == "copy-message-link" {
                if let Some(link) = value["link"].as_str().filter(|s| internal_link(s)) {
                    self.notice = Some(match self.host.write_clipboard_text(link) {
                        Ok(()) => "已复制消息链接".into(),
                        Err(e) => format!("复制失败：{e}"),
                    });
                } else {
                    self.sync_error(value, "无法获取消息链接");
                }
                return Some((None, true));
            }
        }
        let extra = value["@extra"].as_str().unwrap_or_default();
        if extra.starts_with("instant-view:") {
            return Some(self.receive_instant_view(value, extra));
        }
        if let Some(response) = self.receive_chat_feature(value, extra) {
            return Some(response);
        }
        let mut fields = extra.split(':');
        let route = fields.next().unwrap_or_default();
        if route == "close-session" {
            return Some((None, false));
        }
        if route == "quick-switch" {
            let mut parts = [""; 3];
            let mut count = 0;
            for part in fields {
                if count == parts.len() {
                    return Some((None, false));
                }
                parts[count] = part;
                count += 1;
            }
            return Some(self.receive_quick_search(value, &parts[..count]));
        }
        if matches!(
            route,
            "history"
                | "search"
                | "jump"
                | "date"
                | "pinned"
                | "open-chat"
                | "open-session"
                | "unread"
                | "newer"
        ) {
            let chat = fields.next().and_then(|id| id.parse::<i64>().ok());
            if chat != self.store.active_chat || chat.is_none() {
                return Some((None, false));
            }
            let chat = chat.expect("active chat");
            if route == "newer" {
                return Some(self.receive_newer(value, extra));
            }
            if route == "unread" {
                return Some(self.receive_unread_context(value, extra, chat));
            }
            let pending = match route {
                "history" => &mut self.sync.history,
                "search" | "date" => &mut self.sync.search,
                "jump" => &mut self.sync.jump,
                "pinned" => &mut self.sync.pinned,
                "open-session" => &mut self.sync.open_session,
                _ => &mut self.sync.chat,
            };
            if pending.as_deref() != Some(extra) {
                return Some((None, false));
            }
            *pending = None;
            match route {
                "jump" => {
                    let target = fields.next().and_then(|id| id.parse::<i64>().ok())?;
                    return Some(self.receive_jump(value, chat, target));
                }
                "history" => {
                    self.history_loading = false;
                    self.sync.resume.history_finished(value);
                }
                "search" if !self.show_search => return Some((None, false)),
                "search" if value["@type"] == "error" => {
                    self.sync.search_failed = true;
                    self.sync_error(value, "搜索消息失败");
                    self.invalidate_timeline();
                    return Some((None, true));
                }
                "date" => {
                    if let Some(id) = value["id"]
                        .as_i64()
                        .filter(|&id| id > 0 && value["chat_id"] == chat)
                    {
                        self.sync.navigation = Some(Navigation::Date(chat, id));
                    } else {
                        self.sync_error(value, "该日期没有可定位的消息");
                    }
                    return Some((None, true));
                }
                "search" if value["@type"] == "foundChatMessages" => {
                    let next = value["next_from_message_id"].as_i64().unwrap_or_else(|| {
                        value["messages"]
                            .as_array()
                            .filter(|a| a.len() >= 50)
                            .and_then(|a| a.last()?["id"].as_i64())
                            .unwrap_or(0)
                    });
                    let more = self.sync.search_next > 0;
                    self.sync.search_next = if next == self.sync.search_next {
                        0
                    } else {
                        next
                    };
                    if self.inline_search {
                        if more {
                            if !self.store.append_search_page(value) {
                                self.sync.search_next = 0;
                            }
                            self.invalidate_timeline();
                            return Some((None, true));
                        }
                    } else {
                        self.timeline_anchor = None;
                        self.selected_message = None;
                    }
                }
                "pinned" => {
                    let changed = matches!(
                        value["@type"].as_str(),
                        Some("foundChatMessages" | "messages")
                    ) && self.store.set_pin_banner(
                        chat,
                        value["messages"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|msg| msg["chat_id"].as_i64() == Some(chat)),
                    );
                    return Some((None, changed));
                }
                "open-session" => {
                    let failed = value["@type"] == "error";
                    if failed {
                        self.sync_error(value, "无法打开会话");
                    }
                    return Some((None, failed));
                }
                "open-chat" => {
                    if value["@type"] == "chat" && value["id"].as_i64() == Some(chat) {
                        let old_peer = self.store.chat(chat).and_then(|chat| chat.peer);
                        self.store
                            .merge_open_chat(chat, value, !self.sync.draft.cloud_update_seen);
                        if old_peer != self.store.chat(chat).and_then(|chat| chat.peer) {
                            self.sync.details_generation = self.next_sync_generation();
                            self.sync.details_requested = false;
                        }
                        if !self.sync.draft.cloud_update_seen
                            && value.get("draft_message").is_some()
                        {
                            self.accept_cloud_draft((chat, None), &value["draft_message"]);
                        }
                        return Some((None, true));
                    }
                    return Some((None, false));
                }
                _ => {}
            }
            if value["@type"] == "error" {
                if route == "history" && !transient_failure(value) {
                    self.sync.enter_unread = false;
                }
                self.sync_error(
                    value,
                    if route == "history" {
                        "无法加载聊天记录"
                    } else {
                        "消息搜索失败"
                    },
                );
                return Some((None, true));
            }
        }
        if let Some(response) = self.receive_daily_sync(value, route, fields) {
            return Some(response);
        }
        if value["@type"] == "updateMessageIsPinned"
            && let Some(chat) = value["chat_id"].as_i64()
        {
            let changed = self.store.apply(value);
            let request = (!self.demo && Some(chat) == self.store.active_chat)
                .then(|| self.pinned_request(chat));
            return Some((request, changed));
        }
        None
    }
}

impl CoreState {
    pub fn locate_first_unread(&mut self) -> Option<Value> {
        if !std::mem::take(&mut self.sync.enter_unread) {
            return None;
        }
        let chat = self.store.active_chat.and_then(|id| self.store.chat(id))?;
        let (id, marker, unread) = (chat.id, chat.read_inbox, chat.unread);
        if unread <= 0 {
            return None;
        }
        let incoming = self
            .store
            .messages
            .iter()
            .filter(|message| !message.outgoing && message.id > marker);
        if marker > 0
            && self.store.oldest_message_id().is_some_and(|id| id > marker)
            && incoming.count() < unread as usize
        {
            let mut request = actions::jump_to_message(id, marker);
            request["@extra"] = json!(format!("unread:{id}"));
            let tag = tag(&mut request, self.next_sync_generation());
            self.sync.unread_context = Some((tag, marker));
            self.history_loading = true;
            return Some(request);
        }
        self.anchor_unread(marker);
        None
    }

    fn anchor_unread(&mut self, marker: i64) {
        if let Some(message) = self
            .store
            .messages
            .iter()
            .find(|message| !message.outgoing && message.id > marker)
        {
            self.timeline_anchor = Some((message.id, 0));
            self.reveal_jump(message.id);
        }
    }

    fn cancel_unread_context(&mut self) {
        self.sync.enter_unread = false;
        if self.sync.unread_context.take().is_some() {
            self.history_loading = false;
        }
    }

    fn receive_unread_context(&mut self, value: &Value, extra: &str, chat: i64) -> Response {
        let Some((pending, marker)) = self.sync.unread_context.as_ref() else {
            return (None, false);
        };
        if pending != extra {
            return (None, false);
        }
        let marker = *marker;
        self.cancel_unread_context();
        if value["@type"] == "error" && !transient_failure(value) {
            self.sync.resume.history_finished(value);
        }
        if self.store.chat(chat).is_some_and(|chat| chat.unread == 0) {
            return (None, false);
        }
        let marker = self
            .store
            .chat(chat)
            .map_or(marker, |chat| marker.max(chat.read_inbox));
        if let Some(messages) = value["messages"].as_array()
            && let Some(target) = messages
                .iter()
                .filter(|message| {
                    message["chat_id"].as_i64() == Some(chat) && message["is_outgoing"] != true
                })
                .filter_map(|message| message["id"].as_i64())
                .filter(|id| *id > marker)
                .min()
        {
            self.store.replace_context(messages, target);
            self.invalidate_timeline();
        }
        self.anchor_unread(marker);
        (None, true)
    }

    pub(crate) fn sync_connection_changed(&mut self, online: bool, now: Instant) {
        let previous = self.sync.online.replace(online);
        if previous == Some(online) {
            return;
        }
        self.history_connection(online, previous);
        // Drain the complete event batch before replaying drafts: errors or
        // conflicting remote edits can arrive immediately after Ready.
        self.sync.draft.retry_due = online;
        let read = &mut self.sync.read;
        if online
            && self.window_focused
            && read.initialized
            && read.retried
            && read.pending.is_none()
        {
            // Recheck focus, overlays, visibility and the server watermark
            // after a fresh dwell period instead of resending the old request.
            read.retried = false;
            self.restart_viewport_stability(now);
        }
    }

    pub fn record_viewport(&mut self, visible: Vec<i64>, at_bottom: bool, now: Instant) {
        let read = &mut self.sync.read;
        if !read.initialized || read.visible != visible || read.at_bottom != at_bottom {
            read.initialized = true;
            read.at_bottom = at_bottom;
            read.stable = false;
            read.visible = visible;
            read.retried = false;
            read.deadline = Some(now + Duration::from_millis(300));
        }
    }

    pub fn hide_viewport(&mut self) {
        self.sync.read.initialized = false;
        self.sync.read.stable = false;
        self.sync.read.deadline = None;
    }

    pub fn restart_viewport_stability(&mut self, now: Instant) {
        self.sync.read.stable = false;
        self.sync.read.deadline = self
            .sync
            .read
            .initialized
            .then_some(now + Duration::from_millis(300));
    }

    pub fn report_viewport(&mut self, worker: &TdWorker, now: Instant) -> bool {
        if self.sync.draining {
            return false;
        }
        let Some(chat) = self.store.active_chat else {
            self.sync.read.deadline = None;
            return false;
        };
        if self.demo || self.has_overlay() || self.show_search || self.history_loading {
            self.hide_viewport();
            return false;
        }
        if !self.window_focused {
            self.sync.read.stable = false;
            self.sync.read.deadline = None;
            return false;
        }
        let read = &mut self.sync.read;
        if read.pending.is_some() {
            return false;
        }
        if read.deadline.is_none_or(|deadline| deadline > now) {
            return self.maybe_clear_mentions(worker);
        }
        read.deadline = None;
        read.stable = true;
        let read_through = self
            .store
            .chat(chat)
            .filter(|_| self.store.message_scope.is_none())
            .map_or(0, |chat| chat.read_inbox)
            .max(read.reported);
        let ids: Vec<_> = read
            .visible
            .iter()
            .copied()
            .filter(|id| *id > read_through)
            .collect();
        let Some(&newest) = ids.last() else {
            return self.maybe_clear_mentions(worker);
        };
        let generation = self.next_sync_generation();
        let mut request = actions::view_messages(chat, ids, self.store.message_scope);
        request["@extra"] = json!(format!("view:{chat}:{generation}"));
        if send_request(self, worker, request) {
            self.sync.read.pending = Some((generation, newest));
            false
        } else {
            self.sync.read.defer_retry(now);
            true
        }
    }

    fn maybe_clear_mentions(&mut self, worker: &TdWorker) -> bool {
        let read = &self.sync.read;
        if !read.stable
            || self.store.context_window
            || self.store.message_scope.is_some()
            || !read.at_bottom
        {
            return false;
        }
        let Some(chat) = self.store.active_chat.and_then(|id| self.store.chat(id)) else {
            return false;
        };
        let latest = chat
            .latest_message_id
            .max(self.store.messages.last().map_or(0, |message| message.id));
        let at_latest = self
            .store
            .messages
            .last()
            .is_some_and(|message| message.id >= latest)
            || read.visible.last().is_some_and(|id| *id >= latest);
        let empty_read_chat =
            read.visible.is_empty() && self.store.messages.is_empty() && chat.unread == 0;
        let read_confirmed = chat.unread == 0 || read.reported.max(chat.read_inbox) >= latest;
        if (at_latest || empty_read_chat) && read_confirmed {
            return self.clear_mentions(worker);
        }
        false
    }

    pub fn clear_mentions(&mut self, worker: &TdWorker) -> bool {
        let Some(chat) = self.store.active_chat.and_then(|id| self.store.chat(id)) else {
            return false;
        };
        if chat.mention_count <= 0 || chat.mentions_requested || self.sync.mention_clear.is_some() {
            return false;
        }
        let id = chat.id;
        let generation = self.next_sync_generation();
        let mut request = actions::read_all_chat_mentions(id);
        request["@extra"] = json!(format!("clear-mentions:{id}:{generation}"));
        if send_request(self, worker, request) {
            self.sync.mention_clear = Some((id, generation));
            self.store.chat_mut_by_id(id).unwrap().mentions_requested = true;
            return false;
        }
        self.sync.read.stable = false;
        true
    }

    pub fn load_chat_list(&mut self, worker: &TdWorker, list: ChatList) -> bool {
        if self.store.exhausted_lists.contains(&list) {
            return false;
        }
        let request = actions::load_chat_list(list);
        let tag = request["@extra"].as_str().unwrap();
        if self.sync.chat_list_load.is_some() {
            return false;
        }
        let tag = tag.to_owned();
        if send_request(self, worker, request) {
            self.sync.chat_list_load = Some(tag);
        }
        true
    }

    pub fn pending_presence_user(&self) -> Option<i64> {
        self.sync.presence_request.map(|(user, _)| user)
    }

    pub fn request_chat_summary(&mut self, worker: &TdWorker) {
        if self.demo {
            return;
        }
        let Some((chat, peer)) = self.store.active_chat.and_then(|id| {
            self.store
                .chat(id)
                .and_then(|chat| chat.peer.map(|peer| (id, peer)))
        }) else {
            return;
        };
        if self.sync.summary_peer == Some(peer) {
            return;
        }
        let request = match peer {
            ChatPeer::Private(id) => {
                if self.store.user_status(id) != crate::store::UserStatus::Unknown {
                    self.sync.summary_peer = Some(peer);
                    return;
                }
                if self.sync.presence_request.is_some() || self.store.sender_pending(id) {
                    return;
                }
                let generation = self.next_sync_generation();
                let request = json!({"@type":"getUser", "user_id":id, "@extra":format!("presence:{id}:{generation}")});
                if send_request(self, worker, request) {
                    self.sync.presence_request = Some((id, generation));
                    self.sync.presence_updated = false;
                    self.sync.summary_peer = Some(peer);
                }
                return;
            }
            ChatPeer::BasicGroup(id) => json!({"@type":"getBasicGroup", "basic_group_id":id}),
            ChatPeer::Supergroup(id) => json!({"@type":"getSupergroup", "supergroup_id":id}),
        };
        let mut request = request;
        request["@extra"] = json!(format!("details:{chat}:{}", self.sync.details_generation));
        if send_request(self, worker, request) {
            self.sync.summary_peer = Some(peer);
        }
    }

    pub fn next_sync_deadline(&self, include_viewport: bool) -> Option<Instant> {
        let read = &self.sync.read;
        [
            self.store.typing_deadline(),
            self.sync.draft.deadline,
            self.sync.recovery.next_deadline(),
            self.global_search_deadline(),
            self.completion_deadline(),
            self.proxy_deadline(),
            read.deadline
                .filter(|_| include_viewport && read.pending.is_none()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn refresh_visible_chat_info(&mut self, worker: &TdWorker) {
        if let Some((chat_id, markup_id)) = self
            .store
            .active_chat
            .and_then(|id| self.store.chat(id))
            .filter(|c| c.markup_id > 0 && c.keyboard.is_none() && !c.markup_requested)
            .map(|c| (c.id, c.markup_id))
        {
            let r = json!({"@type":"getMessage","chat_id":chat_id,"message_id":markup_id,"@extra":format!("keyboard:{chat_id}:{markup_id}")});
            if send_request(self, worker, r)
                && let Some(c) = self.store.chat_mut_by_id(chat_id)
            {
                c.markup_requested = true;
            }
        }
        if (self.show_chat_info || self.store.bot_chat()) && !self.sync.details_requested {
            self.request_chat_info(worker);
        }
    }

    pub fn request_chat_info(&mut self, worker: &TdWorker) {
        self.request_chat_summary(worker);
        let requests = self.chat_info_requests();
        let mut all_sent = !requests.is_empty();
        for request in requests {
            if !send_request(self, worker, request) {
                all_sent = false;
            }
        }
        if all_sent {
            self.sync.details_requested = true;
        }
    }

    fn chat_info_requests(&mut self) -> Vec<Value> {
        let Some(chat) = self.store.active_chat else {
            return Vec::new();
        };
        let Some(peer) = self.store.chat(chat).and_then(|chat| chat.peer) else {
            return Vec::new();
        };
        let generation = self.sync.details_generation;
        let (field, id, full) = match peer {
            ChatPeer::Private(id) => ("user_id", id, "getUserFullInfo"),
            ChatPeer::BasicGroup(id) => ("basic_group_id", id, "getBasicGroupFullInfo"),
            ChatPeer::Supergroup(id) => ("supergroup_id", id, "getSupergroupFullInfo"),
        };
        vec![json!({"@type":full, field:id, "@extra":format!("details:{chat}:{generation}")})]
    }

    fn apply_chat_details(
        &mut self,
        chat_id: i64,
        peer: ChatPeer,
        value: &Value,
        kind: &str,
    ) -> bool {
        let Some(chat) = self.store.chat_mut_by_id(chat_id) else {
            return false;
        };
        match (peer, kind) {
            (ChatPeer::BasicGroup(id), "basicGroup") if value["id"].as_i64() == Some(id) => {
                chat.member_count = value["member_count"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok());
            }
            (ChatPeer::Private(uid), "userFullInfo") => {
                chat.cache_commands(value, uid);
                chat.bio = limited(value["bio"]["text"].as_str(), 512);
            }
            (ChatPeer::BasicGroup(_), "basicGroupFullInfo") => {
                chat.cache_group_commands(value);
                chat.bio = limited(value["description"].as_str(), 512);
                if let Some(members) = value["members"].as_array() {
                    chat.member_count = u32::try_from(members.len()).ok();
                }
            }
            (ChatPeer::Supergroup(_), "supergroupFullInfo") => {
                chat.cache_group_commands(value);
                chat.bio = limited(value["description"].as_str(), 512);
                if let Some(count) = value["member_count"].as_i64().filter(|count| *count > 0) {
                    chat.member_count = u32::try_from(count).ok();
                }
            }
            (ChatPeer::Supergroup(id), "supergroup") if value["id"].as_i64() == Some(id) => {
                chat.username = chat_username(value);
                chat.is_channel = value["is_channel"].as_bool().unwrap_or(chat.is_channel);
                if let Some(is_forum) = value["is_forum"].as_bool() {
                    chat.is_forum = is_forum;
                }
                if let Some(count) = value["member_count"].as_i64().filter(|count| *count > 0) {
                    chat.member_count = u32::try_from(count).ok();
                }
            }
            _ => return false,
        }
        true
    }

    pub fn toggle_chat_setting(&mut self, worker: &TdWorker, pin: bool) {
        if let Some(id) = self.store.active_chat {
            self.change_setting(worker, id, pin, None)
        }
    }
    pub fn set_timed_mute(&mut self, worker: &TdWorker, seconds: i32) {
        if let Some(id) = self.store.active_chat {
            self.change_setting(worker, id, false, Some(seconds))
        }
    }
    pub(crate) fn change_setting(
        &mut self,
        worker: &TdWorker,
        chat: i64,
        pin: bool,
        duration: Option<i32>,
    ) {
        let Some(details) = self.store.chat(chat) else {
            return;
        };
        let list = self.store.selected_list;
        let (setting, previous) = if pin {
            (Toggle::Pin(list), self.store.chat_pinned(chat, list))
        } else {
            (Toggle::Mute, details.muted)
        };
        if self.sync.toggles.len() >= 16
            || self
                .sync
                .toggles
                .iter()
                .any(|pending| pending.chat == chat && pending.setting == setting)
        {
            self.notice = Some("会话设置正在同步，请稍后再试".into());
            return;
        }
        let mut request = if pin {
            actions::toggle_chat_pin(list, chat, !previous)
        } else {
            let mut request = actions::toggle_chat_mute(chat, !previous);
            if let Some(n) = duration {
                request["notification_settings"]["mute_for"] = json!(n);
            }
            details
                .notifications
                .preserve(&mut request["notification_settings"]);
            request
        };
        let generation = self.next_sync_generation();
        tag(&mut request, generation);
        if send_request(self, worker, request) {
            self.sync.toggles.push(ChatToggle {
                chat,
                setting,
                generation,
                previous: Some(previous),
            });
            self.set_chat_setting(chat, setting, duration.map_or(!previous, |n| n > 0));
            self.notice = None;
            self.notice_error = false;
        }
    }

    fn set_chat_setting(&mut self, chat: i64, setting: Toggle, enabled: bool) {
        match setting {
            Toggle::Mute => {
                if let Some(chat) = self.store.chat_mut_by_id(chat) {
                    chat.muted = enabled;
                }
            }
            Toggle::Pin(list) => self.store.set_chat_pinned(chat, list, enabled),
        }
    }

    fn receive_daily_sync(
        &mut self,
        value: &Value,
        route: &str,
        fields: std::str::Split<'_, char>,
    ) -> Option<Response> {
        let kind = value["@type"].as_str().unwrap_or_default();
        let pair = || {
            let mut fields = fields.clone();
            Some((
                fields.next()?.parse::<i64>().ok()?,
                fields.next()?.parse::<u64>().ok()?,
            ))
        };
        if self.sync.chat_list_load.as_deref() == value["@extra"].as_str()
            && self.sync.chat_list_load.is_some()
        {
            self.sync.chat_list_load = None;
        }
        if matches!(
            route,
            "view"
                | "details"
                | "presence"
                | "clear-mentions"
                | "mute"
                | "pin"
                | "draft"
                | "media-download"
                | "media-cancel"
                | "list-chat"
        ) {
            let Some((id, generation)) = pair() else {
                return Some((None, false));
            };
            let active = self.store.active_chat == Some(id);
            let changed = match route {
                "presence" if self.sync.presence_request == Some((id, generation)) => {
                    self.sync.presence_request = None;
                    if kind == "user" && value["id"].as_i64() == Some(id) {
                        self.store
                            .apply_user(value, id, !self.sync.presence_updated)
                    } else {
                        false
                    }
                }
                "clear-mentions" if self.sync.mention_clear == Some((id, generation)) => {
                    self.sync.mention_clear = None;
                    if kind == "error" {
                        if let Some(chat) = self.store.chat_mut_by_id(id) {
                            chat.mentions_requested = false;
                        }
                        if active {
                            self.sync.read.stable = false;
                        }
                        self.sync_error(value, "无法清除未读提及");
                        true
                    } else {
                        false
                    }
                }
                "view" if active => {
                    if let Some((pending, newest)) = self.sync.read.pending
                        && pending == generation
                    {
                        self.sync.read.pending = None;
                        if kind == "ok" {
                            self.sync.read.reported = newest;
                            self.sync.read.retried = false;
                        } else if kind == "error" && transient_failure(value) && self.window_focused
                        {
                            self.sync.read.defer_retry(Instant::now());
                        } else {
                            self.sync.read.retried = false;
                        }
                    }
                    false
                }
                "details" if active && generation == self.sync.details_generation => {
                    if kind == "error" {
                        self.sync_error(value, "无法加载部分会话详情");
                        true
                    } else {
                        self.store
                            .chat(id)
                            .and_then(|chat| chat.peer)
                            .is_some_and(|peer| self.apply_chat_details(id, peer, value, kind))
                    }
                }
                "list-chat" => {
                    let Some(index) = self
                        .sync
                        .list_hydration
                        .iter()
                        .position(|pending| *pending == (id, generation))
                    else {
                        return Some((None, false));
                    };
                    self.sync.list_hydration.swap_remove(index);
                    if kind != "chat"
                        || value["id"].as_i64() != Some(id)
                        || self.store.chat(id).is_some()
                    {
                        return Some((None, false));
                    }
                    self.store.add_chat(value);
                    if self.selected_chat.is_none() {
                        self.selected_chat = self.store.chat_ids().next();
                    }
                    true
                }
                "mute" | "pin" => self.receive_toggle(value, id, generation),
                "draft" => self.receive_draft(value, id, generation),
                "media-download" | "media-cancel" => {
                    self.receive_media(value, id as i32, generation)
                }
                _ => false,
            };
            return Some((None, changed));
        }
        if let Some((id, _)) = self.sync.presence_request
            && ((kind == "updateUserStatus" && value["user_id"].as_i64() == Some(id))
                || (kind == "updateUser"
                    && value["user"]["id"].as_i64() == Some(id)
                    && value["user"].get("status").is_some()))
        {
            self.sync.presence_updated = true;
        }
        if let Some(chat) = value["chat_id"].as_i64() {
            if kind == "updateChatDraftMessage" {
                let scope = crate::store::message_scope(value);
                if !crate::store::scoped_draft(value) && self.store.active_chat == Some(chat) {
                    self.sync.draft.cloud_update_seen = true;
                }
                // A legacy thread ID alone cannot distinguish a forum from a discussion.
                if scope.is_some() || !crate::store::scoped_draft(value) {
                    self.accept_cloud_draft((chat, scope), &value["draft_message"]);
                }
            }
            for pending in self
                .sync
                .toggles
                .iter_mut()
                .filter(|pending| pending.chat == chat)
            {
                match pending.setting {
                    Toggle::Mute if kind == "updateChatNotificationSettings" => {
                        pending.previous = None
                    }
                    Toggle::Pin(list) => {
                        let position_list =
                            |position: &Value| position.get("list").and_then(ChatList::from_json);
                        if (kind == "updateChatPosition"
                            && position_list(&value["position"]) == Some(list))
                            || (matches!(kind, "updateChatDraftMessage" | "updateChatLastMessage")
                                && value["positions"].is_array())
                        {
                            pending.previous = None;
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    }

    fn receive_toggle(&mut self, value: &Value, chat: i64, generation: u64) -> bool {
        let Some(index) = self
            .sync
            .toggles
            .iter()
            .position(|pending| pending.chat == chat && pending.generation == generation)
        else {
            return false;
        };
        let pending = self.sync.toggles.remove(index);
        if value["@type"] != "error" {
            return false;
        }
        if let Some(previous) = pending.previous {
            self.set_chat_setting(chat, pending.setting, previous);
        }
        if self.store.active_chat == Some(chat) {
            self.sync_error(value, "无法更新会话设置");
        }
        true
    }

    pub(crate) fn reset_downloads(&mut self) {
        self.sync.waiting.clear();
        self.sync.media.clear();
    }

    fn manual_slots_full(&self) -> bool {
        self.sync
            .media
            .iter()
            .filter(|op| !op.cancel || op.previous_download.is_some())
            .count()
            >= usize::from(self.parallel_downloads.clamp(1, 6))
    }

    pub fn download_queued(&self, id: i32) -> bool {
        self.sync.waiting.iter().any(|job| job.file == id)
    }

    pub(crate) fn download_source(&self, id: i32) -> Option<i64> {
        if id <= 0 || self.requested_files.contains(&id) {
            return None;
        }
        self.store
            .messages
            .iter()
            .chain(&self.store.search_results)
            .find_map(|m| {
                let media = m.media.as_ref()?;
                (media.kind.is_large_file()
                    && media.detail_file() == (id, None)
                    && !self.media_hidden(m)
                    && !m
                        .info
                        .extras()
                        .media_meta
                        .as_ref()
                        .is_some_and(|meta| meta.downloading))
                .then_some(m.id)
            })
    }

    // FIFO admission only. TDLib owns the file parts, sessions and DC resource limits.
    // Do not start a deferred request after the source was replaced or hidden.
    pub(crate) fn pump_manual_downloads(&mut self, worker: &TdWorker) -> bool {
        if self.sync.waiting.is_empty()
            || self.sync.draining
            || self.auth.state != "authorizationStateReady"
        {
            return false;
        }
        let mut changed = false;
        while !self.manual_slots_full() && self.sync.media.len() < 16 {
            let Some(job) = self.sync.waiting.pop_front() else {
                break;
            };
            changed = true;
            if job.chat == self.chat_generation
                && job.scope == self.store.message_scope
                && self.download_source(job.file) == Some(job.message)
            {
                self.control_large_file(worker, job.file, false);
            }
        }
        changed
    }

    pub fn control_large_file(&mut self, worker: &TdWorker, id: i32, active: bool) {
        if let Some(i) = self.sync.waiting.iter().position(|job| job.file == id) {
            if active {
                self.sync.waiting.remove(i);
            }
            return;
        }
        if !active && self.requested_files.contains(&id) {
            return;
        }
        let previous = self
            .sync
            .media
            .iter()
            .position(|operation| operation.id == id);
        if previous.is_some_and(|index| self.sync.media[index].cancel || !active) {
            return;
        }
        if !active && self.manual_slots_full() {
            if self.sync.waiting.len() < 16
                && let Some(message) = self.download_source(id)
            {
                self.sync.waiting.push_back(WaitingDownload {
                    chat: self.chat_generation,
                    scope: self.store.message_scope,
                    message,
                    file: id,
                });
                self.failed_files.remove(&id);
                self.notice = Some(format!(
                    "已加入下载队列，前面有 {} 项",
                    self.sync.waiting.len() - 1
                ));
                self.notice_error = false;
            } else {
                self.sync_error(&Value::Null, "下载队列已满或文件已不可用");
            }
            return;
        }
        if previous.is_none() && self.sync.media.len() >= 16 {
            self.sync_error(&Value::Null, "下载任务正在同步，请稍后重试");
            return;
        }
        let generation = self.next_sync_generation();
        let request = if active {
            json!({"@type":"cancelDownloadFile","file_id":id,"only_if_pending":false,
                "@extra":format!("media-cancel:{id}:{generation}")})
        } else {
            let mut request = actions::download(id);
            // Manual files and videos take precedence over speculative media (16).
            request["priority"] = json!(32);
            request["@extra"] = json!(format!("media-download:{id}:{generation}"));
            request
        };
        if send_request(self, worker, request) {
            let previous = previous.map(|index| self.sync.media.remove(index));
            self.sync.media.push(FileOperation {
                id,
                generation,
                cancel: active,
                started: previous.as_ref().is_some_and(|op| op.started),
                stopped_during_cancel: false,

                previous_download: previous.map(|op| op.generation),
            });
            self.failed_files.remove(&id);
            self.store.set_downloading(id, !active);
        }
    }

    fn receive_media(&mut self, value: &Value, id: i32, generation: u64) -> bool {
        let Some(index) = self.sync.media.iter().position(|op| {
            op.id == id && (op.generation == generation || op.previous_download == Some(generation))
        }) else {
            return false;
        };
        if self.sync.media[index].previous_download == Some(generation) {
            // The original request can fail or finish while its cancel is in flight.
            if value["@type"] == "error" {
                self.sync.media[index].stopped_during_cancel = true;
            }
            if value["@type"] == "file"
                && value["id"] == id
                && (value["local"]["is_downloading_active"] == false
                    || value["local"]["can_be_downloaded"] == false
                    || value["local"]["is_downloading_completed"] == true)
            {
                return self.store.update_file(value) | self.observe_large_file(value);
            }
            return false;
        }
        let cancel = self.sync.media[index].cancel;
        if value["@type"] == "error" {
            let mut op = self.sync.media.remove(index);
            if cancel && !op.stopped_during_cancel {
                if let Some(previous) = op.previous_download.take() {
                    op.generation = previous;
                    op.cancel = false;
                    self.sync.media.push(op);
                }
                self.store.set_downloading(id, true);
            } else {
                self.mark_file_failed(id);
                self.store.set_downloading(id, false);
            }
            self.sync_error(
                value,
                if cancel {
                    "取消下载失败"
                } else {
                    "下载失败"
                },
            );
            return true;
        }
        if cancel {
            self.sync.media.remove(index);
            self.store.set_downloading(id, false);
            return true;
        }
        if value["@type"] == "file" && value["id"].as_i64() == Some(i64::from(id)) {
            return self.store.update_file(value) | self.observe_large_file(value);
        }
        false
    }

    pub fn large_file_pending(&self, id: i32) -> bool {
        self.sync.media.iter().any(|op| op.id == id) || self.download_queued(id)
    }

    pub fn cancelling_large_file(&self, id: i32) -> bool {
        self.sync.media.iter().any(|op| op.id == id && op.cancel)
    }

    pub fn observe_large_file(&mut self, file: &Value) -> bool {
        let Some(id) = file["id"].as_i64().and_then(|id| i32::try_from(id).ok()) else {
            return false;
        };
        let Some(index) = self.sync.media.iter().position(|op| op.id == id) else {
            return false;
        };
        let local = &file["local"];
        if local["is_downloading_completed"] == true {
            self.sync.media.remove(index);
            self.failed_files.remove(&id);
            return true;
        }
        // TDLib may first acknowledge a queued transfer with active=false.
        // A cancellation has its own acknowledgement and can stop a queued file.
        let op = &mut self.sync.media[index];
        op.started |= local["is_downloading_active"] == true;
        if local["can_be_downloaded"] == false
            || (local["is_downloading_active"] == false && (op.started || op.cancel))
        {
            if self.sync.media[index].cancel {
                self.sync.media[index].stopped_during_cancel = true;
                return true;
            }
            self.sync.media.remove(index);
            self.mark_file_failed(id);
            return true;
        }
        false
    }

    pub fn mark_file_failed(&mut self, id: i32) {
        if self.failed_files.len() >= 128 {
            self.failed_files.clear();
        }
        self.failed_files.insert(id);
    }

    pub fn request_queue_failed(&mut self, extra: &str) {
        if extra.starts_with("draft:")
            || extra.starts_with("catchup:")
            || extra.starts_with("history:")
            || extra.starts_with("jump:")
            || extra.starts_with("search:")
            || extra.starts_with("date:")
            || extra.starts_with("unread:")
            || extra.starts_with("list-chat:")
            || [
                "mention:",
                "callback:",
                "topics:",
                "thread-info:",
                "thread-history:",
                "newer:",
            ]
            .iter()
            .any(|prefix| extra.starts_with(prefix))
        {
            self.receive_sync(&json!({"@type":"error", "@extra":extra}));
        }
    }
}

fn valid_callback_url(url: &str) -> bool {
    url.len() <= 256
        && !url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        && url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .and_then(|rest| rest.split(['/', '?', '#']).next())
            .is_some_and(|host| {
                !host.is_empty() && !host.contains('@') && !host.contains(char::from(92))
            })
}

fn limited(value: Option<&str>, max: usize) -> String {
    value.unwrap_or_default().chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    mod wake;

    #[test]
    fn saturated_queue_retries_batch_and_storage_without_denials() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        for _ in 0..128 {
            worker.request(Value::Null).unwrap();
        }
        app.multi_select = vec![1, 2];
        app.start_batch(&worker, true);
        app.show_settings = true;
        app.service_storage(&worker);
        assert_eq!(commands.try_iter().count(), 128);
        assert!(app.service_batch(&worker));
        app.service_storage(&worker);
        for _ in 0..2 {
            assert_eq!(request(&commands)["@type"], "getMessageProperties");
        }
        assert_eq!(request(&commands)["@type"], "getStorageStatisticsFast");
    }
    #[test]
    fn available_reactions_reset_page_and_toggle_an_existing_choice() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.store.apply(&json!({"@type":"updateMessageInteractionInfo","chat_id":1,"message_id":2,"interaction_info":{"reactions":{"reactions":[{"type":{"@type":"reactionTypeEmoji","emoji":"👍"},"total_count":1,"is_chosen":true}]}}}));
        app.input_mode = InputMode::React(2);
        app.request_reactions(&worker, 2);
        app.parity.reaction_page = 2;
        deliver(
            &mut app,
            &request(&commands),
            json!({"@type":"availableReactions","top_reactions":[{"type":{"@type":"reactionTypeEmoji","emoji":"👍"}}]}),
        );
        assert_eq!(app.parity.reaction_page, 0);
        assert!(app.pick_reaction(&worker, 0));
        assert_eq!(request(&commands)["@type"], "removeMessageReaction");
    }
    #[test]
    fn original_download_failure_wins_over_failed_cancel() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.control_large_file(&worker, 1, false);
        let download = request(&commands);
        app.control_large_file(&worker, 1, true);
        let cancel = request(&commands);
        deliver(&mut app, &download, json!({"@type":"error"}));
        deliver(&mut app, &cancel, json!({"@type":"error"}));
        assert!(!app.large_file_pending(1));
    }
    #[test]
    fn auto_download_releases_all_slots_on_stop_or_failure() {
        let mut app = live_app();
        app.requested_files.extend(1..=4);
        for id in 1..=4 {
            let local = match id {
                1 => json!({"is_downloading_completed":true}),
                2 => json!({"can_be_downloaded":false}),
                _ => json!({"is_downloading_active":false,"is_downloading_completed":false}),
            };
            let mut file = json!({"@type":"file","id":id,"local":local});
            if id == 3 {
                app.apply(TdEvent::Update(json!({"@type":"updateFile","file":{"id":id,"local":{"is_downloading_active":true}}})));
                assert!(app.requested_files.contains(&id));
                file = json!({"@type":"updateFile","file":file});
            }
            app.apply(TdEvent::Update(file));
            if id == 4 {
                // Queued download response (is_downloading_active: false before starting)
                // must NOT be marked failed; it completes once TDLib delivers the file.
                assert!(!app.failed_files.contains(&id));
                assert!(app.requested_files.contains(&id));
                app.apply(TdEvent::Update(json!({"@type":"updateFile","file":{"id":id,"local":{"is_downloading_completed":true,"path":"/sticker.webp"}}})));
                assert!(!app.failed_files.contains(&id));
            } else {
                assert_eq!(app.failed_files.contains(&id), id != 1);
            }
        }
        assert!(app.requested_files.is_empty());
    }
    #[test]
    fn video_queues_without_failing_and_only_auto_fetches_the_poster() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.store.apply(&json!({"@type":"updateNewMessage","message":{"id":4,"chat_id":1,
            "content":{"@type":"messageVideo","video":{"thumbnail":{"file":{"id":41}},"video":{"id":42,"size":8000}}}}}));
        let video = app.store.messages.last().unwrap().media.as_ref().unwrap();
        assert_eq!(video.timeline_id(), Some(41));
        app.visible_media = vec![41];
        assert_eq!(app.visible_media_download().unwrap()["file_id"], 41);
        assert!(app.visible_media_download().is_none());
        app.control_large_file(&worker, 42, false);
        let download = request(&commands);
        deliver(
            &mut app,
            &download,
            json!({"@type":"file","id":42,"local":{"can_be_downloaded":true,"is_downloading_active":false}}),
        );
        assert!(app.large_file_pending(42));
        assert!(!app.failed_files.contains(&42));
        app.apply(TdEvent::Update(
            json!({"@type":"updateFile","file":{"id":42,"local":{"is_downloading_active":true}}}),
        ));
        app.apply(TdEvent::Update(json!({"@type":"updateFile","file":{"id":42,"local":{"is_downloading_completed":true,"path":"/test.mp4"}}})));
        assert!(!app.large_file_pending(42));
        assert_eq!(
            app.store
                .messages
                .last()
                .unwrap()
                .media
                .as_ref()
                .unwrap()
                .detail_file(),
            (42, Some("/test.mp4"))
        );
        app.store.apply(
            &json!({"@type":"updateNewMessage","message":{"id":5,"chat_id":1,
            "content":{"@type":"messageVideo","video":{"video":{"id":43,"size":8000}}}}}),
        );
        assert_eq!(
            app.store
                .messages
                .last()
                .unwrap()
                .media
                .as_ref()
                .unwrap()
                .timeline_id(),
            None
        );
    }

    #[test]
    fn stopping_during_failed_cancel_does_not_hold_manual_quota() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        for id in 1..=4 {
            app.control_large_file(&worker, id, false);
            let download = request(&commands);
            deliver(
                &mut app,
                &download,
                json!({"@type":"file","id":id,"local":{"is_downloading_active":true}}),
            );
            app.control_large_file(&worker, id, true);
            let cancel = request(&commands);
            app.apply(TdEvent::Update(json!({"@type":"updateFile","file":{"id":id,"local":{"is_downloading_active":false}}})));
            deliver(&mut app, &cancel, json!({"@type":"error"}));
            assert!(!app.large_file_pending(id));
        }
    }
    #[test]
    fn topic_drafts_do_not_touch_main_preview_or_composer() {
        let mut app = live_app();
        app.draft = "main".into();
        app.store.chat_mut_by_id(1).unwrap().draft_preview = "main".into();
        for mut update in [
            json!({"topic_id":{"@type":"messageTopicForum","forum_topic_id":1}}),
            json!({"message_thread_id":9}),
        ] {
            update["@type"] = json!("updateChatDraftMessage");
            update["chat_id"] = json!(1);
            app.apply(TdEvent::Update(update));
            assert_eq!(app.store.chat(1).unwrap().draft_preview, "main");
            assert_eq!(app.draft, "main");
        }
    }
    #[test]
    fn scoped_receipts_ignore_the_main_chat_watermark() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.store.chat_mut_by_id(1).unwrap().read_inbox = 999;
        for (scope, source) in [
            (MessageScope::Forum(9), "messageSourceForumTopicHistory"),
            (
                MessageScope::Discussion(4),
                "messageSourceMessageThreadHistory",
            ),
        ] {
            app.store.set_message_scope(Some(scope));
            app.reset_scoped_timeline();
            let now = Instant::now();
            app.record_viewport(vec![10], true, now);
            app.report_viewport(&worker, now + Duration::from_secs(1));
            let seen = request(&commands);
            assert_eq!(seen["source"]["@type"], source);
            assert_eq!(seen["message_ids"], json!([10]));
        }
    }
    use super::*;
    use crate::store::{MediaKind, Store};
    use crate::tdlib::{TdCommand, TdEvent};
    use crate::{Action, QuickSwitcher, interaction};
    use std::sync::mpsc::Receiver;

    fn request(commands: &Receiver<TdCommand>) -> Value {
        let TdCommand::Request(value) = commands.try_recv().expect("TDLib request") else {
            panic!("unexpected TDLib command");
        };
        value
    }

    fn deliver(app: &mut CoreState, sent: &Value, mut response: Value) -> Response {
        response["@extra"] = sent["@extra"].clone();
        app.apply(TdEvent::Update(response))
    }

    fn message(chat: i64, id: i64) -> Value {
        json!({"@type":"message", "chat_id":chat, "id":id, "content":{
            "@type":"messageText", "text":{"text":format!("消息 {id}")}
        }})
    }

    #[test]
    fn spoiler_edits_are_hidden_in_the_timeline_pin_and_discussion() {
        let mut app = live_app();
        let (worker, _requests) = TdWorker::test_pair();
        app.store.chat_mut_by_id(1).unwrap().pinned_message = Some(crate::store::PinnedBanner {
            id: 2,
            excerpt: "original".into(),
        });
        app.revealed_spoilers.insert(2);
        let mut edit = json!({"@type":"updateMessageContent", "chat_id":2, "message_id":2,
            "new_content":{"@type":"messageText", "text":crate::markdown::formatted_text("答案😀||秘密||。")}});
        app.apply(TdEvent::Update(edit.clone()));
        assert!(app.revealed_spoilers.contains(&2));
        edit["chat_id"] = json!(1);
        app.apply(TdEvent::Update(edit));
        assert!(!app.revealed_spoilers.contains(&2));
        let pin = app.store.chat(1).unwrap().pinned_message.as_ref().unwrap();
        assert_eq!(pin.excerpt, "答案😀██。");
        assert!(app.open_discussion(&worker, 2));
        assert_eq!(app.active_thread.unwrap().title, "答案😀██。");
    }

    #[test]
    fn poll_vote_and_live_results_update_both_windows() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        let mut poll = json!({"id":"99","question":{"text":"When?"},"options":[{"text":{"text":"Now"}},{"text":"Later"}],"type":{"@type":"pollTypeRegular","allow_multiple_answers":true}});
        app.store.apply(&json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,"new_content":{"@type":"messagePoll","poll":poll}}));
        app.store.search_results = app.store.messages.clone();
        app.operation(&worker, Action::PollOption(2, 1));
        app.operation(&worker, Action::Choose(2));
        let vote = rx
            .try_iter()
            .find_map(|r| match r {
                TdCommand::Request(r) if r["@type"] == "setPollAnswer" => Some(r),
                _ => None,
            })
            .unwrap();
        assert_eq!(vote["option_ids"], json!([1]));
        poll["options"][1]["is_chosen"] = json!(true);
        poll["options"][1]["vote_percentage"] = json!(90);
        poll["is_closed"] = json!(true);
        assert!(app.store.apply(&json!({"@type":"updatePoll","poll":poll})));
        for m in [&app.store.messages[1], &app.store.search_results[1]] {
            let p = m.poll().unwrap();
            assert!(p.voted() && p.is_closed && p.option_line(1, true, 60).contains("90%"));
        }
    }
    #[test]
    fn chat_operations_require_confirmation_and_saved_and_invite_resolve_in_steps() {
        use crate::Action::*;
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.store.chat_mut_by_id(1).unwrap().peer = Some(crate::store::ChatPeer::Private(6));
        for (action, kind) in [
            (Block, "setMessageSenderBlockList"),
            (Join, "joinChat"),
            (Leave, "leaveChat"),
            (Logout, "logOut"),
        ] {
            app.operation(&worker, action);
            assert!(rx.try_recv().is_err());
            app.operation(&worker, Choose(0));
            assert_eq!(request(&rx)["@type"], kind);
        }
        app.operation(&worker, Archive);
        assert_eq!(request(&rx)["chat_list"]["@type"], "chatListArchive");
        app.store.apply(
            &json!({"@type":"updateChatIsMarkedAsUnread","chat_id":1,"is_marked_as_unread":true}),
        );
        assert!(app.store.chat(1).unwrap().is_marked_as_unread);
        app.operation(&worker, MuteDuration);
        app.operation(&worker, Choose(1));
        assert_eq!(request(&rx)["notification_settings"]["mute_for"], 28800);
        app.operation(&worker, Saved);
        let me = request(&rx);
        assert_eq!(me["@type"], "getMe");
        let create = deliver(&mut app, &me, json!({"@type":"user","id":55}))
            .0
            .unwrap();
        assert_eq!(create["user_id"], 55);
        let link = "https://t.me/+test";
        app.start_link(&worker, link.into(), actions::get_internal_link_type(link));
        let check = deliver(
            &mut app,
            &request(&rx),
            json!({"@type":"internalLinkTypeChatInvite"}),
        )
        .0
        .unwrap();
        assert_eq!(check["@type"], "checkChatInviteLink");
        deliver(
            &mut app,
            &check,
            json!({"@type":"chatInviteLinkInfo","title":"Test"}),
        );
        app.operation(&worker, Choose(0));
        assert_eq!(request(&rx)["@type"], "joinChatByInviteLink");
        app.auth.state = "authorizationStateWaitPhoneNumber".into();
        app.operation(&worker, QrLogin);
        assert_eq!(request(&rx)["@type"], "requestQrCodeAuthentication");
    }
    #[test]
    fn caption_album_forward_toggles_pins_links_and_silent_sends() {
        use crate::Action::*;
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.store.apply(&json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,"new_content":{"@type":"messagePhoto","caption":{"text":"hi"}}}));
        assert_eq!(app.selected_message().unwrap().edit_markdown(), "hi");
        app.input_mode = InputMode::Edit(2);
        app.draft = "new".into();
        assert_eq!(app.submit_input().unwrap()["@type"], "editMessageCaption");
        for (action, kind) in [
            (PinMessage, "pinChatMessage"),
            (UnpinMessage, "unpinChatMessage"),
            (CopyLink, "getMessageLink"),
        ] {
            app.operation(&worker, action);
            assert_eq!(request(&rx)["@type"], kind);
        }
        app.operation(&worker, Silent);
        for kind in ["sendMessage", "sendMessageAlbum"] {
            send_request(&mut app, &worker, json!({"@type":kind,"chat_id":1}));
            assert_eq!(request(&rx)["options"]["disable_notification"], true);
        }
        app.forward.query = "小林".into();
        assert_eq!(app.filtered_chats(), vec![2]);
        app.operation(&worker, ForwardStrip);
        assert!(app.forward.copy && app.forward.strip);
        for m in &mut app.store.messages {
            m.info.media_album_id = 5;
        }
        app.operation(&worker, AlbumSave);
        assert_eq!(request(&rx)["@type"], "getMe");
        assert_eq!(app.sync.resolution.unwrap().album, vec![1, 2]);
    }
    #[test]
    fn stage5b_date_jump_accepts_leap_days_and_rejects_invalid_dates() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.input_mode = InputMode::Search;
        app.draft = "/date 2025-02-29".into();
        assert!(!crate::submit_composer(&mut app, &worker));
        app.draft = "/date 2024-02-29".into();
        assert!(crate::submit_composer(&mut app, &worker));
        let sent = request(&rx);
        assert_eq!(sent["@type"], "getChatMessageByDate");
        let stamp = crate::calendar::local(sent["date"].as_i64().unwrap()).unwrap();
        assert_eq!(stamp.date(), "2024-02-29");
        assert_eq!(stamp.time(), "23:59");
        deliver(&mut app, &sent, message(1, 1));
        app.service_navigation(&worker);
        assert_eq!(app.selected_message, Some(1));
    }
    #[test]
    fn stage5b_gif_and_sticker_pack_use_full_ids_and_refresh() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.store.apply(&json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,"new_content":{"@type":"messageAnimation","animation":{"animation":{"id":87},"thumbnail":{"file":{"id":4}}}}}));
        app.operation(&worker, Action::SaveGif);
        assert!(
            rx.try_recv().is_err(),
            "unknown save permission must not grant access"
        );
        app.store.messages[1].info.extras_mut().can_save = Some(true);
        app.operation(&worker, Action::SaveGif);
        let gif = request(&rx);
        assert_eq!(gif["animation"]["id"], 87);
        assert_eq!(
            deliver(&mut app, &gif, json!({"@type":"ok"})).0.unwrap()["@type"],
            "getSavedAnimations"
        );
        app.store.apply(&json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,"new_content":{"@type":"messageSticker","sticker":{"set_id":"9007199254740993"}}}));
        for installed in [true, false] {
            app.operation(&worker, Action::StickerPack);
            let sent = request(&rx);
            assert_eq!(sent["set_id"], "9007199254740993");
            deliver(
                &mut app,
                &sent,
                json!({"@type":"stickerSet","id":sent["set_id"],"is_installed":installed,"title":"Pack","stickers":[{"emoji":"🔥"}]}),
            );
            let choice = app.choice.as_ref().unwrap();
            assert!(choice.title.contains("Pack") && choice.labels(&app, 40)[1].contains("🔥"));
            app.operation(&worker, Action::Choose(0));
            let change = request(&rx);
            assert_eq!(change["is_installed"], !installed);
            assert_eq!(
                deliver(&mut app, &change, json!({"@type":"ok"})).0.unwrap()["@type"],
                "getInstalledStickerSets"
            );
        }
    }
    fn live_app() -> CoreState {
        let mut app = crate::fixture();
        app.demo = false;
        app.composer_focus = false;
        app.reset_draft_snapshot();
        app
    }

    #[test]
    fn instant_view_keeps_one_request_in_flight_and_ignores_closed_or_stale_results() {
        use crate::instant_view::State;
        let mut app = crate::fixture();
        let (worker, requests) = TdWorker::test_pair();
        assert!(app.open_instant_view(&worker, "https://telegra.ph/first".into()));
        let first = request(&requests);
        assert!(app.open_instant_view(&worker, "https://graph.org/second".into()));
        assert!(requests.try_recv().is_err());
        let (next, changed) = deliver(&mut app, &first, json!({"@type":"error"}));
        assert!(!changed);
        let next = next.unwrap();
        assert_eq!(next["url"], "https://graph.org/second");
        assert_ne!(first["@extra"], next["@extra"]);
        assert!(matches!(
            app.instant_view.as_ref().unwrap().state,
            State::Loading
        ));
        assert!(!deliver(&mut app, &first, json!({"@type":"error"})).1);
        app.close_overlays();
        assert!(!deliver(&mut app, &next, json!({"@type":"error"})).1);
        assert!(app.instant_view.is_none());

        let (disconnected, requests) = TdWorker::test_pair();
        drop(requests);
        assert!(app.open_instant_view(&disconnected, "https://graph.org/third".into()));
        assert!(matches!(
            app.instant_view.as_ref().unwrap().state,
            State::Failed
        ));
    }

    #[test]
    fn quick_search_caps_results_and_discards_superseded_queries_and_hydration() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.quick_switcher = Some(QuickSwitcher {
            query: "one".into(),
            ..Default::default()
        });
        app.service_quick_search(&worker);
        let old = request(&commands);
        deliver(&mut app, &old, json!({"@type":"chats","chat_ids":[1,90]}));
        app.service_quick_search(&worker);
        let old_chat = request(&commands);
        app.quick_switcher.as_mut().unwrap().query = "two".into();
        app.service_quick_search(&worker);
        let new = request(&commands);
        assert_eq!(
            deliver(
                &mut app,
                &old_chat,
                json!({"@type":"chat","id":90,"title":"已过期"})
            ),
            (None, false)
        );
        assert_eq!(
            deliver(&mut app, &old, json!({"@type":"chats","chat_ids":[3]})),
            (None, false)
        );
        assert!(app.store.global_chat_results.is_empty());
        let ids: Vec<_> = (100..150).collect();
        assert_eq!(
            deliver(&mut app, &new, json!({"@type":"chats","chat_ids":ids})),
            (None, false)
        );
        app.service_quick_search(&worker);
        for id in 100..132 {
            let fetch = request(&commands);
            assert_eq!(fetch["chat_id"], id);
            deliver(
                &mut app,
                &fetch,
                json!({"@type":"chat","id":id,"title":"搜索结果"}),
            );
        }
        assert!(commands.try_recv().is_err());
        assert_eq!(app.store.global_chat_results.len(), 32);
    }

    #[test]
    fn search_chat_updates_cannot_accumulate_outside_lists_and_promotion_rehydrates() {
        let mut app = live_app();
        for id in 100..200 {
            app.apply(TdEvent::Update(
                json!({"@type":"updateNewChat","chat":{"id":id,"title":"公开会话"}}),
            ));
        }
        assert!(app.store.chat(100).is_none());
        assert!(app.store.chat(199).is_some());
        assert!(app.store.chat(1).is_some());
        let (lookup, _) = app.apply(TdEvent::Update(json!({"@type":"updateChatPosition",
            "chat_id":100,"position":{"list":{"@type":"chatListMain"},"order":"200"}})));
        let lookup = lookup.unwrap();
        assert_eq!(lookup["chat_id"], 100);
        deliver(
            &mut app,
            &lookup,
            json!({"@type":"chat","id":100,"title":"加入列表",
            "positions":[{"list":{"@type":"chatListMain"},"order":"200"}]}),
        );
        assert_eq!(app.store.chat_ids().next(), Some(100));
    }

    #[test]
    fn group_typing_resolves_names_clears_only_the_sender_and_expires() {
        let mut store = Store::default();
        store.apply(&json!({"@type":"updateNewChat","chat":{"id":-10,"type":{
            "@type":"chatTypeBasicGroup","basic_group_id":10
        }}}));
        let typing = |id| {
            json!({"@type":"updateChatAction","chat_id":-10,
            "sender_id":{"@type":"messageSenderUser","user_id":id},
            "action":{"@type":"chatActionTyping"}})
        };
        assert!(store.apply(&typing(1)));
        assert_eq!(store.sender_requests(None)[0].1["user_id"], 1);
        store.apply(&json!({"@type":"updateUser","user":{"id":1,"first_name":"小林"}}));
        assert_eq!(store.chat(-10).unwrap().typing, "小林 正在输入…");
        store.apply(&typing(2));
        store.apply(
            &json!({"@type":"updateNewMessage", "message":{"chat_id":-10,
            "sender_id":{"@type":"messageSenderUser","user_id":2}}}),
        );
        assert_eq!(store.chat(-10).unwrap().typing, "小林 正在输入…");
        let deadline = store.typing_deadline().unwrap();
        assert!(!store.expire_typing(deadline - Duration::from_millis(1)));
        assert!(store.expire_typing(deadline));
        assert!(store.chat(-10).unwrap().typing.is_empty());
        assert!(store.typing_deadline().is_none());
    }

    #[test]
    fn missing_jump_anchor_uses_exact_message_and_bottom_reloads_latest() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.jump_to(&worker, 30);
        let sent = request(&commands);
        let (fallback, _) = deliver(
            &mut app,
            &sent,
            json!({"@type":"messages","messages":[message(1,31)]}),
        );
        let fallback = fallback.unwrap();
        assert_eq!(fallback["@type"], "getMessage");
        assert_eq!(fallback["message_id"], 30);
        assert!(deliver(&mut app, &fallback, message(1, 30)).1);
        assert_eq!(app.selected_message, Some(30));
        app.return_to_latest(&worker);
        assert_eq!(request(&commands)["from_message_id"], 0);
        assert!(!app.store.context_window);
    }

    #[test]
    fn context_window_keeps_target_within_both_budgets() {
        let mut app = live_app();
        let text = "x".repeat(65_536);
        let mut values: Vec<_> = (1..=600).rev().map(|id| message(1, id)).collect();
        assert!(app.store.replace_context(&values, 300));
        assert_eq!(app.store.messages.len(), 500);
        for value in &mut values {
            value["content"]["text"]["text"] = json!(text);
        }
        assert!(app.store.replace_context(&values, 300));
        assert!(app.store.messages.iter().any(|message| message.id == 300));
        assert!(
            app.store
                .messages
                .iter()
                .map(|message| message.retained_bytes())
                .sum::<usize>()
                <= 6 * 1024 * 1024
        );
    }

    #[test]
    fn unpin_invalidates_the_previous_lookup_and_loads_the_next_pin() {
        let mut app = live_app();
        let first = app.pinned_request(1);
        let (next, _) = app.apply(TdEvent::Update(json!({"@type":"updateMessageIsPinned",
            "chat_id":1,"message_id":1,"is_pinned":true})));
        assert_eq!(
            app.store
                .chat(1)
                .unwrap()
                .pinned_message
                .as_ref()
                .unwrap()
                .id,
            1
        );
        assert_eq!(
            deliver(
                &mut app,
                &first,
                json!({"@type":"foundChatMessages","messages":[]})
            ),
            (None, false)
        );
        let (unpin, _) = app.apply(TdEvent::Update(json!({"@type":"updateMessageIsPinned",
            "chat_id":1,"message_id":1,"is_pinned":false})));
        assert!(app.store.chat(1).unwrap().pinned_message.is_none());
        assert_eq!(
            deliver(
                &mut app,
                &next.unwrap(),
                json!({"@type":"foundChatMessages","messages":[message(1,1)]})
            ),
            (None, false)
        );
        assert!(
            deliver(
                &mut app,
                &unpin.unwrap(),
                json!({"@type":"foundChatMessages","messages":[message(1,2)]})
            )
            .1
        );
        assert_eq!(
            app.store
                .chat(1)
                .unwrap()
                .pinned_message
                .as_ref()
                .unwrap()
                .id,
            2
        );
    }

    #[test]
    fn viewport_reads_wait_and_use_only_the_latest_visible_unobscured_ids() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        let now = Instant::now();
        app.record_viewport(vec![1, 2], true, now);
        assert!(!app.report_viewport(&worker, now));
        app.record_viewport(vec![8, 9], true, now + Duration::from_millis(250));
        app.report_viewport(&worker, now + Duration::from_millis(300));
        assert!(commands.try_recv().is_err());
        app.show_help = true;
        app.report_viewport(&worker, now + Duration::from_millis(550));
        assert!(commands.try_recv().is_err());
        app.show_help = false;
        app.record_viewport(vec![9, 10], true, now + Duration::from_millis(600));
        app.report_viewport(&worker, now + Duration::from_millis(900));
        let read = request(&commands);
        assert_eq!(read["message_ids"], json!([9, 10]));
        deliver(&mut app, &read, json!({"@type":"ok"}));
        app.record_viewport(vec![10, 11], true, now + Duration::from_millis(1000));
        app.report_viewport(&worker, now + Duration::from_millis(1300));
        assert_eq!(request(&commands)["message_ids"], json!([11]));
    }

    #[test]
    fn daily_text_selection_is_independent_permission_checked_and_revoked() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        let now = Instant::now();
        let check = |app: &mut CoreState, id| {
            app.dispatch(&worker, crate::Command::PrepareTextSelection(id), now)
        };
        let permitted = |app: &CoreState| crate::menu::selectable(app, &app.store.messages[0]);
        assert!(!permitted(&app));
        check(&mut app, 1);
        check(&mut app, 1);
        let req = request(&rx);
        assert_eq!(req["@type"], "getMessageProperties");
        assert!(rx.try_recv().is_err());
        assert_eq!(app.selected_message, Some(2));
        let props = json!({"@type":"messageProperties","can_be_copied":true,"can_be_saved":true});
        deliver(&mut app, &req, props.clone());
        assert!(permitted(&app));
        app.apply(TdEvent::Update(json!({"@type":"updateMessageContent","chat_id":1,"message_id":1,"new_content":{"@type":"messageText","text":{"text":"edited"}}})));
        assert!(!permitted(&app));
        check(&mut app, 1);
        let denied = request(&rx);
        deliver(
            &mut app,
            &denied,
            json!({"@type":"messageProperties","can_be_copied":false,"can_be_saved":true}),
        );
        deliver(&mut app, &req, props.clone());
        assert!(!permitted(&app));
        check(&mut app, 2);
        let other = request(&rx);
        app.apply(TdEvent::Update(json!({"@type":"updateChatHasProtectedContent","chat_id":1,"has_protected_content":true})));
        deliver(&mut app, &other, props);
        assert!(!crate::menu::selectable(&app, &app.store.messages[1]));
        check(&mut app, 1);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn daily_forward_denial_and_queue_failure_never_navigate() {
        for allowed in [false, true] {
            let mut app = live_app();
            let (worker, rx) = TdWorker::test_pair();
            app.multi_select = vec![1];
            interaction::perform(&mut app, &worker, Action::MultiForward);
            let check = request(&rx);
            deliver(
                &mut app,
                &check,
                json!({"@type":"messageProperties","can_be_forwarded":allowed}),
            );
            drop(rx);
            app.dispatch(&worker, crate::Command::ForwardAndOpen(2), Instant::now());
            assert_eq!(app.store.active_chat, Some(1));
            assert_eq!(app.multi_select, vec![1]);
            assert!(!app.batch_submitted());
            assert!(app.notice_error);
        }
    }
    #[test]
    fn daily_forward_explicit_source_and_protected_batch_changes() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        let mut row = message(1, 900);
        row["forward_info"] = json!({"origin":{"@type":"messageOriginUser","sender_user_id":80},"source":{"@type":"forwardSource","chat_id":1,"message_id":1}});
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":row}),
        ));
        app.open_forward_origin(&worker, 900);
        assert_eq!(app.selected_message, Some(1));
        assert!(rx.try_recv().is_err());
        app.multi_select = vec![1];
        interaction::perform(&mut app, &worker, Action::MultiForward);
        let pending = request(&rx);
        app.apply(TdEvent::Update(json!({"@type":"updateChatHasProtectedContent","chat_id":1,"has_protected_content":true})));
        deliver(
            &mut app,
            &pending,
            json!({"@type":"messageProperties","can_be_forwarded":true}),
        );
        app.dispatch(&worker, crate::Command::ForwardAndOpen(2), Instant::now());
        assert_eq!(app.store.active_chat, Some(1));
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn shared_photo_permissions_navigation_and_edits_are_scoped_to_search() {
        let mut app = live_app();
        app.inline_search = true;
        let (worker, rx) = TdWorker::test_pair();
        let selected = app.selected_message;
        app.search_chat(&worker, String::new(), crate::parity::MediaFilter::Photo);
        let req = request(&rx);
        let photo = |id, hidden| {
            json!({"id":id,"chat_id":1,"content":{"@type":"messagePhoto",
            "has_spoiler":hidden, "photo":{"sizes":[
                {"width":60,"photo":{"id":id}},
                {"width":1500,"photo":{"id":id+100,"local":{"is_downloading_completed":true,"path":"/images/large"}}}
            ]}}})
        };
        let mut live = photo(93, true);
        live["can_be_saved"] = json!(false);
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":live}),
        ));
        let mut stale = photo(93, false);
        stale["can_be_saved"] = json!(true);
        let mut ephemeral = photo(91, false);
        ephemeral["self_destruct_type"] = json!({"@type":"messageSelfDestructTypeImmediately"});
        deliver(
            &mut app,
            &req,
            json!({"@type":"foundChatMessages","messages":[photo(94,false),stale,photo(92,false),ephemeral]}),
        );
        let rows = &app.store.search_results;
        assert_eq!(
            app.shared_photo_source(&rows[0]),
            Some((194, "/images/large"))
        );
        assert_eq!(app.shared_photo_source(&rows[1]), None);
        assert_eq!(app.shared_photo_source(&rows[3]), None);
        app.open_shared_photo(91);
        assert!(app.preview_message.is_none());
        app.open_shared_photo(94);
        assert_eq!(app.preview_message, Some(94));
        assert!(!app.can_export_media(Some(94)));
        app.step_preview(1);
        assert_eq!(app.preview_message, Some(92));
        assert_eq!(app.selected_message, selected);
        app.apply(TdEvent::Update(json!({"@type":"updateMessageContent","chat_id":1,"message_id":92,"new_content":photo(92,true)["content"]})));
        assert!(app.preview_message.is_none());
        app.open_shared_photo(93);
        assert!(app.preview_message.is_none() && app.revealed_media.contains(&93));
        app.open_shared_photo(93);
        assert_eq!(app.preview_message, Some(93));
        assert!(!app.can_export_media(Some(93)));
        app.clear_message_search();
        assert!(!app.shared_preview && app.preview_message.is_none());
        assert_eq!(app.active_messages().len(), app.store.messages.len());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn daily_pinned_window_reaches_past_500_and_keeps_a_fixed_budget() {
        let mut app = live_app();
        app.inline_search = true;
        let (worker, rx) = TdWorker::test_pair();
        app.search_chat(&worker, String::new(), crate::parity::MediaFilter::Pinned);
        for page in 0..12 {
            let req = request(&rx);
            let high = 700 - page * 50;
            let rows: Vec<_> = (high - 49..=high).rev().map(|id| message(1, id)).collect();
            deliver(
                &mut app,
                &req,
                json!({"@type":"foundChatMessages","messages":rows,"next_from_message_id":high-50}),
            );
            assert!(app.store.search_results.len() <= 500);
            assert_eq!(app.store.search_results.last().unwrap().id, high - 49);
            assert!(app.search_has_more());
            app.more_search(&worker);
        }
        let req = request(&rx);
        deliver(
            &mut app,
            &req,
            json!({"@type":"foundChatMessages","messages":[],"next_from_message_id":0}),
        );
        assert!(!app.search_has_more());
    }

    #[test]
    fn daily_global_append_keeps_chat_identity_titles_and_retry() {
        let mut app = live_app();
        app.inline_search = true;
        let (worker, rx) = TdWorker::test_pair();
        let now = Instant::now();
        app.quick_switcher = Some(crate::QuickSwitcher {
            query: "release".into(),
            global_messages: true,
            ..Default::default()
        });
        app.service_global_search(&worker, now);
        assert!(app.global_search_status().is_some());
        app.service_global_search(&worker, now + Duration::from_secs(1));
        let first = request(&rx);
        let page = |rows: Vec<Value>, next: &str| json!({"@type":"foundMessages","messages":rows,"next_offset":next});
        deliver(&mut app, &first, page(vec![message(777, 9)], "cursor"));
        app.service_global_search(&worker, now + Duration::from_secs(2));
        let title = request(&rx);
        assert!(app.more_global(&worker));
        let second = request(&rx);
        assert_eq!(second["offset"], "cursor");
        deliver(
            &mut app,
            &second,
            page(
                vec![message(777, 9), message(1, 9), message(777, 8)],
                "last",
            ),
        );
        deliver(
            &mut app,
            &title,
            json!({"@type":"chat","id":777,"title":"project"}),
        );
        assert_eq!(app.quick_entries().len(), 3);
        assert_eq!(app.global_hit_key(0), Some((777, 9)));
        assert_eq!(app.global_hit_key(1), Some((1, 9)));
        assert_eq!(app.quick_entries()[0].1, "project");
        assert_eq!(app.quick_entries()[2].1, "project");
        assert!(app.more_global(&worker));
        let last = request(&rx);
        deliver(&mut app, &last, json!({"@type":"error","code":429}));
        assert!(app.global_search_status().is_some() && app.more_global(&worker));
        let retry = request(&rx);
        assert_eq!(retry["offset"], "last");
        deliver(&mut app, &retry, page(vec![message(1, 9)], "no-progress"));
        assert!(!app.global_has_more());
        assert_eq!(app.quick_entries().len(), 3);
        assert!(app.global_search_status().is_none());
    }

    #[test]
    fn daily_search_cancel_invalidates_unloaded_step_and_keeps_retryable_errors() {
        let mut app = live_app();
        app.inline_search = true;
        let (worker, rx) = TdWorker::test_pair();
        app.search_chat(&worker, "one".into(), crate::parity::MediaFilter::All);
        let query = request(&rx);
        deliver(
            &mut app,
            &query,
            json!({"@type":"foundChatMessages","messages":[message(1,777)],"next_from_message_id":776}),
        );
        app.step_search(&worker, 777);
        let jump = request(&rx);
        app.more_search(&worker);
        let more = request(&rx);
        deliver(&mut app, &more, json!({"@type":"error","code":429}));
        assert!(app.search_has_more() && app.search_failed());
        app.clear_message_search();
        deliver(
            &mut app,
            &jump,
            json!({"@type":"messages","messages":[message(1,777)]}),
        );
        assert!(!app.store.context_window && !app.search_failed());
        assert_ne!(app.selected_message, Some(777));
    }

    #[test]
    fn daily_search_keeps_pages_edit_and_anchor_and_rejects_stale_results() {
        use crate::parity::MediaFilter;
        let mut app = live_app();
        app.inline_search = true;
        app.timeline_anchor = Some((2, 4));
        app.input_mode = crate::InputMode::Edit(2);
        app.draft = "unsaved changes".into();
        let (worker, rx) = TdWorker::test_pair();
        app.search_chat(&worker, "first".into(), MediaFilter::All);
        let old = request(&rx);
        app.search_chat(&worker, String::new(), MediaFilter::Pinned);
        let req = request(&rx);
        assert_eq!(req["filter"]["@type"], "searchMessagesFilterPinned");
        let rows = |ids: Vec<i64>, next| json!({"@type":"foundChatMessages","messages":ids.into_iter().map(|i|message(1,i)).collect::<Vec<_>>(),"next_from_message_id":next});
        deliver(&mut app, &req, rows(vec![4, 3], 3));
        deliver(&mut app, &old, rows(vec![40], 0));
        assert!(app.search_has_more());
        app.more_search(&worker);
        let page = request(&rx);
        assert_eq!(page["from_message_id"], 3);
        deliver(&mut app, &page, rows(vec![3, 2, 1], 0));
        assert_eq!(
            app.store
                .search_results
                .iter()
                .map(|x| x.id)
                .collect::<Vec<_>>(),
            vec![4, 3, 2, 1]
        );
        assert!(!app.search_has_more());
        assert_eq!(app.timeline_anchor, Some((2, 4)));
        app.step_search(&worker, 1);
        assert_eq!(app.selected_message, Some(1));
        assert!(app.show_search && app.reveal_message);
        assert_eq!(app.draft, "unsaved changes");
        assert!(matches!(app.input_mode, crate::InputMode::Edit(2)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn cold_open_fills_short_pages_without_scroll_or_replacing_live_messages() {
        let mut app = live_app();
        let (worker, requests) = TdWorker::test_pair();
        app.selected_chat = Some(2);
        let first = app.open_selected().pop().unwrap();
        let mut live = message(2, 600);
        live["content"]["text"]["text"] = json!("live edit");
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":live}),
        ));
        deliver(
            &mut app,
            &first,
            json!({"@type":"messages","messages":[message(2,600)]}),
        );
        app.service(&worker, Instant::now(), true);
        let older = request(&requests);
        assert_eq!(older["from_message_id"], 600);
        assert_eq!(older["only_local"], false);
        assert!(app.history_loading);
        app.timeline_anchor = Some((600, 4));
        deliver(
            &mut app,
            &older,
            json!({"@type":"messages","messages":[message(2,600),message(2,580)]}),
        );
        app.service(&worker, Instant::now(), true);
        let next = request(&requests);
        assert_eq!(next["from_message_id"], 580);
        let rows: Vec<_> = (531..=580).rev().map(|id| message(2, id)).collect();
        deliver(&mut app, &next, json!({"@type":"messages","messages":rows}));
        app.service(&worker, Instant::now(), true);
        assert!(requests.try_recv().is_err());
        assert_eq!(app.store.messages.len(), 51);
        assert_eq!(app.store.messages.last().unwrap().text, "live edit");
        assert_eq!(app.timeline_anchor, Some((600, 4)));
        assert_eq!(app.selected_message, Some(600));
        assert!(!app.history_loading);
    }

    #[test]
    fn cold_open_stops_on_duplicate_empty_denied_or_switched_history() {
        for end in ["duplicate", "empty", "denied", "switch"] {
            let mut app = live_app();
            let (worker, requests) = TdWorker::test_pair();
            app.selected_chat = Some(2);
            let first = app.open_selected().pop().unwrap();
            let page = json!({"@type":"messages","messages":[message(2,70)]});
            deliver(&mut app, &first, page.clone());
            app.service(&worker, Instant::now(), true);
            let older = request(&requests);
            match end {
                "empty" => {
                    deliver(&mut app, &older, json!({"@type":"messages","messages":[]}));
                }
                "denied" => {
                    deliver(&mut app, &older, json!({"@type":"error","code":429}));
                }
                "switch" => {
                    app.selected_chat = Some(3);
                    app.open_selected();
                    assert!(!deliver(&mut app, &older, page).1);
                }
                _ => {
                    deliver(&mut app, &older, page);
                }
            }
            app.service(&worker, Instant::now(), true);
            assert!(requests.try_recv().is_err(), "{end}");
        }
    }

    #[test]
    fn cold_open_fills_topics_with_a_hard_page_budget() {
        let mut app = live_app();
        let (worker, requests) = TdWorker::test_pair();
        app.open_forum_topic(&worker, 1, 7, "seven".into());
        for id in (97..=100).rev() {
            let req = request(&requests);
            assert_eq!(req["@type"], "getForumTopicHistory");
            assert_eq!(req["forum_topic_id"], 7);
            let mut row = message(1, id);
            row["topic_id"] = json!({"@type":"messageTopicForum","forum_topic_id":7});
            deliver(&mut app, &req, json!({"@type":"messages","messages":[row]}));
            app.service(&worker, Instant::now(), true);
        }
        assert!(requests.try_recv().is_err());
        assert_eq!(app.load_older().unwrap()["from_message_id"], 97);
    }

    #[test]
    fn opening_with_unread_outside_latest_history_fetches_the_boundary() {
        let mut app = live_app();
        app.selected_chat = Some(2);
        app.store
            .apply(&json!({"@type":"updateChatReadInbox","chat_id":2,
            "last_read_inbox_message_id":100,"unread_count":80}));
        let initial = app.open_selected().pop().unwrap();
        let (unread, _) = deliver(
            &mut app,
            &initial,
            json!({"@type":"messages",
            "messages":[message(2,180),message(2,179)]}),
        );
        let unread = unread.unwrap();
        assert_eq!(unread["from_message_id"], 100);
        assert!(app.history_loading);
        deliver(
            &mut app,
            &unread,
            json!({"@type":"messages","messages":[
                message(2,102),message(2,101),message(2,100)
            ]}),
        );
        assert_eq!(app.timeline_anchor, Some((101, 0)));
        assert_eq!(app.selected_message, Some(101));
        assert!(app.store.context_window);
        assert!(!app.history_loading);
    }

    #[test]
    fn mentions_clear_once_after_latest_read_or_stable_mentions_only_view() {
        for unread in [0, 1] {
            let mut app = live_app();
            let (worker, commands) = TdWorker::test_pair();
            let now = Instant::now();
            let chat = app.store.chat_mut_by_id(1).unwrap();
            chat.mention_count = 2;
            chat.unread = unread;
            chat.latest_message_id = 2;
            app.record_viewport(if unread == 0 { vec![] } else { vec![2] }, false, now);
            app.report_viewport(&worker, now + Duration::from_millis(200));
            assert!(commands.try_recv().is_err());
            app.report_viewport(&worker, now + Duration::from_millis(301));
            if unread > 0 {
                let view = request(&commands);
                assert_eq!(view["@type"], "viewMessages");
                assert!(commands.try_recv().is_err());
                deliver(&mut app, &view, json!({"@type":"ok"}));
            }
            assert!(commands.try_recv().is_err(), "scrolled back must not clear");
            app.record_viewport(
                if unread == 0 { vec![] } else { vec![2] },
                true,
                now + Duration::from_millis(310),
            );
            app.report_viewport(&worker, now + Duration::from_millis(611));
            let clear = request(&commands);
            assert_eq!(clear["@type"], "readAllChatMentions");
            assert_eq!(clear["chat_id"], 1);
            app.clear_mentions(&worker);
            deliver(&mut app, &clear, json!({"@type":"ok"}));
            app.report_viewport(&worker, now + Duration::from_secs(1));
            assert!(commands.try_recv().is_err());
            assert_eq!(app.store.chat(1).unwrap().mention_count, 2);
            app.apply(TdEvent::Update(json!({"@type":"updateChatUnreadMentionCount","chat_id":1,"unread_mention_count":0})));
            assert_eq!(app.store.chat(1).unwrap().mention_count, 0);
            assert!(
                !crate::menu::items(&app).any(|item| item.action == crate::Action::ClearMentions)
            );
        }
    }

    #[test]
    fn private_summary_fetch_is_shared_and_only_one_request_is_in_flight() {
        let mut app = live_app();
        app.store.add_chat(
            &json!({"id":1,"title":"小林","type":{"@type":"chatTypePrivate","user_id":5}}),
        );
        let (worker, commands) = TdWorker::test_pair();
        app.request_chat_summary(&worker);
        let user = request(&commands);
        assert_eq!(user["@type"], "getUser");
        app.request_chat_summary(&worker);
        app.request_chat_info(&worker);
        assert_eq!(request(&commands)["@type"], "getUserFullInfo");
        assert!(commands.try_recv().is_err());
        deliver(
            &mut app,
            &user,
            json!({"@type":"user","id":5,"status":{"@type":"userStatusRecently"}}),
        );
        app.request_chat_summary(&worker);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn private_details_respect_live_status_and_chat_generation() {
        let mut app = live_app();
        app.store.add_chat(
            &json!({"id":1,"title":"小林","type":{"@type":"chatTypePrivate","user_id":5}}),
        );
        let (worker, commands) = TdWorker::test_pair();
        app.request_chat_info(&worker);
        let user = request(&commands);
        let full = request(&commands);
        assert_eq!(user["user_id"], 5);
        assert_eq!(full["@type"], "getUserFullInfo");
        app.apply(TdEvent::Update(
            json!({"@type":"updateUserStatus","user_id":5,
            "status":{"@type":"userStatusOnline","expires":crate::store::unix_now()+100}}),
        ));
        deliver(
            &mut app,
            &user,
            json!({"@type":"user","id":5,"usernames":{"active_usernames":["xiaolin"]},
            "status":{"@type":"userStatusOffline"}}),
        );
        assert!(app.store.user_status(5).is_online(crate::store::unix_now()));
        assert_eq!(app.store.chat(1).unwrap().username, "xiaolin");
        app.selected_chat = Some(2);
        app.open_selected();
        assert_eq!(
            deliver(
                &mut app,
                &full,
                json!({"@type":"userFullInfo","bio":{"text":"过期简介"}})
            ),
            (None, false)
        );
        assert!(app.store.chat(1).unwrap().bio.is_empty());
    }

    #[test]
    fn mute_and_pin_errors_roll_back_only_their_own_optimistic_setting() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.store.apply(
            &json!({"@type":"updateChatNotificationSettings","chat_id":1,
            "notification_settings":{"sound_id":"345","use_default_sound":false}}),
        );
        app.toggle_chat_setting(&worker, false);
        let mute = request(&commands);
        assert!(app.store.chat(1).unwrap().muted);
        assert_eq!(mute["notification_settings"]["sound_id"], "345");
        assert_eq!(mute["notification_settings"]["use_default_sound"], false);
        app.toggle_chat_setting(&worker, true);
        let pin = request(&commands);
        assert!(app.store.chat_pinned(1, ChatList::Main));
        let auth_message = app.auth.message.clone();
        deliver(&mut app, &mute, json!({"@type":"error","message":"拒绝"}));
        assert!(!app.store.chat(1).unwrap().muted);
        assert!(app.store.chat(1).unwrap().pinned);
        app.store.select_list(ChatList::Archive);
        deliver(
            &mut app,
            &pin,
            json!({"@type":"error","message":"置顶数量已满"}),
        );
        assert!(!app.store.chat_pinned(1, ChatList::Main));
        assert_eq!(app.auth.message, auth_message);
        assert!(app.notice_error);
    }

    #[test]
    fn draft_scope_roundtrip_preserves_reply_quote_cursor_and_main_preview() {
        let mut app = live_app();
        let (worker, _commands) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        app.draft = "main".into();
        app.open_forum_topic(&worker, 1, 11, "A".into());
        app.input_mode = InputMode::Reply(120);
        app.draft = "||topic A||".into();
        app.reply_quote = Some("quote A".into());
        app.draft_cursor = 3;
        app.open_forum_topic(&worker, 1, 12, "B".into());
        assert!(app.draft.is_empty());
        assert!(app.reply_quote.is_none());
        app.input_mode = InputMode::Send;
        app.draft = "topic B".into();
        app.exit_forum_topic(&worker);
        assert_eq!(app.draft, "main");
        app.open_forum_topic(&worker, 1, 11, "A".into());
        assert_eq!(app.local_draft_preview(1), Some("main"));
        assert_eq!(app.draft, "||topic A||");
        assert_eq!(app.input_mode, InputMode::Reply(120));
        assert_eq!(app.reply_quote.as_deref(), Some("quote A"));
        assert_eq!(app.draft_cursor, 3);
        app.open_forum_topic(&worker, 1, 12, "B".into());
        assert_eq!(app.draft, "topic B");
        assert!(app.reply_quote.is_none());
    }

    #[test]
    fn draft_failed_write_survives_navigation_and_stale_cloud_snapshot() {
        let mut app = live_app();
        app.input_mode = InputMode::Send;
        app.draft = "offline".into();
        app.selected_chat = Some(2);
        let req = app.open_selected().remove(0);
        deliver(&mut app, &req, json!({"@type":"error","code":503}));
        app.selected_chat = Some(1);
        app.open_selected();
        app.composer_focus = false;
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatDraftMessage","chat_id":1,
            "draft_message":{"input_message_text":{"text":{"text":"other device"}}}}),
        ));
        assert_eq!(app.draft, "offline");
        assert!(
            app.flush_draft(Instant::now(), true).is_none(),
            "conflict must not overwrite other device"
        );
        assert!(app.notice.as_deref().unwrap().contains("暂停同步"));
        assert!(!app.resume_drafts());
        app.draft.push('!');
        let edited = app.flush_draft(Instant::now(), true).unwrap();
        assert_eq!(
            edited["draft_message"]["input_message_text"]["text"]["text"],
            "offline!"
        );
    }

    #[test]
    fn draft_retry_preserves_new_edits_and_never_replays_permanent_errors() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        let now = Instant::now();
        app.input_mode = InputMode::Send;
        for code in [400, 403, 429] {
            app.draft = format!("original {code}");
            let req = app.flush_draft(now, true).unwrap();
            deliver(&mut app, &req, json!({"@type":"error","code":code}));
            assert!(!app.resume_drafts());
            assert!(app.flush_draft(now, true).is_none());
        }
        app.draft = "temporary".into();
        let old = app.flush_draft(now, true).unwrap();
        deliver(&mut app, &old, json!({"@type":"error","code":503}));
        app.draft = "new edit".into();
        app.observe_draft(now);
        assert!(app.resume_drafts());
        app.retry_drafts(&worker);
        assert!(commands.try_recv().is_err());
        let new = app
            .flush_draft(now + Duration::from_millis(1500), false)
            .unwrap();
        assert_eq!(
            new["draft_message"]["input_message_text"]["text"]["text"],
            "new edit"
        );
        deliver(&mut app, &old, json!({"@type":"error","code":500}));
        assert!(app.draft_pending());
        deliver(&mut app, &new, json!({"@type":"ok"}));
        assert!(!app.resume_drafts());
        assert!(!app.draft_pending());
    }

    #[test]
    fn draft_queue_failure_retries_on_resume_and_not_again_after_send() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        for _ in 0..128 {
            worker.request(Value::Null).unwrap();
        }
        let now = Instant::now();
        app.input_mode = InputMode::Send;
        app.draft = "unsent".into();
        let req = app.flush_draft(now, true).unwrap();
        assert!(!send_request(&mut app, &worker, req));
        assert!(!app.draft_pending());
        assert_eq!(commands.try_iter().count(), 128);
        assert!(app.resume_drafts());
        app.service(&worker, now, false);
        assert!(
            !commands
                .try_iter()
                .any(|c| matches!(c,TdCommand::Request(v) if v["@type"] == "setChatDraftMessage"))
        );
        app.retry_drafts(&worker);
        let retry = request(&commands);
        assert_eq!(retry["@type"], "setChatDraftMessage");
        assert!(crate::submit_composer(&mut app, &worker));
        assert_eq!(request(&commands)["@type"], "sendMessage");
        deliver(&mut app, &retry, json!({"@type":"error","code":503}));
        assert!(!app.resume_drafts());
        assert!(app.flush_draft(now, true).is_none());
        assert!(app.draft.is_empty());
    }

    #[test]
    fn draft_cloud_routes_only_to_matching_typed_scope_and_ignores_unsupported_content() {
        let mut app = live_app();
        let (worker, _commands) = TdWorker::test_pair();
        app.open_forum_topic(&worker, 1, 7, "topic".into());
        let cloud = |scope: MessageScope, draft: Value| {
            TdEvent::Update(json!({
                "@type":"updateChatDraftMessage", "chat_id":1, "topic_id":scope.json(), "draft_message":draft
            }))
        };
        let draft = actions::set_draft(1, "||secret||", Some(23))["draft_message"].clone();
        app.apply(cloud(MessageScope::Discussion(7), draft.clone()));
        assert!(app.draft.is_empty());
        app.apply(cloud(MessageScope::Forum(7), draft));
        assert_eq!(app.draft, "||secret||");
        assert_eq!(app.input_mode, InputMode::Reply(23));
        assert_eq!(app.local_draft_preview(1), None);
        app.apply(cloud(
            MessageScope::Forum(7),
            json!({"input_message_text":{"@type":"inputMessageVoiceNote"}}),
        ));
        assert_eq!(app.draft, "||secret||");
        assert!(app.notice_error);
        app.apply(cloud(MessageScope::Forum(7), Value::Null));
        assert!(app.draft.is_empty());
        assert_eq!(app.input_mode, InputMode::Off);
    }

    #[test]
    fn draft_parent_cloud_update_is_available_after_leaving_a_topic() {
        let mut app = live_app();
        let (worker, _commands) = TdWorker::test_pair();
        app.open_forum_topic(&worker, 1, 7, "topic".into());
        app.input_mode = InputMode::Send;
        app.draft = "local topic".into();
        let parent = actions::set_draft(1, "||private||", Some(22));
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatDraftMessage", "chat_id":1,
            "draft_message":parent["draft_message"]}),
        ));
        assert_eq!(app.draft, "local topic");
        assert!(!app.draft_snippet(1).unwrap().contains("private"));
        app.exit_forum_topic(&worker);
        assert_eq!(app.draft, "||private||");
        assert_eq!(app.input_mode, InputMode::Reply(22));
        assert!(app.flush_draft(Instant::now(), true).is_none());
    }

    #[test]
    fn draft_matching_echo_settles_a_failed_clear_but_does_not_restore_old_text() {
        let mut app = live_app();
        app.input_mode = InputMode::Send;
        app.draft = "old".into();
        app.reset_draft_snapshot();
        app.draft.clear();
        let clear = app.flush_draft(Instant::now(), true).unwrap();
        assert!(clear["draft_message"].is_null());
        deliver(&mut app, &clear, json!({"@type":"error","code":503}));
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatDraftMessage","chat_id":1,"draft_message":null}),
        ));
        assert!(!app.resume_drafts());
        assert!(app.draft.is_empty());
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatDraftMessage","chat_id":1,
            "draft_message":actions::set_draft(1,"new",None)["draft_message"]}),
        ));
        assert_eq!(app.draft, "new");
    }

    #[test]
    fn draft_retry_stress_forgets_evicted_sources_instead_of_clearing_the_cloud() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.sync_connection_changed(false, Instant::now());
        for topic in 1..=100 {
            app.open_forum_topic(&worker, 1, topic, "topic".into());
            assert_eq!(request(&commands)["@type"], "getForumTopicHistory");
            assert!(commands.try_recv().is_err());
            app.input_mode = InputMode::Send;
            app.draft = format!("{topic}:{}", "x".repeat(65530));
            let req = app.flush_draft(Instant::now(), true).unwrap();
            deliver(&mut app, &req, json!({"@type":"error","code":500}));
        }
        app.exit_forum_topic(&worker);
        assert_eq!(request(&commands)["@type"], "getChatHistory");
        assert!(commands.try_recv().is_err());
        assert_eq!(app.drafts.len(), 8);
        assert!(!app.resume_drafts());
        app.sync_connection_changed(true, Instant::now());
        app.retry_drafts(&worker);
        let mut ids = Vec::new();
        for cmd in commands.try_iter() {
            let TdCommand::Request(v) = cmd else {
                panic!("expected draft")
            };
            assert_eq!(v["@type"], "setChatDraftMessage");
            let topic = v["topic_id"]["forum_topic_id"].as_i64().unwrap();
            assert!(
                v["draft_message"]["input_message_text"]["text"]["text"]
                    .as_str()
                    .unwrap()
                    .starts_with(&format!("{topic}:"))
            );
            ids.push(topic);
        }
        ids.sort_unstable();
        assert_eq!(ids, (93..=100).collect::<Vec<_>>());
    }

    #[test]
    fn draft_reconnect_retries_once_in_the_original_topic_without_resending_messages() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        let connection = |state: &str| {
            TdEvent::Update(json!({"@type":"updateConnectionState","state":{"@type":state}}))
        };
        app.apply(connection("connectionStateWaitingForNetwork"));
        app.open_forum_topic(&worker, 1, 7, "A".into());
        app.input_mode = InputMode::Reply(19);
        app.draft = "||offline||".into();
        app.exit_forum_topic(&worker);
        let write = commands
            .try_iter()
            .find_map(|cmd| match cmd {
                TdCommand::Request(v) if v["@type"] == "setChatDraftMessage" => Some(v),
                _ => None,
            })
            .unwrap();
        deliver(&mut app, &write, json!({"@type":"error","code":503}));
        app.apply(connection("connectionStateReady"));
        app.service(&worker, Instant::now(), true);
        let retry = commands
            .try_iter()
            .find_map(|cmd| match cmd {
                TdCommand::Request(v) if v["@type"] == "setChatDraftMessage" => Some(v),
                TdCommand::Request(v) if v["@type"] == "sendMessage" => panic!("message resent"),
                _ => None,
            })
            .expect("retry parked draft on reconnect");
        assert_ne!(retry["@extra"], write["@extra"]);
        assert_eq!(retry["topic_id"]["forum_topic_id"], 7);
        assert_eq!(retry["draft_message"], write["draft_message"]);
        assert!(app.draft.is_empty());
        deliver(&mut app, &retry, json!({"@type":"error","code":503}));
        app.apply(connection("connectionStateReady"));
        app.service(&worker, Instant::now(), true);
        assert!(
            !commands.try_iter().any(
                |cmd| matches!(cmd,TdCommand::Request(v) if v["@type"] == "setChatDraftMessage")
            )
        );
    }

    #[test]
    fn draft_updates_protect_edits_and_debounce_latest_text_then_clear() {
        let mut app = live_app();
        let now = Instant::now();
        let cloud = |text: &str| {
            TdEvent::Update(json!({"@type":"updateChatDraftMessage","chat_id":1,
            "draft_message":{"input_message_text":{"text":{"text":text}}}}))
        };
        app.apply(cloud("云端"));
        assert_eq!(app.draft, "云端");
        app.composer_focus = true;
        app.draft = "编辑中".into();
        app.observe_draft(now);
        app.apply(cloud("外部更改"));
        assert_eq!(app.draft, "编辑中");
        assert!(
            app.flush_draft(now + Duration::from_millis(1499), false)
                .is_none()
        );
        app.draft.push('！');
        app.observe_draft(now + Duration::from_millis(1499));
        assert!(
            app.flush_draft(now + Duration::from_millis(1500), false)
                .is_none()
        );
        let edited = app
            .flush_draft(now + Duration::from_millis(2999), false)
            .unwrap();
        assert_eq!(
            edited["draft_message"]["input_message_text"]["text"]["text"],
            "编辑中！"
        );
        app.draft.clear();
        let clear = app
            .flush_draft(now + Duration::from_millis(3000), true)
            .unwrap();
        assert!(clear["draft_message"].is_null());
        assert_eq!(
            deliver(
                &mut app,
                &edited,
                json!({"@type":"error","message":"旧请求失败"})
            ),
            (None, false)
        );
        assert_eq!(
            deliver(&mut app, &clear, json!({"@type":"ok"})),
            (None, false)
        );
        assert!(app.draft.is_empty());
    }

    #[test]
    fn switching_chats_flushes_composer_before_close_and_protects_pending_draft() {
        let mut app = live_app();
        app.input_mode = InputMode::Reply(3);
        app.draft = "回复草稿".into();
        app.selected_chat = Some(2);
        let requests = app.open_selected();
        let draft = &requests[0];
        assert_eq!(draft["@type"], "setChatDraftMessage");
        assert_eq!(draft["draft_message"]["reply_to"]["message_id"], 3);
        assert_eq!(requests[1]["@type"], "closeChat");
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatDraftMessage","chat_id":1,
            "draft_message":null}),
        ));
        app.selected_chat = Some(1);
        app.open_selected();
        assert_eq!(app.draft, "回复草稿");
        assert!(app.input_mode == InputMode::Reply(3));
    }

    #[test]
    fn newer_pages_merge_and_resume_live_messages_at_the_latest_known_id() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.store
            .replace_context(&[message(1, 10), message(1, 11)], 11);
        app.store.chat_mut_by_id(1).unwrap().latest_message_id = 15;
        assert!(app.load_newer(&worker));
        let first = request(&commands);
        assert_eq!(first["offset"], -50);
        assert_eq!(first["from_message_id"], 11);
        deliver(
            &mut app,
            &first,
            json!({"@type":"messages","messages":[message(1,13),message(1,12)]}),
        );
        assert!(app.store.context_window);
        assert!(app.load_newer(&worker));
        let second = request(&commands);
        assert_eq!(second["from_message_id"], 13);
        assert!(
            !deliver(
                &mut app,
                &first,
                json!({"@type":"messages","messages":[message(1,99)]})
            )
            .1
        );
        deliver(
            &mut app,
            &second,
            json!({"@type":"messages","messages":[message(1,15),message(1,14)]}),
        );
        assert!(!app.store.context_window);
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":message(1,16)}),
        ));
        assert_eq!(
            app.store
                .messages
                .iter()
                .map(|msg| msg.id)
                .collect::<Vec<_>>(),
            [10, 11, 12, 13, 14, 15, 16]
        );
        app.store.replace_context(&[message(1, 11)], 11);
        app.load_newer(&worker);
        let old = request(&commands);
        app.selected_chat = Some(2);
        app.open_selected();
        assert!(
            !deliver(
                &mut app,
                &old,
                json!({"@type":"messages","messages":[message(1,12)]})
            )
            .1
        );
    }

    #[test]
    fn viewport_queue_rejection_defers_a_single_retry_and_does_not_read_hidden_rows() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        for _ in 0..128 {
            worker.request(Value::Null).unwrap();
        }
        let now = Instant::now();
        app.record_viewport(vec![11], true, now);
        let due = now + Duration::from_millis(300);
        assert!(app.report_viewport(&worker, due));
        assert_eq!(commands.try_iter().count(), 128);
        let retry = app
            .next_sync_deadline(true)
            .expect("queue saturation must not drop the receipt");
        assert_eq!(retry, due + Duration::from_secs(3));
        app.report_viewport(&worker, retry);
        let queued = request(&commands);
        assert_eq!(queued["message_ids"], json!([11]));
        app.hide_viewport();
        deliver(&mut app, &queued, json!({"@type":"error","code":503}));
        assert!(app.next_sync_deadline(true).is_none());
        app.report_viewport(&worker, retry + Duration::from_secs(5));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn viewport_reconnect_rearms_only_failed_visible_receipts_once() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        let connection = |state: &str| {
            TdEvent::Update(json!({"@type":"updateConnectionState","state":{"@type":state}}))
        };
        app.apply(connection("connectionStateWaitingForNetwork"));
        app.record_viewport(vec![14, 15], true, Instant::now());
        for _ in 0..2 {
            app.report_viewport(&worker, app.next_sync_deadline(true).unwrap());
            let attempt = request(&commands);
            deliver(&mut app, &attempt, json!({"@type":"error","code":503}));
        }
        assert!(app.next_sync_deadline(true).is_none());
        app.apply(connection("connectionStateReady"));
        let due = app
            .next_sync_deadline(true)
            .expect("fresh viewport check after reconnect");
        app.apply(connection("connectionStateReady"));
        assert_eq!(app.next_sync_deadline(true), Some(due));
        // Another device caught up to 14 during the outage.
        app.store.chat_mut_by_id(1).unwrap().read_inbox = 14;
        app.report_viewport(&worker, due - Duration::from_millis(1));
        assert!(commands.try_recv().is_err());
        app.report_viewport(&worker, due);
        let attempt = request(&commands);
        assert_eq!(attempt["message_ids"], json!([15]));
        deliver(&mut app, &attempt, json!({"@type":"ok"}));
        app.apply(connection("connectionStateConnecting"));
        app.apply(connection("connectionStateReady"));
        assert!(app.next_sync_deadline(true).is_none());
    }

    #[test]
    fn viewport_does_not_replay_denials_or_late_hidden_failures() {
        for (code, hide) in [(403, false), (429, false), (503, true)] {
            let mut app = live_app();
            let (worker, commands) = TdWorker::test_pair();
            let now = Instant::now();
            app.record_viewport(vec![15], true, now);
            app.report_viewport(&worker, now + Duration::from_millis(300));
            let first = request(&commands);
            if hide {
                app.hide_viewport();
            }
            deliver(&mut app, &first, json!({"@type":"error","code":code}));
            app.sync_connection_changed(false, now);
            app.sync_connection_changed(true, now);
            assert!(app.next_sync_deadline(true).is_none());
            app.report_viewport(&worker, now + Duration::from_secs(5));
            assert!(commands.try_recv().is_err());
        }
    }

    #[test]
    fn viewport_errors_retry_once_without_a_new_frame() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        let now = Instant::now();
        app.record_viewport(vec![7], true, now);
        app.report_viewport(&worker, now + Duration::from_millis(300));
        let first = request(&commands);
        deliver(&mut app, &first, json!({"@type":"error"}));
        let retry = app.next_sync_deadline(true).unwrap();
        app.report_viewport(&worker, retry - Duration::from_millis(1));
        assert!(commands.try_recv().is_err());
        app.report_viewport(&worker, retry);
        let second = request(&commands);
        assert_eq!(second["message_ids"], json!([7]));
        assert_ne!(first["@extra"], second["@extra"]);
        deliver(&mut app, &second, json!({"@type":"error"}));
        assert!(app.next_sync_deadline(true).is_none());
    }

    #[test]
    fn composer_rejected_attachment_preserves_selection_caption_reply_and_new_input() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.input_mode = InputMode::Reply(1);
        interaction::open_attachments(&mut app, false);
        let path = std::env::current_exe().unwrap().canonicalize().unwrap();
        let picker = app.attachments.as_mut().unwrap();
        picker.add_paths(vec![path.clone()]).unwrap();
        picker.set_caption("**图😀**");
        for limit in [1, 2] {
            app.apply(TdEvent::Update(json!({"@type":"updateOption","name":"message_caption_length_max","value":{"@type":"optionValueInteger","value":limit}})));
            interaction::perform(&mut app, &worker, Action::Confirm);
            if limit == 1 {
                assert!(rx.try_recv().is_err());
                assert!(app.attachments.as_ref().unwrap().error.is_some());
            }
        }
        let request = request(&rx);
        assert_eq!(request["input_message_content"]["caption"]["text"], "图😀");
        assert!(app.attachments.is_none());
        app.draft = "新的输入".into();
        deliver(
            &mut app,
            &request,
            json!({"@type":"error","message":"rejected"}),
        );
        assert_eq!(app.draft, "新的输入");
        assert!(
            app.attachments.is_none(),
            "a late failure must not steal focus"
        );
        assert!(app.recover_failed_draft());
        assert_eq!(app.draft, "新的输入");
        let picker = app.attachments.as_ref().unwrap();
        assert_eq!(picker.selected, [path]);
        assert_eq!(picker.caption, "**图😀**");
        assert_eq!(picker.reply_to, Some(1));
        assert!(picker.error.is_some());
    }

    #[test]
    fn composer_failed_edit_does_not_replace_suspended_draft() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        app.draft = "原草稿".into();
        interaction::begin_input(&mut app, InputMode::Edit(2));
        app.draft = "**新文字**".into();
        assert!(crate::submit_composer(&mut app, &worker));
        let sent = request(&rx);
        assert_eq!(sent["@type"], "editMessageText");
        deliver(&mut app, &sent, json!({"@type":"error"}));
        assert_eq!(app.draft, "原草稿");
        assert!(app.has_failed_draft());
        app.draft.clear();
        assert!(app.recover_failed_draft());
        assert_eq!(app.input_mode, InputMode::Edit(2));
        assert_eq!(app.draft, "**新文字**");
    }

    #[test]
    fn composer_rejects_overlong_text_before_queue_and_recovers_rejected_replies() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.input_mode = InputMode::Reply(1);
        app.reply_quote = Some("引用".into());
        app.draft = "中".repeat(4500);
        assert!(!crate::submit_composer(&mut app, &worker));
        assert!(commands.try_recv().is_err());
        assert_eq!(app.draft.chars().count(), 4500);
        app.draft = "**原稿😀**".into();
        app.draft_cursor = 2;
        assert!(crate::submit_composer(&mut app, &worker));
        let r = request(&commands);
        assert!(app.draft.is_empty());
        deliver(
            &mut app,
            &r,
            json!({"@type":"error","message":"CHAT_WRITE_FORBIDDEN"}),
        );
        assert_eq!(app.draft, "**原稿😀**");
        assert_eq!(app.input_mode, InputMode::Reply(1));
        assert_eq!(app.reply_quote.as_deref(), Some("引用"));
        assert_eq!(app.draft_cursor, 2);
        assert!(app.notice_error && !app.has_failed_draft());
    }

    #[test]
    fn failed_outbox_keeps_one_bounded_lane_for_other_chats_and_stable_ids() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        let mut outstanding = vec![];
        for n in 0..16 {
            app.draft = format!("old draft {n}");
            assert!(crate::submit_composer(&mut app, &worker));
            outstanding.push(request(&rx));
        }
        app.select_chat(&worker, 2);
        rx.try_iter().for_each(drop);
        for req in outstanding {
            deliver(
                &mut app,
                &req,
                json!({"@type":"error","code":400,"message":"CHAT_WRITE_FORBIDDEN"}),
            );
        }
        assert!(!app.has_failed_draft());
        let failed: Vec<_> = app.failed_submissions().collect();
        assert_eq!(failed.len(), 16);
        assert!(
            failed
                .iter()
                .all(|f| !f.here && !f.label.contains("old draft"))
        );
        app.input_mode = InputMode::Send;
        for _ in 0..3 {
            app.draft = "different chat".into();
            assert!(crate::submit_composer(&mut app, &worker));
            let req = request(&rx);
            assert_eq!(req["chat_id"], 2);
            app.draft = "must stay".into();
            assert!(!crate::submit_composer(&mut app, &worker));
            assert_eq!(app.draft, "must stay");
            deliver(&mut app, &req, json!({"@type":"message","id":27}));
        }
        app.copy_failed(failed[2].id);
        assert!(
            matches!(app.host.read_clipboard(),Ok(crate::host::ClipboardPayload::Text(t)) if t=="old draft 2")
        );
        app.discard_failed(failed[0].id);
        app.discard_failed(failed[0].id);
        assert_eq!(app.failed_submissions().count(), 15);
        assert_eq!(app.draft, "must stay");
        app.review_failed(&worker, failed[2].id);
        assert_eq!(app.store.active_chat, Some(1));
        assert!(app.draft.is_empty());
        app.review_failed(&worker, failed[2].id);
        assert_eq!(app.draft, "old draft 2");
        assert!(
            app.failed_submissions()
                .all(|f| f.here && f.id != failed[2].id)
        );
        assert!(
            rx.try_iter()
                .all(|v| !matches!(v,TdCommand::Request(req) if req["@type"]=="sendMessage"))
        );
        app.close_recovery(true);
        assert!(!app.has_failed_submissions());
    }

    #[test]
    fn failed_outbox_topic_navigation_never_overwrites_input_or_auto_sends() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.store.set_message_scope(Some(MessageScope::Forum(42)));
        app.input_mode = InputMode::Send;
        app.draft = "topic body".into();
        assert!(crate::submit_composer(&mut app, &worker));
        let req = request(&rx);
        app.select_chat(&worker, 2);
        deliver(&mut app, &req, json!({"@type":"error"}));
        let id = app.failed_submissions().next().unwrap().id;
        app.review_failed(&worker, id);
        assert_eq!(app.store.message_scope, Some(MessageScope::Forum(42)));
        app.draft = "different text".into();
        app.review_failed(&worker, id);
        assert!(app.has_failed_draft());
        assert_eq!(app.draft, "different text");
        app.draft.clear();
        app.review_failed(&worker, id);
        assert_eq!(app.draft, "topic body");
        assert!(!app.has_failed_submissions());
        assert!(
            rx.try_iter()
                .all(|v| !matches!(v,TdCommand::Request(req) if req["@type"]=="sendMessage"))
        );
    }

    #[test]
    fn failed_outbox_discard_releases_only_its_attachment_source() {
        let mut app = live_app();
        let staged =
            std::sync::Arc::new(crate::staging::stage_image(1, 1, &[1, 2, 3, 255]).unwrap());
        let path = staged.path.clone();
        let mut picker = crate::attachments::Picker::new(true, None);
        picker.selected.push(path.clone());
        picker.clipboard_images.push(staged);
        app.retain_attachment(1, "attachment:7".into(), picker);
        app.store.open(2);
        app.receive_sync(&json!({"@type":"error","@extra":"attachment:7"}));
        let item = app.failed_submissions().next().unwrap();
        assert!(!item.here && !item.can_copy && path.exists());
        app.discard_failed(item.id);
        assert!(!path.exists());
        assert!(!app.has_failed_submissions());
    }

    #[test]
    fn failed_outbox_recovers_in_original_discussion_not_parent() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.store.open(2);
        app.store
            .set_message_scope(Some(MessageScope::Discussion(900)));
        app.active_thread = Some(crate::ThreadView {
            source_chat: 1,
            post_id: 2,
            thread_id: 900,
            discussion_chat: Some(2),
            title: "thread".into(),
        });
        app.input_mode = InputMode::Send;
        app.draft = "comment".into();
        assert!(crate::submit_composer(&mut app, &worker));
        let req = request(&rx);
        app.select_chat(&worker, 3);
        deliver(&mut app, &req, json!({"@type":"error"}));
        let id = app.failed_submissions().next().unwrap().id;
        app.review_failed(&worker, id);
        assert_eq!(app.store.active_chat, Some(2));
        assert_eq!(app.store.message_scope, Some(MessageScope::Discussion(900)));
        assert!(app.draft.is_empty());
        app.review_failed(&worker, id);
        assert_eq!(app.draft, "comment");
        assert!(
            rx.try_iter()
                .all(|v| !matches!(v,TdCommand::Request(r) if r["@type"]=="sendMessage"))
        );
    }

    #[test]
    fn draft_retention_evicts_synced_before_uncertain_or_failed_drafts() {
        let mut app = live_app();
        app.input_mode = InputMode::Send;
        app.draft = "uncertain".into();
        app.hold_local_draft((1, None), true);
        app.save_draft();
        for id in 2..=17 {
            app.cache_draft(
                (id, None),
                crate::SavedDraft {
                    mode: InputMode::Send,
                    text: format!("synced {id}"),
                    cursor: 0,
                    quote: None,
                },
            );
        }
        assert_eq!(app.drafts.len(), 16);
        assert!(!app.drafts.iter().any(|(k, _)| k.0 == 2));
        app.restore_draft(1);
        assert_eq!(app.draft, "uncertain");
        assert!(app.submission_unknown((1, None)));
    }

    #[test]
    fn composer_outbox_bounds_and_topic_isolation() {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.store.set_message_scope(Some(MessageScope::Forum(3)));
        app.input_mode = InputMode::Send;
        let mut requests = Vec::new();
        for n in 0..16 {
            app.draft = format!("draft {n}");
            assert!(crate::submit_composer(&mut app, &worker));
            requests.push(request(&rx));
        }
        app.draft = "不要丢失".into();
        assert!(!crate::submit_composer(&mut app, &worker));
        assert_eq!(app.draft, "不要丢失");
        assert!(rx.try_recv().is_err());
        app.store.set_message_scope(Some(MessageScope::Forum(4)));
        deliver(&mut app, &requests[0], json!({"@type":"error"}));
        assert!(!app.has_failed_draft());
        deliver(&mut app, &requests[1], json!({"@type":"message","id":11}));
        assert!(crate::submit_composer(&mut app, &worker));
        assert_eq!(request(&rx)["topic_id"]["forum_topic_id"], 4);
        app.store.set_message_scope(Some(MessageScope::Forum(3)));
        assert!(app.recover_failed_draft());
        assert_eq!(app.draft, "draft 0");
    }

    #[test]
    fn composer_late_errors_are_scoped_and_never_replace_new_typing() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        app.draft = "first".into();
        assert!(crate::submit_composer(&mut app, &worker));
        let first = request(&commands);
        app.draft = "second".into();
        assert!(crate::submit_composer(&mut app, &worker));
        let second = request(&commands);
        deliver(&mut app, &second, json!({"@type":"message","id":22}));
        app.store.open(2);
        deliver(
            &mut app,
            &first,
            json!({"@type":"error","message":"failed"}),
        );
        assert!(!app.has_failed_draft());
        assert!(app.draft.is_empty());
        app.store.open(1);
        app.draft = "third".into();
        assert!(app.has_failed_draft());
        assert!(!app.recover_failed_draft());
        assert_eq!(app.draft, "third");
        app.draft.clear();
        assert!(app.recover_failed_draft());
        assert_eq!(app.draft, "first");
        assert!(!app.has_failed_draft());
        deliver(&mut app, &second, json!({"@type":"error"}));
        assert!(!app.has_failed_draft());
    }

    #[test]
    fn cloud_entities_survive_reply_restore_and_sidebar_masks_spoilers() {
        let mut app = live_app();
        let formatted =
            crate::markdown::formatted_text("😀 **加粗** ||秘密|| [链接](https://example.org)");
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatDraftMessage","chat_id":1,
            "draft_message":{"reply_to":{"message_id":2},"input_message_text":{"text":formatted}}}),
        ));
        assert_eq!(app.input_mode, InputMode::Reply(2));
        assert!(!app.store.chat(1).unwrap().draft_preview.contains("秘密"));
        assert!(!app.draft_snippet(1).unwrap().contains("秘密"));
        assert_eq!(
            app.submit_input().unwrap()["input_message_content"]["text"],
            formatted
        );
        app.draft.push('!');
        let draft = app.flush_draft(Instant::now(), true).unwrap();
        assert_eq!(
            draft["draft_message"]["input_message_text"]["text"]["entities"],
            formatted["entities"]
        );
    }

    #[test]
    fn caption_and_media_spoilers_are_revealed_independently() {
        let mut app = live_app();
        let (worker, _) = TdWorker::test_pair();
        let content = json!({"@type":"messagePhoto","has_spoiler":true,"caption":crate::markdown::formatted_text("||秘密||"),"photo":{"sizes":[{"width":80,"photo":{"id":41}}]}});
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":{"chat_id":1,"id":3,"content":content}}),
        ));
        app.selected_message = Some(3);
        interaction::perform(&mut app, &worker, Action::ToggleSpoiler);
        assert!(app.revealed_spoilers.contains(&3));
        assert!(app.media_hidden(app.selected_message().unwrap()));
        interaction::perform(&mut app, &worker, Action::ToggleSpoiler);
        interaction::perform(&mut app, &worker, Action::Preview);
        assert!(!app.revealed_spoilers.contains(&3));
        assert!(!app.media_hidden(app.selected_message().unwrap()));
        app.apply(TdEvent::Update(json!({"@type":"updateMessageContent","chat_id":1,"message_id":3,"new_content":content})));
        assert!(app.media_hidden(app.selected_message().unwrap()));
    }

    #[test]
    fn media_spoilers_block_auto_download_and_gallery_until_revealed() {
        let mut app = live_app();
        let (worker, _) = TdWorker::test_pair();
        for id in 3..=5 {
            app.store.apply(&json!({"@type":"updateNewMessage","message":{"chat_id":1,"id":id,
              "content":{"@type":"messagePhoto","has_spoiler":id==4,"photo":{"sizes":[{"width":80,"photo":{"id":id+10}}]}}}}));
        }
        app.selected_message = Some(4);
        app.dispatch(
            &worker,
            crate::Command::ReportVisibleMedia(vec![14]),
            Instant::now(),
        );
        assert!(app.visible_media.is_empty());
        // A stale viewport report or an already cached file must not bypass the cover.
        app.visible_media = vec![14];
        assert!(app.selected_message().unwrap().has_spoiler());
        assert!(app.visible_media_download().is_none());
        assert!(app.preview_selected().is_none());
        assert!(app.preview_message.is_none());
        assert!(!app.can_export_media(Some(4)));
        app.preview_message = Some(3);
        app.step_preview(1);
        assert_eq!(app.preview_message, Some(5));
        app.close_preview();
        app.selected_message = Some(4);
        interaction::perform(&mut app, &worker, Action::ToggleSpoiler);
        assert_eq!(app.visible_media_download().unwrap()["file_id"], 14);
        app.preview_selected();
        assert_eq!(app.preview_message, Some(4));
        interaction::perform(&mut app, &worker, Action::ToggleSpoiler);
        assert!(app.preview_message.is_none());
    }

    #[test]
    fn send_message_updates_the_draft_snapshot() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        let now = Instant::now();
        app.input_mode = InputMode::Send;
        app.draft = "sent".into();
        app.observe_draft(now);
        assert!(crate::submit_composer(&mut app, &worker));
        assert_eq!(
            request(&commands)["input_message_content"]["clear_draft"],
            true
        );
        app.observe_draft(now);
        assert!(
            app.flush_draft(now + Duration::from_secs(3), false)
                .is_none()
        );
    }

    #[test]
    fn open_chat_merges_cached_metadata_and_dispatches_visible_details() {
        let mut app = live_app();
        app.show_chat_info = true;
        app.store.add_chat(
            &json!({"id":2, "type":{"@type":"chatTypePrivate","user_id":42},
            "positions":[{"list":{"@type":"chatListMain"},"order":"300","is_pinned":true}]}),
        );
        app.selected_chat = Some(2);
        let requests = app.open_selected();
        assert!(
            requests
                .iter()
                .any(|req| req["@type"] == "getUserFullInfo" && req["user_id"] == 42)
        );
        let sent = requests
            .iter()
            .find(|req| req["@type"] == "getChat")
            .unwrap();
        deliver(
            &mut app,
            sent,
            json!({"@type":"chat","id":2,"unread_count":2,
            "last_read_inbox_message_id":20,"last_read_outbox_message_id":18,
            "notification_settings":{"mute_for":99}, "pinned_message":{"id":16,"excerpt":"pinned"},
            "draft_message":{"input_message_text":{"text":{"text":"cloud"}}},"positions":[]}),
        );
        let chat = app.store.chat(2).unwrap();
        assert_eq!(
            (chat.unread, chat.read_inbox, chat.read_outbox),
            (2, 20, 18)
        );
        assert!(chat.pinned && chat.muted);
        assert_eq!(chat.pinned_message.as_ref().unwrap().id, 16);
        assert_eq!(app.store.chat_ids().next(), Some(2));
        assert_eq!(app.draft, "cloud");
    }

    fn download_fixture() -> (CoreState, TdWorker, Receiver<TdCommand>) {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        for id in 20..=45 {
            let content = if id % 2 == 0 {
                json!({"@type":"messageVideo","video":{"video":{"id":id,"size":4000}}})
            } else {
                json!({"@type":"messageDocument","document":{"document":{"id":id,"size":3000}}})
            };
            app.store.apply(&json!({"@type":"updateNewMessage","message":{"id":id,"chat_id":1,"content":content}}));
        }
        (app, worker, commands)
    }

    #[test]
    fn parallel_downloads_prioritize_manual_files_and_fill_slots_once() {
        use crate::Command::*;
        let (mut app, worker, commands) = download_fixture();
        let now = Instant::now();
        for id in 20..=45 {
            for _ in 0..2 {
                app.dispatch(&worker, RequestFileDownload(id), now);
            }
        }
        let first: Vec<_> = (0..3).map(|_| request(&commands)).collect();
        assert!(commands.try_recv().is_err());
        assert_eq!(app.sync.waiting.len(), 16);
        assert!(!app.large_file_pending(39));
        for (id, job) in (20..=22).zip(&first) {
            assert_eq!(job["file_id"], id);
            assert_eq!(job["priority"], 32);
            assert_eq!(job["synchronous"], false);
            assert_eq!(job["limit"], 0);
            assert_eq!(job["@type"], "downloadFile");
        }
        app.dispatch(&worker, CancelFileDownload(23), now);
        assert!(!app.large_file_pending(23));
        app.dispatch(&worker, SetParallelDownloads(6), now);
        for id in 24..27 {
            assert_eq!(request(&commands)["file_id"], id);
        }
        assert!(commands.try_recv().is_err());
        deliver(&mut app, &first[0], json!({"@type":"error","code":400}));
        app.apply(TdEvent::Update(json!({"@type":"updateFile","file":{"id":21,"local":{"is_downloading_completed":true,"path":"/done"}}})));
        app.dispatch(&worker, CancelFileDownload(22), now);
        let cancel = request(&commands);
        assert_eq!(cancel["@type"], "cancelDownloadFile");
        deliver(&mut app, &cancel, json!({"@type":"ok"}));
        assert!(app.pump_manual_downloads(&worker));
        for id in 27..30 {
            assert_eq!(request(&commands)["file_id"], id);
        }
        app.dispatch(&worker, SetParallelDownloads(1), now);
        assert!(!app.pump_manual_downloads(&worker));
        assert_eq!(app.sync.media.len(), 6);
        assert!(commands.try_recv().is_err());
        app.reset_chat_requests();
        assert!(!app.large_file_pending(30));
    }

    #[test]
    fn parallel_downloads_revalidate_spoilers_replacements_and_logout() {
        use crate::Command::*;
        let (mut app, worker, commands) = download_fixture();
        let now = Instant::now();
        app.dispatch(&worker, SetParallelDownloads(1), now);
        for id in 20..25 {
            app.dispatch(&worker, RequestFileDownload(id), now);
        }
        let first = request(&commands);
        for (id, file, hidden) in [(21, 108, false), (22, 22, true)] {
            app.apply(TdEvent::Update(json!({"@type":"updateMessageContent","chat_id":1,"message_id":id,"new_content":{"@type":"messageVideo","has_spoiler":hidden,"video":{"video":{"id":file}}}})));
        }
        deliver(&mut app, &first, json!({"@type":"error"}));
        assert!(app.pump_manual_downloads(&worker));
        assert_eq!(request(&commands)["file_id"], 23);
        assert!(app.download_queued(24));
        app.apply(TdEvent::Update(json!({"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateLoggingOut"}})));
        assert!(!app.large_file_pending(24));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn thumbnail_and_manual_download_quotas_are_independent() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.requested_files.extend(10..14);
        for id in 20..23 {
            app.control_large_file(&worker, id, false);
            let sent = request(&commands);
            assert_eq!(sent["file_id"], id);
            deliver(
                &mut app,
                &sent,
                json!({"@type":"file","id":id,"local":{"is_downloading_active":true}}),
            );
        }
        app.control_large_file(&worker, 24, false);
        assert!(commands.try_recv().is_err());
        app.requested_files.remove(&10);
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":{"id":60,"chat_id":1,
            "content":{"@type":"messagePhoto","photo":{"sizes":[{"photo":{"id":30}}]}}}}),
        ));
        app.visible_media.push(30);
        assert_eq!(app.visible_media_download().unwrap()["file_id"], 30);
        app.apply(TdEvent::Update(
            json!({"@type":"updateFile","file":{"id":20,
            "local":{"is_downloading_completed":true,"path":"/finished"}}}),
        ));
        app.control_large_file(&worker, 24, false);
        assert_eq!(request(&commands)["file_id"], 24);
    }

    #[test]
    fn remote_media_preview_and_exact_title_precede_weak_local_match() {
        let mut app = live_app();
        app.store.chat_mut_by_id(1).unwrap().preview = "旧记录包含 资料".into();
        let remote = app.store.remote_chat_summary(12, &json!({"@type":"chat","id":12,"title":"资料",
            "last_message":{"content":{"@type":"messageDocument","document":{"file_name":"报告.pdf"}}}})).unwrap();
        assert_eq!(remote.subtitle, "[文件] 报告.pdf");
        app.store.global_chat_results.push(remote);
        let entries = app.store.quick_switch_entries("资料");
        assert_eq!((entries[0].0, entries[1].0), (12, 1));
    }

    #[test]
    fn batch_forward_is_bounded_and_skips_protected_messages() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.multi_select = (1..=6).rev().collect();
        interaction::perform(&mut app, &worker, Action::MultiForward);
        app.selected_chat = Some(2);
        let first: Vec<_> = (0..4).map(|_| request(&commands)).collect();
        assert!(commands.try_recv().is_err());
        interaction::perform(&mut app, &worker, Action::Confirm);
        assert!(commands.try_recv().is_err());
        deliver(
            &mut app,
            &first[0],
            json!({"@type":"messageProperties","can_be_forwarded":false}),
        );
        app.service_batch(&worker);
        let fifth = request(&commands);
        assert!(commands.try_recv().is_err());
        for request in first.iter().skip(1).chain([&fifth]) {
            deliver(
                &mut app,
                request,
                json!({"@type":"messageProperties","can_be_forwarded":true}),
            );
        }
        app.service_batch(&worker);
        let sixth = request(&commands);
        deliver(
            &mut app,
            &sixth,
            json!({"@type":"messageProperties","can_be_forwarded":true}),
        );
        assert!(app.batch_prompt().unwrap().contains("1 条无法转发"));
        interaction::perform(&mut app, &worker, Action::Confirm);
        let forward = request(&commands);
        assert_eq!(forward["@type"], "forwardMessages");
        assert_eq!(forward["chat_id"], 2);
        assert_eq!(forward["message_ids"], json!([1, 2, 3, 4, 5]));
    }

    #[test]
    fn batch_delete_distinguishes_revoke_and_self_and_ignores_cancelled_generation() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.multi_select = vec![1, 2, 3];
        interaction::perform(&mut app, &worker, Action::MultiDelete);
        let first: Vec<_> = (0..3).map(|_| request(&commands)).collect();
        app.close_overlays();
        interaction::perform(&mut app, &worker, Action::MultiDelete);
        let second: Vec<_> = (0..3).map(|_| request(&commands)).collect();
        assert!(
            !deliver(
                &mut app,
                &first[2],
                json!({"@type":"messageProperties","can_be_deleted_for_all_users":true})
            )
            .1
        );
        deliver(
            &mut app,
            &second[0],
            json!({"@type":"messageProperties","can_be_deleted_for_all_users":true}),
        );
        deliver(
            &mut app,
            &second[1],
            json!({"@type":"messageProperties","can_be_deleted_only_for_self":true}),
        );
        deliver(
            &mut app,
            &second[2],
            json!({"@type":"messageProperties","can_be_deleted_only_for_self":false}),
        );
        let prompt = app.batch_prompt().unwrap();
        assert!(prompt.contains("1 条仅为自己删除") && prompt.contains("1 条无法删除"));
        interaction::perform(&mut app, &worker, Action::Confirm);
        let revoke = request(&commands);
        let own = request(&commands);
        assert_eq!(revoke["revoke"], true);
        assert_eq!(revoke["message_ids"], json!([1]));
        assert_eq!(own["revoke"], false);
        assert_eq!(own["message_ids"], json!([2]));
    }

    #[test]
    fn reactions_scope_to_current_message_cap_choices_and_fall_back_on_error() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.input_mode = InputMode::React(1);
        app.request_reactions(&worker, 1);
        let first = request(&commands);
        app.input_mode = InputMode::React(2);
        app.request_reactions(&worker, 2);
        let second = request(&commands);
        assert!(
            !deliver(
                &mut app,
                &first,
                json!({"@type":"availableReactions","top_reactions":[]})
            )
            .1
        );
        assert_eq!(app.reaction_choices().len(), 8);
        deliver(&mut app, &second, json!({"@type":"error"}));
        assert_eq!(app.reaction_choices().len(), 8);
        app.request_reactions(&worker, 2);
        let third = request(&commands);
        let choices: Vec<_> = (1..30).map(|id| json!({"type":{"@type":"reactionTypeCustomEmoji","custom_emoji_id":id.to_string()}})).collect();
        deliver(
            &mut app,
            &third,
            json!({"@type":"availableReactions","top_reactions":choices}),
        );
        assert_eq!(app.reaction_choices().len(), 24);
        app.parity.reaction_page = 1;
        assert!(app.pick_reaction(&worker, 0));
        assert_eq!(request(&commands)["reaction_type"]["custom_emoji_id"], "9");
    }

    #[test]
    fn storage_statistics_are_once_per_open_and_cleanup_requires_confirmation() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.show_settings = true;
        app.service_storage(&worker);
        let stats = request(&commands);
        app.service_storage(&worker);
        app.confirm_storage_cleanup(&worker);
        assert!(commands.try_recv().is_err());
        deliver(
            &mut app,
            &stats,
            json!({"@type":"storageStatisticsFast","files_size":8192}),
        );
        assert_eq!(app.parity.storage_size, Some(8192));
        interaction::perform(&mut app, &worker, Action::CleanStorage);
        assert!(commands.try_recv().is_err());
        interaction::perform(&mut app, &worker, Action::ConfirmStorage);
        let cleanup = request(&commands);
        assert_eq!(cleanup["@type"], "optimizeStorage");
        deliver(
            &mut app,
            &cleanup,
            json!({"@type":"storageStatistics","size":0}),
        );
        assert_eq!(app.parity.storage_size, Some(0));
    }

    #[test]
    fn card_download_can_cancel_then_retry_and_ignores_the_superseded_response() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.store.apply(&json!({"@type":"updateNewMessage","message":{"id":4,"chat_id":1,
            "content":{"@type":"messageDocument","document":{"file_name":"test.zip","document":{"id":42,"size":8000}}}}}));
        assert!(
            app.store
                .messages
                .last()
                .unwrap()
                .media
                .as_ref()
                .unwrap()
                .kind
                == MediaKind::Document
        );
        app.selected_message = Some(4);
        interaction::perform(&mut app, &worker, Action::Preview);
        let first = request(&commands);
        assert_eq!(first["synchronous"], false);
        interaction::perform(&mut app, &worker, Action::Preview);
        let cancel = request(&commands);
        assert_eq!(cancel["@type"], "cancelDownloadFile");
        assert!(
            !deliver(
                &mut app,
                &first,
                json!({"@type":"error","message":"cancelled"})
            )
            .1
        );
        assert!(!app.failed_files.contains(&42));
        deliver(&mut app, &cancel, json!({"@type":"ok"}));
        interaction::perform(&mut app, &worker, Action::Preview);
        let retried = request(&commands);
        deliver(
            &mut app,
            &retried,
            json!({"@type":"error","message":"download failed"}),
        );
        assert!(app.failed_files.contains(&42));
        interaction::perform(&mut app, &worker, Action::Preview);
        assert!(!app.failed_files.contains(&42));
        let successful = request(&commands);
        deliver(
            &mut app,
            &successful,
            json!({"@type":"file","id":42,
            "local":{"path":"/test.zip","is_downloading_completed":true}}),
        );
        assert_eq!(
            app.store
                .messages
                .last()
                .unwrap()
                .media
                .as_ref()
                .unwrap()
                .path
                .as_deref(),
            Some("/test.zip")
        );
    }

    #[test]
    fn global_search_hydrates_unloaded_chat_titles_and_ignores_stale_replies() {
        let mut app = crate::fixture();
        let (worker, commands) = TdWorker::test_pair();
        let now = Instant::now();
        app.quick_switcher = Some(crate::QuickSwitcher {
            query: "release".into(),
            cursor: 7,
            selected: 0,
            scroll: 0,
            global_messages: true,
        });
        app.service_global_search(&worker, now);
        app.service_global_search(&worker, now + Duration::from_millis(250));
        let req = request(&commands);
        assert_eq!(req["@type"], "searchMessages");
        app.receive_parity(&json!({
            "@type": "foundMessages",
            "@extra": req["@extra"],
            "messages": [{"id": 500, "chat_id": 777, "content": {"@type": "messageText", "text": {"text": "release notes"}}}]
        }));
        assert_eq!(app.quick_entries()[0].1, "会话 777");
        app.service_global_search(&worker, now + Duration::from_millis(260));
        let hydrate = request(&commands);
        assert_eq!(hydrate["@type"], "getChat");
        assert_eq!(hydrate["chat_id"], 777);
        assert_eq!(
            app.receive_parity(&json!({
                "@type": "chat",
                "id": 777,
                "title": "归档项目群",
                "@extra": hydrate["@extra"],
            })),
            Some(true)
        );
        assert_eq!(app.quick_entries()[0].1, "归档项目群");
        // Stale hydration reply with wrong generation is ignored.
        assert_eq!(
            app.receive_parity(&json!({
                "@type": "chat",
                "id": 777,
                "title": "旧标题",
                "@extra": "global-chat:0:777",
            })),
            Some(false)
        );
        assert_eq!(app.quick_entries()[0].1, "归档项目群");
    }

    #[test]
    fn rich_named_mentions_resolve_by_id_and_ignore_late_responses() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        let message =
            crate::markdown::preview("😀 [同名](tg://user?id=71) [同名](tg://user?id=72)");
        let requests = message
            .links_and_mentions()
            .into_iter()
            .map(|item| {
                let crate::store::LinkItem::Url(url) = item else {
                    panic!("expected a user link")
                };
                crate::interaction::open_message_url(&mut app, &worker, &url);
                request(&commands)
            })
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 2);
        for (r, id) in requests.iter().zip([71, 72]) {
            assert_eq!(r["@type"], "createPrivateChat");
            assert_eq!(r["user_id"], id);
        }
        deliver(
            &mut app,
            &requests[0],
            json!({"@type":"chat","id":71,"title":"同名"}),
        );
        assert!(app.store.chat(71).is_none());
        deliver(
            &mut app,
            &requests[1],
            json!({"@type":"chat","id":72,"title":"同名"}),
        );
        assert!(app.service_navigation(&worker));
        assert_eq!(app.store.active_chat, Some(72));
    }

    #[test]
    fn latest_mention_opens_the_returned_unlisted_chat_and_errors_stay_in_chat() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        app.search_mention(&worker, "@first");
        let first = request(&commands);
        app.search_mention(&worker, "@second");
        let second = request(&commands);
        assert_eq!(second["username"], "second");
        assert_eq!(
            deliver(
                &mut app,
                &first,
                json!({"@type":"chat","id":80,"title":"过期"})
            ),
            (None, false)
        );
        assert!(app.store.chat(80).is_none());
        deliver(
            &mut app,
            &second,
            json!({"@type":"chat","id":81,"title":"新会话"}),
        );
        assert!(app.service_navigation(&worker));
        assert_eq!(app.store.active_chat, Some(81));
        assert_eq!(app.store.chat_title(81), "新会话");
        assert_eq!(request(&commands)["@type"], "closeChat");
        assert_eq!(request(&commands)["chat_id"], 81);
        app.search_mention(&worker, "@missing");
        let missing = commands
            .try_iter()
            .filter_map(|command| match command {
                TdCommand::Request(value) if value["@type"] == "searchPublicChat" => Some(value),
                _ => None,
            })
            .next()
            .unwrap();
        let previous_auth = app.auth.message.clone();
        deliver(
            &mut app,
            &missing,
            json!({"@type":"error","message":"USERNAME_NOT_OCCUPIED"}),
        );
        assert!(app.notice.as_deref().unwrap().contains("找不到提及"));
        assert_eq!(app.auth.message, previous_auth);
    }

    #[test]
    fn callback_accepts_one_request_and_scopes_alert_and_url_to_chat() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        assert!(app.request_callback(&worker, 2, "YWNr"));
        let sent = request(&commands);
        assert_eq!(sent["payload"]["data"], "YWNr");
        assert!(!app.request_callback(&worker, 2, "YWNr"));
        assert!(commands.try_recv().is_err());
        deliver(
            &mut app,
            &sent,
            json!({"@type":"callbackQueryAnswer","show_alert":true,
            "text":"提".repeat(200),"url":"https://example.org/bot"}),
        );
        let notice = app.notice.as_deref().unwrap();
        assert!(notice.starts_with("Bot 提醒："));
        assert_eq!(notice.chars().filter(|ch| *ch == '提').count(), 161);
        assert!(notice.contains("https://example.org/bot") && app.notice_error);
        assert!(!valid_callback_url("file:///tmp/example"));
        assert!(!valid_callback_url("https://"));
        app.request_callback(&worker, 2, "YWNr");
        let old = request(&commands);
        app.selected_chat = Some(2);
        app.open_selected();
        assert_eq!(
            deliver(&mut app, &old, json!({"@type":"error","message":"stale"})),
            (None, false)
        );
        assert!(app.request_callback(&worker, 1, "YWNr"));
    }

    #[test]
    fn discussion_resolves_linked_group_filters_other_threads_and_returns_to_original_post() {
        let mut app = live_app();
        let (worker, commands) = TdWorker::test_pair();
        assert!(app.open_discussion(&worker, 2));
        let info = request(&commands);
        assert_eq!(info["@type"], "getMessageThread");
        assert_eq!(info["chat_id"], 1);
        assert!(commands.try_recv().is_err());
        app.input_mode = InputMode::Send;
        app.draft = "频道草稿".into();
        assert!(app.submit_input().is_none());
        app.reset_draft_snapshot();
        deliver(
            &mut app,
            &info,
            json!({"@type":"messageThreadInfo","chat_id":88,"message_thread_id":900}),
        );
        assert!(app.service_navigation(&worker));
        assert_eq!(request(&commands)["@type"], "closeChat");
        let open = request(&commands);
        assert_eq!(open["@type"], "openChat");
        assert_eq!(open["chat_id"], 88);
        let history = request(&commands);
        assert_eq!(history["@type"], "getMessageThreadHistory");
        assert_eq!(history["chat_id"], 88);
        assert_eq!(history["message_id"], 900);
        let comment = |msg, root| {
            let mut value = message(88, msg);
            value["topic_id"] = json!({"@type":"messageTopicThread","message_thread_id":root});
            value
        };
        deliver(
            &mut app,
            &history,
            json!({"@type":"messages","messages":[message(1,2),comment(902,777),comment(901,900),message(88,900)]}),
        );
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":comment(903,777)}),
        ));
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":comment(904,900)}),
        ));
        assert_eq!(
            app.store.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
            [900, 901, 904]
        );
        let older = app.load_older().unwrap();
        assert_eq!(older["from_message_id"], 900);
        app.input_mode = InputMode::Reply(901);
        app.draft = "评论".into();
        let sent = app.submit_input().unwrap();
        assert_eq!(sent["chat_id"], 88);
        assert_eq!(
            sent["topic_id"],
            json!({"@type":"messageTopicThread","message_thread_id":900})
        );
        assert_eq!(sent["reply_to"]["message_id"], 901);
        app.reset_draft_snapshot();
        app.exit_discussion(&worker);
        assert_eq!(app.store.active_chat, Some(1));
        assert!(app.active_thread.is_none());
        assert_eq!(app.draft, "频道草稿");
        let jump = commands
            .try_iter()
            .find_map(|command| match command {
                TdCommand::Request(value) if value["@type"] == "getChatHistory" => Some(value),
                _ => None,
            })
            .unwrap();
        assert_eq!(jump["from_message_id"], 2);
        assert!(
            !deliver(
                &mut app,
                &older,
                json!({"@type":"messages","messages":[comment(899,900)]})
            )
            .1
        );
        deliver(
            &mut app,
            &jump,
            json!({"@type":"messages","messages":[message(1,2)]}),
        );
        assert_eq!(app.selected_message, Some(2));
    }
}
