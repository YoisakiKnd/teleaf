//! Semantic actions shared by the terminal and native clients.
use crate::{Action, CoreState, InputMode, TdWorker, actions, send_request, submit_composer, text};
impl CoreState {
    pub fn pinned_target(&self) -> Option<i64> {
        self.store
            .chat(self.store.active_chat?)?
            .pinned_message
            .as_ref()
            .map(|pin| pin.id)
    }
    pub fn quote_target(&self) -> Option<i64> {
        let reply = self.selected_message()?.info.extras().reply.as_ref()?;
        ((!self.show_search || self.inline_search)
            && (reply.chat_id == 0 || Some(reply.chat_id) == self.store.active_chat)
            && reply.message_id != 0)
            .then_some(reply.message_id)
    }
}

pub fn open_attachments(app: &mut CoreState, photos: bool) {
    let reply = if let InputMode::Reply(id) = app.input_mode {
        Some(id)
    } else {
        None
    };
    app.close_overlays();
    app.attachments = Some(crate::attachments::Picker::new(photos, reply));
}

pub fn begin_input(app: &mut CoreState, mode: InputMode) {
    app.completion.reset_interaction();
    if matches!(mode, InputMode::Send | InputMode::Reply(_)) {
        app.reply_quote = None;
    }
    if app.input_mode != mode {
        if matches!(mode, InputMode::Send | InputMode::Reply(_)) {
            if matches!(
                app.input_mode,
                InputMode::Edit(_) | InputMode::Search | InputMode::React(_)
            ) {
                finish_input(app);
            }
        } else {
            if app.suspended_input.is_none()
                && let Some((saved, _, cursor)) = app.draft_source()
            {
                app.suspended_input = Some((saved, std::mem::take(&mut app.draft), cursor));
            }
            app.draft.clear();
            app.draft_cursor = usize::MAX;
        }
    }
    app.clear_selection();
    app.input_mode = mode;
    app.composer_focus = true;
    app.focus_messages = true;
}

pub fn finish_input(app: &mut CoreState) {
    if app.suspended_input.is_none() {
        app.reply_quote = None;
    }
    app.completion.reset_interaction();
    app.clear_reactions();
    app.clear_selection();
    app.draft.clear();
    app.draft_cursor = usize::MAX;
    app.input_mode = InputMode::Off;
    app.composer_focus = false;
    if let Some((mode, draft, cursor)) = app.suspended_input.take() {
        app.input_mode = mode;
        app.draft = draft;
        app.draft_cursor = cursor;
        app.composer_focus = true;
    }
}

pub fn zoomable(app: &CoreState) -> bool {
    app.preview_message
        .and_then(|id| app.preview_messages().iter().find(|m| m.id == id))
        .and_then(|m| m.media.as_ref())
        .is_some_and(|m| {
            matches!(
                m.kind,
                crate::store::MediaKind::Photo | crate::store::MediaKind::Sticker
            )
        })
}

pub fn open_message_url(app: &mut CoreState, worker: &TdWorker, url: &str) -> bool {
    if let Some(id) = url
        .strip_prefix("tg://user?id=")
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|id| *id > 0)
    {
        app.start_link(
            worker,
            String::new(),
            serde_json::json!({"@type":"createPrivateChat","user_id":id,"force":true}),
        );
        true
    } else if crate::sync::internal_link(url) {
        let url = if url.starts_with("t.me/") {
            format!("https://{url}")
        } else {
            url.into()
        };
        app.start_link(worker, url.clone(), actions::get_internal_link_type(&url));
        true
    } else {
        external_link(app, url)
    }
}
pub fn external_link(app: &mut CoreState, url: &str) -> bool {
    let allowed = text::web_url(url)
        || (["tg://", "mailto:", "tel:"]
            .iter()
            .any(|scheme| url.starts_with(scheme))
            && !url.contains(|ch: char| ch.is_whitespace() || ch.is_control()));
    let result = if allowed {
        app.host.open_url(url)
    } else {
        Err("链接地址无效".into())
    };
    match result {
        Ok(()) => app.notice = Some(format!("已打开链接：{url}")),
        Err(error) => {
            app.notice = Some(error);
            app.notice_error = true;
        }
    }
    true
}

