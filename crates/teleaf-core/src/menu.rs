//! Small context menus; only the current message's permission response is kept.
use serde_json::{Value, json};

use crate::{Action, CoreState, TdWorker, interaction, send_request};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Scope {
    #[default]
    Chat,
    Message {
        chat: i64,
        message: i64,
    },
    Selection,
}

#[derive(Clone, Copy, Default)]
pub struct Permissions {
    pub edit: bool,
    pub pin: bool,
    pub delete_for_all: bool,
    pub delete_for_self: bool,
    pub forward: bool,
    pub copy: bool,
}

pub struct Check {
    chat: i64,
    message: i64,
    generation: u64,
    value: Option<Permissions>,
    pending: Option<Action>,
}

impl Check {
    pub fn cancel_pending(&mut self) {
        self.pending = None;
    }
}

#[derive(Clone, Copy)]
pub struct Item {
    pub label: &'static str,
    pub key: char,
    pub action: Action,
}

const CHAT: &[Item] = &[
    Item {
        action: Action::Saved,
        label: "打开收藏夹",
        key: '\0',
    },
    Item {
        action: Action::Archive,
        label: "归档会话",
        key: '\0',
    },
    Item {
        action: Action::MarkUnread,
        label: "标为未读",
        key: '\0',
    },
    Item {
        action: Action::MuteDuration,
        label: "定时静音",
        key: '\0',
    },
    Item {
        action: Action::Join,
        label: "加入群组或频道",
        key: '\0',
    },
    Item {
        action: Action::Leave,
        label: "退出群组",
        key: '\0',
    },
    Item {
        action: Action::Block,
        label: "屏蔽用户",
        key: '\0',
    },
    Item {
        action: Action::Silent,
        label: "静音发送",
        key: '\0',
    },
    Item {
        label: "切换聊天分组",
        key: 'F',
        action: Action::Folders,
    },
    Item {
        label: "静音/取消静音",
        key: 'M',
        action: Action::ToggleMute,
    },
    Item {
        label: "置顶/取消置顶",
        key: 'P',
        action: Action::TogglePin,
    },
    Item {
        label: "查看置顶消息",
        key: 'p',
        action: Action::JumpToPinned,
    },
    Item {
        label: "写消息",
        key: 'i',
        action: Action::Write,
    },
    Item {
        label: "搜索当前会话",
        key: '/',
        action: Action::Search,
    },
    Item {
        label: "快速切换会话",
        key: 'K',
        action: Action::QuickSwitch,
    },
    Item {
        label: "会话详情",
        key: 'I',
        action: Action::ChatInfo,
    },
    Item {
        label: "加载更早消息",
        key: 'g',
        action: Action::History,
    },
    Item {
        label: "清除全部 @ 提及",
        key: '\0',
        action: Action::ClearMentions,
    },
    Item {
        label: "回到最新消息",
        key: 'G',
        action: Action::Bottom,
    },
    Item {
        label: "返回引用前位置",
        key: 'b',
        action: Action::QuoteBack,
    },
    Item {
        label: "返回聊天记录",
        key: '\0',
        action: Action::ClearSearch,
    },
];
const MESSAGE: &[Item] = &[
    Item {
        label: "保存 GIF 到常用",
        key: '\0',
        action: Action::SaveGif,
    },
    Item {
        label: "查看贴纸包",
        key: '\0',
        action: Action::StickerPack,
    },
    Item {
        label: "显示/隐藏剧透",
        key: ' ',
        action: Action::ToggleSpoiler,
    },
    Item {
        label: "显示/隐藏剧透媒体",
        key: '\0',
        action: Action::ToggleMediaSpoiler,
    },
    Item {
        label: "回复消息",
        key: 'r',
        action: Action::Reply,
    },
    Item {
        action: Action::Poll,
        label: "投票 / 查看选项",
        key: '\0',
    },
    Item {
        action: Action::PinMessage,
        label: "置顶消息",
        key: '\0',
    },
    Item {
        action: Action::UnpinMessage,
        label: "取消置顶",
        key: '\0',
    },
    Item {
        action: Action::CopyLink,
        label: "复制消息链接",
        key: '\0',
    },
    Item {
        action: Action::AlbumForward,
        label: "转发整个相册",
        key: '\0',
    },
    Item {
        action: Action::AlbumDelete,
        label: "删除整个相册",
        key: '\0',
    },
    Item {
        action: Action::AlbumSave,
        label: "收藏整个相册",
        key: '\0',
    },
    Item {
        action: Action::AlbumExport,
        label: "保存整个相册",
        key: '\0',
    },
    Item {
        label: "查看评论串",
        key: 'C',
        action: Action::CommentThread,
    },
    Item {
        label: "跳转到引用消息",
        key: 'J',
        action: Action::JumpToQuote,
    },
    Item {
        label: "在聊天中定位",
        key: '\0',
        action: Action::JumpToMessage,
    },
    Item {
        label: "打开链接 / 提及",
        key: 'L',
        action: Action::OpenMessageLink,
    },
    Item {
        label: "Bot 按钮",
        key: 'B',
        action: Action::InlineButtons,
    },
    Item {
        label: "多选消息",
        key: 'V',
        action: Action::ToggleMultiSelect,
    },
    Item {
        label: "复制文字",
        key: 'c',
        action: Action::Copy,
    },
    Item {
        label: "翻译消息",
        key: 't',
        action: Action::TranslateMessage,
    },
    Item {
        label: "表情回应",
        key: 'x',
        action: Action::React,
    },
    Item {
        label: "预览 / 下载媒体",
        key: 'v',
        action: Action::Preview,
    },
    Item {
        label: "用系统程序打开",
        key: 'o',
        action: Action::OpenExternal,
    },
    Item {
        label: "另存为到下载目录",
        key: 'E',
        action: Action::SaveFileAs,
    },
    Item {
        label: "重试失败消息",
        key: 'R',
        action: Action::Retry,
    },
    Item {
        label: "快速收藏到收藏夹",
        key: 'S',
        action: Action::SaveMessage,
    },
    Item {
        label: "复读到当前会话",
        key: 'D',
        action: Action::Repeat,
    },
    Item {
        label: "编辑文字或说明",
        key: 'e',
        action: Action::Edit,
    },
    Item {
        label: "转发消息",
        key: 'f',
        action: Action::Forward,
    },
    Item {
        label: "删除消息",
        key: 'd',
        action: Action::Delete,
    },
];
const SELECTION: &[Item] = &[Item {
    label: "复制选中文字",
    key: 'c',
    action: Action::Copy,
}];

