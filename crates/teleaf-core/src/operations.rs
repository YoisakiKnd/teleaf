//! Short-lived actions and dialogs. Keep only IDs, bounded input and user choices.
use crate::{
    Action, CoreState, TdWorker, actions, menu, send_request,
    store::{ChatPeer, Message},
    text::EditKey,
};
use serde_json::json;
#[derive(Default)]
pub struct Forward {
    pub query: String,
    pub cursor: usize,
    pub copy: bool,
    pub strip: bool,
    pub album: bool,
}
pub enum Dialog {
    Pack {
        set: i64,
        installed: bool,
        emojis: Vec<String>,
    },
    Mute,
    Poll {
        message: i64,
        poll: i64,
        checked: u32,
    },
    Leave,
    Join,
    Block(i64, bool),
    Invite(String),
    Logout,
    SharePhoneNumber,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollCreator {
    pub chat_id: i64,
    pub question: String,
    pub options: Vec<String>,
    pub is_anonymous: bool,
    pub allows_multiple_answers: bool,
    pub is_quiz: bool,
    pub correct_option: usize,
    pub explanation: String,
    pub force_regular: bool,
    pub force_quiz: bool,
}

impl PollCreator {
    pub fn new(chat_id: i64, force_regular: bool, force_quiz: bool) -> Self {
        Self {
            chat_id,
            question: String::new(),
            options: vec![String::new(), String::new()],
            is_anonymous: true,
            allows_multiple_answers: false,
            is_quiz: force_quiz && !force_regular,
            correct_option: 0,
            explanation: String::new(),
            force_regular,
            force_quiz,
        }
    }
}
pub struct Choice {
    pub kind: Dialog,
    pub chat: Option<i64>,
    pub title: String,
    pub selected: usize,
}
const MUTES: [(&str, i32); 5] = [
    ("1 小时", 3600),
    ("8 小时", 28800),
    ("2 天", 172800),
    ("永久静音", i32::MAX),
    ("取消静音", 0),
];
#[derive(Clone, Copy)]
enum Pick {
    ToggleSet,
    Preview,
    Option(usize),
    Vote,
    Retract,
    Stop,
    Confirm,
    Cancel,
    Mute(i32),
}
impl Choice {
    fn rows(&self, app: &CoreState, width: usize) -> Vec<(String, Pick)> {
        let mut rows = vec![];
        match self.kind {
            Dialog::Pack {
                installed,
                ref emojis,
                ..
            } => {
                rows.push((
                    if installed {
                        "[卸载贴纸包] · 已安装"
                    } else {
                        "[安装贴纸包] · 未安装"
                    }
                    .into(),
                    Pick::ToggleSet,
                ));
                for group in emojis.chunks(6) {
                    rows.push((group.join("  "), Pick::Preview));
                }
            }
            Dialog::Mute => rows.extend(MUTES.map(|(s, n)| (s.into(), Pick::Mute(n)))),
            Dialog::Poll {
                message,
                poll,
                checked,
            } => {
                if let Some(p) = app
                    .selected_message()
                    .filter(|m| m.id == message)
                    .and_then(Message::poll)
                    .filter(|p| p.poll_id == poll)
                {
                    for i in 0..p.options.len() {
                        rows.push((
                            p.option_line(i, checked & (1 << i) != 0, width),
                            Pick::Option(i),
                        ))
                    }
                    if !p.is_closed {
                        if p.allows_multiple_answers {
                            rows.push(("提交选择".into(), Pick::Vote))
                        }
                        if p.voted() && !p.is_quiz {
                            rows.push(("撤回投票".into(), Pick::Retract))
                        }
                        if menu::permissions(app).is_some_and(|p| p.edit) {
                            rows.push(("结束投票".into(), Pick::Stop))
                        }
                    }
                }
            }
            _ => rows.push(("确认".into(), Pick::Confirm)),
        }
        rows.push(("取消 / 返回".into(), Pick::Cancel));
        rows
    }
    pub fn labels(&self, app: &CoreState, width: usize) -> Vec<String> {
        self.rows(app, width).into_iter().map(|r| r.0).collect()
    }
}
impl CoreState {
    pub fn filtered_chats(&self) -> Vec<i64> {
        let q = self.forward.query.trim().to_lowercase();
        self.store
            .chat_ids()
            .filter(|id| {
                q.is_empty()
                    || self.store.chat(*id).is_some_and(|c| {
                        c.title.to_lowercase().contains(&q)
                            || c.username.to_lowercase().contains(&q)
                    })
            })
            .collect()
    }
    pub fn open_poll_creator(&mut self, force_regular: bool, force_quiz: bool) {
        let Some(chat_id) = self.store.active_chat else {
            self.notice = Some("请先打开一个会话".into());
            return;
        };
        self.close_overlays();
        self.poll_creator = Some(PollCreator::new(chat_id, force_regular, force_quiz));
    }