pub fn poll_attachments(app: &mut CoreState, worker: &TdWorker) -> bool {
    let Some(picker) = &mut app.attachments else {
        return false;
    };
    let Some(job) = &picker.preparing else {
        return false;
    };
    let result = match job.result.try_recv() {
        Ok(result) => result,
        Err(std::sync::mpsc::TryRecvError::Empty) => return false,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("图片压缩已中断".into()),
    };
    picker.preparing = None;
    match result {
        Ok(photos) => submit_attachments(app, worker, photos),
        Err(error) => picker.error = Some(error),
    }
    true
}

fn submit_attachments(
    app: &mut CoreState,
    worker: &TdWorker,
    photos: Vec<crate::attachments::PreparedPhoto>,
) {
    let Some(chat) = app.store.active_chat else {
        return;
    };
    if !app.check_attachment_submission() {
        return;
    }
    let picker = app.attachments.as_mut().unwrap();
    let mut request = match picker.submit(chat, &photos) {
        Ok(request) => request,
        Err(error) => {
            picker.error = Some(error);
            return;
        }
    };
    let tag = app.clipboard.upload_tag();
    request["@extra"] = serde_json::json!(tag);
    if send_request(app, worker, request) {
        let picker = app.attachments.take().unwrap();
        app.preview_generation = app.preview_generation.wrapping_add(1);
        app.clipboard.cancel();
        let mut staged = picker
            .clipboard_images
            .iter()
            .filter(|file| request_uses_source(&picker.selected, &photos, &file.path))
            .cloned()
            .collect::<Vec<_>>();
        staged.extend(photos.into_iter().filter_map(|photo| photo.staged));
        if !staged.is_empty() {
            app.clipboard.submitted(tag.clone(), staged);
        }
        if picker.consume_path_draft {
            finish_input(app);
            if app.input_mode == InputMode::Off {
                app.input_mode = InputMode::Send;
                app.composer_focus = true;
            }
        }
        app.retain_attachment(chat, tag, picker);
        app.notice = Some("附件已提交，上传结果见聊天记录".into());
    } else if let Some(picker) = &mut app.attachments {
        picker.error = app.notice.clone();
    }
}

fn request_uses_source(
    selected: &[std::path::PathBuf],
    photos: &[crate::attachments::PreparedPhoto],
    path: &std::path::Path,
) -> bool {
    photos.is_empty()
        || std::fs::canonicalize(path).is_ok_and(|path| {
            selected
                .iter()
                .zip(photos)
                .any(|(source, photo)| *source == path && photo.staged.is_none())
        })
}