pub fn permissions(app: &CoreState) -> Option<Permissions> {
    let message = app.selected_message()?;
    if app.demo {
        return Some(Permissions {
            edit: message.outgoing,
            pin: true,
            delete_for_all: true,
            delete_for_self: true,
            forward: true,
            copy: true,
        });
    }
    app.message_check
        .as_ref()
        .filter(|check| Some(check.chat) == app.store.active_chat && check.message == message.id)
        .and_then(|check| check.value)
}

pub fn items(app: &CoreState) -> impl Iterator<Item = Item> + '_ {
    let entries = match app.menu_scope {
        Scope::Chat => CHAT,
        Scope::Message { .. } => MESSAGE,
        Scope::Selection => SELECTION,
    };
    let chat = app.store.active_chat.and_then(|id| app.store.chat(id));
    entries
        .iter()
        .copied()
        .map(move |mut item| {
            if let Some(c) = chat {
                item.label = match item.action {
                    Action::Archive if app.store.archived(c.id) => "取消归档",
                    Action::MarkUnread if c.is_marked_as_unread || c.unread > 0 => "标为已读",
                    Action::Block if c.blocked => "取消屏蔽",
                    Action::Leave if c.is_channel => "取消订阅频道",
                    Action::Silent if app.silent_send => "关闭静音发送",
                    _ => item.label,
                };
            }
            item
        })
        .filter(move |item| {
            if let Scope::Message { chat, message } = app.menu_scope
                && (Some(chat) != app.store.active_chat || Some(message) != app.selected_message)
            {
                return false;
            }
            let message = app.selected_message();
            match item.action {
                Action::Saved => true,
                Action::SaveGif => message.is_some_and(|m| {
                    app.can_export_media(Some(m.id))
                        && m.info.extras().set_id == 0
                        && m.media.as_ref().is_some_and(|media| {
                            media.kind == crate::store::MediaKind::Animation
                                && media.detail_file().0 > 0
                        })
                }),
                Action::StickerPack => message.is_some_and(|m| m.info.extras().set_id != 0),
                Action::Join | Action::Leave => matches!(
                    chat.and_then(|c| c.peer),
                    Some(
                        crate::store::ChatPeer::BasicGroup(_)
                            | crate::store::ChatPeer::Supergroup(_)
                    )
                ),
                Action::Block => matches!(
                    chat.and_then(|c| c.peer),
                    Some(crate::store::ChatPeer::Private(_))
                ),
                Action::Poll => message.is_some_and(|m| m.poll().is_some()),
                Action::CopyLink => matches!(
                    chat.and_then(|c| c.peer),
                    Some(crate::store::ChatPeer::Supergroup(_))
                ),
                Action::PinMessage | Action::UnpinMessage => {
                    permissions(app).is_some_and(|p| p.pin)
                        && message
                            .is_some_and(|m| m.info.pinned == (item.action == Action::UnpinMessage))
                }
                Action::AlbumForward
                | Action::AlbumDelete
                | Action::AlbumSave
                | Action::AlbumExport => {
                    app.multi_select.is_empty()
                        && message.is_some_and(|m| m.info.media_album_id != 0)
                }
                Action::ToggleSpoiler => message.is_some_and(crate::store::Message::has_spoiler),
                Action::ToggleMediaSpoiler => {
                    message.is_some_and(|m| m.info.extras().media_spoiler && m.has_text_spoiler())
                }
                Action::JumpToPinned => app.pinned_target().is_some(),
                Action::JumpToQuote => app.quote_target().is_some(),
                Action::CommentThread => {
                    message.is_some_and(|m| m.info.can_get_thread) && app.active_thread.is_none()
                }
                Action::Folders => true,
                Action::ClearMentions => app
                    .store
                    .active_chat
                    .and_then(|id| app.store.chat(id))
                    .is_some_and(|chat| chat.mention_count > 0),
                Action::Copy => {
                    matches!(app.menu_scope, Scope::Selection)
                        || (!app.protected_chat()
                            && permissions(app).is_none_or(|p| p.copy)
                            && message.is_some_and(|m| !m.text.is_empty() && !m.copy_restricted()))
                }
                Action::TranslateMessage => message.is_some_and(|m| !m.text.trim().is_empty()),
                Action::OpenExternal => {
                    app.can_export_media(app.selected_message)
                        && message.is_some_and(|m| m.media.is_some())
                }
                Action::Preview => message.is_some_and(|m| m.media.is_some()),
                Action::SaveFileAs => message
                    .filter(|_| app.can_export_media(app.selected_message))
                    .and_then(|m| m.media.as_ref())
                    .and_then(|media| media.detail_file().1)
                    .is_some(),
                Action::Retry => message.is_some_and(|m| m.retryable()),
                Action::Edit => {
                    message.is_some_and(|m| m.editable_text())
                        && permissions(app).is_some_and(|p| p.edit)
                }
                Action::Delete => {
                    permissions(app).is_some_and(|p| p.delete_for_self || p.delete_for_all)
                }
                Action::Forward => permissions(app).is_some_and(|p| p.forward),
                Action::SaveMessage => {
                    crate::quick_message::eligible(app)
                        && permissions(app).is_some_and(|p| p.forward)
                }
                Action::Repeat => {
                    crate::quick_message::eligible(app) && permissions(app).is_some_and(|p| p.copy)
                }
                Action::Reply | Action::React | Action::ToggleMultiSelect => message.is_some(),
                Action::JumpToMessage => app.show_search && message.is_some(),
                Action::OpenMessageLink => {
                    message.is_some_and(|m| !m.links_and_mentions().is_empty())
                }
                Action::InlineButtons => {
                    message.is_some_and(|m| m.inline_buttons().next().is_some())
                }
                Action::QuoteBack => app.quote_back.is_some(),
                Action::ClearSearch => app.show_search,
                Action::QuickSwitch => true,
                _ => app.store.active_chat.is_some(),
            }
        })
}

