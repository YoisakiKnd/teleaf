//! Intent API. IDs refer to TDLib objects, not positions in a rendered list.
use crate::{
    Action, CoreDelta as D, CoreState, InputMode, QuickSwitcher, TdWorker, actions,
    auth::AuthField,
    interaction,
    parity::{MediaFilter, ReactionChoice},
    send_request, stickers, submit_composer,
};
use std::{path::PathBuf, time::Instant};

#[derive(Debug)]
pub enum Command {
    RegisterPushDevice(crate::PushDeviceToken),
    ProcessPushNotification(String),
    /// Offline fixture injection for view tests without a live account.
    #[cfg(feature = "test-support")]
    DemoFixture(serde_json::Value),
    AuthSetField {
        index: usize,
        value: String,
    },
    AuthSetInput(String),
    AuthSubmit,
    AuthBack,
    AuthRequestQr,
    AuthStartNewLogin,
    AuthOpenSetup,
    SelectChat(i64),
    StepChat(isize),
    SelectFolder(usize),
    StepFolder(isize),
    LoadMoreChats,
    ToggleSidebar,
    ToggleChatInfo,
    SetChatInfoModal(bool),
    SelectMessage(Option<i64>),
    PrepareTextSelection(i64),
    StepMessage(isize),
    EditLastOutgoing,
    AcknowledgeReveal(i64),
    ExecuteMenu(Action),
    ToggleSelection(i64),
    ConfirmForwardTo(i64),
    ForwardAndOpen(i64),
    OpenForwardOrigin(i64),
    ToggleDeleteRevoke,
    ToggleMessageReaction {
        message_id: i64,
        index: usize,
    },
    ChooseLink(usize),
    MoreSearch,
    LoadOlderHistory,
    LoadNewerHistory,
    JumpToMessage(i64),
    StepSearch(i64),
    JumpToPinned,
    JumpToQuote,
    ReturnFromQuote,
    ScrollToBottom,
    ReportVisibleMessages(Vec<i64>),
    VoiceStarted {
        chat_id: i64,
        message_id: i64,
        file_id: i32,
    },
    ReportVisibleMedia(Vec<i32>),
    ReportVisibleAvatars(Vec<i32>),
    SetInputMode(InputMode),
    SetDraft(String),
    SendText,
    RetryMessage(i64),
    ToggleReaction {
        message_id: i64,
        emoji: String,
    },
    DeleteMessages {
        ids: Vec<i64>,
        revoke: bool,
    },
    ForwardMessages {
        ids: Vec<i64>,
        target_chat: i64,
        send_copy: bool,
        strip_caption: bool,
    },
    SaveMessage(i64),
    RepeatMessage(i64),
    PinMessage {
        message_id: i64,
        silent: bool,
    },
    UnpinMessage(i64),
    OpenQuickSwitcher,
    SetQuickSwitchQuery {
        query: String,
        global_messages: bool,
    },
    OpenGlobalSearchHit {
        chat_id: i64,
        message_id: i64,
    },
    CloseOverlays,
    SearchChat {
        query: String,
        filter: MediaFilter,
    },
    ClearSearch,
    ToggleMute(i64),
    MuteChatFor {
        chat_id: i64,
        seconds: i32,
    },
    ToggleUnread(i64),
    TogglePin(i64),
    ArchiveChat(i64, bool),
    MarkUnread(i64, bool),
    JoinChat(i64),
    LeaveChat(i64),
    BlockUser {
        user_id: i64,
        block: bool,
    },
    ConfirmLogout,
    OpenTopics,
    SelectTopic(i64),
    ExitTopic,
    OpenCommentThread(i64),
    ExitThread,
    RequestFileDownload(i32),
    CancelFileDownload(i32),
    OpenMediaPreview(i64),
    OpenSharedPhoto(i64),
    CloseMediaPreview,
    PreviewZoom(isize),
    PreviewPan {
        movement: (i32, i32),
        viewport: (u32, u32),
    },
    SetPreviewFit((u16, u16)),
    TogglePreviewAnimation,
    OpenAttachments {
        photos: bool,
    },
    AddAttachmentPaths(Vec<PathBuf>),
    AddAttachmentImage(crate::staging::TemporaryImage),
    RemoveAttachment(usize),
    SetAttachmentCaption(String),
    PasteAttachment,
    SubmitAttachments,
    OpenStickers,
    SelectStickerTab(stickers::Tab),
    SearchStickers(String),
    ToggleStickerFavorite(usize),
    PreviewSticker {
        index: usize,
        file: i32,
    },
    InspectStickerSet,
    ReportStickerViewport {
        top: usize,
        columns: usize,
        rows: usize,
    },
    SendSticker {
        index: usize,
    },
    OpenProxySettings,
    ProxyAction {
        id: i32,
        action: Action,
    },
    SetProxyField {
        index: usize,
        value: String,
    },
    OpenStorageStats,
    SetDownloadDirectory(PathBuf),
    SetParallelDownloads(u8),
    HideNotificationBody(bool),
    OptimizeStorage,
    OpenUrl(String),
    OpenMention(String),
    OpenInstantView(String),
    TriggerInlineButton {
        message_id: i64,
        row: usize,
        col: usize,
    },
    VotePoll {
        message_id: i64,
        options: Vec<usize>,
    },
    PerformAction(Action),
}