pub fn perform(app: &mut CoreState, worker: &TdWorker, action: Action) -> bool {
    if action == Action::Cancel {
        app.quick_message.cancel_preparation();
    }
    if action == Action::Edit && app.selected_message().is_some_and(|m| !m.editable_text()) {
        app.notice = Some("当前仅支持编辑文字消息".into());
        return true;
    }
    if !crate::menu::authorize(app, worker, action) {
        return true;
    }
    if let Action::CopyCode(index) = action {
        let Some(message) = app.selected_message() else {
            return false;
        };
        let Some(entity) = message.info.extras().entities.get(index) else {
            return false;
        };
        if !matches!(
            entity.kind,
            crate::store::EntityKind::Pre(_) | crate::store::EntityKind::Code
        ) {
            return false;
        }
        let Some(code) = message.text.get(entity.start..entity.end) else {
            return false;
        };
        let result = app.host.write_clipboard_text(code);
        app.notice_error = result.is_err();
        app.notice = Some(result.map_or_else(|error| error, |()| "已复制代码".into()));
        return true;
    }
    if app.operation(worker, action) {
        return true;
    }
    if matches!(action, Action::ZoomIn | Action::ZoomOut | Action::ZoomReset) && !zoomable(app) {
        return false;
    }
    match action {
        Action::ReviewFailed(id) => app.review_failed(worker, id),
        Action::CopyFailed(id) => app.copy_failed(id),
        Action::DiscardFailed(id) => app.discard_failed(id),
        Action::RecoverDraft => {
            app.recover_failed_draft();
        }
        Action::DiscardRecovery => {
            app.discard_checkpoint();
        }
        Action::Complete(i) => {
            app.accept_completion_with_worker(worker, i);
        }
        Action::ToggleCommandMenu => {
            app.toggle_command_menu(worker);
        }
        Action::LoadMoreInlineResults => {
            app.load_more_inline_results(worker);
        }
        Action::TriggerInlineBotButton => {
            app.trigger_inline_bot_button(worker);
        }
        Action::OpenPollCreator => {
            app.open_poll_creator(false, false);
        }
        Action::TranslateMessage => {
            if let Some(id) = app.selected_message {
                app.translate_message(worker, id);
            }
        }
        Action::OpenScheduledMessages => {
            app.open_scheduled_messages(worker);
        }
        Action::OpenMenuWebApp => {
            if let Some(app_btn) = app
                .store
                .active_chat
                .and_then(|id| app.store.chat(id))
                .and_then(|c| c.menu_web_app.clone())
            {
                app.open_web_app(worker, app_btn.bot_user_id, &app_btn.url);
            }
        }
        Action::BotToggle => app.toggle_keyboard(),
        Action::BotSend(i) => app.send_button(worker, i),
        Action::Submit => {
            if app.sticker_picker {
                crate::stickers::close(app);
            }
            if app.input_mode == InputMode::Off {
                begin_input(app, InputMode::Send);
            }
            return submit_composer(app, worker);
        }
        Action::Confirm => {
            if app.attachments.is_some() {
                if !app.check_attachment_submission() {
                    return false;
                }
                let budget = app.attachment_budget();
                let picker = app.attachments.as_mut().unwrap();
                if picker.preparing.is_some() {
                    return false;
                }
                if picker.photos {
                    match picker.prepare_and_wake(
                        &app.photo_worker_busy,
                        budget,
                        Some(app.host.waker()),
                    ) {
                        Ok(worker) => app.photo_worker = Some(worker),
                        Err(error) => picker.error = Some(error),
                    }
                } else {
                    submit_attachments(app, worker, Vec::new());
                }
            } else if (app.confirm_delete_many && app.confirm_delete.is_some())
                || (app.forward_many && app.forward_message.is_some())
            {
                app.confirm_batch(worker);
            } else if let Some(message_id) = app.confirm_delete {
                if let Some(chat) = app.store.active_chat {
                    let ids = if app.confirm_delete_many && !app.multi_select.is_empty() {
                        app.multi_select.clone()
                    } else {
                        vec![message_id]
                    };
                    if send_request(
                        app,
                        worker,
                        actions::delete_many(chat, ids, app.delete_revoke),
                    ) {
                        app.confirm_delete = None;
                        if app.confirm_delete_many {
                            app.confirm_delete_many = false;
                            app.multi_select.clear();
                        }
                    }
                }
            } else if let Some(message_id) = app.forward_message {
                if let (Some(from), Some(to)) = (app.store.active_chat, app.selected_chat) {
                    let ids = if app.forward_many && !app.multi_select.is_empty() {
                        app.multi_select.clone()
                    } else {
                        vec![message_id]
                    };
                    if send_request(
                        app,
                        worker,
                        actions::forward_many_with_options(
                            from,
                            ids,
                            to,
                            app.forward.copy,
                            app.forward.strip,
                        ),
                    ) {
                        app.forward_message = None;
                        app.forward = Default::default();
                        if app.forward_many {
                            app.forward_many = false;
                            app.multi_select.clear();
                        }
                        app.selected_chat = app.store.active_chat;
                        app.reveal_chat = true;
                    }
                }
            } else if app.sticker_picker {
                if let Some(sticker) = app.sticker_items().get(app.sticker_cursor)
                    && let Some(chat) = app.store.active_chat
                {
                    let (request, notice, refresh) = if sticker.is_animation {
                        (
                            actions::send_animation(
                                chat,
                                sticker.file_id,
                                sticker.width,
                                sticker.height,
                                sticker.duration,
                            ),
                            "GIF 已提交",
                            actions::saved_animations(),
                        )
                    } else {
                        (
                            actions::send_sticker(
                                chat,
                                sticker.file_id,
                                &sticker.emoji,
                                sticker.width,
                                sticker.height,
                            ),
                            "贴纸已提交",
                            actions::recent_stickers(),
                        )
                    };
                    if send_request(app, worker, request) {
                        app.notice = Some(notice.into());
                        send_request(app, worker, refresh);
                    }
                }
            } else if app.auth.setup.is_some() || app.auth.state != "authorizationStateReady" {
                let request = app.auth.submit();
                app.send_auth_request(worker, request);
            } else {
                return submit_composer(app, worker);
            }
        }
        Action::AttachmentPhotos | Action::AttachmentFiles => {
            if let Some(picker) = &mut app.attachments {
                picker.set_photos(action == Action::AttachmentPhotos);
            }
        }
        Action::PasteClipboard => {
            crate::start_clipboard_paste(app);
        }
        Action::AttachmentParent => {
            if let Some(picker) = &mut app.attachments
                && let Some(parent) = picker.directory.parent()
            {
                picker.navigate(parent.to_path_buf());
            }
        }
        Action::StickerPrevious => return crate::stickers::cycle_tab(app, worker, -1),
        Action::StickerNext => return crate::stickers::cycle_tab(app, worker, 1),
        Action::StickerSearch => crate::stickers::search(app, worker),
        Action::StickerFavorite => crate::stickers::favorite(app, worker),
        Action::Cancel => {
            if app.has_overlay() {
                app.dismiss_overlay();
            } else if app.auth.setup.is_some() {
                app.auth.cancel_setup();
            } else if app.input_mode != InputMode::Off {
                finish_input(app);
            } else {
                return false;
            }
        }
        Action::Back if app.auth.setup.is_some() || app.auth.state != "authorizationStateReady" => {
            return app.auth.back();
        }
        Action::Back => {
            app.composer_focus = false;
            app.focus_messages = false;
        }
        Action::Bottom => {
            app.return_to_latest(worker);
            app.quote_back = None;
            app.timeline_anchor = None;
            app.pending_messages = 0;
        }
        Action::Menu => {
            crate::menu::open_message(app, worker);
        }
        Action::ChatMenu => {
            crate::menu::open(app, worker, crate::menu::Scope::Chat);
        }
        Action::Folders => {
            app.close_overlays();
            app.show_folders = true;
            app.folder_cursor = app
                .store
                .chat_lists()
                .iter()
                .position(|(list, _)| *list == app.store.selected_list)
                .unwrap_or(0);
        }
        Action::CycleTheme | Action::ToggleMouse => return false,
        Action::QuickSwitch => {
            if app.quick_switcher.is_some() {
                app.close_quick_switcher();
            } else {
                app.close_overlays();
                app.reset_quick_search();
                app.quick_switcher = Some(crate::QuickSwitcher::default());
            }
        }
        Action::ChatInfo => {
            if app.store.active_chat.is_none() {
                app.notice = Some("请先打开一个会话".into());
            } else {
                let next = !app.show_chat_info;
                if next && app.chat_info_modal {
                    app.close_overlays();
                }
                app.show_chat_info = next;
                if next {
                    app.request_chat_info(worker);
                }
            }
        }
        Action::JumpToQuote => {
            return app
                .quote_target()
                .is_some_and(|id| jump_reference(app, worker, id));
        }
        Action::JumpToPinned => {
            return app
                .pinned_target()
                .is_some_and(|id| jump_reference(app, worker, id));
        }
        Action::CommentThread => {
            return app
                .selected_message()
                .filter(|msg| msg.info.can_get_thread && app.active_thread.is_none())
                .map(|msg| msg.id)
                .is_some_and(|id| app.open_discussion(worker, id));
        }
        Action::ToggleMute => app.toggle_chat_setting(worker, false),
        Action::TogglePin => app.toggle_chat_setting(worker, true),
        Action::DismissPinBanner => {
            app.collapsed_pin_chat = app.store.active_chat;
        }
        Action::QuickReact(index) => return app.pick_reaction(worker, index),
        Action::MoreGlobal => {
            app.more_global(worker);
        }
        Action::CycleMediaFilter => app.parity.filter = app.parity.filter.next(),
        Action::CleanStorage => {
            if app.show_settings && app.auth.state == "authorizationStateReady" {
                app.parity.storage_confirmation = true;
            }
        }
        Action::ConfirmStorage => app.confirm_storage_cleanup(worker),
        Action::CancelStorage => app.parity.storage_confirmation = false,
        Action::ToggleMultiSelect => {
            app.cancel_checked_copy();
            if !app.multi_select.is_empty() {
                app.multi_select.clear();
            } else if let Some(id) = app.selected_message {
                if matches!(
                    app.input_mode,
                    InputMode::Search | InputMode::Edit(_) | InputMode::React(_)
                ) {
                    finish_input(app);
                }
                app.clear_selection();
                app.composer_focus = false;
                app.multi_select.push(id);
                app.notice = Some("多选模式：Space/点击勾选 · Esc 取消".into());
            } else {
                app.notice = Some("请先选择一条消息".into());
            }
        }
        Action::MultiClear => {
            app.cancel_checked_copy();
            app.multi_select.clear();
        }
        Action::MultiCopy => {
            if !app.multi_select.is_empty() {
                let mut combined = String::new();
                let mut ids = Vec::new();
                for msg in app.active_messages() {
                    if app.multi_select.contains(&msg.id) && !msg.text.is_empty() {
                        ids.push(msg.id);
                        if !combined.is_empty() {
                            combined.push('\n');
                        }
                        combined.push_str(
                            msg.info
                                .caption_start
                                .and_then(|start| msg.text.get(start..))
                                .unwrap_or(&msg.text),
                        );
                    }
                }
                if combined.is_empty() {
                    app.notice = Some("所选消息没有可复制的文字".into());
                } else {
                    app.start_checked_copy(worker, ids, combined, true);
                }
            }
        }
        Action::MultiForward => {
            if let Some(&first) = app.multi_select.first() {
                app.invalidate_overlay();

                app.forward_many = true;
                app.forward_message = Some(first);
                app.reveal_chat = true;
                app.start_batch(worker, true);
            }
        }
        Action::MultiDelete => {
            if let Some(&first) = app.multi_select.first() {
                app.invalidate_overlay();

                app.confirm_delete_many = true;
                app.confirm_delete = Some(first);
                app.start_batch(worker, false);
            }
        }
        Action::OpenMessageLink => {
            let items = app
                .selected_message()
                .map(crate::store::Message::links_and_mentions)
                .unwrap_or_default();
            if items.is_empty() {
                app.notice = Some("当前消息没有链接或提及".into());
            } else if items.len() == 1
                && let crate::store::LinkItem::Url(url) = &items[0]
            {
                open_message_url(app, worker, url);
            } else {
                app.close_overlays();
                app.link_picker = Some(crate::LinkPicker { items, selected: 0 });
            }
        }
        Action::InlineButtons => {
            if let Some(message) = app
                .selected_message()
                .filter(|message| message.inline_buttons().next().is_some())
            {
                let id = message.id;
                app.close_overlays();
                app.inline_picker = Some(crate::InlinePicker {
                    message: id,
                    selected: 0,
                });
            } else {
                app.notice = Some("当前消息没有 Bot 按钮".into());
            }
        }
        Action::OpenInstantViewBrowser => {
            if let Some(url) = app.instant_view.as_ref().map(|reader| reader.url.clone()) {
                return open_message_url(app, worker, &url);
            }
            return false;
        }
        Action::CloseInstantView => {
            if app.instant_view.is_some() {
                app.close_overlays();
            }
        }
        Action::SaveFileAs => app.save_selected_file(),
        Action::PreviewPrev | Action::PreviewNext => {
            let direction = if action == Action::PreviewNext { 1 } else { -1 };
            if let Some(request) = app.step_preview(direction) {
                app.submit_preview_download(worker, request);
            }
        }
        Action::ProxySettings => app.open_proxy_modal(worker),
        Action::ProxyAdd => app.start_add_proxy(false),
        Action::ProxyImportEnv => app.start_add_proxy(true),
        Action::ProxyToggle => app.toggle_selected_proxy(worker),
        Action::ProxyPing => app.ping_selected_proxy(worker),
        Action::ProxyDelete => app.remove_selected_proxy(worker),
        Action::ProxyDisableAll => app.disable_all_proxies(worker),
        Action::ProxySubmit => {
            app.submit_proxy_form(worker);
        }
        Action::ProxyCancelForm => {
            app.proxy.form = None;
        }
        Action::ProxyKindPrev => {
            if let Some(form) = &mut app.proxy.form {
                form.kind = form.kind.prev();
                form.field = form.field.min(form.field_count() - 1);
            }
        }
        Action::ProxyKindNext => {
            if let Some(form) = &mut app.proxy.form {
                form.kind = form.kind.next();
                form.field = form.field.min(form.field_count() - 1);
            }
        }
        Action::Topics => {
            if let Some(chat_id) = app.store.active_chat
                && app.store.chat(chat_id).is_some_and(|chat| chat.is_forum)
            {
                app.close_overlays();
                app.show_topics = true;
                app.topic_cursor = 0;
                app.request_forum_topics(worker, chat_id);
            } else {
                app.notice = Some("当前会话不是话题群".into());
            }
        }
        Action::ExitTopic => app.exit_forum_topic(worker),
        Action::ExitThread => app.exit_discussion(worker),
        Action::JumpToMessage => {
            if let Some(target) = app.selected_message {
                app.jump_to(worker, target);
            }
        }
        Action::ClearSearch => {
            app.clear_message_search();
            app.invalidate_timeline();
            app.timeline_anchor = None;
            app.clear_selection();
        }
        Action::Settings => {
            app.close_overlays();
            app.show_settings = true;
        }
        Action::Help => {
            app.close_overlays();
            app.show_help = true;
        }
        Action::ApiSetup if app.demo => {
            app.notice = Some("离线演示无需 API 配置".into());
        }
        Action::ApiSetup => {
            app.close_overlays();
            app.auth.begin_setup();
        }
        Action::NextField => {
            app.auth.key(crate::text::EditKey::Tab);
        }
        Action::NewLogin => app.auth.choose_new_login(),
        Action::ToggleSidebar => {
            if app.store.active_chat.is_some() {
                app.sidebar_hidden = !app.sidebar_hidden;
                if app.sidebar_hidden {
                    app.focus_messages = true;
                }
            }
        }
        Action::ToggleNotifications => {
            app.notifications.toggle();
            app.persist(crate::config::Preferences {
                notifications_enabled: Some(app.notifications.enabled),
                ..Default::default()
            });
            if app.auth.state == "authorizationStateReady" && !app.demo {
                for request in app.notifications.requests() {
                    send_request(app, worker, request);
                }
            }
        }
        Action::OpenLink => {
            let url = if app.auth.setup.is_some() || app.show_settings {
                "https://my.telegram.org/apps"
            } else {
                app.auth
                    .confirmation_link
                    .as_deref()
                    .unwrap_or("https://my.telegram.org/apps")
            };
            if let Err(error) = app.host.open_url(url) {
                app.notice = Some(error);
            }
        }
        Action::MoreChats => {
            if app.store.exhausted_lists.contains(&app.store.selected_list) {
                app.notice = Some("这个分组的会话已全部加载".into());
            } else {
                app.load_chat_list(worker, app.store.selected_list);
            }
        }
        Action::ClearMentions => {
            app.clear_mentions(worker);
        }
        Action::ZoomIn => return app.preview_view.step(1),
        Action::ZoomOut => return app.preview_view.step(-1),
        Action::ZoomReset => {
            let changed = app.preview_view != crate::media::View::default();
            app.preview_view = crate::media::View::default();
            return changed;
        }
        Action::ToggleSpoiler | Action::ToggleMediaSpoiler => {
            let Some(message) = app.selected_message().filter(|m| m.has_spoiler()) else {
                return false;
            };
            let id = message.id;
            let revealed = if action == Action::ToggleMediaSpoiler || !message.has_text_spoiler() {
                if !message.info.extras().media_spoiler {
                    return false;
                }
                &mut app.revealed_media
            } else {
                &mut app.revealed_spoilers
            };
            if !revealed.remove(&id) {
                if revealed.len() >= 128 {
                    revealed.clear();
                }
                revealed.insert(id);
            }
            if app.preview_message == app.selected_message
                && app.selected_message().is_some_and(|m| app.media_hidden(m))
            {
                app.close_preview();
            }
        }
        Action::OpenExternal => app.open_selected_external(),
        Action::Preview => {
            if app.selected_message().is_some_and(|m| app.media_hidden(m)) {
                return perform(app, worker, Action::ToggleMediaSpoiler);
            }
            if let Some((id, active)) = app.selected_message().and_then(|msg| {
                let media = msg.media.as_ref()?;
                let (file_id, path) = media.detail_file();
                (media.kind.is_large_file() && path.is_none()).then(|| {
                    (
                        file_id,
                        app.large_file_pending(file_id)
                            || msg
                                .info
                                .extras()
                                .media_meta
                                .as_ref()
                                .is_some_and(|meta| meta.downloading),
                    )
                })
            }) {
                app.control_large_file(worker, id, active);
            } else if let Some(request) = app.preview_selected() {
                app.submit_preview_download(worker, request);
            }
        }
        _ => {
            if app.store.active_chat.is_none() {
                app.notice = Some("请先打开一个会话".into());
                return true;
            }
            match action {
                Action::Write => begin_input(app, InputMode::Send),
                Action::Reply => {
                    if let Some(id) = app.selected_message {
                        begin_input(app, InputMode::Reply(id));
                    }
                }
                Action::Retry => {
                    if let Some(message) = app.selected_message() {
                        if message.retryable() {
                            send_request(
                                app,
                                worker,
                                actions::resend(
                                    app.store.active_chat.expect("active chat"),
                                    message.id,
                                ),
                            );
                        } else if let crate::store::Sending::Failed { reason, .. } =
                            &message.info.sending
                        {
                            app.notice = Some(format!("暂不能重试：{reason}"));
                        } else {
                            app.notice = Some("这条消息没有发送失败".into());
                        }
                    }
                }
                Action::QuoteBack => {
                    if let Some(position) = app.quote_back.take() {
                        if let Some(id) = position.selected
                            && !app.store.messages.iter().any(|message| message.id == id)
                        {
                            if position.anchor.is_none() {
                                app.return_to_latest(worker);
                                app.timeline_anchor = None;
                            } else {
                                app.jump_to(worker, id);
                            }
                        } else {
                            app.timeline_anchor = position.anchor;
                            app.selected_message = position.selected;
                            app.reveal_message = false;
                        }
                    }
                }
                Action::React => {
                    if let Some(id) = app.selected_message {
                        begin_input(app, InputMode::React(id));
                        app.request_reactions(worker, id);
                    }
                }
                Action::Edit => {
                    if let Some((id, value)) = app
                        .selected_message()
                        .filter(|m| m.editable_text())
                        .map(|m| (m.id, m.edit_markdown()))
                    {
                        begin_input(app, InputMode::Edit(id));
                        app.draft = value;
                        app.draft_cursor = usize::MAX;
                    } else {
                        app.notice = Some("当前仅支持编辑文字消息".into());
                    }
                }
                Action::Delete => {
                    app.invalidate_overlay();

                    if let Some(p) = crate::menu::permissions(app) {
                        app.delete_revoke = p.delete_for_all;
                        app.delete_toggle = p.delete_for_self && p.delete_for_all;
                        app.confirm_delete = app.selected_message;
                    }
                }
                Action::Forward => {
                    app.invalidate_overlay();

                    app.forward_message = app.selected_message;
                    app.reveal_chat = true;
                }
                Action::SaveMessage | Action::Repeat => {
                    crate::quick_message::start(app, worker, action);
                }
                Action::Copy => {
                    app.notice_error = false;
                    if let Some(msg) = app.selected_message() {
                        app.notice = Some(
                            match app.host.write_clipboard_text(
                                msg.info
                                    .caption_start
                                    .and_then(|start| msg.text.get(start..))
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(&msg.text),
                            ) {
                                Ok(()) => "已复制文字".into(),
                                Err(e) => e,
                            },
                        );
                    }
                }
                Action::Search => {
                    if app.chat_info_modal {
                        app.show_chat_info = false;
                    }
                    begin_input(app, InputMode::Search);
                }
                Action::Photo => open_attachments(app, true),
                Action::File => open_attachments(app, false),
                Action::Stickers => {
                    if app.sticker_picker {
                        crate::stickers::close(app);
                    } else {
                        crate::stickers::open(app, worker);
                    }
                }
                Action::History => {
                    if let Some(request) = app.load_older()
                        && !send_request(app, worker, request)
                    {
                        app.history_loading = false;
                    }
                }
                _ => return false,
            }
        }
    }
    true
}