pub fn loading_permissions(app: &CoreState) -> bool {
    app.message_check.as_ref().is_some_and(|check| {
        check.value.is_none()
            && Some(check.chat) == app.store.active_chat
            && Some(check.message) == app.selected_message
    })
}

pub fn query(app: &mut CoreState, worker: &TdWorker, pending: Option<Action>) {
    let (Some(chat), Some(message)) = (app.store.active_chat, app.selected_message) else {
        return;
    };
    if let Some(check) = &mut app.message_check
        && check.chat == chat
        && check.message == message
        && check.value.is_none()
    {
        if pending.is_some() {
            check.pending = pending;
        }
        return;
    }
    app.menu_generation = app.menu_generation.wrapping_add(1);
    let generation = app.menu_generation;
    app.message_check = Some(Check {
        chat,
        message,
        generation,
        value: None,
        pending,
    });
    if !send_request(
        app,
        worker,
        json!({
            "@type": "getMessageProperties", "chat_id": chat, "message_id": message,
            "@extra": {"kind": "message-properties", "chat": chat, "message": message, "generation": generation}
        }),
    ) {
        app.message_check = None;
    }
}

pub fn open(app: &mut CoreState, worker: &TdWorker, scope: Scope) {
    app.close_overlays();
    app.menu_scope = scope;
    app.action_menu = Some(0);
    if matches!(scope, Scope::Message { .. }) && !app.demo {
        query(app, worker, None);
    }
}

