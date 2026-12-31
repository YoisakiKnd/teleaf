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
    ToggleCommandMenu,
    RunBotCommand {
        index: usize,
        send_now: bool,
    },
    DismissCompletion,
    SendInlineResult(usize),
    LoadMoreInlineResults,
    TriggerInlineBotButton,
    OpenMenuWebApp,
    OpenPollCreator,
    UpdatePollCreator {
        question: String,
        options: Vec<String>,
        is_anonymous: bool,
        allows_multiple_answers: bool,
        is_quiz: bool,
        correct_option: usize,
        explanation: String,
    },
    SubmitPollCreator,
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
    SetLanguage(crate::i18n::Lang),
    LoadProfile,
    UpdateProfileName {
        first_name: String,
        last_name: String,
    },
    UpdateProfileBio(String),
    UpdateProfileUsername(String),
    SetProfilePhoto(PathBuf),
    DeleteProfilePhoto,
    OpenContacts,
    ImportContact {
        phone: String,
        first_name: String,
        last_name: String,
    },
    RemoveContact(i64),
    StartPrivateChat(i64),
    CreateBasicGroup {
        title: String,
        user_ids: Vec<i64>,
    },
    CreateSupergroup {
        title: String,
        description: String,
        is_channel: bool,
        is_forum: bool,
    },
    CreateForumTopic(String),
    EditForumTopic {
        topic_id: i64,
        name: String,
    },
    ToggleForumTopicClosed {
        topic_id: i64,
        closed: bool,
    },
    LoadGroupMembers {
        more: bool,
    },
    SetGroupMemberAction {
        user_id: i64,
        action: crate::social::MemberAction,
    },
    UpdateChatInfo {
        title: Option<String>,
        description: Option<String>,
        photo: Option<PathBuf>,
    },
    LoadInviteLinks,
    CreateInviteLink {
        name: String,
        creates_join_request: bool,
    },
    LoadJoinRequests,
    ProcessJoinRequest {
        user_id: i64,
        approve: bool,
    },
    OpenFolderEditor(Option<i32>),
    SaveChatFolder(crate::social::FolderDraft),
    DeleteChatFolder(i32),
    ReorderChatFolders(Vec<i32>),
    LoadSecurityCenter,
    TerminateSession(i64),
    TerminateAllOtherSessions,
    SetPrivacyRule {
        kind: crate::security::PrivacyKind,
        level: crate::security::PrivacyLevel,
    },
    SetCloudPassword {
        old_password: String,
        new_password: String,
        hint: String,
    },
    SetLocalPasscode {
        current: String,
        new_passcode: String,
    },
    LockApp,
    UnlockApp(String),
    LoadAccounts,
    AddAccount(String),
    SwitchAccount(String),
    RemoveAccount(String),
    SetScheduleMode(Option<crate::security::SchedulingMode>),
    OpenScheduledMessages,
    SendScheduledNow(i64),
    RescheduleMessage {
        message_id: i64,
        send_date: i32,
    },
    DeleteScheduledMessage(i64),
    TranslateMessage(i64),
    SetTranslateLang(String),
    StartVoiceRecording,
    StopVoiceRecording,
    CancelVoiceRecording,
    SendRecordedVoice,
    SetUseSecretChats(bool),
    CreateSecretChat(i64),
    SetAutoDeleteTime {
        chat_id: i64,
        ttl: i32,
    },
    ToggleChecklistTask {
        message_id: i64,
        task_id: i32,
        done: bool,
    },
    OpenChatStories(i64),
    StepStory(isize),
    CloseStoryViewer,
    StartVoiceCall(i64),
    AcceptVoiceCall,
    DiscardVoiceCall,
    ToggleCallMute,
    CheckForUpdates,
    FinishUpdateCheck(crate::diagnostics::UpdateStatus),
    ExportCrashReport(Option<PathBuf>),
    ReportNotificationStatus(Result<String, String>),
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
                                | "updateUserFullInfo"
                                | "updateBasicGroupFullInfo"
                                | "updateSupergroupFullInfo"
                                | "updateUser"
                                | "stickers"
                                | "stickerSet"
                                | "chatMembers"
                                | "inlineQueryResults"
                                | "webAppOpenInfo"
                                | "updateCall"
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
                    && (self
                        .playback_path(chat_id, message_id, file_id, crate::store::MediaKind::Voice)
                        .is_some()
                        || self
                            .playback_path(
                                chat_id,
                                message_id,
                                file_id,
                                crate::store::MediaKind::Audio,
                            )
                            .is_some())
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
                self.completion.dismissed = false;
                self.completion.selected = 0;
                if self.draft.starts_with('/') && !self.chat_has_commands() && !self.demo {
                    self.request_chat_info(worker);
                }
                self.observe_completion(now);
                // The active row's draft preview observes the composer. Editing
                // does not change folder counts, chat order or the other rows.
                D::COMPOSER
            }
            ToggleCommandMenu => {
                self.toggle_command_menu(worker);
                D::COMPOSER | D::NOTICE
            }
            RunBotCommand { index, send_now } => {
                self.execute_bot_command(worker, index, send_now);
                D::COMPOSER | D::TIMELINE | D::NOTICE
            }
            DismissCompletion => {
                self.completion.dismissed = true;
                self.completion.command_menu_open = false;
                D::COMPOSER
            }
            SendInlineResult(index) => {
                self.send_inline_result(worker, index);
                D::COMPOSER | D::TIMELINE | D::NOTICE
            }
            LoadMoreInlineResults => {
                self.load_more_inline_results(worker);
                D::COMPOSER | D::NOTICE
            }
            TriggerInlineBotButton => {
                self.trigger_inline_bot_button(worker);
                navigation
            }
            OpenMenuWebApp => {
                if let Some(app_btn) = self
                    .store
                    .active_chat
                    .and_then(|id| self.store.chat(id))
                    .and_then(|c| c.menu_web_app.clone())
                {
                    self.open_web_app(worker, app_btn.bot_user_id, &app_btn.url);
                }
                D::NOTICE | D::OVERLAY
            }
            OpenPollCreator => {
                self.open_poll_creator(false, false);
                overlay
            }
            UpdatePollCreator {
                question,
                options,
                is_anonymous,
                allows_multiple_answers,
                is_quiz,
                correct_option,
                explanation,
            } => {
                if let Some(p) = &mut self.poll_creator {
                    p.question = question.chars().take(255).collect();
                    p.options = options
                        .into_iter()
                        .take(10)
                        .map(|o| o.chars().take(100).collect())
                        .collect();
                    if p.options.len() < 2 {
                        p.options.resize(2, String::new());
                    }
                    p.is_anonymous = is_anonymous;
                    if !p.force_quiz && !p.force_regular {
                        p.is_quiz = is_quiz;
                    }
                    p.allows_multiple_answers = !p.is_quiz && allows_multiple_answers;
                    p.correct_option = correct_option.min(p.options.len() - 1);
                    p.explanation = explanation.chars().take(200).collect();
                }
                overlay
            }
            SubmitPollCreator => {
                self.submit_poll_creator(worker);
                overlay | timeline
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
            SetLanguage(lang) => {
                self.language = lang;
                self.persist(crate::config::Preferences {
                    language: Some(lang.code().into()),
                    ..Default::default()
                });
                if self.auth.state == "authorizationStateReady" && !self.demo {
                    send_request(
                        self,
                        worker,
                        serde_json::json!({
                            "@type": "setOption",
                            "name": "language_pack_id",
                            "value": {"@type": "optionValueString", "value": lang.code()},
                            "@extra": "lightweight-option"
                        }),
                    );
                }
                D::SETTINGS | D::CHAT_LIST | D::ACTIVE_CHAT | D::CHAT_INFO | D::COMPOSER
            }
            LoadProfile => {
                self.load_my_profile(worker);
                D::SETTINGS | D::NOTICE
            }
            UpdateProfileName {
                first_name,
                last_name,
            } => {
                self.update_profile_name(worker, &first_name, &last_name);
                D::SETTINGS | D::NOTICE
            }
            UpdateProfileBio(bio) => {
                self.update_profile_bio(worker, &bio);
                D::SETTINGS | D::NOTICE
            }
            UpdateProfileUsername(username) => {
                self.update_profile_username(worker, &username);
                D::SETTINGS | D::NOTICE
            }
            SetProfilePhoto(path) => {
                self.update_profile_photo(worker, &path);
                D::SETTINGS | D::NOTICE | D::AVATARS
            }
            DeleteProfilePhoto => {
                self.delete_profile_photo(worker);
                D::SETTINGS | D::NOTICE | D::AVATARS
            }
            OpenContacts => {
                self.open_contacts(worker);
                overlay
            }
            ImportContact {
                phone,
                first_name,
                last_name,
            } => {
                self.import_contact(worker, &phone, &first_name, &last_name);
                overlay
            }
            RemoveContact(user_id) => {
                self.remove_contact(worker, user_id);
                overlay
            }
            StartPrivateChat(user_id) => {
                self.start_private_chat(worker, user_id);
                navigation
            }
            CreateBasicGroup { title, user_ids } => {
                self.create_basic_group(worker, &title, user_ids);
                navigation
            }
            CreateSupergroup {
                title,
                description,
                is_channel,
                is_forum,
            } => {
                self.create_supergroup(worker, &title, &description, is_channel, is_forum);
                navigation
            }
            CreateForumTopic(name) => {
                self.create_forum_topic(worker, &name);
                overlay | D::CHAT_INFO
            }
            EditForumTopic { topic_id, name } => {
                self.edit_forum_topic(worker, topic_id, &name);
                overlay | D::CHAT_INFO
            }
            ToggleForumTopicClosed { topic_id, closed } => {
                self.toggle_forum_topic_closed(worker, topic_id, closed);
                overlay | D::CHAT_INFO
            }
            LoadGroupMembers { more } => {
                self.load_group_members(worker, more);
                D::CHAT_INFO | D::NOTICE
            }
            SetGroupMemberAction { user_id, action } => {
                self.set_group_member_action(worker, user_id, action);
                D::CHAT_INFO | D::NOTICE
            }
            UpdateChatInfo {
                title,
                description,
                photo,
            } => {
                self.update_chat_info(
                    worker,
                    title.as_deref(),
                    description.as_deref(),
                    photo.as_deref(),
                );
                D::CHAT_INFO | D::CHAT_LIST | D::NOTICE
            }
            LoadInviteLinks => {
                self.load_invite_links(worker);
                D::CHAT_INFO | D::NOTICE
            }
            CreateInviteLink {
                name,
                creates_join_request,
            } => {
                self.create_invite_link(worker, &name, creates_join_request);
                D::CHAT_INFO | D::NOTICE
            }
            LoadJoinRequests => {
                self.load_join_requests(worker);
                D::CHAT_INFO | D::NOTICE
            }
            ProcessJoinRequest { user_id, approve } => {
                self.process_join_request(worker, user_id, approve);
                D::CHAT_INFO | D::NOTICE
            }
            OpenFolderEditor(folder_id) => {
                self.open_folder_editor(worker, folder_id);
                overlay
            }
            SaveChatFolder(draft) => {
                self.save_chat_folder(worker, draft);
                overlay | D::CHAT_LIST
            }
            DeleteChatFolder(folder_id) => {
                self.delete_chat_folder(worker, folder_id);
                overlay | D::CHAT_LIST
            }
            ReorderChatFolders(ids) => {
                self.reorder_chat_folders(worker, ids);
                overlay | D::CHAT_LIST
            }
            LoadSecurityCenter => {
                self.load_security_center(worker);
                D::SETTINGS | D::NOTICE
            }
            TerminateSession(id) => {
                self.terminate_session(worker, id);
                D::SETTINGS | D::NOTICE
            }
            TerminateAllOtherSessions => {
                self.terminate_other_sessions(worker);
                D::SETTINGS | D::NOTICE
            }
            SetPrivacyRule { kind, level } => {
                self.set_privacy_rule(worker, kind, level);
                D::SETTINGS | D::NOTICE
            }
            SetCloudPassword {
                old_password,
                new_password,
                hint,
            } => {
                self.set_cloud_password(worker, &old_password, &new_password, &hint);
                D::SETTINGS | D::NOTICE
            }
            SetLocalPasscode {
                current,
                new_passcode,
            } => {
                self.set_local_passcode(&current, &new_passcode);
                D::SETTINGS | D::NOTICE | D::AUTH
            }
            LockApp => {
                self.lock_app();
                D::AUTH | D::OVERLAY | D::NOTICE
            }
            UnlockApp(code) => {
                self.unlock_app(&code);
                D::AUTH | D::NOTICE
            }
            LoadAccounts => {
                if let Some(dir) = self.preference_dir.clone() {
                    self.accounts.load(&dir);
                    if let Some(uid) = self.store.me_user_id {
                        let name =
                            format!("{} {}", self.store.me_first_name, self.store.me_last_name);
                        self.accounts.sync_current_identity(
                            &dir,
                            uid,
                            &name,
                            &self.store.me_username,
                        );
                    }
                } else if self.demo && self.accounts.slots.is_empty() {
                    self.accounts.slots.push(crate::accounts::AccountSlot {
                        session_id: String::new(),
                        label: "演示账号".into(),
                        username: "teleaf_demo".into(),
                        user_id: 999,
                    });
                }
                D::SETTINGS
            }
            AddAccount(label) => {
                if let Some(dir) = self.preference_dir.clone() {
                    match self.accounts.add_account(&dir, &label) {
                        Ok(_) => {
                            self.auth.request_restart();
                            self.notice = Some("已创建新账号并切换会话".into());
                            self.notice_error = false;
                        }
                        Err(e) => {
                            self.notice = Some(e);
                            self.notice_error = true;
                        }
                    }
                } else if self.demo && self.accounts.slots.len() < crate::accounts::MAX_ACCOUNTS {
                    let idx = self.accounts.slots.len() + 1;
                    self.accounts.slots.push(crate::accounts::AccountSlot {
                        session_id: format!("demo-{idx}"),
                        label: if label.trim().is_empty() {
                            format!("演示账号 {idx}")
                        } else {
                            label.trim().chars().take(64).collect()
                        },
                        username: String::new(),
                        user_id: idx as i64,
                    });
                }
                D::SETTINGS | D::AUTH | D::NOTICE
            }
            SwitchAccount(session_id) => {
                if let Some(dir) = self.preference_dir.clone() {
                    match self.accounts.switch_to(&dir, &session_id) {
                        Ok(true) => {
                            self.auth.request_restart();
                            self.notice = Some("正在切换账号…".into());
                            self.notice_error = false;
                        }
                        Ok(false) => {}
                        Err(e) => {
                            self.notice = Some(e);
                            self.notice_error = true;
                        }
                    }
                } else if self.demo {
                    self.accounts.active_session = session_id;
                    self.notice = Some("已切换演示账号".into());
                }
                D::SETTINGS | D::AUTH | D::NOTICE
            }
            RemoveAccount(session_id) => {
                if let Some(dir) = self.preference_dir.clone() {
                    if let Err(e) = self.accounts.remove_account(&dir, &session_id) {
                        self.notice = Some(e);
                        self.notice_error = true;
                    } else {
                        self.notice = Some("已移除该账号记录".into());
                        self.notice_error = false;
                    }
                } else if self.demo && self.accounts.active_session != session_id {
                    self.accounts.slots.retain(|s| s.session_id != session_id);
                }
                D::SETTINGS | D::NOTICE
            }
            SetScheduleMode(mode) => {
                self.set_schedule_mode(mode);
                D::COMPOSER | D::NOTICE
            }
            OpenScheduledMessages => {
                self.open_scheduled_messages(worker);
                overlay
            }
            SendScheduledNow(id) => {
                self.send_scheduled_now(worker, id);
                overlay | timeline
            }
            RescheduleMessage {
                message_id,
                send_date,
            } => {
                self.reschedule_message(worker, message_id, send_date);
                overlay
            }
            DeleteScheduledMessage(id) => {
                self.delete_scheduled_message(worker, id);
                overlay
            }
            TranslateMessage(id) => {
                self.translate_message(worker, id);
                timeline
            }
            SetTranslateLang(lang) => {
                let clean: String = lang.trim().chars().take(16).collect();
                self.security.translate_lang = clean.clone();
                self.persist(crate::config::Preferences {
                    translate_lang: Some(clean),
                    ..Default::default()
                });
                D::SETTINGS | D::NOTICE
            }
            StartVoiceRecording => {
                self.start_voice_recording(now);
                D::COMPOSER | D::NOTICE
            }
            StopVoiceRecording => {
                self.stop_voice_recording(now, None);
                D::COMPOSER | D::NOTICE
            }
            CancelVoiceRecording => {
                self.cancel_voice_recording();
                D::COMPOSER | D::NOTICE
            }
            SendRecordedVoice => {
                self.send_recorded_voice(worker);
                D::COMPOSER | timeline
            }
            SetUseSecretChats(enabled) => {
                self.use_secret_chats = enabled;
                self.persist(crate::config::Preferences {
                    use_secret_chats: Some(enabled),
                    ..Default::default()
                });
                self.notice = Some(if enabled {
                    "已启用秘密聊天支持（重新连接后生效）".into()
                } else {
                    "已关闭秘密聊天支持".into()
                });
                self.notice_error = false;
                D::SETTINGS | D::NOTICE
            }
            CreateSecretChat(user_id) => {
                if !self.use_secret_chats && !self.demo {
                    self.notice = Some("请先在「设置 → 通知与隐私」中开启秘密聊天".into());
                    self.notice_error = true;
                } else if send_request(self, worker, actions::create_new_secret_chat(user_id)) {
                    self.notice = Some("正在创建端到端加密秘密聊天…".into());
                    self.notice_error = false;
                }
                D::CHAT_LIST | D::NOTICE
            }
            SetAutoDeleteTime { chat_id, ttl } => {
                if send_request(
                    self,
                    worker,
                    actions::set_chat_auto_delete_time(chat_id, ttl),
                ) {
                    self.notice = Some(if ttl == 0 {
                        "已关闭消息自动删除".into()
                    } else {
                        format!("已设置消息在 {} 天后自动删除", ttl / 86400)
                    });
                    self.notice_error = false;
                }
                D::CHAT_INFO | D::NOTICE
            }
            ToggleChecklistTask {
                message_id,
                task_id,
                done,
            } => {
                if let Some(chat_id) = chat {
                    let (done_ids, not_done_ids) = if done {
                        (vec![task_id], vec![])
                    } else {
                        (vec![], vec![task_id])
                    };
                    if send_request(
                        self,
                        worker,
                        actions::mark_checklist_tasks(chat_id, message_id, done_ids, not_done_ids),
                    ) {
                        for m in self
                            .store
                            .messages
                            .iter_mut()
                            .filter(|m| m.id == message_id)
                        {
                            if let Some(crate::store::Detail::Checklist { tasks, .. }) =
                                m.info.extras_mut().detail.as_deref_mut()
                                && let Some(t) = tasks.iter_mut().find(|t| t.id == task_id)
                            {
                                t.completed = done;
                            }
                        }
                        self.invalidate_timeline();
                    }
                }
                timeline
            }
            OpenChatStories(chat_id) => {
                self.open_chat_stories(worker, chat_id);
                overlay
            }
            StepStory(delta) => {
                self.step_story(worker, delta);
                overlay
            }
            CloseStoryViewer => {
                self.close_story_viewer(worker);
                overlay
            }
            StartVoiceCall(user_id) => {
                self.start_voice_call(worker, user_id);
                D::NOTICE | D::ACTIVE_CHAT | D::OVERLAY
            }
            AcceptVoiceCall => {
                self.accept_voice_call(worker);
                D::NOTICE | D::ACTIVE_CHAT | D::OVERLAY
            }
            DiscardVoiceCall => {
                self.discard_voice_call(worker);
                D::NOTICE | D::ACTIVE_CHAT | D::OVERLAY
            }
            ToggleCallMute => {
                self.toggle_call_mute();
                D::ACTIVE_CHAT | D::OVERLAY
            }
            CheckForUpdates => {
                if self.demo {
                    self.diagnostics.update_status = crate::diagnostics::UpdateStatus::UpToDate {
                        current: env!("CARGO_PKG_VERSION").into(),
                    };
                    self.notice = Some(self.diagnostics.update_status.label());
                    self.notice_error = false;
                } else {
                    self.diagnostics.update_status = crate::diagnostics::UpdateStatus::Checking;
                }
                D::SETTINGS | D::NOTICE
            }
            FinishUpdateCheck(status) => {
                let msg = status.label();
                let is_err = matches!(status, crate::diagnostics::UpdateStatus::Error(_));
                self.diagnostics.update_status = status;
                self.notice = Some(msg);
                self.notice_error = is_err;
                D::SETTINGS | D::NOTICE
            }
            ExportCrashReport(target_dir) => {
                let dest_dir = target_dir
                    .or_else(|| self.download_dir.as_ref().map(PathBuf::from))
                    .or_else(|| self.preference_dir.clone())
                    .unwrap_or_else(std::env::temp_dir);
                match crate::diagnostics::export_crash_report(
                    self.preference_dir.as_deref(),
                    &dest_dir,
                    env!("CARGO_PKG_VERSION"),
                ) {
                    Ok(path) => {
                        let shown = path.display().to_string();
                        self.diagnostics.last_exported_report = Some(shown.clone());
                        self.notice = Some(format!("已导出脱敏崩溃报告：{shown}"));
                        self.notice_error = false;
                    }
                    Err(err) => {
                        self.notice = Some(err);
                        self.notice_error = true;
                    }
                }
                D::SETTINGS | D::NOTICE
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
            ReportNotificationStatus(status) => {
                self.diagnostics.last_notification_status = Some(status.clone());
                match status {
                    Ok(msg) => {
                        self.notice = Some(msg);
                        self.notice_error = false;
                    }
                    Err(err) => {
                        self.notice = Some(err);
                        self.notice_error = true;
                    }
                }
                D::SETTINGS | D::NOTICE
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