    pub fn submit_poll_creator(&mut self, worker: &TdWorker) -> bool {
        let Some(creator) = self.poll_creator.clone() else {
            return false;
        };
        let question = creator.question.trim();
        let options: Vec<String> = creator
            .options
            .iter()
            .map(|o| o.trim().chars().take(100).collect::<String>())
            .filter(|o| !o.is_empty())
            .take(10)
            .collect();
        if question.is_empty() {
            self.notice = Some("请输入投票问题".into());
            self.notice_error = true;
            return false;
        }
        if options.len() < 2 {
            self.notice = Some("请至少填写 2 个有效选项".into());
            self.notice_error = true;
            return false;
        }
        let quiz_correct = if creator.is_quiz {
            Some(creator.correct_option.min(options.len() - 1))
        } else {
            None
        };
        let req = actions::send_poll(
            creator.chat_id,
            &question.chars().take(255).collect::<String>(),
            &options,
            creator.is_anonymous,
            !creator.is_quiz && creator.allows_multiple_answers,
            quiz_correct,
            &creator.explanation.chars().take(200).collect::<String>(),
        );
        if send_request(self, worker, req) {
            self.poll_creator = None;
            self.notice = Some("投票已发送".into());
            self.notice_error = false;
            true
        } else {
            false
        }
    }