pub fn open_message(app: &mut CoreState, worker: &TdWorker) {
    if let (Some(chat), Some(message)) = (app.store.active_chat, app.selected_message) {
        open(app, worker, Scope::Message { chat, message });
    } else {
        app.notice = Some("请先选择一条消息".into());
    }
}

/// The pointer can arrive before a click. Keep one independent permission
/// probe so dragging text never changes the keyboard target or a pending menu.
pub fn prepare_text(app: &mut CoreState, worker: &TdWorker, id: i64) {
    let Some(chat) = app.store.active_chat else {
        return;
    };
    if app.demo
        || app.protected_chat()
        || !app.multi_select.is_empty()
        || app
            .message_check
            .as_ref()
            .is_some_and(|c| c.chat == chat && c.message == id)
        || app
            .text_check
            .as_ref()
            .is_some_and(|c| c.chat == chat && c.message == id)
        || !app.store.messages.iter().any(|m| {
            m.id == id
                && !m.text.is_empty()
                && !m.copy_restricted()
                && !m.info.extras().self_destructing
        })
    {
        return;
    }
    let generation = app.next_sync_generation();
    if send_request(
        app,
        worker,
        json!({"@type":"getMessageProperties","chat_id":chat,"message_id":id,
        "@extra":{"kind":"text-selection","generation":generation}}),
    ) {
        app.text_check = Some(Check {
            chat,
            message: id,
            generation,
            value: None,
            pending: None,
        });
    }
}

pub fn selectable(app: &CoreState, m: &crate::store::Message) -> bool {
    if app.protected_chat() || m.copy_restricted() || m.info.extras().self_destructing {
        return false;
    }
    app.demo
        || [app.message_check.as_ref(), app.text_check.as_ref()]
            .into_iter()
            .flatten()
            .find(|c| {
                Some(c.chat) == app.store.active_chat && c.message == m.id && c.value.is_some()
            })
            .is_some_and(|c| c.value.is_some_and(|p| p.copy))
}

pub fn receive(app: &mut CoreState, value: &Value) -> Option<bool> {
    let extra = &value["@extra"];
    if extra["kind"] == "text-selection" {
        if let Some(check) = &mut app.text_check
            && extra["generation"] == check.generation
            && Some(check.chat) == app.store.active_chat
            && check.value.is_none()
        {
            check.value = Some(Permissions {
                copy: value["@type"] == "messageProperties"
                    && value["can_be_copied"] == true
                    && value["can_be_saved"] != false,
                ..Default::default()
            });
            return Some(true);
        }
        return Some(false);
    }
    if extra["kind"].as_str() != Some("message-properties") {
        return None;
    }
    if close_stale(app) {
        return Some(true);
    }
    let highlighted = app
        .action_menu
        .and_then(|i| items(app).nth(i))
        .map(|item| item.action);
    let Some(check) = app.message_check.as_mut() else {
        return Some(false);
    };
    if extra["chat"].as_i64() != Some(check.chat)
        || extra["message"].as_i64() != Some(check.message)
        || extra["generation"].as_u64() != Some(check.generation)
        || app.store.active_chat != Some(check.chat)
        || app.selected_message != Some(check.message)
    {
        return Some(false);
    }
    if value["@type"] == "messageProperties" {
        if app
            .text_check
            .as_ref()
            .is_some_and(|c| c.message == check.message)
        {
            app.text_check = None;
        }
        // Keep file permission on media, but don't allocate extras for a plain
        // text message when the current copy check already grants access.
        for m in app
            .store
            .messages
            .iter_mut()
            .chain(&mut app.store.search_results)
            .filter(|m| m.id == check.message)
        {
            let save = value["can_be_saved"].as_bool();
            if value["can_be_copied"] == false
                || m.copy_restricted()
                || (save.is_some() && m.media.is_some())
                || save == Some(false)
            {
                let media = m.media.is_some();
                let extras = m.info.extras_mut();
                if let Some(can_copy) = value["can_be_copied"].as_bool() {
                    extras.copy_denied = !can_copy;
                }
                if let Some(can_save) = save {
                    extras.can_save = (media || !can_save).then_some(can_save);
                }
                m.info.prune_extras();
            }
        }
        check.value = Some(Permissions {
            pin: value["can_be_pinned"] == true,
            edit: value["can_be_edited"].as_bool().unwrap_or(false),
            delete_for_self: value["can_be_deleted_only_for_self"] == true,
            delete_for_all: value["can_be_deleted_for_all_users"]
                .as_bool()
                .unwrap_or(false),
            forward: value["can_be_forwarded"].as_bool().unwrap_or(false),
            copy: value["can_be_copied"] == true && value["can_be_saved"] != false,
        });
    } else {
        app.message_check = None;
        app.notice = Some("无法读取消息权限，请重新打开菜单重试".into());
    }
    if let Some(action) = highlighted {
        let index = items(app).position(|item| item.action == action);
        app.action_menu = index;
    }
    Some(true)
}

