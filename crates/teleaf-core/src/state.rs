//! Shared session state and transitions. Hosts retain layout caches and input devices.
use crate::{
    CoreDelta as D, actions, animation, attachments,
    auth::AuthFlow,
    calendar, clipboard, completion, config,
    host::PlatformHost,
    instant_view, interaction, media, menu, notifications, operations, parity, proxy,
    quick_message, stickers,
    store::{self, Message, Store},
    sync,
    tdlib::{TdEvent, TdWorker},
    text,
};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    io,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::Instant,
};
pub const AUTO_ANIMATION_MAX_BYTES: u64 = 6 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InputMode {
    Off,
    Send,
    Reply(i64),
    Edit(i64),
    Search,
    React(i64),
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedDraft {
    pub quote: Option<String>,
    pub mode: InputMode,
    pub text: String,
    pub cursor: usize,
}

pub struct ReadingPosition {
    pub anchor: Option<(i64, usize)>,
    pub selected: Option<i64>,
}

#[derive(Default)]
pub struct QuickSwitcher {
    pub query: String,
    pub global_messages: bool,
    pub cursor: usize,
    pub selected: usize,
    pub scroll: usize,
}

pub const QUICK_REACTIONS: [&str; 8] = ["👍", "❤️", "😂", "😮", "😢", "🔥", "🎉", "👏"];

pub struct LinkPicker {
    pub items: Vec<store::LinkItem>,
    pub selected: usize,
}

pub struct InlinePicker {
    pub message: i64,
    pub selected: usize,
}

#[derive(Clone)]
pub struct ThreadView {
    pub source_chat: i64,
    pub post_id: i64,
    pub thread_id: i64,
    pub discussion_chat: Option<i64>,
    pub title: String,
}

pub struct CoreState {
    pub demo: bool,
    pub(crate) demo_drafts: bool,
    pub preference_dir: Option<std::path::PathBuf>,
    pub download_dir: Option<String>,
    pub parallel_downloads: u8,
    pub status: String,
    pub tdlib_path: Option<String>,
    pub tdlib_connected: bool,
    pub connection_label: String,
    pub notice: Option<String>,
    pub notice_error: bool,
    pub auth: AuthFlow,
    pub store: Store,
    pub sync: sync::Sync,
    pub parity: parity::Parity,
    pub proxy: proxy::ProxyState,
    pub language: crate::i18n::Lang,
    pub social: crate::social::SocialState,
    pub security: crate::security::SecurityState,
    pub accounts: crate::accounts::AccountManager,
    pub calls: crate::calls::CallAndStoryState,
    pub voice_recorder: crate::voice_record::VoiceRecorder,
    pub use_secret_chats: bool,
    pub diagnostics: crate::diagnostics::DiagnosticsState,
    pub link_picker: Option<LinkPicker>,
    pub inline_picker: Option<InlinePicker>,
    pub instant_view: Option<instant_view::Reader>,
    pub show_topics: bool,
    pub topic_cursor: usize,
    pub active_thread: Option<ThreadView>,
    pub selected_chat: Option<i64>,
    pub selected_message: Option<i64>,
    pub focus_messages: bool,
    pub preview_message: Option<i64>,
    pub(crate) shared_preview: bool,
    pub sticker_picker: bool,
    pub sticker_cursor: usize,
    pub sticker_panel: stickers::Panel,
    pub attachments: Option<attachments::Picker>,
    pub clipboard: clipboard::State,
    pub photo_worker_busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub photo_worker: Option<std::thread::JoinHandle<()>>,
    pub notifications: notifications::State,
    pub window_focused: bool,
    pub presence_deadline: Option<Instant>,
    pub show_help: bool,
    pub show_settings: bool,
    pub sidebar_hidden: bool,
    pub show_chat_info: bool,
    pub chat_info_modal: bool,
    pub quick_switcher: Option<QuickSwitcher>,
    pub collapsed_pin_chat: Option<i64>,
    pub multi_select: Vec<i64>,
    pub confirm_delete_many: bool,
    pub forward_many: bool,
    pub choice: Option<operations::Choice>,
    pub poll_creator: Option<operations::PollCreator>,
    pub forward: operations::Forward,
    pub silent_send: bool,
    pub action_menu: Option<usize>,
    pub menu_scope: menu::Scope,
    pub menu_generation: u64,
    pub message_check: Option<menu::Check>,
    pub(crate) text_check: Option<menu::Check>,
    pub quick_message: quick_message::State,
    pub timeline_anchor: Option<(i64, usize)>,
    pub quote_back: Option<ReadingPosition>,
    pub reveal_message: bool,
    pub pending_messages: usize,
    pub reveal_chat: bool,
    pub folder_cursor: usize,
    pub show_folders: bool,
    pub(crate) avatars: crate::avatars::Avatars,
    pub visible_media: Vec<i32>,
    pub visible_animations: Vec<(i32, u64, bool)>,
    pub preview_view: media::View,
    pub composer_focus: bool,
    pub draft_cursor: usize,
    pub reply_quote: Option<String>,
    pub completion: completion::State,
    pub drafts: VecDeque<(sync::DraftKey, SavedDraft)>,
    pub suspended_input: Option<(InputMode, String, usize)>,
    pub revealed_spoilers: std::collections::HashSet<i64>,
    pub revealed_media: std::collections::HashSet<i64>,
    pub search_query: String,
    pub show_search: bool,
    /// Hosts with a separate search-results list continue targeting timeline IDs.
    pub(crate) inline_search: bool,
    pub(crate) video_backend: animation::VideoBackend,
    pub confirm_delete: Option<i64>,
    pub delete_revoke: bool,
    pub delete_toggle: bool,
    pub forward_message: Option<i64>,
    pub requested_files: HashSet<i32>,
    pub active_downloads: HashSet<i32>,
    pub failed_files: HashSet<i32>,
    repaired_images: VecDeque<i32>,
    pub history_loading: bool,
    pub input_mode: InputMode,
    pub draft: String,
    pub update_count: u64,
    pub last_update: String,
    pub host: Arc<dyn PlatformHost>,
    pub timeline_generation: u64,
    pub folders_generation: u64,
    pub selection_generation: u64,
    pub overlay_generation: u64,
    pub preview_generation: u64,
    pub chat_generation: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreOverlay {
    Proxy,
    InstantView,
    InlinePicker,
    Choice,
    PollCreator,
    Contacts,
    FolderEditor,
    ScheduledMessages,
    StoryViewer,
    LinkPicker,
    Topics,
    QuickSwitcher,
    Settings,
    Help,
    Folders,
    Attachments,
    Stickers,
    ActionMenu,
    Forward,
    DeleteConfirm,
    Preview,
    ChatInfo,
}
impl CoreState {
    // The docked details pane is background content. On resize, an already
    // open dialog keeps priority over the newly floating details pane.
    pub fn active_overlay(&self) -> Option<CoreOverlay> {
        if self.choice.is_some() {
            Some(CoreOverlay::Choice)
        } else if self.poll_creator.is_some() {
            Some(CoreOverlay::PollCreator)
        } else if self.social.contacts_open {
            Some(CoreOverlay::Contacts)
        } else if self.social.folder_editor.is_some() {
            Some(CoreOverlay::FolderEditor)
        } else if self.security.scheduled_open {
            Some(CoreOverlay::ScheduledMessages)
        } else if self.calls.story_viewer.is_some() {
            Some(CoreOverlay::StoryViewer)
        } else if self.proxy.open {
            Some(CoreOverlay::Proxy)
        } else if self.instant_view.is_some() {
            Some(CoreOverlay::InstantView)
        } else if self.inline_picker.is_some() {
            Some(CoreOverlay::InlinePicker)
        } else if self.link_picker.is_some() {
            Some(CoreOverlay::LinkPicker)
        } else if self.show_topics {
            Some(CoreOverlay::Topics)
        } else if self.quick_switcher.is_some() {
            Some(CoreOverlay::QuickSwitcher)
        } else if self.show_settings {
            Some(CoreOverlay::Settings)
        } else if self.show_help {
            Some(CoreOverlay::Help)
        } else if self.show_folders {
            Some(CoreOverlay::Folders)
        } else if self.attachments.is_some() {
            Some(CoreOverlay::Attachments)
        } else if self.sticker_picker {
            Some(CoreOverlay::Stickers)
        } else if self.action_menu.is_some() {
            Some(CoreOverlay::ActionMenu)
        } else if self.forward_message.is_some() {
            Some(CoreOverlay::Forward)
        } else if self.confirm_delete.is_some() {
            Some(CoreOverlay::DeleteConfirm)
        } else if self.preview_message.is_some() {
            Some(CoreOverlay::Preview)
        } else if self.show_chat_info && self.chat_info_modal {
            Some(CoreOverlay::ChatInfo)
        } else {
            None
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Choose(usize),
    Poll,
    PollOption(i64, usize),
    PinMessage,
    UnpinMessage,
    CopyLink,
    Silent,
    AttachmentSpoiler,
    MoreGlobal,
    Complete(usize),
    ToggleCommandMenu,
    LoadMoreInlineResults,
    TriggerInlineBotButton,
    OpenPollCreator,
    OpenMenuWebApp,
    TranslateMessage,
    OpenScheduledMessages,
    BotToggle,
    BotSend(usize),
    SaveGif,
    StickerPack,
    ResetDownloads,
    ForwardCopy,
    ForwardStrip,
    AlbumForward,
    AlbumDelete,
    AlbumSave,
    AlbumExport,
    Saved,
    Archive,
    MarkUnread,
    MuteDuration,
    Join,
    Leave,
    Block,
    Logout,
    QrLogin,
    Write,
    Reply,
    Retry,
    QuoteBack,
    Edit,
    Forward,
    SaveMessage,
    Repeat,
    React,
    Delete,
    Photo,
    File,
    Stickers,
    Search,
    History,
    MoreChats,
    Copy,
    CopyCode(usize),
    Menu,
    ChatMenu,
    Submit,
    Confirm,
    Cancel,
    Bottom,
    OpenExternal,
    Preview,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    OpenLink,
    ApiSetup,
    Settings,
    Help,
    ToggleMouse,
    ToggleNotifications,
    CycleTheme,
    QuickSwitch,
    ChatInfo,
    ToggleSidebar,
    ToggleMute,
    TogglePin,
    DismissPinBanner,
    ToggleSpoiler,
    ToggleMediaSpoiler,
    RecoverDraft,
    ReviewFailed(usize),
    CopyFailed(usize),
    DiscardFailed(usize),
    DiscardRecovery,
    ToggleMultiSelect,
    MultiCopy,
    MultiForward,
    MultiDelete,
    MultiClear,
    OpenMessageLink,
    InlineButtons,
    OpenInstantViewBrowser,
    CloseInstantView,
    JumpToMessage,
    JumpToQuote,
    JumpToPinned,
    CommentThread,
    QuickReact(usize),
    CycleMediaFilter,
    CleanStorage,
    ConfirmStorage,
    CancelStorage,
    ProxySettings,
    ProxyAdd,
    ProxyImportEnv,
    ProxyToggle,
    ProxyPing,
    ProxyDelete,
    ProxyDisableAll,
    ProxySubmit,
    ProxyCancelForm,
    ProxyKindPrev,
    ProxyKindNext,
    SaveFileAs,
    PreviewPrev,
    PreviewNext,
    Topics,
    ExitTopic,
    ExitThread,
    NextField,
    NewLogin,
    Folders,
    ClearSearch,
    Back,
    AttachmentPhotos,
    AttachmentFiles,
    ClearMentions,
    AttachmentParent,
    PasteClipboard,
    StickerPrevious,
    StickerNext,
    StickerSearch,
    StickerFavorite,
}
impl CoreState {
    pub fn invalidate_timeline(&mut self) {
        self.timeline_generation = self.timeline_generation.wrapping_add(1);
    }
    pub fn clear_selection(&mut self) {
        self.selection_generation = self.selection_generation.wrapping_add(1);
    }
    pub fn invalidate_overlay(&mut self) {
        self.overlay_generation = self.overlay_generation.wrapping_add(1);
    }
    pub fn persist(&self, changes: config::Preferences) {
        if !self.demo
            && let Some(dir) = &self.preference_dir
        {
            let _ = changes.save(dir);
        }
    }

    pub fn new(auth: AuthFlow, host: Arc<dyn PlatformHost>) -> Self {
        Self {
            host,
            timeline_generation: 0,
            folders_generation: 0,
            selection_generation: 0,
            overlay_generation: 0,
            preview_generation: 0,
            chat_generation: 0,
            demo: false,
            demo_drafts: false,
            preference_dir: None,
            download_dir: None,
            parallel_downloads: 3,
            status: "正在连接 TDLib…".into(),
            tdlib_path: None,
            tdlib_connected: false,
            connection_label: "连接中".into(),
            notice: None,
            notice_error: false,
            auth,
            store: Store::default(),
            sync: sync::Sync::default(),
            parity: parity::Parity::default(),
            proxy: proxy::ProxyState::default(),
            language: crate::i18n::Lang::default(),
            social: crate::social::SocialState::default(),
            security: crate::security::SecurityState::new(),
            accounts: crate::accounts::AccountManager::default(),
            calls: crate::calls::CallAndStoryState::default(),
            voice_recorder: crate::voice_record::VoiceRecorder::default(),
            use_secret_chats: false,
            diagnostics: crate::diagnostics::DiagnosticsState::default(),
            link_picker: None,
            inline_picker: None,
            instant_view: None,
            show_topics: false,
            topic_cursor: 0,
            active_thread: None,
            selected_chat: None,
            selected_message: None,
            focus_messages: false,
            preview_message: None,
            shared_preview: false,
            sticker_picker: false,
            sticker_cursor: 0,
            sticker_panel: stickers::Panel::default(),
            attachments: None,
            clipboard: clipboard::State::default(),
            photo_worker_busy: Default::default(),
            photo_worker: None,
            notifications: notifications::State::default(),
            window_focused: true,
            presence_deadline: None,
            show_help: false,
            show_settings: false,
            sidebar_hidden: false,
            show_chat_info: false,
            chat_info_modal: true,
            quick_switcher: None,
            collapsed_pin_chat: None,
            multi_select: Vec::new(),
            confirm_delete_many: false,
            forward_many: false,
            choice: None,
            poll_creator: None,
            forward: Default::default(),
            silent_send: false,
            action_menu: None,
            menu_scope: menu::Scope::default(),
            menu_generation: 0,
            message_check: None,
            text_check: None,
            quick_message: quick_message::State::default(),
            timeline_anchor: None,
            quote_back: None,
            reveal_message: false,
            pending_messages: 0,
            reveal_chat: true,
            folder_cursor: 0,
            show_folders: false,
            avatars: Default::default(),
            visible_media: Vec::new(),
            visible_animations: Vec::new(),
            preview_view: media::View::default(),
            composer_focus: true,
            draft_cursor: usize::MAX,
            reply_quote: None,
            completion: Default::default(),
            drafts: VecDeque::new(),
            suspended_input: None,
            revealed_spoilers: Default::default(),
            revealed_media: Default::default(),
            search_query: String::new(),
            show_search: false,
            inline_search: false,
            video_backend: animation::VideoBackend::Terminal,
            confirm_delete: None,
            delete_revoke: true,
            delete_toggle: false,
            forward_message: None,
            requested_files: HashSet::new(),
            active_downloads: HashSet::new(),
            failed_files: HashSet::new(),
            repaired_images: VecDeque::new(),
            history_loading: false,
            input_mode: InputMode::Off,
            draft: String::new(),
            update_count: 0,
            last_update: "尚无更新".into(),
        }
    }

    pub fn sync_notification_view(&mut self) {
        let viewed = if self.window_focused
            && self.focus_messages
            && !self.show_search
            && !self.has_overlay()
            && self.auth.state == "authorizationStateReady"
        {
            self.store.active_chat
        } else {
            None
        };
        self.notifications.set_viewed(viewed);
    }

    pub fn observe_auto_download(&mut self, file: &Value) -> bool {
        let Some(id) = file["id"].as_i64().and_then(|v| i32::try_from(v).ok()) else {
            return false;
        };
        let local = &file["local"];
        if local["is_downloading_completed"] == true {
            self.active_downloads.remove(&id);
            return self.requested_files.remove(&id) | self.failed_files.remove(&id);
        }
        if !self.requested_files.contains(&id) {
            return false;
        }
        // Only treat a download as stopped after it actually became active, or
        // when TDLib reports the file cannot be downloaded. Queued downloads
        // commonly report is_downloading_active == false before starting.
        let stopped =
            local["is_downloading_active"] == false && self.active_downloads.contains(&id);
        if stopped || local["can_be_downloaded"] == false {
            self.active_downloads.remove(&id);
            self.requested_files.remove(&id);
            self.mark_file_failed(id);
            return true;
        }
        if local["is_downloading_active"] == true {
            self.active_downloads.insert(id);
        }
        false
    }
    pub fn apply(&mut self, event: TdEvent) -> (Option<Value>, bool) {
        match event {
            TdEvent::Connected { version, path } => {
                self.status = format!("TDLib {version} 已连接");
                self.tdlib_path = Some(path.display().to_string());
                self.tdlib_connected = true;
                (None, true)
            }
            TdEvent::Error(message) => {
                if self.tdlib_connected {
                    // A malformed update does not terminate an established worker.
                    self.notice = Some(message);
                    self.notice_error = true;
                } else {
                    self.status = message;
                    self.fail_instant_view();
                }
                (None, true)
            }
            TdEvent::Update(value) => {
                self.clipboard.observe_upload(&value);
                if let Some(result) = stickers::pack_response(self, &value) {
                    return result;
                }
                if let Some(result) = quick_message::receive(self, &value) {
                    return result;
                }
                quick_message::observe(self, &value);
                if let Some(changed) = menu::receive(self, &value) {
                    return (None, changed);
                }
                if value["chat_id"].as_i64() == self.store.active_chat
                    && matches!(
                        value["@type"].as_str(),
                        Some(
                            "updateChatPermissions"
                                | "updateChatHasProtectedContent"
                                | "updateChatIsProtectedContent"
                                | "updateDeleteMessages"
                                | "updateMessageContent"
                        )
                    )
                {
                    self.cancel_checked_copy();
                    // A batch confirmation is only valid for the exact set
                    // whose permissions we checked, not a later edit/delete.
                    let removed =
                        value["@type"] == "updateDeleteMessages" && value["from_cache"] != true;
                    let before = self.multi_select.len();
                    if removed && let Some(ids) = value["message_ids"].as_array() {
                        self.multi_select
                            .retain(|id| !ids.iter().any(|v| v.as_i64() == Some(*id)));
                    }
                    let stale = match value["@type"].as_str() {
                        Some("updateDeleteMessages") => self.multi_select.len() != before,
                        Some("updateMessageContent") => value["message_id"]
                            .as_i64()
                            .is_some_and(|id| self.multi_select.contains(&id)),
                        _ => true,
                    };
                    if stale && (self.forward_many || self.confirm_delete_many) {
                        self.close_overlays();
                        self.notice = Some("所选消息或权限已变更，请重新确认".into());
                    }
                }
                let mut menu_changed = menu::invalidate(self, &value);
                if let Some((request, changed)) = self.receive_proxy(&value) {
                    return (request, changed || menu_changed);
                }
                if let Some(changed) = self.receive_parity(&value) {
                    return (None, changed || menu_changed);
                }
                if let Some((request, changed)) = self.receive_completion(&value) {
                    return (request, changed || menu_changed);
                }
                if let Some((request, changed)) = self.receive_social(&value) {
                    return (request, changed || menu_changed);
                }
                if let Some((request, changed)) = self.receive_security(&value) {
                    return (request, changed || menu_changed);
                }
                if let Some((request, changed)) = self.receive_stories(&value) {
                    return (request, changed || menu_changed);
                }
                if self.observe_call_update(&value) {
                    return (None, true);
                }
                if let Some((request, changed)) = self.receive_sync(&value) {
                    return (request, changed || menu_changed);
                }
                if value["@extra"] == "lightweight-option" {
                    return (None, false);
                }
                let was_ready = self.auth.state == "authorizationStateReady";
                self.update_count += 1;
                self.last_update = value
                    .get("@type")
                    .and_then(|kind| kind.as_str())
                    .unwrap_or("未知事件")
                    .to_owned();
                self.sync_notification_view();
                self.notifications.update(
                    &value,
                    &self.store,
                    self.auth.state == "authorizationStateReady" && !self.demo,
                );
                if self.last_update == "updateConnectionState" {
                    let connection = value.pointer("/state/@type").and_then(Value::as_str);
                    let now = Instant::now();
                    self.proxy_connection_state(connection.unwrap_or_default(), now);
                    self.sync_connection_changed(connection == Some("connectionStateReady"), now);
                    if connection == Some("connectionStateReady") {
                        self.failed_files.clear();
                    }
                    self.connection_label = match connection {
                        Some("connectionStateReady") => "在线",
                        Some("connectionStateUpdating") => "同步中",
                        Some("connectionStateWaitingForNetwork") => "等待网络",
                        Some("connectionStateConnectingToProxy") => "连接代理",
                        _ => "连接中",
                    }
                    .into();
                    return (None, true);
                }
                if matches!(self.last_update.as_str(), "updateFile" | "file" | "error")
                    && self.avatars.observe(&value)
                {
                    return (None, false);
                }
                let media_changed = match self.last_update.as_str() {
                    "updateFile" => {
                        self.observe_large_file(&value["file"])
                            | self.observe_auto_download(&value["file"])
                            | self.observe_story_file(&value)
                    }
                    "file" => self.observe_auto_download(&value) | self.observe_story_file(&value),
                    _ => false,
                };
                if self.last_update == "error" && value["@extra"].as_str() == Some("sender-name") {
                    // Keep the ID fallback when metadata is unavailable; don't interrupt login.
                    return (None, false);
                }
                if self.last_update == "error"
                    && let Some(id) = value["@extra"]
                        .as_str()
                        .and_then(|extra| extra.strip_prefix("download:"))
                        .and_then(|id| id.parse::<i32>().ok())
                {
                    self.active_downloads.remove(&id);
                    self.requested_files.remove(&id);
                    self.mark_file_failed(id);
                    return (None, true);
                }
                if matches!(
                    self.last_update.as_str(),
                    "messages"
                        | "foundChatMessages"
                        | "updatePoll"
                        | "updateMessageContent"
                        | "updateMessageEdited"
                        | "updateMessageSendFailed"
                        | "updateNewMessage"
                        | "updateMessageSendSucceeded"
                        | "updateDeleteMessages"
                        | "updateMessageInteractionInfo"
                ) {
                    self.invalidate_timeline();
                }
                if self.last_update == "updateNewMessage"
                    && self.timeline_anchor.is_some()
                    && !self.show_search
                    && self.store.message_in_window(&value["message"])
                {
                    self.pending_messages = self.pending_messages.saturating_add(1);
                }
                if matches!(
                    self.last_update.as_str(),
                    "updateMessageContent"
                        | "updateDeleteMessages"
                        | "updateMessageSendSucceeded"
                        | "foundChatMessages"
                ) {
                    self.clear_selection();
                }
                // Revealing an old version must not reveal a sender's subsequent edit.
                if self.last_update == "updateMessageContent"
                    && value["chat_id"].as_i64() == self.store.active_chat
                    && let Some(id) = value["message_id"].as_i64()
                {
                    self.revealed_spoilers.remove(&id);
                    self.revealed_media.remove(&id);
                    if self.preview_message == Some(id)
                        && value["new_content"]["has_spoiler"] == true
                    {
                        self.close_preview();
                    }
                }
                let previous_list = self.store.selected_list;
                if matches!(
                    self.last_update.as_str(),
                    "updateMessageSendSucceeded" | "updateMessageSendFailed"
                ) && value["message"]["chat_id"].as_i64() == self.store.active_chat
                    && let (Some(old), Some(new)) = (
                        value["old_message_id"].as_i64(),
                        value["message"]["id"].as_i64(),
                    )
                {
                    if self.selected_message == Some(old) {
                        self.selected_message = Some(new);
                    }
                    if self.preview_message == Some(old) {
                        self.preview_message = Some(new);
                    }
                    if let Some((id, offset)) = self.timeline_anchor
                        && id == old
                    {
                        self.timeline_anchor = Some((new, offset));
                    }
                }
                let deleted_preview = self.last_update == "updateDeleteMessages"
                    && value["from_cache"] != true
                    && value["chat_id"].as_i64() == self.store.active_chat
                    && self.preview_message.is_some_and(|id| {
                        value["message_ids"]
                            .as_array()
                            .is_some_and(|ids| ids.iter().any(|item| item.as_i64() == Some(id)))
                    });
                if deleted_preview {
                    self.close_preview();
                }
                let store_changed = self.store.apply(&value) || media_changed || deleted_preview;
                if store_changed
                    && self.shared_preview
                    && !self.preview_messages().iter().any(|m| {
                        Some(m.id) == self.preview_message
                            && !self.media_hidden(m)
                            && m.media
                                .as_ref()
                                .is_some_and(|f| f.kind == store::MediaKind::Photo)
                    })
                {
                    self.close_preview();
                }
                if self.last_update == "updateNewMessage"
                    && self.store.message_in_window(&value["message"])
                    && value["message"]["reply_markup"]["@type"] == "replyMarkupForceReply"
                {
                    self.focus_force_reply();
                }
                if self.last_update == "updateFile"
                    && let Some(id) = value["file"]["id"].as_i64()
                    && self.large_file_pending(id as i32)
                    && !self.download_queued(id as i32)
                    && !self.cancelling_large_file(id as i32)
                {
                    self.store.set_downloading(id as i32, true);
                }
                let list_request = self.hydrate_positioned_chat(&value);
                let unread_request = if self.last_update == "messages"
                    && value["@extra"]
                        .as_str()
                        .is_some_and(|extra| extra.starts_with("history:"))
                {
                    self.locate_first_unread()
                } else {
                    None
                };
                stickers::on_response(self, &value);
                if self.last_update == "updateChatFolders" {
                    self.folders_generation = self.folders_generation.wrapping_add(1);
                    if previous_list != self.store.selected_list {
                        self.reveal_chat = true;
                    }
                }
                if self.selected_chat.is_none()
                    || (self.selected_chat != self.store.active_chat
                        && !self
                            .store
                            .chat_ids()
                            .any(|id| Some(id) == self.selected_chat))
                {
                    self.selected_chat = self.filtered_chats().first().copied();
                }
                if self.selected_message.is_none()
                    || !self
                        .active_messages()
                        .iter()
                        .any(|message| Some(message.id) == self.selected_message)
                {
                    self.selected_message = self.active_messages().last().map(|message| message.id);
                }
                menu_changed |= menu::close_stale(self);
                let auth_request = self.auth.on_update(&value);
                let logging_out = self.auth.state == "authorizationStateLoggingOut";
                if was_ready && self.auth.state != "authorizationStateReady" {
                    self.clipboard.clear_sent();
                    self.reset_downloads();
                    self.reset_history_sync();
                    self.close_recovery(logging_out);
                } else if logging_out {
                    self.close_recovery(true);
                }
                if value["@extra"].as_str() == Some("refresh-favorites") {
                    return (
                        Some(json!({"@type":"getFavoriteStickers","@extra":"favorite-stickers"})),
                        true,
                    );
                }
                if value["@extra"].as_str() == Some("refresh-saved-animations") {
                    return (Some(actions::saved_animations()), true);
                }
                if self.sticker_picker {
                    let request = match self.last_update.as_str() {
                        "updateFavoriteStickers" => Some(
                            json!({"@type":"getFavoriteStickers","@extra":"favorite-stickers"}),
                        ),
                        "updateSavedAnimations" => Some(actions::saved_animations()),
                        "updateRecentStickers" if value["is_attached"] != true => {
                            Some(actions::recent_stickers())
                        }
                        "updateInstalledStickerSets"
                            if value.pointer("/sticker_type/@type").and_then(Value::as_str)
                                == Some("stickerTypeRegular") =>
                        {
                            Some(
                                json!({"@type":"getInstalledStickerSets","sticker_type":{"@type":"stickerTypeRegular"},"@extra":"installed-sticker-sets"}),
                            )
                        }
                        _ => None,
                    };
                    if request.is_some() {
                        return (request, true);
                    }
                }
                let auth_changed = matches!(
                    self.last_update.as_str(),
                    "updateAuthorizationState" | "error"
                );
                if self.auth.state == "authorizationStateReady"
                    && self.last_update == "updateAuthorizationState"
                {
                    return (Some(actions::load_chats()), true);
                }
                (
                    unread_request.or(list_request).or(auth_request),
                    !was_ready || store_changed || auth_changed || menu_changed,
                )
            }
        }
    }

    pub fn move_selected(&mut self, delta: isize) {
        let ids = self.filtered_chats();
        if ids.is_empty() {
            return;
        }
        let current = self
            .selected_chat
            .and_then(|id| ids.iter().position(|candidate| *candidate == id))
            .unwrap_or(0);
        let next = current.saturating_add_signed(delta).min(ids.len() - 1);
        self.selected_chat = Some(ids[next]);
        self.reveal_chat = true;
    }

    pub fn has_overlay(&self) -> bool {
        self.active_overlay().is_some()
    }

    pub fn dismiss_overlay(&mut self) {
        if self.active_overlay() == Some(CoreOverlay::Preview) && self.shared_preview {
            self.close_preview();
        } else if self.active_overlay() == Some(CoreOverlay::Proxy) && self.show_settings {
            self.proxy.open = false;
            self.proxy.form = None;
            self.invalidate_overlay();
        } else {
            self.close_overlays();
        }
    }

    pub fn finish_photo_worker(&mut self) {
        self.attachments = None;
        if let Some(worker) = self.photo_worker.take() {
            let _ = worker.join();
        }
    }

    pub fn close_overlays(&mut self) {
        self.sticker_panel.preview_request = None;
        if self.sticker_pack().is_some() {
            self.preview_generation = self.preview_generation.wrapping_add(1);
        }
        self.choice = None;
        self.poll_creator = None;
        self.social.contacts_open = false;
        self.social.folder_editor = None;
        self.security.scheduled_open = false;
        self.calls.story_viewer = None;
        if self.forward.album {
            self.multi_select.clear()
        }
        self.forward = Default::default();
        self.clipboard.cancel();
        self.quick_message.cancel_preparation();
        if self.sticker_picker {
            stickers::close(self);
        }
        if let Some(check) = &mut self.message_check {
            check.cancel_pending();
        }
        self.invalidate_overlay();
        self.proxy.open = false;
        self.proxy.form = None;
        self.link_picker = None;
        self.inline_picker = None;
        self.instant_view = None;
        self.show_topics = false;
        self.show_folders = false;
        self.show_help = false;
        self.show_settings = false;
        self.close_quick_switcher();
        self.cancel_batch();
        self.reset_storage_view();
        if self.chat_info_modal {
            self.show_chat_info = false;
        }
        self.action_menu = None;
        self.sticker_picker = false;
        if self.attachments.take().is_some() {
            self.preview_generation = self.preview_generation.wrapping_add(1);
        }
        self.confirm_delete = None;
        self.confirm_delete_many = false;
        if self.forward_message.take().is_some() {
            self.forward_many = false;
            self.selected_chat = self.store.active_chat;
            self.reveal_chat = true;
        }
        self.close_preview();
    }

    pub fn toggle_multi_select_message(&mut self, id: i64) {
        self.cancel_checked_copy();
        if let Some(pos) = self
            .multi_select
            .iter()
            .position(|existing| *existing == id)
        {
            self.multi_select.remove(pos);
        } else if self.multi_select.len() < 100 {
            self.multi_select.push(id);
        }
    }

    pub fn draft_source(&self) -> Option<(InputMode, &str, usize)> {
        let (mode, text, cursor) = match &self.suspended_input {
            Some((mode, text, cursor)) => (*mode, text.as_str(), *cursor),
            // Esc parks a Send draft in place, keeping the editor unfocused.
            None if self.input_mode == InputMode::Off && !self.draft.is_empty() => {
                (InputMode::Send, self.draft.as_str(), self.draft_cursor)
            }
            None => (self.input_mode, self.draft.as_str(), self.draft_cursor),
        };
        matches!(mode, InputMode::Send | InputMode::Reply(_)).then_some((mode, text, cursor))
    }

    pub fn local_draft_preview(&self, chat_id: i64) -> Option<&str> {
        if self.store.active_chat == Some(chat_id) && self.store.message_scope.is_none() {
            return self
                .draft_source()
                .map(|(_, text, _)| text)
                .filter(|text| !text.is_empty());
        }
        self.drafts
            .iter()
            .find(|(key, saved)| *key == (chat_id, None) && !saved.text.is_empty())
            .map(|(_, saved)| saved.text.as_str())
    }

    pub fn draft_snippet(&self, chat_id: i64) -> Option<String> {
        if let Some(text) = self.local_draft_preview(chat_id) {
            // Even incomplete spoiler markup should stay out of the sidebar.
            return Some(if text.contains("||") {
                "[含剧透的草稿]".into()
            } else {
                text.chars().take(160).collect()
            });
        }
        let preview = &self.store.chat(chat_id)?.draft_preview;
        (!preview.is_empty()).then(|| preview.clone())
    }

    pub fn open_selected(&mut self) -> Vec<Value> {
        let Some(id) = self.selected_chat else {
            return Vec::new();
        };
        let previous = self.store.active_chat;
        if previous == Some(id)
            && self.active_thread.is_none()
            && self.store.message_scope.is_none()
        {
            self.focus_messages = true;
            return Vec::new();
        }
        self.clear_selection();
        let mut requests: Vec<_> = self.flush_draft(Instant::now(), true).into_iter().collect();
        self.save_draft();
        self.revealed_spoilers.clear();
        self.revealed_media.clear();
        self.clipboard.cancel();
        if previous == Some(id) {
            self.store.set_message_scope(None);
        } else {
            self.store.open(id);
        }
        self.cancel_batch();
        self.clear_reactions();
        self.parity.filter = parity::MediaFilter::All;
        self.quick_message.cancel_preparation();
        self.message_check = None;
        self.restore_draft(id);
        self.selected_message = None;
        self.close_preview();
        self.chat_generation = self.chat_generation.wrapping_add(1);
        self.failed_files.clear();
        self.repaired_images.clear();
        self.clear_message_search();
        self.show_topics = false;
        self.active_thread = None;
        self.reset_chat_requests();
        self.link_picker = None;
        self.inline_picker = None;
        self.instant_view = None;
        self.multi_select.clear();
        self.confirm_delete_many = false;
        self.forward_many = false;
        self.focus_messages = true;
        self.timeline_anchor = None;
        self.quote_back = None;
        self.pending_messages = 0;
        self.visible_media.clear();
        self.invalidate_timeline();
        if let Some(previous) = previous
            && previous != id
        {
            requests
                .push(json!({"@type": "closeChat", "chat_id": previous, "@extra":"close-session"}));
        }
        self.sync_open(id, &mut requests);
        requests
    }

    pub fn save_draft(&mut self) {
        if let Some(id) = self.store.active_chat {
            let key = (id, self.store.message_scope);
            self.drafts.retain(|(k, _)| *k != key);
            if let Some((mode, text, cursor)) = self.draft_source()
                && (!text.is_empty() || matches!(mode, InputMode::Reply(_)))
            {
                let saved = SavedDraft {
                    quote: self.reply_quote.clone(),
                    mode,
                    text: text.to_owned(),
                    cursor,
                };
                self.cache_draft(key, saved);
            }
        }
        self.suspended_input = None;
        self.draft.clear();
        self.reply_quote = None;
        self.clear_completion_chat();
        self.social.clear_group_scope();
        self.security.clear_chat_scope();
        self.voice_recorder.cancel();
        self.input_mode = InputMode::Off;
        self.composer_focus = false;
        self.draft_cursor = usize::MAX;
    }

    pub(crate) fn cache_draft(&mut self, key: sync::DraftKey, saved: SavedDraft) {
        self.drafts.push_back((key, saved));
        while self.drafts.len() > 16
            || self
                .drafts
                .iter()
                .map(|(_, saved)| saved.text.len() + saved.quote.as_ref().map_or(0, String::len))
                .sum::<usize>()
                > 524288
        {
            let (index, rank) = self
                .drafts
                .iter()
                .enumerate()
                .map(|(i, (k, _))| (i, self.draft_retention(*k)))
                .min_by_key(|&(_, rank)| rank)
                .expect("over-budget draft cache");
            let (evicted, _) = self.drafts.remove(index).expect("draft index");
            self.forget_draft_write(evicted);
            if rank != 0 {
                self.notice_error = true;
                self.notice = Some("草稿缓存已满，已移除一份未确认同步的本地草稿".into());
            }
        }
    }

    pub fn restore_draft(&mut self, id: i64) {
        let key = (id, self.store.message_scope);
        if let Some(index) = self.drafts.iter().position(|(k, _)| *k == key) {
            let (_, saved) = self.drafts.remove(index).expect("draft");
            self.input_mode = saved.mode;
            self.reply_quote = saved.quote;
            self.draft = saved.text;
            self.draft_cursor = saved.cursor;
        }
        self.composer_focus = self.input_mode != InputMode::Off;
    }

    pub fn active_messages(&self) -> &[Message] {
        if self.show_search && !self.inline_search {
            &self.store.search_results
        } else {
            &self.store.messages
        }
    }

    pub fn selected_message(&self) -> Option<&Message> {
        let selected = self.selected_message?;
        self.active_messages()
            .iter()
            .find(|message| message.id == selected)
    }

    pub fn cancel_message_preparation(&mut self) {
        self.quick_message.cancel_preparation();
        if let Some(check) = &mut self.message_check {
            check.cancel_pending();
        }
    }
    pub fn move_message(&mut self, delta: isize) {
        self.cancel_message_preparation();
        self.reveal_message = true;
        let messages = self.active_messages();
        if messages.is_empty() {
            return;
        }
        let Some(mut current) = self
            .selected_message
            .and_then(|id| messages.iter().position(|message| message.id == id))
        else {
            let last = store::album_range(messages, messages.len() - 1).start;
            self.selected_message = Some(messages[last].id);
            return;
        };
        for _ in 0..delta.unsigned_abs() {
            let group = store::album_range(messages, current);
            current = if delta < 0 && group.start > 0 {
                store::album_range(messages, group.start - 1).start
            } else if delta > 0 && group.end < messages.len() {
                group.end
            } else {
                break;
            };
        }
        self.selected_message = Some(messages[current].id);
    }

    pub fn selected_album(&self) -> Option<std::ops::Range<usize>> {
        let messages = self.active_messages();
        let index = messages
            .iter()
            .position(|message| Some(message.id) == self.selected_message)?;
        let range = store::album_range(messages, index);
        (range.len() > 1).then_some(range)
    }

    pub fn step_album(&mut self, delta: isize) {
        self.cancel_message_preparation();
        let Some(group) = self.selected_album() else {
            return;
        };
        let messages = &self.active_messages()[group];
        let current = messages
            .iter()
            .position(|message| Some(message.id) == self.selected_message)
            .unwrap();
        let next = current.saturating_add_signed(delta).min(messages.len() - 1);
        self.selected_message = Some(messages[next].id);
        self.clear_selection();
        self.reveal_message = true;
    }

    pub fn submit_input(&mut self) -> Option<Value> {
        let chat_id = self.store.active_chat?;
        let text: String = if self.input_mode == InputMode::Search {
            self.draft.trim().chars().take(256).collect()
        } else {
            self.draft.trim().to_owned()
        };
        let caption = if let InputMode::Edit(id) = self.input_mode {
            self.active_messages()
                .iter()
                .find(|m| m.id == id && m.info.caption_start.is_some())
                .map(|m| m.info.caption_above)
        } else {
            None
        };
        if text.is_empty()
            && caption.is_none()
            && !(self.input_mode == InputMode::Search
                && self.parity.filter != parity::MediaFilter::All)
        {
            return None;
        }
        if self
            .active_thread
            .as_ref()
            .is_some_and(|thread| thread.discussion_chat.is_none() || thread.thread_id <= 0)
        {
            return None;
        }
        let mut request = match self.input_mode {
            InputMode::Off => return None,
            InputMode::Send => actions::send_text(chat_id, text, None, None),
            InputMode::Reply(message_id) => {
                actions::send_text(chat_id, text, Some(message_id), self.reply_quote.as_deref())
            }
            InputMode::Edit(message_id) => {
                if let Some(above) = caption {
                    actions::edit_caption(chat_id, message_id, &text, above)
                } else {
                    actions::edit_text(chat_id, message_id, text)
                }
            }
            InputMode::Search => {
                let mut request = actions::search(chat_id, text);
                request["filter"] = json!({"@type":self.parity.filter.tdlib_type()});
                request
            }
            InputMode::React(message_id) => actions::react(chat_id, message_id, text),
        };
        self.scope_outgoing_request(&mut request);
        Some(request)
    }

    pub fn load_older(&mut self) -> Option<Value> {
        if self.store.history_exhausted || self.history_loading {
            return None;
        }
        let chat = self.store.active_chat?;
        let from = self.store.oldest_message_id()?;
        Some(if self.store.message_scope.is_some() {
            self.scoped_history_request(chat, from)
        } else {
            self.history_request(chat, from)
        })
    }

    pub fn set_window_focus(&mut self, focused: bool, now: Instant) -> bool {
        if self.window_focused != focused {
            self.history_focus(focused, now);
            if focused {
                self.restart_viewport_stability(now);
            }
        }
        self.window_focused = focused;
        self.sync_notification_view();
        if !focused {
            return false;
        }
        self.preview_message
            .and_then(|id| {
                self.preview_messages()
                    .iter()
                    .find(|message| message.id == id)
            })
            .and_then(|message| message.media.as_ref())
            .is_some_and(|media| media.kind == store::MediaKind::Animation)
            || (self.sticker_grid_open()
                && self
                    .sticker_items()
                    .get(self.sticker_cursor)
                    .is_some_and(|item| item.preview.kind == store::MediaKind::Animation))
            || (!self.has_overlay()
                && self.active_messages().iter().any(|message| {
                    message
                        .media
                        .as_ref()
                        .is_some_and(|media| media.kind == store::MediaKind::Animation)
                }))
    }

    pub fn close_preview(&mut self) {
        self.shared_preview = false;
        if self.preview_message.take().is_some() {
            self.preview_generation = self.preview_generation.wrapping_add(1);
        }
    }

    pub fn media_hidden(&self, message: &Message) -> bool {
        message.info.extras().media_spoiler && !self.revealed_media.contains(&message.id)
    }

    /// Revalidate the original attachment, not just the row ID: a sender can
    /// replace the file while a native player still owns the previous one.
    pub fn playback_path(
        &self,
        chat: i64,
        id: i64,
        file: i32,
        kind: store::MediaKind,
    ) -> Option<&str> {
        if self.store.active_chat != Some(chat) || !self.window_focused || file <= 0 {
            return None;
        }
        let message = self.store.messages.iter().find(|m| m.id == id)?;
        let media = message.media.as_ref()?;
        if self.media_hidden(message) || media.kind != kind {
            return None;
        }
        let (current, path) = media.detail_file();
        path.filter(|p| current == file && std::path::Path::new(p).is_absolute())
    }

    pub fn protected_chat(&self) -> bool {
        self.store
            .active_chat
            .and_then(|id| self.store.chat(id))
            .is_some_and(|chat| chat.has_protected_content)
    }

    // Process only failures from the current decoder epoch. A replacement
    // with the same file ID must not inherit a failure for an older path.
    pub fn recover_missing_image(&mut self, worker: &TdWorker, id: i32, path: &str) -> bool {
        if self.missing_image(id, path) {
            self.service_downloads(worker);
            return true;
        }
        self.active_messages().iter().any(|m| {
            m.media.as_ref().is_some_and(|f| {
                (f.file_id == id && f.path.as_deref() != Some(path))
                    || (f.detail_file().0 == id && f.detail_file().1 != Some(path))
            })
        })
    }

    /// A successful upload or history response may point at a file since
    /// evicted from disk. A late decode must never invalidate a newer path.
    /// Clear the stale location only; normal visibility, spoiler and queue
    /// checks decide whether to request the file again.
    fn missing_image(&mut self, id: i32, path: &str) -> bool {
        if id <= 0 {
            return false;
        }
        let mut changed = false;
        for message in self
            .store
            .messages
            .iter_mut()
            .chain(&mut self.store.search_results)
        {
            if !matches!(message.info.sending, store::Sending::Sent) {
                continue;
            }
            let Some(media) = &mut message.media else {
                continue;
            };
            if media.file_id == id && media.path.as_deref() == Some(path) {
                media.path = None;
                changed = true;
            }
            if let Some(detail) = &mut media.detail
                && detail.file_id == id
                && detail.path.as_deref() == Some(path)
            {
                detail.path = None;
                changed = true;
            }
        }
        if !changed {
            return false;
        }
        // If TDLib reports the same missing file as complete again, stop.
        // The viewer's Retry button explicitly grants another attempt.
        if self.repaired_images.contains(&id) {
            self.mark_file_failed(id);
        } else {
            if self.repaired_images.len() >= 128 {
                self.repaired_images.pop_front();
            }
            self.repaired_images.push_back(id);
        }
        true
    }

    /// Viewer navigation must not replace the timeline selection or its anchor.
    pub fn preview_messages(&self) -> &[Message] {
        if self.shared_preview {
            &self.store.search_results
        } else {
            self.active_messages()
        }
    }

    /// Never hand a hidden attachment or a mismatched (thumbnail id, detail path)
    /// pair to a view, even when the original has already been downloaded.
    pub fn shared_photo_source<'a>(&self, message: &'a Message) -> Option<(i32, &'a str)> {
        let media = message.media.as_ref()?;
        if self.media_hidden(message) || media.kind != store::MediaKind::Photo {
            return None;
        }
        let (file, path) = if media.path.is_some() {
            (media.file_id, media.path.as_deref())
        } else {
            media.detail_file()
        };
        Some((file, path?)).filter(|(id, _)| *id > 0)
    }

    pub(crate) fn open_shared_photo(&mut self, id: i64) -> Option<Value> {
        if !self.show_search
            || !self.inline_search
            || self.parity.filter != crate::parity::MediaFilter::Photo
        {
            return None;
        }
        let message = self.store.search_results.iter().find(|m| m.id == id)?;
        if message.media.as_ref()?.kind != store::MediaKind::Photo {
            return None;
        }
        if self.media_hidden(message) {
            if self.revealed_media.len() >= 128 {
                self.revealed_media.clear();
            }
            self.revealed_media.insert(id);
            return None;
        }
        self.preview_from(id, true)
    }

    pub fn preview_selected(&mut self) -> Option<Value> {
        self.preview_from(self.selected_message?, false)
    }

    fn preview_from(&mut self, id: i64, shared: bool) -> Option<Value> {
        let messages = if shared {
            &self.store.search_results[..]
        } else {
            self.active_messages()
        };
        let message = messages.iter().find(|m| m.id == id)?;
        if self.media_hidden(message) {
            return None;
        }
        let media = message.media.as_ref()?;
        let (file_id, path) = media.detail_file();
        let missing = path.is_none();
        if self.preview_message != Some(id) || shared != self.shared_preview {
            self.close_preview();
        }
        self.shared_preview = shared;
        self.preview_message = Some(id);
        self.clear_selection();
        self.preview_view = media::View::default();
        if missing {
            self.repaired_images.retain(|id| *id != file_id);
            self.failed_files.remove(&file_id);
            if self.requested_files.len() >= 4 || !self.requested_files.insert(file_id) {
                return None;
            }
            return Some(actions::download(file_id));
        }
        None
    }

    pub(crate) fn submit_preview_download(&mut self, worker: &TdWorker, request: Value) {
        let file = request["file_id"].as_i64().unwrap_or_default() as i32;
        if !send_request(self, worker, request) {
            self.requested_files.remove(&file);
            self.mark_file_failed(file);
        }
    }

    pub fn pending_preview_download(&mut self) -> Option<Value> {
        let message = self.preview_message?;
        let media = self
            .preview_messages()
            .iter()
            .find(|item| item.id == message && !self.media_hidden(item))?
            .media
            .as_ref()?;
        if !media.kind.is_inline_image() {
            return None;
        }
        let (id, path) = media.detail_file();
        if id > 0
            && path.is_none()
            && self.requested_files.len() < 4
            && !self.failed_files.contains(&id)
            && self.requested_files.insert(id)
        {
            Some(actions::download(id))
        } else {
            None
        }
    }

    pub fn visible_media_download(&mut self) -> Option<Value> {
        if self.requested_files.len() >= 4 {
            return None;
        }
        let id =
            self.visible_media
                .iter()
                .copied()
                .find(|id| {
                    *id > 0
                        && !self.requested_files.contains(id)
                        && !self.failed_files.contains(id)
                        && self.active_messages().iter().any(|message| {
                            !self.media_hidden(message)
                                && message.media.as_ref().is_some_and(|media| {
                                    media.file_id == *id && media.path.is_none()
                                })
                        })
                })
                .or_else(|| {
                    if self.has_overlay() || !self.window_focused {
                        return None;
                    }
                    self.visible_animations
                        .iter()
                        .copied()
                        .find(|(id, size, builtin_animation)| {
                            *id > 0
                                && *size <= AUTO_ANIMATION_MAX_BYTES
                                && self.video_backend.auto_download(*size, *builtin_animation)
                                && !self.requested_files.contains(id)
                                && !self.failed_files.contains(id)
                                && self.active_messages().iter().any(|message| {
                                    !self.media_hidden(message)
                                        && message.media.as_ref().is_some_and(|media| {
                                            media.detail.as_ref().is_some_and(|d| {
                                                d.file_id == *id && d.path.is_none()
                                            })
                                        })
                                })
                        })
                        .map(|(id, _, _)| id)
                })?;
        self.requested_files
            .insert(id)
            .then(|| actions::download(id))
    }

    pub fn open_selected_external(&mut self) {
        let id = self.preview_message.or(self.selected_message);
        if !self.can_export_media(id) {
            self.notice_error = true;
            self.notice = Some("该媒体受保护或尚未揭示".into());
            return;
        }
        let Some(path) = self
            .preview_messages()
            .iter()
            .find(|m| Some(m.id) == id)
            .and_then(|message| message.media.as_ref())
            .and_then(|media| media.detail_file().1)
        else {
            self.notice = Some("文件尚未下载；先按 v 下载".into());
            return;
        };
        match std::fs::canonicalize(path)
            .map_err(|e| e.to_string())
            .and_then(|p| self.host.open_file(&p))
        {
            Ok(_) => self.notice = Some("已请求系统打开文件".into()),
            Err(error) => self.notice = Some(format!("无法打开文件：{error}")),
        }
    }

    pub fn can_export_media(&self, id: Option<i64>) -> bool {
        !self.protected_chat()
            && self.preview_messages().iter().any(|m| {
                Some(m.id) == id
                    && m.media.is_some()
                    && !self.media_hidden(m)
                    && m.info.extras().can_save.unwrap_or(self.demo)
            })
    }

    pub fn save_selected_file(&mut self) {
        let id = self.preview_message.or(self.selected_message);
        if !self.can_export_media(id) {
            self.notice_error = true;
            self.notice = Some("该媒体受保护或尚未揭示".into());
            return;
        }
        let Some(message) = self.preview_messages().iter().find(|m| Some(m.id) == id) else {
            self.notice = Some("未选中含媒体的消息".into());
            return;
        };
        let Some(path) = message
            .media
            .as_ref()
            .and_then(|media| media.detail_file().1)
            .map(str::to_owned)
        else {
            self.notice = Some("文件尚未下载；先按 v 下载".into());
            return;
        };
        let suggested = message
            .info
            .extras()
            .media_meta
            .as_ref()
            .map(|meta| meta.file_name.as_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        match export_file_to_downloads(&path, suggested.as_deref(), self.download_dir.as_deref()) {
            Ok(dest) => {
                self.notice = Some(format!("已保存到 {}", dest.display()));
                self.notice_error = false;
            }
            Err(error) => {
                self.notice = Some(error);
                self.notice_error = true;
            }
        }
    }

    pub fn step_preview(&mut self, delta: isize) -> Option<Value> {
        let current = self.preview_message?;
        let media_ids: Vec<i64> = self
            .preview_messages()
            .iter()
            .filter(|m| !self.media_hidden(m))
            .filter(|m| {
                m.media
                    .as_ref()
                    .is_some_and(|media| media.kind.is_inline_image())
            })
            .map(|m| m.id)
            .collect();
        let pos = media_ids.iter().position(|id| *id == current)?;
        let next = pos.checked_add_signed(delta)?;
        let target = *media_ids.get(next)?;
        if self.shared_preview {
            return self.open_shared_photo(target);
        }
        self.selected_message = Some(target);
        self.reveal_message = true;
        self.preview_selected()
    }
}

pub fn export_file_to_downloads(
    // Resolved at startup, and updated immediately on reset.
    source: &str,
    suggested_name: Option<&str>,
    custom: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    let source_path = std::path::Path::new(source);
    if !source_path.is_file() {
        return Err("源文件不存在或已被清理".into());
    }
    let downloads = custom
        .map(std::path::PathBuf::from)
        .or_else(|| {
            directories::UserDirs::new()
                .and_then(|dirs| dirs.download_dir().map(std::path::Path::to_path_buf))
        })
        .or_else(|| directories::UserDirs::new().map(|dirs| dirs.home_dir().join("Downloads")))
        .ok_or_else(|| "无法确定下载目录".to_owned())?;
    export_file(source_path, suggested_name, &downloads)
}

pub fn export_file(
    source: &std::path::Path,
    suggested_name: Option<&str>,
    downloads: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(downloads).map_err(|e| format!("无法创建下载目录：{e}"))?;
    let mut input = std::fs::File::open(source).map_err(|e| format!("无法读取源文件：{e}"))?;
    let raw_name = suggested_name
        .and_then(|name| std::path::Path::new(name).file_name())
        .or_else(|| source.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("teleaf-file");
    let mut safe_name = String::new();
    for ch in raw_name.chars() {
        let ch = if ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            '_'
        } else {
            ch
        };
        if safe_name.len() + ch.len_utf8() > 180 {
            break;
        }
        safe_name.push(ch);
    }
    let safe_name = safe_name.trim_end_matches(['.', ' ']);
    let safe_name = if safe_name.is_empty() {
        "teleaf-file"
    } else {
        safe_name
    };
    let path = std::path::Path::new(safe_name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("teleaf-file");
    let extension = path.extension().and_then(|ext| ext.to_str());
    for suffix in 0..=999 {
        let candidate = if suffix == 0 {
            safe_name.to_owned()
        } else if let Some(ext) = extension {
            format!("{stem} ({suffix}).{ext}")
        } else {
            format!("{stem} ({suffix})")
        };
        let target = downloads.join(candidate);
        let mut output = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(output) => output,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("无法创建目标文件：{error}")),
        };
        if let Err(error) = io::copy(&mut input, &mut output) {
            drop(output);
            let _ = std::fs::remove_file(&target);
            return Err(format!("保存文件失败：{error}"));
        }
        return Ok(target);
    }
    Err("目标目录中同名文件过多".into())
}

pub fn drain_events(receiver: &Receiver<TdEvent>, app: &mut CoreState, worker: &TdWorker) -> D {
    let mut changed = D::default();
    app.sync.draining = false;
    // A busy update stream must not starve keyboard input or drawing.
    for _ in 0..256 {
        match receiver.try_recv() {
            Ok(event) => {
                let was_connected = app.tdlib_connected;
                let was_ready = app.auth.state == "authorizationStateReady";
                let mask = event_delta(&event);
                let (request, redraw) = app.apply(event);
                let mut failed = false;
                if !was_connected && app.tdlib_connected && !app.demo {
                    app.bootstrap_env_proxy(worker);
                }
                app.initialize_proxy_list(worker);
                if !was_ready && app.auth.state == "authorizationStateReady" && !app.demo {
                    app.start_recovery(worker);
                    failed |= !send_request(
                        app,
                        worker,
                        config::tdlib_boolean_option("disable_top_chats"),
                    );
                    send_request(
                        app,
                        worker,
                        json!({"@type":"getOption","name":"unix_time","@extra":"notification-clock"}),
                    );
                    for request in app.notifications.requests() {
                        failed |= !send_request(app, worker, request);
                    }
                }
                if let Some(request) = request {
                    failed |= !send_request(app, worker, request);
                }
                if redraw {
                    changed |= mask;
                }
                if failed {
                    changed |= D::NOTICE;
                }
                if app.service_navigation(worker) {
                    changed |= D::ACTIVE_CHAT
                        | D::TIMELINE
                        | D::CHAT_INFO
                        | D::COMPOSER
                        | D::OVERLAY
                        | D::CHAT_LIST;
                }
                app.refresh_visible_chat_info(worker);
                if app.service_batch(worker) {
                    changed |= D::OVERLAY;
                }
                if menu::complete_pending(app, worker) {
                    changed |= D::OVERLAY | D::COMPOSER | D::NOTICE;
                }
            }
            Err(TryRecvError::Empty) => return changed,
            Err(TryRecvError::Disconnected) => return changed,
        }
    }
    app.sync.draining = true;
    app.host.waker().wake();
    changed
}

pub fn send_request(app: &mut CoreState, worker: &TdWorker, mut request: Value) -> bool {
    if matches!(
        request["@type"].as_str(),
        Some("sendMessage" | "sendMessageAlbum")
    ) && request["chat_id"].as_i64() == app.store.active_chat
    {
        if app
            .active_thread
            .as_ref()
            .is_some_and(|thread| thread.discussion_chat.is_none())
        {
            app.notice = Some("评论串仍在加载，请稍后发送".into());
            app.notice_error = true;
            return false;
        }
        app.scope_outgoing_request(&mut request);
        let schedule = app.security.pending_schedule.take();
        if app.silent_send || schedule.is_some() {
            let mut opts = json!({
                "@type": "messageSendOptions",
                "disable_notification": app.silent_send
            });
            if let Some(sched) = schedule {
                opts["scheduling_state"] = sched.to_tdlib_json();
            }
            request["options"] = opts;
        }
    }
    let extra = &request["@extra"];
    let quick = extra["kind"] == "quick-message";
    let tag = extra.as_str().unwrap_or_default().to_owned();
    if let Err(error) = worker.request(request) {
        app.request_queue_failed(&tag);
        if tag.starts_with("instant-view:") {
            app.receive_instant_view(&json!({"@type":"error","@extra":tag}), &tag);
        }
        if tag.starts_with("proxy-") {
            app.receive_proxy(&json!({"@type":"error","@extra":tag}));
        }
        if quick {
            app.quick_message.request_failed();
        }
        app.notice = Some(error);
        app.notice_error = true;
        false
    } else {
        true
    }
}

pub fn start_clipboard_paste(app: &mut CoreState) {
    if app
        .photo_worker_busy
        .load(std::sync::atomic::Ordering::Acquire)
    {
        app.notice = Some("图片正在压缩，请稍后粘贴".into());
        return;
    }
    if app.auth.setup.is_some() || app.auth.state != "authorizationStateReady" {
        return;
    }
    if app.store.active_chat.is_none() {
        app.notice = Some("请先打开一个会话".into());
        return;
    }
    if (app.has_overlay() && app.attachments.is_none())
        || !matches!(
            app.input_mode,
            InputMode::Off | InputMode::Send | InputMode::Reply(_)
        )
    {
        app.notice = Some("请在聊天输入区或附件窗口粘贴".into());
        return;
    }
    if app.clipboard.start(
        app.store.active_chat.unwrap(),
        app.input_mode,
        app.host.clone(),
    ) {
        app.notice = Some("正在读取剪贴板…（Esc 取消）".into());
    } else {
        app.notice = Some("剪贴板仍在读取，请稍后重试".into());
    }
}

pub fn accept_clipboard(
    app: &mut CoreState,
    chat: i64,
    mode: InputMode,
    result: Result<clipboard::Content, String>,
) {
    if app.auth.setup.is_some()
        || app.auth.state != "authorizationStateReady"
        || app.store.active_chat != Some(chat)
        || app.input_mode != mode
        || (app.has_overlay() && app.attachments.is_none())
    {
        return;
    }
    let result = result.and_then(|content| {
        let (paths, image) = match content {
            clipboard::Content::Text(text) => {
                app.notice = Some("已粘贴剪贴板文字".into());
                paste_text(app, &text);
                return Ok(());
            }
            clipboard::Content::Files(paths) => (paths, None),
            clipboard::Content::Image(image) => (vec![image.path.clone()], Some(image)),
        };
        if app
            .photo_worker_busy
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err("图片正在压缩，请稍后粘贴".into());
        }
        if let Some(image) = &image
            && {
                let (bytes, count) = app.attachment_budget();
                count == 0 || image.bytes > bytes
            }
        {
            return Err("本次运行的剪贴板暂存已达 256 MiB；请改用已保存的文件".into());
        }
        if paths.is_empty() || paths.len() > attachments::MAX_FILES {
            return Err("剪贴板文件数量无效".into());
        }
        let opened = app.attachments.is_none();
        if opened {
            interaction::open_attachments(app, image.is_some() || attachments::photo_paths(&paths));
        }
        let picker = app.attachments.as_mut().unwrap();
        if let Err(error) = picker.add_paths(paths) {
            if opened {
                app.attachments = None;
            }
            return Err(error);
        }
        if let Some(image) = image {
            picker.clipboard_images.push(std::sync::Arc::new(image));
            picker.quick_confirm = opened;
        }
        app.notice = Some("已加入附件；确认后按 F8 发送".into());
        Ok(())
    });
    if let Err(error) = result {
        if let Some(picker) = &mut app.attachments {
            picker.error = Some(error.clone());
        }
        app.notice = Some(error);
        app.notice_error = true;
    }
}

pub fn open_path_draft(app: &mut CoreState, pasted: Option<&str>) -> bool {
    let value = pasted.unwrap_or(&app.draft);
    let Some((prefix, paths)) = attachments::split_files(value) else {
        return false;
    };
    let caption = if pasted.is_some() && !app.draft.is_empty() {
        format!("{}{}", app.draft, prefix).trim_end().to_owned()
    } else {
        prefix.to_owned()
    };
    interaction::open_attachments(app, attachments::photo_paths(&paths));
    let picker = app.attachments.as_mut().unwrap();
    picker.consume_path_draft = pasted.is_none() || !app.draft.is_empty() || !caption.is_empty();
    picker.caption = caption;
    picker.caption_cursor = usize::MAX;
    if let Err(error) = picker.add_paths(paths) {
        picker.error = Some(error);
    }
    true
}

pub fn paste_text(app: &mut CoreState, text: &str) {
    paste_with(app, text, |_| {});
}
pub fn paste_with(app: &mut CoreState, text: &str, remove_selection: impl FnOnce(&mut CoreState)) {
    if app.proxy.open {
        if let Some(form) = &mut app.proxy.form {
            let trimmed = text.trim();
            if proxy::explicit_scheme(trimmed)
                && let Some(parsed) = proxy::parse_proxy_url(trimmed)
            {
                *form = proxy::ProxyForm::from_parsed(parsed);
                return;
            }
            let field = form.field;
            if let Some((buf, cursor, max_chars)) = form.active_text_mut() {
                let clean: String = text
                    .chars()
                    .filter(|c| !c.is_control() && (field != 2 || c.is_ascii_digit()))
                    .take(max_chars.saturating_sub(buf.chars().count()))
                    .collect();
                text::insert(buf, cursor, &clean, max_chars * 4);
            }
        }
        return;
    }
    if app.show_settings || app.show_help {
        return;
    }
    if app.auth.setup.is_some() || app.auth.state != "authorizationStateReady" {
        app.auth.paste(text);
    } else if let Some(switcher) = &mut app.quick_switcher {
        let clean: String = text.chars().filter(|c| !c.is_control()).take(128).collect();
        text::insert(&mut switcher.query, &mut switcher.cursor, &clean, 128);
        switcher.selected = 0;
        switcher.scroll = 0;
    } else if app.attachments.is_some() {
        if let Some(picker) = &mut app.attachments {
            if picker.preparing.is_some() {
                return;
            }
            picker.quick_confirm = false;
            if picker.focus == attachments::Focus::Caption
                && attachments::pasted_files(text).is_none()
            {
                if attachments::broken_drop(text) {
                    picker.error = Some("未找到拖入的文件，请检查路径或访问权限".into());
                    return;
                }
                let clean: String = text
                    .chars()
                    .filter(|c| !c.is_control() || matches!(*c, '\n' | '\t'))
                    .take(4096)
                    .collect();
                text::insert(
                    &mut picker.caption,
                    &mut picker.caption_cursor,
                    &clean,
                    4096,
                );
            } else {
                picker.paste_paths(text);
            }
        }
    } else if app.sticker_picker && app.sticker_panel.search_focus {
        let clean: String = text.chars().filter(|c| !c.is_control()).take(256).collect();
        text::insert(
            &mut app.sticker_panel.query,
            &mut app.sticker_panel.query_cursor,
            &clean,
            256,
        );
    } else if app.store.active_chat.is_some() && !app.has_overlay() {
        if accepts_drop(app) {
            if open_path_draft(app, Some(text)) {
                return;
            }
            if attachments::broken_drop(text) {
                app.notice = Some("未找到拖入的文件，请检查路径或访问权限".into());
                app.notice_error = true;
                return;
            }
        }
        if app.input_mode == InputMode::Off {
            app.input_mode = InputMode::Send;
            app.composer_focus = true;
        }
        app.composer_focus = true;
        remove_selection(app);
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || matches!(*c, '\n' | '\t'))
            .take(65536usize.saturating_sub(app.draft.chars().count()))
            .collect();
        if matches!(
            app.input_mode,
            InputMode::Send | InputMode::Reply(_) | InputMode::Edit(_)
        ) {
            text::insert(&mut app.draft, &mut app.draft_cursor, &text, 262144);
        } else {
            text::insert(&mut app.draft, &mut app.draft_cursor, text.trim(), 262144);
        }
    }
}

pub fn submit_composer(app: &mut CoreState, worker: &TdWorker) -> bool {
    app.clear_selection();
    if matches!(app.input_mode, InputMode::Send | InputMode::Reply(_)) && open_path_draft(app, None)
    {
        return true;
    }
    if app.input_mode == InputMode::Search
        && let Some(raw) = app.draft.trim().strip_prefix("/date ")
        && let Some(chat) = app.store.active_chat
    {
        let Some(date) = calendar::day_end(raw.trim()) else {
            app.notice = Some("请输入有效日期 YYYY-MM-DD".into());
            app.notice_error = true;
            return false;
        };
        let mut r = actions::get_chat_message_by_date(chat, date);
        app.tag_search(&mut r);
        if !send_request(app, worker, r) {
            return false;
        }
        interaction::finish_input(app);
        return true;
    }
    if let Some(mut request) = app.submit_input() {
        if app.input_mode == InputMode::Search {
            app.tag_search(&mut request);
        }
        if !app.enqueue_composer(worker, request) {
            return false;
        }
        let keep_composer = matches!(app.input_mode, InputMode::Send | InputMode::Reply(_));
        if app.input_mode == InputMode::Search {
            app.search_query = app.draft.trim().chars().take(256).collect();
            app.show_search = true;
            app.store.search_results = Vec::new();
            app.selected_message = None;
            app.invalidate_timeline();
        }
        app.timeline_anchor = None;
        app.pending_messages = 0;
        interaction::finish_input(app);
        if keep_composer {
            if let Some(chat) = app.store.active_chat {
                app.forget_draft_write((chat, app.store.message_scope));
            }
            app.reset_draft_snapshot();
        }
        if keep_composer && app.input_mode == InputMode::Off {
            app.input_mode = InputMode::Send;
            app.composer_focus = true;
            app.focus_messages = true;
        }
        true
    } else {
        false
    }
}

pub fn accepts_drop(app: &CoreState) -> bool {
    app.auth.setup.is_none()
        && app.auth.state == "authorizationStateReady"
        && app.store.active_chat.is_some()
        && (!app.has_overlay()
            || app
                .attachments
                .as_ref()
                .is_some_and(|p| p.preparing.is_none()))
        && matches!(
            app.input_mode,
            InputMode::Off | InputMode::Send | InputMode::Reply(_)
        )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn fixture() -> CoreState {
    let mut app = CoreState::new(
        AuthFlow::empty(),
        Arc::new(crate::host::TestHost::default()),
    );
    app.demo = true;
    app.auth.state = "authorizationStateReady".into();
    app.tdlib_connected = true;
    app.status = "TDLib 1.8.61 已连接".into();
    app.connection_label = "在线".into();
    app.tdlib_path = Some("/example/target/tdlib/libtdjson.dylib".into());
    for (id, title, preview, unread) in [
        (1, "产品讨论", "新界面已完成，来看看吧", 3),
        (2, "小林", "明天下午见", 0),
        (3, "Telegram", "欢迎使用 Telegram", 1),
    ] {
        app.store.apply(&json!({"@type":"updateNewChat","chat": {
            "id":id,"title":title,"unread_count":unread,
            "positions":[{"list":{"@type":"chatListMain"},"order":100-id}],
            "last_message":{"content":{"@type":"messageText","text":{"text":preview}}}
        }}));
    }
    app.store.open(1);
    app.store.messages = vec![
            Message { id:1, text:"我们来看看新的终端界面。长消息现在会自动换行，中文、English 和 emoji 👋 都能正常阅读。".into(), outgoing:false, sender:None, author_signature:String::new(), media:None, ..Message::default() },
            Message { id:2, text:"好，输入、回复、图片和贴纸都在更多操作菜单里。\n按 Enter 试试吧。".into(), outgoing:true, sender:None, author_signature:String::new(), media:None, ..Message::default() },
        ];
    app.selected_chat = Some(1);
    for message in &mut app.store.messages {
        message.info.text_message = true;
    }
    app.selected_message = Some(2);
    app.focus_messages = true;
    app
}

fn event_delta(event: &TdEvent) -> D {
    match event {
        TdEvent::Connected { .. } => D::CONNECTION | D::AUTH,
        TdEvent::Error(_) => D::NOTICE | D::CONNECTION | D::AUTH | D::OVERLAY,
        TdEvent::Update(v) => match v["@type"].as_str().unwrap_or_default() {
            "updateAuthorizationState" => D::AUTH | D::CHAT_LIST,
            "updateConnectionState" => D::CONNECTION | D::OVERLAY,
            "updateFile" | "file" => {
                D::CHAT_LIST | D::MEDIA_READY | D::FILES | D::OVERLAY | D::NOTICE
            }
            "updateNewMessage"
            | "updateDeleteMessages"
            | "messages"
            | "foundChatMessages"
            | "message" => {
                D::TIMELINE | D::CHAT_LIST | D::CHAT_INFO | D::COMPOSER | D::OVERLAY | D::NOTICE
            }
            k if k.starts_with("updateMessage") => {
                D::TIMELINE | D::CHAT_LIST | D::OVERLAY | D::COMPOSER | D::NOTICE
            }
            k if k.starts_with("updateChat")
                || k.starts_with("updateUser")
                || k == "updateNewChat" =>
            {
                D::CHAT_LIST | D::TIMELINE | D::CHAT_INFO | D::COMPOSER | D::OVERLAY | D::NOTICE
            }
            "error" => D::ALL,
            _ => {
                D::CHAT_LIST
                    | D::CHAT_INFO
                    | D::TIMELINE
                    | D::NOTICE
                    | D::OVERLAY
                    | D::COMPOSER
                    | D::SETTINGS
            }
        },
    }
}
impl CoreState {
    pub fn service(&mut self, worker: &TdWorker, now: Instant, foreground: bool) -> D {
        let app = self;
        let mut delta = D::default();
        if app.store.expire_typing(now) {
            delta |= D::CHAT_LIST | D::CHAT_INFO | D::TIMELINE;
        }
        if app
            .presence_deadline
            .is_some_and(|deadline| deadline <= now)
        {
            app.presence_deadline = None;
            delta |= D::CHAT_INFO | D::CHAT_LIST | D::TIMELINE;
        }
        if app.expire_proxy_connection(now) {
            delta |= D::OVERLAY | D::NOTICE | D::CONNECTION;
        }
        app.sync_notification_view();
        app.observe_history_pause(now);
        delta |= drain_events(&worker.events, app, worker);
        // On resume the debounce may already be overdue. A competing cloud
        // edit can still be queued behind the first 256 updates.
        if !app.sync.draining
            && let Some(request) = app.flush_draft(now, false)
            && !send_request(app, worker, request)
        {
            delta |= D::NOTICE;
        }
        if app.checkpoint_drafts(now, false) {
            delta |= D::NOTICE;
        }
        if foreground && !app.sync.draining {
            if app.retry_drafts(worker) {
                delta |= D::NOTICE;
            }
            if app.resume_history(worker) || app.fill_initial_history(worker) {
                delta |= D::TIMELINE | D::NOTICE;
            }
        }
        // Replies can queue title hydration or invalidate storage stats. Service
        // those before sleeping: a native host will not poll for more work.
        if app.service_quick_search(worker) | app.service_global_search(worker, now) {
            delta |= D::OVERLAY | D::NOTICE;
        }
        if app.service_completion(worker, now) {
            delta |= D::COMPOSER | D::NOTICE | D::AVATARS;
        }
        if app.service_storage(worker) {
            delta |= D::OVERLAY | D::NOTICE | D::SETTINGS;
        }
        if app.auth.state == "authorizationStateReady" {
            app.request_chat_summary(worker);
        }
        let pending_presence = app.pending_presence_user();
        for (sender, request) in app.store.sender_requests(pending_presence) {
            if !send_request(app, worker, request) {
                app.store.retry_sender(sender);
            }
        }
        let extra_custom_emojis: Vec<i64> = app
            .reaction_choices()
            .into_iter()
            .filter_map(|choice| match choice {
                parity::ReactionChoice::Custom(id) => Some(id),
                parity::ReactionChoice::Emoji(_) => None,
            })
            .collect();
        if let Some((ids, request)) = app.store.custom_emoji_request(&extra_custom_emojis)
            && !send_request(app, worker, request)
        {
            app.store.retry_custom_emojis(&ids);
        }
        if foreground {
            if app.pump_manual_downloads(worker) {
                delta |= D::FILES | D::NOTICE;
            }
            app.service_downloads(worker);
        }
        if interaction::poll_attachments(app, worker) {
            delta |= D::OVERLAY | D::NOTICE | D::COMPOSER;
        }
        if let Some((chat, mode, result)) = app.clipboard.poll() {
            accept_clipboard(app, chat, mode, result);
            app.observe_draft(now);
            delta |= D::OVERLAY | D::COMPOSER | D::NOTICE;
        }
        delta
    }
    pub fn service_downloads(&mut self, worker: &TdWorker) {
        if let Some(request) = self
            .pending_preview_download()
            .or_else(|| self.visible_media_download())
        {
            let id = request["file_id"].as_i64().unwrap_or_default() as i32;
            if !send_request(self, worker, request) {
                self.requested_files.remove(&id);
            }
        }
        stickers::download_visible(self, worker);
    }
    pub(crate) fn shrink_transient(&mut self) {
        self.store.messages.shrink_to_fit();
        self.store.search_results.shrink_to_fit();
        self.store.global_chat_results.shrink_to_fit();
        self.visible_media.shrink_to_fit();

        self.visible_animations.shrink_to_fit();
        self.failed_files.shrink_to_fit();
        self.requested_files.shrink_to_fit();
        self.active_downloads.shrink_to_fit();
        self.revealed_spoilers.shrink_to_fit();
        self.drafts.shrink_to_fit();
        self.draft.shrink_to_fit();
        self.multi_select.shrink_to_fit();
        self.social.shrink_transient();
        self.security.shrink_transient();
    }
    pub fn finish_session(&mut self, worker: &TdWorker, now: Instant) {
        if let Some(request) = self.flush_draft(now, true) {
            send_request(self, worker, request);
        }
        self.checkpoint_drafts(now, true);
        self.finish_photo_worker();
    }
    pub fn restart_if_needed(&mut self, worker: &mut TdWorker, now: Instant) -> bool {
        if self.demo || !self.auth.take_restart() {
            return false;
        }
        self.finish_session(worker, now);
        worker.finish();
        let focused = self.window_focused;
        let inline_search = self.inline_search;
        let video_backend = self.video_backend;
        let dir = self.preference_dir.clone();
        let auth = dir.clone().map(AuthFlow::new_at).unwrap_or_default();
        *self = Self::new(auth, self.host.clone());
        self.window_focused = focused;
        self.inline_search = inline_search;
        self.video_backend = video_backend;
        if let Some(dir) = dir {
            self.configure_directory(dir);
        }
        *worker = TdWorker::spawn_with_waker(self.host.waker());
        true
    }
    pub fn configure_directory(&mut self, dir: std::path::PathBuf) {
        let prefs = config::Preferences::load_at(&dir);
        self.preference_dir = Some(dir);
        self.download_dir = prefs.download_dir;
        self.parallel_downloads = prefs.parallel_downloads.unwrap_or(3);
        self.notifications.enabled = prefs.notifications_enabled.unwrap_or(true);
        self.notifications.hide_body = prefs.hide_notification_body.unwrap_or(false);
        self.language = prefs
            .language
            .as_deref()
            .map(crate::i18n::Lang::from_code)
            .unwrap_or_default();
        self.security.translate_lang = prefs.translate_lang.unwrap_or_default();
        self.security.passcode_salt = prefs.passcode_salt;
        self.security.passcode_hash = prefs.passcode_hash;
        self.security.locked = self.security.has_passcode();
        self.use_secret_chats = prefs.use_secret_chats.unwrap_or(false);
        if let Some(dir) = &self.preference_dir {
            self.accounts.load(dir);
        }
    }
}

pub fn track_presence(deadline: &mut Option<Instant>, status: store::UserStatus) {
    let store::UserStatus::Online { expires } = status else {
        return;
    };
    let Some(expires) = u64::try_from(expires)
        .ok()
        .and_then(|seconds| {
            std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(seconds))
        })
        .and_then(|expires| expires.duration_since(std::time::SystemTime::now()).ok())
        .and_then(|remaining| Instant::now().checked_add(remaining))
    else {
        return;
    };
    *deadline = Some(deadline.map_or(expires, |old| old.min(expires)));
}