impl CoreState {
    fn dispatch_push(
        &mut self,
        worker: &TdWorker,
        request: Result<serde_json::Value, &'static str>,
    ) -> D {
        match request {
            Ok(value) => {
                send_request(self, worker, value);
            }
            Err(error) => {
                self.notice = Some(error.into());
                self.notice_error = true;
            }
        }
        D::NOTICE
    }

    /// Common entry point for hosts that keep their own event loop and media backend.
    pub fn dispatch(&mut self, worker: &TdWorker, cmd: Command, now: Instant) -> D {
        use Command::*;
        let chat = self.store.active_chat;
        let timeline = D::TIMELINE | D::NOTICE;
        let overlay = D::OVERLAY | D::NOTICE;
        let navigation = D::ACTIVE_CHAT
            | D::CHAT_LIST
            | timeline
            | D::CHAT_INFO
            | D::COMPOSER
            | D::OVERLAY
            | D::MEDIA_READY;
        // A viewer retry stays in the same gallery, even for an ID absent
        // from the timeline. It must not select a timeline row as a side effect.
        let cmd = match cmd {
            OpenMediaPreview(id) if self.shared_preview => OpenSharedPhoto(id),
            other => other,
        };
        let delta = match cmd {
            RegisterPushDevice(token) => {
                self.dispatch_push(worker, actions::register_device(&token))
            }
            ProcessPushNotification(payload) => {
                self.dispatch_push(worker, actions::process_push_notification(&payload))
            }
            #[cfg(feature = "test-support")]
            DemoFixture(value) => {
                if self.demo {
                    if value["@type"] == "failedDraft" {
                        if let (Some(chat), Some(text)) =
                            (value["chat_id"].as_i64(), value["text"].as_str())
                        {
                            self.demo_rejection(chat, text);
                        }
                        return D::COMPOSER;
                    }
                    if value["@type"] == "foundChatMessages"
                        && self.show_search
                        && !self.search_pending()
                    {
                        self.store.search_results.clear();
                        self.store.append_search_page(&value);
                        return D::TIMELINE;
                    }
                    if value["@type"] == "updateFile" {
                        self.apply(crate::tdlib::TdEvent::Update(value));
                        return D::FILES | D::MEDIA_READY | D::OVERLAY;
                    }
                    if matches!(
                        value["@type"].as_str(),
                        Some(
                            "updateNewMessage"
                                | "updateMessageContent"
                                | "updateDeleteMessages"
                                | "updateChatHasProtectedContent"
                                | "animations"
                                | "updateNewChat"
                                | "updateChatFolders"
                                | "stickers"
                                | "stickerSet"
                        )
                    ) {
                        self.apply(crate::tdlib::TdEvent::Update(value));
                    } else if let Some(reader) = &mut self.instant_view
                        && let Some(article) =
                            crate::instant_view::InstantViewArticle::parse(&value)
                    {
                        reader.state = crate::instant_view::State::Ready(article);
                    }
                }
                navigation
            }
            AuthSetField { index, value } => {
                let field = match index {
                    0 => AuthField::ApiId,
                    1 => AuthField::ApiHash,
                    2 => AuthField::DatabaseKey,
                    _ => return D::default(),
                };
                self.auth.set_field(field, &value);
                D::AUTH
            }
            AuthSetInput(value) => {
                self.auth.set_field(AuthField::Input, &value);
                D::AUTH
            }
            AuthSubmit | AuthRequestQr => {
                let request = if matches!(cmd, AuthSubmit) {
                    self.auth.submit()
                } else {
                    self.auth.request_qr()
                };
                self.send_auth_request(worker, request);
                D::AUTH
            }
            AuthBack => {
                self.auth.back();
                D::AUTH
            }
            AuthStartNewLogin => {
                if self.show_settings && !self.demo && self.auth.state == "authorizationStateReady"
                {
                    self.close_overlays();
                    self.auth.begin_setup();
                    if let Some(form) = &mut self.auth.setup {
                        form.recovering = true;
                    }
                }
                self.auth.choose_new_login();
                D::AUTH | overlay
            }
            AuthOpenSetup => self.perform(worker, Action::ApiSetup, D::AUTH | overlay),
            SelectChat(id) => {
                self.select_chat(worker, id);
                navigation
            }
            StepChat(delta) => {
                let ids: Vec<i64> = self.store.chat_ids().collect();
                if ids.is_empty() {
                    return D::default();
                }
                let next = match self
                    .store
                    .active_chat
                    .and_then(|active| ids.iter().position(|id| *id == active))
                {
                    Some(pos) => ids[pos.saturating_add_signed(delta).min(ids.len() - 1)],
                    None if delta < 0 => *ids.last().unwrap(),
                    None => ids[0],
                };
                if Some(next) != self.store.active_chat {
                    self.select_chat(worker, next);
                    navigation
                } else {
                    D::default()
                }
            }
            SelectFolder(index) => {
                if let Some(&(list, _)) = self.store.chat_lists().get(index) {
                    interaction::select_folder(self, worker, list);
                }
                D::CHAT_LIST | overlay
            }
            StepFolder(delta) => {
                let lists = self.store.chat_lists();
                if lists.len() <= 1 {
                    return D::default();
                }
                let current = lists
                    .iter()
                    .position(|(list, _)| *list == self.store.selected_list)
                    .unwrap_or(0);
                let len = lists.len() as isize;
                let next = ((current as isize + delta).rem_euclid(len)) as usize;
                interaction::select_folder(self, worker, lists[next].0);
                D::CHAT_LIST | overlay
            }
            LoadMoreChats => self.perform(worker, Action::MoreChats, D::CHAT_LIST),
            ToggleSidebar => {
                self.perform(worker, Action::ToggleSidebar, D::CHAT_LIST | D::ACTIVE_CHAT)
            }
            ToggleChatInfo => self.perform(worker, Action::ChatInfo, D::CHAT_INFO | overlay),
            SetChatInfoModal(modal) => {
                self.chat_info_modal = modal;
                D::CHAT_INFO | overlay
            }
            PrepareTextSelection(id) => {
                crate::menu::prepare_text(self, worker, id);
                D::default()
            }
            SelectMessage(id) => {
                self.cancel_message_preparation();
                self.reveal_message = false;
                self.selected_message = id;
                self.focus_messages = true;
                self.composer_focus = false;
                // Native text selection can write directly to the OS clipboard.
                // Check only the clicked message, never the entire viewport.
                if !self.demo
                    && !self.protected_chat()
                    && crate::menu::permissions(self).is_none()
                    && self.selected_message().is_some_and(|m| !m.text.is_empty())
                {
                    crate::menu::query(self, worker, None);
                }
                D::TIMELINE | D::COMPOSER | D::NOTICE
            }
            StepMessage(delta) => {
                let ids: Vec<i64> = self
                    .active_messages()
                    .iter()
                    .filter(|m| !m.info.is_service)
                    .map(|m| m.id)
                    .collect();
                if ids.is_empty() {
                    return D::default();
                }
                let next = match self
                    .selected_message
                    .and_then(|sel| ids.iter().position(|id| *id == sel))
                {
                    Some(pos) => ids[pos.saturating_add_signed(delta).min(ids.len() - 1)],
                    None => *ids.last().unwrap(),
                };
                self.cancel_message_preparation();
                self.selected_message = Some(next);
                self.reveal_message = true;
                self.focus_messages = true;
                self.composer_focus = false;
                D::TIMELINE | D::COMPOSER
            }
            EditLastOutgoing => {
                let last_editable = self
                    .active_messages()
                    .iter()
                    .rev()
                    .find(|m| m.outgoing && m.editable_text())
                    .map(|m| m.id);
                if let Some(id) = last_editable {
                    self.selected_message = Some(id);
                    self.perform(worker, Action::Edit, D::COMPOSER | D::TIMELINE)
                } else {
                    D::default()
                }
            }
            AcknowledgeReveal(id) => {
                if self.selected_message == Some(id) {
                    self.reveal_message = false;
                }
                D::default()
            }
            ExecuteMenu(action) => {
                crate::menu::execute(self, worker, action);
                navigation
            }
            ToggleSelection(id) => {
                if self.active_messages().iter().any(|m| m.id == id) {
                    self.toggle_multi_select_message(id);
                }
                timeline | overlay
            }
            OpenForwardOrigin(id) => {
                self.open_forward_origin(worker, id);
                navigation
            }
            ConfirmForwardTo(id) | ForwardAndOpen(id) => {
                if self.active_overlay() == Some(crate::CoreOverlay::Forward)
                    && self.store.chat(id).is_some()
                {
                    self.selected_chat = Some(id);
                    let many = self.forward_many;
                    interaction::perform(self, worker, Action::Confirm);
                    if matches!(cmd, ForwardAndOpen(_))
                        && self.forward_message.is_none()
                        && (!many || self.batch_submitted())
                    {
                        self.select_chat(worker, id);
                    }
                }
                navigation
            }
            ToggleDeleteRevoke => {
                if self.confirm_delete.is_some() && self.can_toggle_revoke() {
                    self.delete_revoke = !self.delete_revoke;
                }
                overlay
            }
            ToggleMessageReaction { message_id, index } => {
                self.toggle_reaction_at(worker, message_id, index);
                timeline
            }
            ChooseLink(index) => {
                use crate::store::LinkItem;
                match self
                    .link_picker
                    .take()
                    .and_then(|p| p.items.into_iter().nth(index))
                {
                    Some(LinkItem::Url(url)) => {
                        interaction::open_message_url(self, worker, &url);
                    }
                    Some(LinkItem::InstantView(url)) => {
                        self.open_instant_view(worker, url);
                    }
                    Some(LinkItem::Mention(name)) => self.search_mention(worker, &name),
                    Some(LinkItem::Tag(query)) => {
                        self.dispatch(
                            worker,
                            SearchChat {
                                query,
                                filter: MediaFilter::All,
                            },
                            now,
                        );
                    }
                    None => {}
                }
                navigation
            }
            MoreSearch => {
                self.more_search(worker);
                timeline
            }
            LoadOlderHistory => self.perform(worker, Action::History, timeline),
            LoadNewerHistory => {
                self.load_newer(worker);
                timeline
            }
            JumpToMessage(id) => {
                self.jump_to(worker, id);
                timeline | D::COMPOSER
            }
            StepSearch(id) => {
                self.step_search(worker, id);
                timeline
            }
            JumpToPinned => self.perform(worker, Action::JumpToPinned, timeline),
            JumpToQuote => self.perform(worker, Action::JumpToQuote, timeline),
            ReturnFromQuote => self.perform(worker, Action::QuoteBack, timeline),
            ScrollToBottom => self.perform(worker, Action::Bottom, timeline),
            VoiceStarted {
                chat_id,
                message_id,
                file_id,
            } => {
                if !self.demo
                    && self
                        .playback_path(chat_id, message_id, file_id, crate::store::MediaKind::Voice)
                        .is_some()
                {
                    send_request(
                        self,
                        worker,
                        actions::open_message_content(chat_id, message_id),
                    );
                }
                D::default()
            }
            ReportVisibleMessages(mut ids) => {
                ids.truncate(500);
                let at_bottom = self
                    .store
                    .messages
                    .last()
                    .is_some_and(|m| ids.contains(&m.id))
                    && !self.store.context_window;
                self.record_viewport(ids, at_bottom, now);
                D::default()
            }
            ReportVisibleAvatars(ids) => {
                self.avatars.report(ids);
                D::default()
            }
            ReportVisibleMedia(mut ids) => {
                ids.truncate(500);
                ids.retain(|id| {
                    self.store.messages.iter().any(|m| {
                        !self.media_hidden(m)
                            && m.media.as_ref().and_then(|media| media.timeline_id()) == Some(*id)
                    })
                });
                self.visible_animations.clear();
                for file in self
                    .store
                    .messages
                    .iter()
                    .filter(|m| {
                        !m.info.extras().media_spoiler || self.revealed_media.contains(&m.id)
                    })
                    .filter_map(|m| m.media.as_ref())
                    .filter(|m| {
                        m.kind == crate::store::MediaKind::Animation
                            && m.timeline_id().is_some_and(|id| ids.contains(&id))
                    })
                    .filter_map(|m| m.detail.as_ref())
                    .filter(|file| {
                        file.file_id > 0
                            && file.path.is_none()
                            && file.size <= crate::AUTO_ANIMATION_MAX_BYTES
                            && self
                                .video_backend
                                .auto_download(file.size, file.builtin_animation)
                    })
                    .take(crate::animation::MAX_INLINE_SLOTS)
                {
                    self.visible_animations
                        .push((file.file_id, file.size, file.builtin_animation));
                }
                self.visible_media = ids;
                D::default()
            }
            SetInputMode(mode) => {
                if mode == InputMode::Off {
                    interaction::finish_input(self);
                } else {
                    interaction::begin_input(self, mode);
                }
                D::COMPOSER | D::TIMELINE
            }
            SetDraft(text) => {
                if self.input_mode == InputMode::Off {
                    interaction::begin_input(self, InputMode::Send);
                }
                self.draft = text.chars().take(65536).collect();
                self.draft_cursor = self.draft.len();
                self.completion = Default::default();
                // The active row's draft preview observes the composer. Editing
                // does not change folder counts, chat order or the other rows.
                D::COMPOSER
            }
            SendText => {
                if self.input_mode == InputMode::Off {
                    interaction::begin_input(self, InputMode::Send);
                }
                submit_composer(self, worker);
                timeline | D::COMPOSER | D::CHAT_LIST | D::OVERLAY
            }
            OpenSharedPhoto(id) => {
                if let Some(request) = self.open_shared_photo(id) {
                    self.submit_preview_download(worker, request);
                }
                timeline | D::OVERLAY | D::MEDIA_READY
            }
            RetryMessage(id)
            | SaveMessage(id)
            | RepeatMessage(id)
            | OpenMediaPreview(id)
            | OpenCommentThread(id) => {
                self.selected_message = Some(id);
                let action = match cmd {
                    RetryMessage(_) => Action::Retry,
                    SaveMessage(_) => Action::SaveMessage,
                    RepeatMessage(_) => Action::Repeat,
                    OpenMediaPreview(_) => Action::Preview,
                    _ => Action::CommentThread,
                };
                self.perform(
                    worker,
                    action,
                    if action == Action::CommentThread {
                        navigation
                    } else {
                        timeline | D::OVERLAY | D::MEDIA_READY
                    },
                )
            }
            ToggleReaction { message_id, emoji } => {
                self.toggle_reaction(worker, message_id, ReactionChoice::Emoji(emoji));
                timeline
            }
            DeleteMessages { ids, revoke } => {
                if let Some(chat) = chat
                    && (1..=100).contains(&ids.len())
                {
                    send_request(self, worker, actions::delete_many(chat, ids, revoke));
                }
                timeline
            }
            ForwardMessages {
                ids,
                target_chat,
                send_copy,
                strip_caption,
            } => {
                if let Some(chat) = chat
                    && (1..=100).contains(&ids.len())
                {
                    send_request(
                        self,
                        worker,
                        actions::forward_many_with_options(
                            chat,
                            ids,
                            target_chat,
                            send_copy,
                            strip_caption,
                        ),
                    );
                }
                timeline
            }
            PinMessage { message_id, silent } => {
                if let Some(chat) = chat {
                    send_request(self, worker, actions::pin_message(chat, message_id, silent));
                }
                timeline
            }
            UnpinMessage(id) => {
                if let Some(chat) = chat {
                    send_request(self, worker, actions::unpin_message(chat, id));
                }
                timeline
            }
            OpenQuickSwitcher => {
                if self.quick_switcher.is_none() {
                    interaction::perform(self, worker, Action::QuickSwitch);
                }
                overlay
            }
            SetQuickSwitchQuery {
                query,
                global_messages,
            } => {
                if self.quick_switcher.is_none() {
                    self.close_overlays();
                }
                let query: String = query.chars().take(128).collect();
                self.quick_switcher = Some(QuickSwitcher {
                    cursor: query.len(),
                    query,
                    global_messages,
                    ..Default::default()
                });
                self.service_quick_search(worker);
                self.service_global_search(worker, now);
                overlay
            }
            OpenGlobalSearchHit {
                chat_id,
                message_id,
            } => {
                self.open_global_hit(worker, chat_id, message_id);
                navigation
            }
            CloseOverlays => {
                self.close_overlays();
                overlay | D::CHAT_INFO | D::COMPOSER | D::MEDIA_READY
            }
            SearchChat { query, filter } => {
                self.search_chat(worker, query, filter);
                timeline
            }
            ClearSearch => {
                let close_viewer = self.shared_preview;
                self.clear_message_search();
                if close_viewer {
                    timeline | D::OVERLAY | D::MEDIA_READY
                } else {
                    timeline
                }
            }
            ToggleUnread(id) => {
                self.toggle_unread(worker, id);
                D::CHAT_LIST | D::NOTICE
            }
            ToggleMute(id) | TogglePin(id) => {
                self.change_setting(worker, id, matches!(cmd, TogglePin(_)), None);
                D::CHAT_LIST | D::CHAT_INFO | D::NOTICE
            }
            MuteChatFor { chat_id, seconds } => {
                self.change_setting(worker, chat_id, false, Some(seconds));
                D::CHAT_LIST | D::CHAT_INFO | D::NOTICE
            }
            ArchiveChat(id, on) => {
                send_request(self, worker, actions::archive(id, on));
                D::CHAT_LIST | D::NOTICE
            }
            MarkUnread(id, on) => {
                send_request(self, worker, actions::mark_unread(id, on));
                D::CHAT_LIST | D::NOTICE
            }
            JoinChat(id) => {
                send_request(self, worker, actions::join_chat(id));
                D::CHAT_LIST | D::CHAT_INFO | D::NOTICE
            }
            LeaveChat(id) => {
                send_request(self, worker, actions::leave_chat(id));
                D::CHAT_LIST | D::CHAT_INFO | D::NOTICE
            }
            BlockUser { user_id, block } => {
                send_request(self, worker, actions::block_user(user_id, block));
                D::CHAT_LIST | D::CHAT_INFO | D::NOTICE
            }
            ConfirmLogout => {
                if self.auth.state == "authorizationStateReady" {
                    send_request(self, worker, serde_json::json!({"@type": "logOut"}));
                }
                D::AUTH | D::OVERLAY | D::NOTICE
            }
            OpenTopics => self.perform(worker, Action::Topics, overlay),
            SelectTopic(id) => {
                if let Some(chat) = chat
                    && let Some(topic) = self
                        .store
                        .chat(chat)
                        .and_then(|c| c.topics.iter().find(|t| t.thread_id == id))
                {
                    self.show_topics = false;
                    self.open_forum_topic(worker, chat, id, topic.title.clone());
                }
                navigation
            }
            ExitTopic => self.perform(worker, Action::ExitTopic, navigation),
            ExitThread => self.perform(worker, Action::ExitThread, navigation),
            RequestFileDownload(id) | CancelFileDownload(id) => {
                let cancel = matches!(cmd, CancelFileDownload(_));
                if cancel || self.download_source(id).is_some() {
                    self.control_large_file(worker, id, cancel);
                }
                D::FILES | D::NOTICE | D::MEDIA_READY
            }
            CloseMediaPreview => {
                self.close_preview();
                overlay | D::MEDIA_READY
            }
            SetPreviewFit(fit) => {
                if self.preview_message.is_some() && self.preview_view.fit != fit {
                    self.preview_view.fit = fit;
                    D::MEDIA_READY
                } else {
                    D::default()
                }
            }
            PreviewZoom(direction) => {
                if interaction::zoomable(self) {
                    self.preview_view.step(direction);
                }
                overlay | D::MEDIA_READY
            }
            PreviewPan { movement, viewport } => {
                let start = self.preview_view;
                if interaction::zoomable(self)
                    && self.preview_view.pan_from(start, movement, viewport)
                {
                    D::MEDIA_READY
                } else {
                    D::default()
                }
            }
            TogglePreviewAnimation => D::MEDIA_READY,
            OpenAttachments { photos } => {
                interaction::open_attachments(self, photos);
                overlay
            }
            AddAttachmentPaths(paths) => {
                if let Some(p) = self.attachments.as_mut()
                    && p.preparing.is_none()
                    && let Err(err) = p.add_paths(paths)
                {
                    p.error = Some(err);
                }
                overlay
            }
            AddAttachmentImage(image) => {
                if let Some(chat) = chat
                    && self
                        .attachments
                        .as_ref()
                        .is_some_and(|p| p.preparing.is_none())
                {
                    crate::accept_clipboard(
                        self,
                        chat,
                        self.input_mode,
                        Ok(crate::host::ClipboardPayload::Image(image)),
                    );
                }
                overlay
            }
            RemoveAttachment(index) => {
                if let Some(p) = &mut self.attachments
                    && p.preparing.is_none()
                    && index < p.selected.len()
                {
                    p.remove_selected(index);
                    self.preview_generation = self.preview_generation.wrapping_add(1);
                }
                overlay
            }
            SetAttachmentCaption(text) => {
                if let Some(p) = &mut self.attachments {
                    p.set_caption(&text);
                }
                overlay
            }
            PasteAttachment => {
                if let Some(p) = &mut self.attachments
                    && p.preparing.is_none()
                {
                    p.focus = crate::attachments::Focus::Caption;
                    crate::start_clipboard_paste(self);
                }
                overlay
            }
            SubmitAttachments => {
                if self.attachments.is_some() {
                    interaction::perform(self, worker, Action::Confirm);
                }
                overlay | D::COMPOSER
            }
            OpenStickers => {
                if !self.sticker_picker {
                    stickers::open(self, worker);
                }
                overlay
            }
            SelectStickerTab(tab) => {
                stickers::select_tab(self, worker, tab);
                overlay
            }
            SearchStickers(query) => {
                self.sticker_panel.query = query.chars().take(256).collect();
                stickers::search(self, worker);
                overlay
            }
            PreviewSticker { index, file } => {
                if self.sticker_grid_open()
                    && self
                        .sticker_items()
                        .get(index)
                        .is_some_and(|v| v.file_id == file)
                {
                    self.sticker_cursor = index;
                }
                D::MEDIA_READY
            }
            ReportStickerViewport { top, columns, rows } => {
                let panel = &mut self.sticker_panel;
                panel.top = top.min(256);
                panel.columns = columns.clamp(1, 256);
                panel.rows = rows.min(256);
                panel.preview_visible = rows > 0;
                D::MEDIA_READY
            }
            ToggleStickerFavorite(index) => {
                if self.sticker_picker && index < self.sticker_items().len() {
                    self.sticker_cursor = index;
                    stickers::favorite(self, worker);
                }
                overlay
            }
            InspectStickerSet => {
                if self.sticker_picker
                    && let stickers::Tab::Set(set) = self.sticker_panel.tab
                    && let Some((_, title)) = self
                        .store
                        .installed_sticker_sets
                        .iter()
                        .find(|(id, _)| *id == set)
                {
                    let emojis = self
                        .sticker_items()
                        .iter()
                        .map(|s| s.emoji.clone())
                        .collect();
                    self.prompt(
                        crate::operations::Dialog::Pack {
                            set,
                            installed: true,
                            emojis,
                        },
                        title.clone(),
                    );
                }
                overlay
            }
            SendSticker { index } => {
                if self.sticker_picker && index < self.sticker_items().len() {
                    self.sticker_cursor = index;
                    interaction::perform(self, worker, Action::Confirm);
                }
                overlay | D::COMPOSER
            }
            OpenProxySettings => self.perform(worker, Action::ProxySettings, overlay | D::SETTINGS),
            ProxyAction { id, action } => {
                if self.proxy.open
                    && matches!(
                        action,
                        Action::ProxyToggle | Action::ProxyPing | Action::ProxyDelete
                    )
                    && let Some(index) = self.proxy.entries.iter().position(|e| e.id == id)
                {
                    self.proxy.selected = index;
                    interaction::perform(self, worker, action);
                }
                overlay | D::SETTINGS
            }
            SetProxyField { index, value } => {
                if let Some(form) = &mut self.proxy.form
                    && (1..form.field_count()).contains(&index)
                {
                    form.field = index;
                    form.error = None;
                    if let Some((buf, cursor, limit)) = form.active_text_mut() {
                        *buf = value
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(limit)
                            .collect();
                        *cursor = buf.len();
                    }
                }
                overlay
            }
            HideNotificationBody(hide) => {
                self.notifications.hide_body = hide;
                let changes = crate::config::Preferences {
                    hide_notification_body: Some(hide),
                    ..Default::default()
                };
                if !self.demo
                    && let Some(base) = &self.preference_dir
                    && let Err(err) = changes.save(base)
                {
                    self.notice_error = true;
                    self.notice = Some(format!("隐私设置仅在当前会话生效：{err}"));
                }
                D::SETTINGS | D::NOTICE
            }
            SetParallelDownloads(limit) => {
                if matches!(limit, 1 | 3 | 6) {
                    let changes = crate::config::Preferences {
                        parallel_downloads: Some(limit),
                        ..Default::default()
                    };
                    if !self.demo
                        && let Some(base) = &self.preference_dir
                        && let Err(err) = changes.save(base)
                    {
                        self.notice = Some(err);
                        self.notice_error = true;
                    } else {
                        self.parallel_downloads = limit;
                        self.pump_manual_downloads(worker);
                    }
                }
                D::SETTINGS | D::FILES | D::NOTICE
            }
            SetDownloadDirectory(path) => {
                if let Some(dir) = path
                    .to_str()
                    .filter(|_| path.is_absolute() && path.is_dir())
                {
                    let changes = crate::config::Preferences {
                        download_dir: Some(dir.to_owned()),
                        ..Default::default()
                    };
                    if !self.demo
                        && let Some(base) = &self.preference_dir
                        && let Err(err) = changes.save(base)
                    {
                        self.notice = Some(err);
                        self.notice_error = true;
                    } else {
                        self.download_dir = changes.download_dir;
                        self.notice_error = false;
                        self.notice = Some("已更新下载目录".into());
                    }
                } else {
                    self.notice = Some("请选择有效的本地文件夹".into());
                    self.notice_error = true;
                }
                D::SETTINGS | D::NOTICE
            }
            OpenStorageStats => {
                self.close_overlays();
                self.show_settings = true;
                self.service_storage(worker);
                overlay | D::SETTINGS
            }
            OptimizeStorage => {
                if self.show_settings && self.auth.state == "authorizationStateReady" {
                    self.parity.storage_confirmation = true;
                    self.confirm_storage_cleanup(worker);
                }
                overlay | D::SETTINGS
            }
            OpenInstantView(url) => {
                self.open_instant_view(worker, url);
                overlay
            }
            OpenMention(handle) => {
                self.search_mention(worker, &handle);
                navigation
            }
            OpenUrl(url) => {
                interaction::open_message_url(self, worker, &url);
                overlay
            }
            TriggerInlineButton {
                message_id,
                row,
                col,
            } => {
                interaction::inline_button(self, worker, message_id, row, col);
                overlay | D::COMPOSER
            }
            VotePoll {
                message_id,
                options,
            } => {
                if let Some(chat) = chat {
                    send_request(
                        self,
                        worker,
                        actions::set_poll_answer(chat, message_id, options),
                    );
                }
                timeline
            }
            PerformAction(action) => {
                let mask = match action {
                    Action::Write
                    | Action::Reply
                    | Action::Edit
                    | Action::React
                    | Action::Search
                    | Action::Complete(_) => D::COMPOSER | D::TIMELINE | D::CHAT_INFO,
                    Action::Menu
                    | Action::ChatMenu
                    | Action::MoreGlobal
                    | Action::MoreChats
                    | Action::QuickSwitch
                    | Action::Folders
                    | Action::Help
                    | Action::Settings => overlay | D::CHAT_LIST | D::SETTINGS,
                    Action::ToggleNotifications
                    | Action::CleanStorage
                    | Action::ConfirmStorage
                    | Action::CancelStorage => overlay | D::SETTINGS,
                    Action::TogglePin
                    | Action::ToggleMute
                    | Action::Archive
                    | Action::MarkUnread => D::CHAT_LIST | D::CHAT_INFO,
                    Action::Preview
                    | Action::PreviewNext
                    | Action::PreviewPrev
                    | Action::ZoomIn
                    | Action::ZoomOut
                    | Action::ZoomReset => overlay | D::MEDIA_READY | D::TIMELINE,
                    Action::History
                    | Action::Bottom
                    | Action::JumpToPinned
                    | Action::JumpToQuote
                    | Action::QuoteBack
                    | Action::ToggleSpoiler
                    | Action::ToggleMediaSpoiler => timeline,
                    Action::Copy | Action::SaveFileAs | Action::OpenExternal => D::NOTICE,
                    _ => navigation | D::AUTH | D::SETTINGS,
                };
                self.perform(worker, action, mask)
            }
        };
        if delta.contains(D::COMPOSER) {
            self.observe_draft(now);
        }
        delta
    }
    fn perform(&mut self, worker: &TdWorker, action: Action, mask: D) -> D {
        if interaction::perform(self, worker, action) {
            mask | D::NOTICE
        } else {
            D::default()
        }
    }
    pub fn send_auth_request(&mut self, worker: &TdWorker, request: Option<serde_json::Value>) {
        if let Some(request) = request
            && let Err(error) = worker.request(request)
        {
            self.auth.message = error;
            self.auth.is_error = true;
        }
    }
    pub fn select_chat(&mut self, worker: &TdWorker, id: i64) {
        self.close_overlays();
        self.selected_chat = Some(id);
        for request in self.open_selected() {
            send_request(self, worker, request);
        }
    }
}