pub fn close_stale(app: &mut CoreState) -> bool {
    if let Scope::Message { chat, message } = app.menu_scope
        && app.action_menu.is_some()
        && (Some(chat), Some(message)) != (app.store.active_chat, app.selected_message)
    {
        app.action_menu = None;
        app.message_check = None;
        app.quick_message.cancel_preparation();
        return true;
    }
    false
}

fn affected(app: &CoreState, check: &Check, value: &Value) -> bool {
    let same_chat = value["chat_id"].as_i64() == Some(check.chat);
    match value["@type"].as_str().unwrap_or("") {
        "updateMessageContent" | "updateMessageEdited" => {
            same_chat && value["message_id"].as_i64() == Some(check.message)
        }
        "updateDeleteMessages" if value["from_cache"] != true => {
            same_chat
                && value["message_ids"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|id| id.as_i64() == Some(check.message)))
        }
        "updateChatPermissions"
        | "updateChatHasProtectedContent"
        | "updateChatIsProtectedContent" => same_chat,
        "updateMessageSendSucceeded" | "updateMessageSendFailed" => {
            value["message"]["chat_id"].as_i64() == Some(check.chat)
                && value["old_message_id"].as_i64() == Some(check.message)
        }
        "updateSupergroup" | "updateSupergroupFullInfo" => {
            matches!(app.store.chat(check.chat).and_then(|chat|chat.peer),Some(crate::store::ChatPeer::Supergroup(id)) if Some(id)==value["supergroup"]["id"].as_i64().or_else(||value["supergroup_id"].as_i64()))
        }
        _ => false,
    }
}

pub fn invalidate(app: &mut CoreState, value: &Value) -> bool {
    let revoked = app
        .text_check
        .as_ref()
        .is_some_and(|c| affected(app, c, value));
    if revoked {
        app.text_check = None;
    }
    if close_stale(app) {
        return true;
    }
    let Some(check) = app
        .message_check
        .as_ref()
        .filter(|c| affected(app, c, value))
    else {
        return revoked;
    };
    app.quick_message.cancel_preparation();
    let pending = check.pending.is_some();
    app.message_check = None;
    let visible = app.action_menu.is_some() && matches!(app.menu_scope, Scope::Message { .. });
    if visible || pending {
        app.action_menu = None;
        app.notice = Some("消息状态已变化，请重新打开菜单".into());
    }
    visible || pending || revoked
}

pub fn complete_pending(app: &mut CoreState, worker: &TdWorker) -> bool {
    // Neither repeating a message nor copying code consumes the draft.
    let preserve_draft = matches!(
        app.input_mode,
        crate::InputMode::Send | crate::InputMode::Reply(_) | crate::InputMode::Edit(_)
    ) && matches!(
        app.message_check.as_ref().and_then(|c| c.pending),
        Some(Action::Repeat | Action::Copy | Action::CopyCode(_))
    );
    if app.has_overlay() || (app.input_mode != crate::InputMode::Off && !preserve_draft) {
        if let Some(check) = &mut app.message_check {
            check.cancel_pending();
        }
        return false;
    }
    let pending = app.message_check.as_mut().and_then(|check| {
        (check.value.is_some()
            && Some(check.chat) == app.store.active_chat
            && Some(check.message) == app.selected_message)
            .then(|| check.pending.take())
            .flatten()
    });
    pending.is_some_and(|action| interaction::perform(app, worker, action))
}