pub fn select_folder(app: &mut CoreState, worker: &TdWorker, list: crate::store::ChatList) -> bool {
    let changed = app.store.select_list(list);
    let overlay = app.show_folders;
    app.close_overlays();
    if changed {
        app.selected_chat = app.store.chat_ids().next();
        app.reveal_chat = true;
        if !app.store.exhausted_lists.contains(&list) {
            send_request(app, worker, actions::load_chat_list(list));
        }
    }
    changed || overlay
}
pub fn jump_reference(app: &mut CoreState, worker: &TdWorker, id: i64) -> bool {
    app.quote_back.get_or_insert(crate::ReadingPosition {
        anchor: app.timeline_anchor,
        selected: app.selected_message,
    });
    app.jump_to(worker, id)
}
pub fn inline_button(
    app: &mut CoreState,
    worker: &TdWorker,
    message_id: i64,
    row: usize,
    col: usize,
) -> bool {
    let button = app
        .active_messages()
        .iter()
        .find(|m| m.id == message_id)
        .and_then(|m| m.info.extras().inline_keyboard.get(row))
        .and_then(|r| r.get(col))
        .cloned();
    let Some(button) = button else {
        return false;
    };
    if app.inline_picker.is_some() {
        app.close_overlays();
    }
    match button.kind {
        crate::store::InlineButtonKind::Url(url) if !url.is_empty() => {
            open_message_url(app, worker, &url)
        }
        crate::store::InlineButtonKind::CopyText(s) => {
            if app.protected_chat()
                || app
                    .active_messages()
                    .iter()
                    .any(|m| m.id == message_id && m.copy_restricted())
            {
                app.notice_error = true;
                app.notice = Some("该消息禁止复制".into());
                return true;
            }
            let result = app.host.write_clipboard_text(&s);
            app.notice_error = result.is_err();
            app.notice =
                Some(result.map_or_else(|e| format!("复制失败：{e}"), |_| "已复制按钮文本".into()));
            true
        }
        crate::store::InlineButtonKind::WebApp(url) => {
            let bot_user_id = app
                .active_messages()
                .iter()
                .find(|m| m.id == message_id)
                .and_then(|m| {
                    let via = m.info.extras().via_bot_user_id;
                    if via > 0 {
                        Some(via)
                    } else if let Some(crate::store::Sender::User(uid)) = m.sender {
                        Some(uid)
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    app.store
                        .chat(app.store.active_chat?)
                        .and_then(|c| match c.peer {
                            Some(crate::store::ChatPeer::Private(uid)) => Some(uid),
                            _ => None,
                        })
                })
                .unwrap_or(0);
            app.open_web_app(worker, bot_user_id, &url)
        }
        crate::store::InlineButtonKind::LoginUrl(url) => {
            let result = if url.starts_with("https://") && text::web_url(&url) {
                app.host.open_url(&url)
            } else {
                Err("仅允许有效 HTTPS 链接".into())
            };
            app.notice_error = result.is_err();
            app.notice = Some(result.map_or_else(|e| e, |_| "已请求浏览器打开机器人链接".into()));
            true
        }
        crate::store::InlineButtonKind::SwitchInline(query) => {
            let bot = app
                .active_messages()
                .iter()
                .find(|m| m.id == message_id)
                .and_then(|m| {
                    let id = m.info.extras().via_bot_user_id;
                    if id > 0 {
                        Some(crate::store::Sender::User(id))
                    } else {
                        m.sender
                    }
                })
                .and_then(|s| app.store.handle(s))
                .or_else(|| {
                    app.store
                        .chat(app.store.active_chat?)
                        .filter(|c| matches!(c.peer, Some(crate::store::ChatPeer::Private(_))))
                        .map(|c| c.username.trim_start_matches('@'))
                });
            let Some(bot) = bot.filter(|s| !s.is_empty()) else {
                app.notice = Some("未找到机器人用户名".into());
                return true;
            };
            let prefix = format!("@{bot} {query}");
            begin_input(app, InputMode::Send);
            app.draft = prefix;
            app.draft_cursor = usize::MAX;
            app.observe_completion(std::time::Instant::now());
            true
        }
        crate::store::InlineButtonKind::Callback(data) => {
            app.request_callback(worker, message_id, &data)
        }
        _ => {
            app.notice = Some(format!("暂不支持按钮「{}」的类型", button.text));
            true
        }
    }
}