    pub fn prompt(&mut self, kind: Dialog, title: String) {
        self.close_overlays();
        if matches!(kind, Dialog::Pack { .. }) {
            self.sticker_panel.preview_visible = false;
            self.sticker_panel.search_focus = false;
            self.sticker_cursor = 0;
        }
        self.choice = Some(Choice {
            kind,
            chat: self.store.active_chat,
            title,
            selected: 0,
        })
    }
    pub fn choice_key(&mut self, worker: &TdWorker, code: EditKey) {
        let Some(c) = &self.choice else { return };
        let len = c.rows(self, 40).len();
        let i = c.selected.min(len - 1);
        match code {
            EditKey::Esc | EditKey::Char('q') => self.close_overlays(),
            EditKey::Up | EditKey::Char('k') => {
                self.choice.as_mut().unwrap().selected = i.saturating_sub(1)
            }
            EditKey::Down | EditKey::Char('j') | EditKey::Tab => {
                self.choice.as_mut().unwrap().selected = (i + 1) % len
            }
            EditKey::Enter | EditKey::Char(' ') => self.choose(worker, i),
            _ => {}
        }
    }
    fn choose(&mut self, worker: &TdWorker, i: usize) {
        let Some(mut c) = self.choice.take() else {
            return;
        };
        if c.chat != self.store.active_chat {
            return;
        }
        let Some((_, pick)) = c.rows(self, 40).get(i).cloned() else {
            return;
        };
        let chat = c.chat.unwrap_or_default();
        let request = match (&mut c.kind, pick) {
            (Dialog::Pack { set, installed, .. }, Pick::ToggleSet) => {
                self.preview_generation = self.preview_generation.wrapping_add(1);
                json!({"@type":"changeStickerSet","set_id":set.to_string(),"is_installed":!*installed,"is_archived":false,"@extra":"refresh-packs"})
            }
            (Dialog::Pack { .. }, Pick::Preview) => {
                c.selected = i;
                self.choice = Some(c);
                return;
            }
            (Dialog::Mute, Pick::Mute(n)) => {
                self.set_timed_mute(worker, n);
                return;
            }
            (Dialog::Leave, Pick::Confirm) => actions::leave_chat(chat),
            (Dialog::Join, Pick::Confirm) => actions::join_chat(chat),
            (Dialog::Block(user, on), Pick::Confirm) => actions::block_user(*user, *on),
            (Dialog::Logout, Pick::Confirm) if self.auth.state == "authorizationStateReady" => {
                json!({"@type":"logOut"})
            }
            (Dialog::SharePhoneNumber, Pick::Confirm) => {
                self.share_own_phone_number(worker, chat);
                return;
            }
            (Dialog::Invite(link), Pick::Confirm) => {
                self.start_link(
                    worker,
                    link.clone(),
                    actions::join_chat_by_invite_link(link),
                );
                return;
            }
            (
                Dialog::Poll {
                    message, checked, ..
                },
                pick,
            ) => {
                let Some(p) = self.selected_message().and_then(Message::poll) else {
                    return;
                };
                if p.is_closed {
                    return;
                }
                match pick {
                    Pick::Stop => actions::stop_poll(chat, *message),
                    Pick::Retract => actions::set_poll_answer(chat, *message, vec![]),
                    Pick::Vote => actions::set_poll_answer(
                        chat,
                        *message,
                        (0..p.options.len())
                            .filter(|j| *checked & (1 << j) != 0)
                            .collect(),
                    ),
                    Pick::Option(j) if p.allows_multiple_answers => {
                        *checked ^= 1 << j;
                        c.selected = i;
                        self.choice = Some(c);
                        return;
                    }
                    Pick::Option(j) if !p.voted() => {
                        actions::set_poll_answer(chat, *message, vec![j])
                    }
                    Pick::Option(j) if !p.is_quiz => actions::set_poll_answer(
                        chat,
                        *message,
                        if p.options[j].chosen { vec![] } else { vec![j] },
                    ),
                    _ => return,
                }
            }
            _ => return,
        };
        send_request(self, worker, request);
    }
    fn open_poll(&mut self, worker: &TdWorker, option: Option<usize>) {
        let Some(m) = self.selected_message() else {
            return;
        };
        let Some(p) = m.poll() else { return };
        let checked = p
            .options
            .iter()
            .enumerate()
            .fold(0, |bits, (i, o)| bits | (u32::from(o.chosen) << i));
        let ask = !p.is_closed && menu::permissions(self).is_none();
        self.prompt(
            Dialog::Poll {
                message: m.id,
                poll: p.poll_id,
                checked,
            },
            p.question.clone(),
        );
        if ask {
            menu::query(self, worker, None)
        }
        if let Some(i) = option {
            self.choose(worker, i)
        }
    }
    fn album_action(&mut self, worker: &TdWorker, action: Action) {
        if !self.multi_select.is_empty() {
            return;
        }
        let msgs = self.active_messages();
        let Some(i) = msgs
            .iter()
            .position(|m| Some(m.id) == self.selected_message && m.info.media_album_id != 0)
        else {
            return;
        };
        let album = &msgs[crate::store::album_range(msgs, i)];
        if album.len() > 100 {
            return;
        }
        let ids: Vec<_> = album.iter().map(|m| m.id).collect();
        if action == Action::AlbumExport {
            if ids.iter().any(|id| !self.can_export_media(Some(*id))) {
                self.notice_error = true;
                self.notice = Some("相册包含受保护或尚未揭示的媒体，未导出".into());
                return;
            }
            let old = self.selected_message;
            let mut ok = 0;
            for &id in &ids {
                self.selected_message = Some(id);
                self.notice_error = false;
                self.save_selected_file();
                if !self.notice_error
                    && self
                        .selected_message()
                        .and_then(|m| m.media.as_ref())
                        .and_then(|m| m.detail_file().1)
                        .is_some()
                {
                    ok += 1
                }
            }
            self.selected_message = old;
            self.notice = Some(format!(
                "已保存 {ok}/{} 项到下载目录，未下载的项目请先按 v",
                ids.len()
            ));
            return;
        }
        if action == Action::AlbumSave {
            self.resolve_saved(worker, ids);
            return;
        }
        self.forward.album = true;
        self.multi_select = ids;
        crate::interaction::perform(
            self,
            worker,
            if action == Action::AlbumForward {
                Action::MultiForward
            } else {
                Action::MultiDelete
            },
        );
    }
    pub fn operation(&mut self, worker: &TdWorker, action: Action) -> bool {
        use Action::*;
        match action {
            Choose(i) => self.choose(worker, i),
            ResetDownloads => {
                if !self.demo
                    && let Some(dir) = &self.preference_dir
                    && let Err(err) = (crate::config::Preferences {
                        download_dir: Some(String::new()),
                        ..Default::default()
                    })
                    .save(dir)
                {
                    self.notice = Some(err);
                    self.notice_error = true;
                    return true;
                }
                self.download_dir = None;
                self.notice = Some("下载目录已恢复默认".into());
            }
            SaveGif => {
                if !self.can_export_media(self.selected_message) {
                    self.notice_error = true;
                    self.notice = Some("该媒体受保护或尚未揭示".into());
                    return true;
                }
                if let Some(media) = self
                    .selected_message()
                    .and_then(|m| m.media.as_ref())
                    .filter(|m| m.kind == crate::store::MediaKind::Animation)
                {
                    send_request(
                        self,
                        worker,
                        actions::add_saved_animation(media.detail_file().0),
                    );
                }
            }
            StickerPack => crate::stickers::preview_pack(self, worker),
            Poll => self.open_poll(worker, None),
            PollOption(id, i) => {
                self.selected_message = Some(id);
                self.focus_messages = true;
                self.open_poll(worker, Some(i))
            }
            Silent => self.silent_send = !self.silent_send,
            AttachmentSpoiler => {
                if let Some(p) = &mut self.attachments
                    && p.photos
                    && p.preparing.is_none()
                {
                    p.spoiler = !p.spoiler
                }
            }
            ForwardCopy => {
                self.forward.copy = !self.forward.copy;
                self.forward.strip &= self.forward.copy
            }
            ForwardStrip => {
                self.forward.strip = !self.forward.strip;
                self.forward.copy |= self.forward.strip
            }
            AlbumForward | AlbumDelete | AlbumSave | AlbumExport => {
                self.album_action(worker, action)
            }
            Saved => {
                self.close_overlays();
                self.resolve_saved(worker, vec![])
            }
            Logout if self.auth.state == "authorizationStateReady" => {
                self.prompt(Dialog::Logout, "确认退出登录？".into())
            }
            QrLogin => {
                if let Some(r) = self.auth.request_qr() {
                    send_request(self, worker, r);
                }
            }
            PinMessage | UnpinMessage | CopyLink => {
                if let (Some(chat), Some(id)) = (self.store.active_chat, self.selected_message) {
                    let r = match action {
                        PinMessage => actions::pin_message(chat, id, true),
                        UnpinMessage => actions::unpin_message(chat, id),
                        _ => actions::get_message_link(chat, id),
                    };
                    send_request(self, worker, r);
                }
            }
            Archive | MarkUnread | MuteDuration | Block | Join | Leave => {
                let Some(chat) = self.store.active_chat.and_then(|id| self.store.chat(id)) else {
                    return true;
                };
                let id = chat.id;
                match action {
                    Archive => {
                        send_request(self, worker, actions::archive(id, !self.store.archived(id)));
                    }
                    MarkUnread => self.toggle_unread(worker, id),
                    MuteDuration => self.prompt(Dialog::Mute, "通知设置".into()),
                    Block => {
                        if let Some(ChatPeer::Private(user)) = chat.peer {
                            self.prompt(
                                Dialog::Block(user, !chat.blocked),
                                format!(
                                    "确认{} {}？",
                                    if chat.blocked {
                                        "取消屏蔽"
                                    } else {
                                        "屏蔽"
                                    },
                                    chat.title
                                ),
                            )
                        }
                    }
                    Leave => self.prompt(
                        Dialog::Leave,
                        format!(
                            "确认{} {}？",
                            if chat.is_channel {
                                "取消订阅"
                            } else {
                                "退出"
                            },
                            chat.title
                        ),
                    ),
                    _ => self.prompt(Dialog::Join, format!("确认加入 {}？", chat.title)),
                }
            }
            _ => return false,
        }
        true
    }
}

impl CoreState {
    pub(crate) fn toggle_unread(&mut self, worker: &TdWorker, id: i64) {
        let Some(chat) = self.store.chat(id) else {
            return;
        };
        let mark = !chat.is_marked_as_unread && chat.unread == 0;
        if chat.unread > 0 && chat.latest_message_id != 0 {
            let mut r = actions::view_messages(id, vec![chat.latest_message_id], None);
            r["force_read"] = json!(true);
            send_request(self, worker, r);
        }
        send_request(self, worker, actions::mark_unread(id, mark));
    }
}