pub fn authorize(app: &mut CoreState, worker: &TdWorker, action: Action) -> bool {
    if app.protected_chat()
        && matches!(
            action,
            Action::Copy
                | Action::MultiCopy
                | Action::AlbumSave
                | Action::CopyCode(_)
                | Action::SaveFileAs
                | Action::AlbumExport
                | Action::SaveGif
                | Action::OpenExternal
                | Action::Repeat
        )
    {
        app.notice = Some("该会话禁止复制或保存内容".into());
        app.notice_error = true;
        return false;
    }
    if !matches!(
        action,
        Action::PinMessage
            | Action::UnpinMessage
            | Action::Edit
            | Action::Delete
            | Action::Forward
            | Action::SaveMessage
            | Action::Repeat
            | Action::Copy
            | Action::CopyCode(_)
    ) {
        return true;
    }
    if matches!(action, Action::SaveMessage | Action::Repeat)
        && !crate::quick_message::eligible(app)
    {
        app.notice = Some("请先选择一条已发送的消息".into());
        return false;
    }
    if let Some(permissions) = permissions(app) {
        if match action {
            Action::Edit => permissions.edit,
            Action::PinMessage | Action::UnpinMessage => permissions.pin,
            Action::Delete => permissions.delete_for_self || permissions.delete_for_all,
            Action::Forward | Action::SaveMessage => permissions.forward,
            Action::Repeat | Action::Copy | Action::CopyCode(_) => {
                permissions.copy && app.selected_message().is_some_and(|m| !m.copy_restricted())
            }
            _ => false,
        } {
            return true;
        }
        app.notice = Some("这条消息当前不允许此操作".into());
        app.notice_error = true;
    } else if app.selected_message().is_some() {
        query(app, worker, Some(action));
        app.notice = Some("正在读取消息权限…".into());
    }
    false
}

pub fn execute(app: &mut CoreState, worker: &TdWorker, action: Action) -> bool {
    take_action(app, action) && interaction::perform(app, worker, action)
}
pub fn take_action(app: &mut CoreState, action: Action) -> bool {
    if app.action_menu.is_none() || !items(app).any(|item| item.action == action) {
        return false;
    }
    app.action_menu = None;
    app.invalidate_overlay();
    if action == Action::Copy && matches!(app.menu_scope, Scope::Selection) {
        return true;
    }
    app.focus_messages = true;
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn asynchronous_permissions_preserve_cursor_and_ignore_other_groups() {
        let mut app = crate::fixture();
        app.demo = false;
        let (worker, requests) = TdWorker::test_pair();
        open_message(&mut app, &worker);
        let check = request(&requests);
        let i = items(&app)
            .position(|item| item.action == Action::Copy)
            .unwrap();
        app.action_menu = Some(i);
        assert!(!invalidate(
            &mut app,
            &json!({"@type":"updateSupergroup","supergroup":{"id":888}})
        ));
        let mut props = response(&check, true, true, true);
        props["can_be_copied"] = json!(true);
        receive(&mut app, &props);
        assert_eq!(
            items(&app).nth(app.action_menu.unwrap()).unwrap().action,
            Action::Copy
        );
        app.message_check = None;
        app.selected_message = Some(1);
        assert!(invalidate(&mut app, &Value::Null));
        assert!(app.action_menu.is_none());
    }
    #[test]
    fn self_only_delete_submits_without_revoke() {
        let mut app = crate::fixture();
        app.demo = false;
        let (worker, requests) = TdWorker::test_pair();
        interaction::perform(&mut app, &worker, Action::Delete);
        let check = request(&requests);
        let mut props = response(&check, false, false, false);
        props["can_be_deleted_only_for_self"] = json!(true);
        receive(&mut app, &props);
        assert!(complete_pending(&mut app, &worker));
        interaction::perform(&mut app, &worker, Action::Confirm);
        assert_eq!(request(&requests)["revoke"], false);
    }
    use super::*;
    use crate::{
        InputMode,
        tdlib::{TdCommand, TdEvent},
    };

    fn request(receiver: &std::sync::mpsc::Receiver<TdCommand>) -> Value {
        let TdCommand::Request(value) = receiver.try_recv().unwrap() else {
            panic!("request");
        };
        value
    }

    fn response(request: &Value, edit: bool, delete: bool, forward: bool) -> Value {
        json!({"@type":"messageProperties", "@extra":request["@extra"],
            "can_be_edited":edit, "can_be_deleted_for_all_users":delete, "can_be_forwarded":forward})
    }

    #[test]
    fn copy_is_cancelled_on_protection_change_selection_change_or_failed_queue() {
        let mut app = crate::fixture();
        app.demo = false;
        let (worker, rx) = TdWorker::test_pair();
        app.multi_select = vec![1];
        interaction::perform(&mut app, &worker, Action::MultiCopy);
        let first = request(&rx);
        app.toggle_multi_select_message(2);
        app.apply(TdEvent::Update(
            json!({"@type":"messageProperties","@extra":first["@extra"],"can_be_copied":true}),
        ));
        assert!(app.host.read_clipboard().is_err());
        interaction::perform(&mut app, &worker, Action::MultiCopy);
        let pending = [request(&rx), request(&rx)];
        for protected in [true, false] {
            app.apply(TdEvent::Update(json!({"@type":"updateChatHasProtectedContent","chat_id":1,"has_protected_content":protected})));
        }
        for check in pending {
            app.apply(TdEvent::Update(
                json!({"@type":"messageProperties","@extra":check["@extra"],"can_be_copied":true}),
            ));
        }
        assert!(app.host.read_clipboard().is_err());
        drop(rx);
        interaction::perform(&mut app, &worker, Action::MultiCopy);
        assert!(app.notice_error && !app.batch_checking());
    }

    #[test]
    fn message_save_denial_covers_album_gif_and_external_open() {
        let mut app = crate::fixture();
        let (worker, rx) = TdWorker::test_pair();
        for id in 3..=4 {
            app.apply(TdEvent::Update(json!({"@type":"updateNewMessage","message":{"id":id,"chat_id":1,"media_album_id":"120","can_be_saved":id==3,"content":{"@type":"messageAnimation","animation":{"animation":{"id":77},"thumbnail":{"file":{"id":33}}}}}})));
        }
        assert!(app.can_export_media(Some(3)));
        assert!(!app.can_export_media(Some(4)));
        app.selected_message = Some(3);
        interaction::perform(&mut app, &worker, Action::AlbumExport);
        assert!(app.notice_error && app.notice.as_ref().unwrap().contains("未导出"));
        app.selected_message = Some(4);
        for action in [
            Action::SaveGif,
            Action::OpenExternal,
            Action::SaveFileAs,
            Action::Copy,
        ] {
            app.notice_error = false;
            interaction::perform(&mut app, &worker, action);
            assert!(app.notice_error);
        }
        assert!(rx.try_recv().is_err());
        assert!(app.host.read_clipboard().is_err());
    }

    #[test]
    fn copy_and_multi_copy_require_explicit_permission_for_every_message() {
        let mut app = crate::fixture();
        app.demo = false;
        let (worker, requests) = TdWorker::test_pair();
        for allowed in [false, true] {
            app.message_check = None;
            interaction::perform(&mut app, &worker, Action::Copy);
            let check = request(&requests);
            let mut props = response(&check, false, false, true);
            props["can_be_copied"] = json!(allowed);
            receive(&mut app, &props);
            complete_pending(&mut app, &worker);
            assert_eq!(app.host.read_clipboard().is_ok(), allowed);
        }
        for allowed in [false, true] {
            app.host.write_clipboard_text("unchanged").unwrap();
            app.multi_select = vec![1, 2];
            interaction::perform(&mut app, &worker, Action::MultiCopy);
            let checks = [request(&requests), request(&requests)];
            for (i, check) in checks.iter().rev().enumerate() {
                let mut props = response(check, false, false, true);
                props["can_be_copied"] = json!(i == 0 || allowed);
                app.apply(TdEvent::Update(props));
                assert!(
                    matches!(app.host.read_clipboard(), Ok(crate::host::ClipboardPayload::Text(s)) if (s!="unchanged")== (i==1 && allowed))
                );
            }
            assert_eq!(app.multi_select.is_empty(), allowed);
        }
        app.apply(TdEvent::Update(json!({"@type":"updateChatHasProtectedContent","chat_id":1,"has_protected_content":true})));
        assert!(app.protected_chat());
        assert!(!app.can_export_media(Some(2)));
        assert!(!authorize(&mut app, &worker, Action::Copy));
    }

    #[test]
    fn rich_code_copy_checks_permission_and_preserves_the_reply_draft() {
        for allowed in [false, true] {
            let mut app = crate::fixture();
            app.demo = false;
            let (worker, requests) = TdWorker::test_pair();
            let caption =
                crate::markdown::formatted_text("图😀\n```rust\nlet x = 1;\nlet y = 2;\n```");
            app.apply(TdEvent::Update(
                json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,
                "new_content":{"@type":"messagePhoto","caption":caption}}),
            ));
            app.input_mode = InputMode::Reply(1);
            app.draft = "未发完的回复".into();
            interaction::perform(&mut app, &worker, Action::CopyCode(0));
            let check = request(&requests);
            assert_eq!(check["@type"], "getMessageProperties");
            assert!(app.host.read_clipboard().is_err());
            let mut props = response(&check, false, false, true);
            props["can_be_copied"] = json!(allowed);
            receive(&mut app, &props);
            assert!(complete_pending(&mut app, &worker));
            if allowed {
                assert!(
                    matches!(app.host.read_clipboard(), Ok(crate::host::ClipboardPayload::Text(s)) if s == "let x = 1;\nlet y = 2;")
                );
            } else {
                assert!(app.host.read_clipboard().is_err());
            }
            assert_eq!(app.draft, "未发完的回复");
            assert!(matches!(app.input_mode, InputMode::Reply(1)));
        }
    }

    #[test]
    fn scopes_filter_actions_and_bind_message_target() {
        let mut app = crate::fixture();
        let (worker, requests) = TdWorker::test_pair();
        open(&mut app, &worker, Scope::Chat);
        assert!(items(&app).any(|i| i.action == Action::History));
        assert!(
            !items(&app).any(|i| matches!(i.action, Action::Delete | Action::Edit | Action::Reply))
        );
        open_message(&mut app, &worker);
        assert!(items(&app).any(|i| i.action == Action::Delete));
        assert!(
            !items(&app)
                .any(|i| matches!(i.action, Action::History | Action::Photo | Action::File))
        );
        app.selected_message = Some(1);
        assert!(!execute(&mut app, &worker, Action::Delete));
        assert!(app.confirm_delete.is_none());
        app.selected_message = Some(2);
        assert!(execute(&mut app, &worker, Action::Reply));
        assert!(
            !execute(&mut app, &worker, Action::Delete),
            "stale menu targets must stop working immediately"
        );
        assert!(app.confirm_delete.is_none());
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn edit_uses_tdlib_permission_even_for_non_outgoing_text() {
        let mut app = crate::fixture();
        app.demo = false;
        app.store.messages[1].outgoing = false;
        let (worker, requests) = TdWorker::test_pair();
        interaction::perform(&mut app, &worker, Action::Edit);
        let check = request(&requests);
        assert_eq!(check["@type"], "getMessageProperties");
        assert_eq!(check["message_id"], 2);
        assert!(app.input_mode == InputMode::Off);
        app.apply(TdEvent::Update(response(&check, true, false, false)));
        assert!(complete_pending(&mut app, &worker));
        assert!(app.input_mode == InputMode::Edit(2));
        assert_eq!(app.draft, app.store.messages[1].text);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn editable_polls_are_not_mistaken_for_editable_text() {
        let mut app = crate::fixture();
        app.demo = false;
        app.store.apply(
            &json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,
            "new_content":{"@type":"messagePoll","poll":{"question":{"text":"投票"}}}}),
        );
        let (worker, requests) = TdWorker::test_pair();
        open_message(&mut app, &worker);
        let check = request(&requests);
        receive(&mut app, &response(&check, true, true, true));
        assert!(!items(&app).any(|item| item.action == Action::Edit));
        interaction::perform(&mut app, &worker, Action::Edit);
        assert!(app.input_mode == InputMode::Off);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn late_or_denied_permissions_do_not_enable_delete_and_requests_coalesce() {
        let mut app = crate::fixture();
        app.demo = false;
        let (worker, requests) = TdWorker::test_pair();
        interaction::perform(&mut app, &worker, Action::Delete);
        let old = request(&requests);
        interaction::perform(&mut app, &worker, Action::Delete);
        assert!(requests.try_recv().is_err());
        app.selected_message = Some(1);
        open_message(&mut app, &worker);
        let current = request(&requests);
        assert_eq!(
            receive(&mut app, &response(&old, true, true, true)),
            Some(false)
        );
        assert!(permissions(&app).is_none());
        receive(&mut app, &response(&current, false, false, false));
        assert!(
            !items(&app)
                .any(|i| matches!(i.action, Action::Delete | Action::Edit | Action::Forward))
        );
        interaction::perform(&mut app, &worker, Action::Delete);
        assert!(app.confirm_delete.is_none());
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn permission_changes_discard_cached_capabilities_and_cancel_open_menu() {
        let mut app = crate::fixture();
        app.demo = false;
        let (worker, requests) = TdWorker::test_pair();
        open_message(&mut app, &worker);
        let check = request(&requests);
        receive(&mut app, &response(&check, true, true, true));
        assert!(!invalidate(
            &mut app,
            &json!({"@type":"updateChatPermissions","chat_id":999})
        ));
        assert!(permissions(&app).unwrap().delete_for_all);
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatPermissions","chat_id":1}),
        ));
        assert!(app.action_menu.is_none() && app.message_check.is_none());
        interaction::perform(&mut app, &worker, Action::Delete);
        let current = request(&requests);
        assert_eq!(
            receive(&mut app, &response(&check, true, true, true)),
            Some(false)
        );
        assert!(app.confirm_delete.is_none());
        receive(&mut app, &response(&current, false, false, false));
        complete_pending(&mut app, &worker);
        assert!(app.confirm_delete.is_none());
    }
}
