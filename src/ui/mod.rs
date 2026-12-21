//! Shared page layout. Views render only visible messages and reuse media caches.
use ratatui::Frame;
use ratatui::buffer::CellDiffOption;
use ratatui::layout::{Alignment, Constraint, Layout, Rect, Size};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui_image::Image;
use ratatui_image::sliced::{SignedPosition, SlicedImage};
use unicode_segmentation::UnicodeSegmentation;

use crate::selection::{self, Point, Source};
use crate::store::{EntityKind, MediaKind, MediaRef, Message, TextEntity};
use crate::text::{self, Row, grapheme_width, width as text_width};
use crate::theme::palette;
use crate::{App, InputMode};

mod chat_list;
use chat_list::*;
mod chrome;
use chrome::*;
mod composer;
use composer::*;
mod media;
use media::*;
mod modals;
use modals::*;
mod timeline;
use timeline::*;
mod widgets;
use widgets::*;

use crate::attachments::display_size as format_bytes;
pub(crate) use timeline::{scroll_timeline, set_timeline_top};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActiveOverlay {
    Proxy,
    InstantView,
    InlinePicker,
    Choice,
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
impl App {
    // The docked details pane is background content. On resize, an already
    // open dialog keeps priority over the newly floating details pane.
    pub(crate) fn active_overlay(&self) -> Option<ActiveOverlay> {
        if self.choice.is_some() {
            Some(ActiveOverlay::Choice)
        } else if self.proxy.open {
            Some(ActiveOverlay::Proxy)
        } else if self.instant_view.is_some() {
            Some(ActiveOverlay::InstantView)
        } else if self.inline_picker.is_some() {
            Some(ActiveOverlay::InlinePicker)
        } else if self.link_picker.is_some() {
            Some(ActiveOverlay::LinkPicker)
        } else if self.show_topics {
            Some(ActiveOverlay::Topics)
        } else if self.quick_switcher.is_some() {
            Some(ActiveOverlay::QuickSwitcher)
        } else if self.show_settings {
            Some(ActiveOverlay::Settings)
        } else if self.show_help {
            Some(ActiveOverlay::Help)
        } else if self.show_folders {
            Some(ActiveOverlay::Folders)
        } else if self.attachments.is_some() {
            Some(ActiveOverlay::Attachments)
        } else if self.sticker_picker {
            Some(ActiveOverlay::Stickers)
        } else if self.action_menu.is_some() {
            Some(ActiveOverlay::ActionMenu)
        } else if self.forward_message.is_some() {
            Some(ActiveOverlay::Forward)
        } else if self.confirm_delete.is_some() {
            Some(ActiveOverlay::DeleteConfirm)
        } else if self.preview_message.is_some() {
            Some(ActiveOverlay::Preview)
        } else if self.show_chat_info && self.chat_info_modal {
            Some(ActiveOverlay::ChatInfo)
        } else {
            None
        }
    }
}
fn sanitize_wide_boundary(frame: &mut Frame, area: Rect) {
    let Some(x) = area.x.checked_sub(1) else {
        return;
    };
    let buffer = frame.buffer_mut();
    for y in area.y..area.bottom() {
        if let Some(cell) = buffer.cell_mut((x, y))
            && grapheme_width(cell.symbol()) == 2
        {
            let style = cell.style();
            cell.reset();
            cell.set_style(style);
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pane {
    Chats,
    Timeline,
    Modal,
    ChatInfo,
    AttachmentQueue,
    Folders,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Editor {
    Composer,
    Auth(usize),
    Proxy(usize),
    AttachmentPath,
    AttachmentCaption,
    StickerSearch,
    QuickSwitch,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    Chat(i64),
    Folder(crate::store::ChatList),
    FolderPage(isize),
    Media(i64),
    MessageAction(i64, Action),
    Message(i64),
    ReferencedMessage(i64),
    Quote(i64, i64),
    PinnedBanner(i64),
    Reaction(i64, usize),
    QuickSwitchChat(i64),
    GlobalSearchHit(i64, i64),
    ProxyEntry(usize),
    ProxyField(usize),
    LinkEntry(usize),
    TopicEntry(usize),
    InlineButton(i64, usize, usize),
    AlbumItem(i64),
    PreviewLink(i64),
    InstantViewLink(i64),
    CommentThread(i64),
    TextRow(TextRowHit),
    Text(Point),
    Image(Rect),
    Composer,
    Action(Action),
    Sticker(usize),
    StickerTab(crate::stickers::Tab),
    AttachmentEntry(usize),
    AttachmentRemove(usize),
    AttachmentQueue,
    Command(Action),
    Panel(Pane),
    Cursor(Editor, usize),
    Scroll(Pane, usize),
    Backdrop,
    Modal,
}

// The enclosing hit target supplies the rectangle and paint order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct TextRowHit {
    pub source: RowSource,
    pub start: usize,
    pub end: usize,
    pub cursor_end: usize,
    pub masked: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RowSource {
    Message(i64),
    Editor(Editor),
}

pub fn action_for_key(key: char) -> Option<Action> {
    Some(match key {
        'i' => Action::Write,
        'r' => Action::Reply,
        'R' => Action::Retry,
        'b' => Action::QuoteBack,
        'e' => Action::Edit,
        'f' => Action::Forward,
        'S' => Action::SaveMessage,
        'D' => Action::Repeat,
        'x' => Action::React,
        'd' => Action::Delete,
        'c' | 'y' => Action::Copy,
        'p' => Action::Photo,
        'a' => Action::File,
        't' => Action::Stickers,
        '/' => Action::Search,
        'g' => Action::History,
        'G' => Action::Bottom,
        'm' => Action::MoreChats,
        'o' => Action::OpenExternal,
        'v' => Action::Preview,
        'K' => Action::QuickSwitch,
        'I' => Action::ChatInfo,
        'J' => Action::JumpToQuote,
        'C' => Action::CommentThread,
        'M' => Action::ToggleMute,
        'P' => Action::TogglePin,
        'F' => Action::Folders,
        'V' => Action::ToggleMultiSelect,
        'L' => Action::OpenMessageLink,
        'B' => Action::InlineButtons,
        'E' => Action::SaveFileAs,
        'T' => Action::Topics,
        _ => return None,
    })
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    app.media.begin_frame();
    app.visible_media.clear();
    app.visible_messages.clear();
    app.visible_animations.clear();
    app.visible_read_ids.clear();
    app.presence_deadline = None;
    app.hit_targets.clear();
    app.scrollbars.clear();
    let area = frame.area();
    frame.buffer_mut().set_style(area, palette().base());
    if area.width < 30 || area.height < 12 {
        empty(
            frame,
            area,
            "终端窗口太小",
            "请调到至少 30 列 × 12 行 · Ctrl+Q 退出",
        );
        app.media.end_frame();
        return;
    }
    let layout = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(area);
    header(frame, app, layout[0]);
    if app.auth.setup.is_some() || app.auth.state != "authorizationStateReady" {
        auth_page(frame, app, layout[1]);
    } else {
        chat_page(frame, app, layout[1]);
    }
    footer(frame, app, layout[2]);
    let active = app.active_overlay();
    if app.hit_overlay != active {
        app.mouse_press = None;
        app.drag = None;
    }
    app.hit_overlay = active;
    if let Some(overlay) = active {
        app.hit_targets.clear();
        app.scrollbars.clear();
        app.hit_targets.push((area, Target::Backdrop));
        frame
            .buffer_mut()
            .set_style(layout[1], Style::default().fg(palette().muted));

        let area = layout[1];
        use ActiveOverlay::*;
        match overlay {
            Preview => preview_dialog(frame, app, area),
            Folders => folders_dialog(frame, app, area),
            QuickSwitcher => quick_switcher_dialog(frame, app, area),
            ChatInfo => {
                let inner = modal(frame, app, centered(area, 56, 20), "会话详情");
                chat_info_body(frame, app, inner);
            }
            Help => help_dialog(frame, app, area),
            Settings => settings_dialog(frame, app, area),
            ActionMenu => action_dialog(frame, app, area, app.action_menu.unwrap()),
            Forward => forward_dialog(frame, app, area),
            Attachments => attachment_dialog(frame, app, area),
            Stickers => {
                sticker_dialog(frame, app, area);
                let column = chat_column(app, area);
                let ch = composer_height(app, column.width, column.height);
                let rows =
                    Layout::vertical([Constraint::Min(3), Constraint::Length(ch)]).split(column);
                frame.render_widget(Clear, rows[1]);
                composer(frame, app, rows[1]);
            }
            DeleteConfirm => delete_confirm_dialog(frame, app, area),
            Topics => topics_dialog(frame, app, area),
            Choice => choice_dialog(frame, app, area),
            LinkPicker => link_picker_dialog(frame, app, area),
            InlinePicker => inline_picker_dialog(frame, app, area),
            InstantView => instant_view_dialog(frame, app, area),
            Proxy => proxy_dialog(frame, app, area),
        }
    }
    if !matches!(
        active,
        Some(ActiveOverlay::Preview | ActiveOverlay::Stickers)
    ) {
        app.media.stop_animation();
    }
    app.media.end_frame();
}
#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn sixel_restores_cursor_before_adjacent_text_and_keeps_idle_frames_unchanged() {
        use ratatui_image::protocol::{Protocol, sixel::Sixel};
        let image = Protocol::Sixel(Sixel {
            data: "\x1bP0;1;0q#0;2;100;0;0#0~-\x1b\\".into(),
            size: Size::new(1, 1),
            is_tmux: false,
        });
        let mut terminal = Terminal::new(TestBackend::new(8, 3)).unwrap();
        let mut previous = None;
        for _ in 0..2 {
            terminal
                .draw(|frame| {
                    let area = Rect::new(2, 1, 1, 1);
                    frame.render_widget(Image::new(&image), area);
                    finish_sixel(frame, area, "Sixel");
                    frame.render_widget(Paragraph::new("ok"), Rect::new(3, 1, 2, 1));
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            assert!(buffer[(2, 1)].symbol().ends_with("\x1b[2;4H"));
            assert_eq!(buffer[(3, 1)].symbol(), "o");
            if let Some(previous) = &previous {
                assert_eq!(buffer, previous);
            }
            previous = Some(buffer.clone());
        }
    }
    use super::*;
    use crate::auth::AuthFlow;
    use crate::media::MediaManager;
    use crate::store::{Message, Sticker};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui_image::picker::Picker;
    use serde_json::json;

    pub(crate) fn fixture() -> App {
        let mut app = App::with_parts(
            AuthFlow::empty(),
            MediaManager::from_picker(Picker::halfblocks()),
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

    #[test]
    fn presence_dots_titles_and_mention_badge_follow_store_updates() {
        let mut app = fixture();
        app.store.chat_mut_by_id(1).unwrap().peer = Some(crate::store::ChatPeer::Private(7));
        app.store.chat_mut_by_id(2).unwrap().peer = Some(crate::store::ChatPeer::BasicGroup(8));
        app.store
            .apply(&json!({"@type":"updateUserStatus","user_id":7,
            "status":{"@type":"userStatusOnline","expires":crate::store::unix_now()+30}}));
        app.store.apply(
            &json!({"@type":"updateChatUnreadMentionCount","chat_id":1,"unread_mention_count":1}),
        );
        let mut terminal = Terminal::new(TestBackend::new(130, 34)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let list = app
            .hit_targets
            .iter()
            .find(|(_, target)| *target == Target::Chat(1))
            .unwrap()
            .0;
        let timeline = app
            .hit_targets
            .iter()
            .find(|(_, target)| *target == Target::Panel(Pane::Timeline))
            .unwrap()
            .0;
        for rect in [list, timeline] {
            let buffer = terminal.backend().buffer();
            assert!((rect.x..rect.right()).any(|x| {
                let cell = &buffer[(x, rect.y)];
                cell.symbol() == "●" && cell.fg == palette().accent
            }));
        }
        assert!(
            (list.x..list.right())
                .any(|x| terminal.backend().buffer()[(x, list.y + 1)].symbol() == "@")
        );
        assert!(app.presence_deadline.is_some());
        app.store
            .apply(&json!({"@type":"updateUserStatus","user_id":7,
            "status":{"@type":"userStatusOnline","expires":1}}));
        app.store.apply(
            &json!({"@type":"updateChatUnreadMentionCount","chat_id":1,"unread_mention_count":0}),
        );
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        for rect in [list, timeline] {
            assert!((rect.x..rect.right()).all(|x| {
                !matches!(terminal.backend().buffer()[(x, rect.y)].symbol(), "●" | "@")
            }));
        }
        assert!(snapshot(&mut app, 130, 34).contains("产品讨论 · 离线"));
        app.store
            .apply(&json!({"@type":"updateBasicGroup","basic_group":{"id":8,"member_count":128}}));
        app.store.apply(
            &json!({"@type":"updateChatOnlineMemberCount","chat_id":2,"online_member_count":14}),
        );
        app.store.open(2);
        assert!(snapshot(&mut app, 130, 34).contains("128 人 · 14 人在线"));
    }

    #[test]
    fn composer_mode_and_attachment_controls_reflect_context() {
        let mut app = fixture();
        for (mode, expected) in [
            (InputMode::Off, "点击写消息"),
            (InputMode::Send, "写消息"),
            (InputMode::Reply(2), "回复消息"),
            (InputMode::Edit(2), "编辑消息"),
            (InputMode::Search, "搜索关键词"),
            (InputMode::React(2), "[回应]"),
        ] {
            app.input_mode = mode;
            let screen = snapshot(&mut app, 120, 34);
            assert!(screen.contains(expected), "missing {expected}");
            let media = !matches!(mode, InputMode::Edit(_) | InputMode::React(_));
            for action in [Action::Photo, Action::File, Action::Stickers] {
                assert_eq!(
                    app.hit_targets
                        .iter()
                        .any(|(_, t)| *t == Target::Command(action)),
                    media
                );
            }
            if matches!(mode, InputMode::Edit(_)) {
                assert!(screen.contains("[保存]") && screen.contains("[取消]"));
            }
        }
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, target)| *target == Target::Command(Action::MoreChats))
        );
        app.attachments = Some(crate::attachments::Picker::new(true, Some(2)));
        let text = snapshot(&mut app, 120, 34);
        assert!(
            text.contains("发送图片 · 回复")
                && text.contains("[● 压缩图片]")
                && text.contains("[发送图片 (0)]")
        );
        let (worker, _commands) = crate::TdWorker::test_pair();
        crate::interaction::perform(&mut app, &worker, Action::AttachmentFiles);
        let text = snapshot(&mut app, 120, 34);
        assert!(
            text.contains("发送原文件 · 回复")
                && text.contains("[● 原文件]")
                && text.contains("[发送原文件 (0)]")
        );
    }

    #[test]
    fn bot_keyboards_share_emoji_width_background_and_hit_areas() {
        use crate::store::{InlineButton, InlineButtonKind};
        let mut app = fixture();
        let name = "✏️ Other (type answer)";
        app.store.messages[1].info.extras_mut().inline_keyboard = vec![
            vec![InlineButton {
                text: name.into(),
                kind: InlineButtonKind::Callback("YQ==".into()),
            }],
            vec![
                InlineButton {
                    text: "网址".repeat(9),
                    kind: InlineButtonKind::Url("https://example.com".into()),
                },
                InlineButton {
                    text: "确认".into(),
                    kind: InlineButtonKind::Callback("Yg==".into()),
                },
            ],
        ];
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let buffer = terminal
            .draw(|frame| draw(frame, &mut app))
            .unwrap()
            .buffer
            .clone();
        let get = |r, c| {
            app.hit_targets
                .iter()
                .find(|(_, target)| *target == Target::InlineButton(2, r, c))
                .unwrap()
                .0
        };
        let single = get(0, 0);
        let left = get(1, 0);
        let right = get(1, 1);
        assert_eq!(single.width, left.width + right.width + 1);
        assert_eq!(left.right() + 1, right.x);
        assert!(left.width.abs_diff(right.width) <= 1);
        let pencil = (single.x..single.right())
            .find(|&x| buffer[(x, single.y)].symbol() == "✏️")
            .unwrap();
        assert_eq!(buffer[(pencil + 2, single.y)].symbol(), " ");
        assert_eq!(buffer[(pencil + 3, single.y)].symbol(), "O");
        assert_eq!(
            buffer[(pencil, single.y)].bg,
            buffer[(pencil + 1, single.y)].bg
        );
        assert_eq!(
            buffer[(pencil, single.y)].bg,
            buffer[(pencil + 2, single.y)].bg
        );
        let previous =
            ratatui::buffer::Buffer::filled(buffer.area, ratatui::buffer::Cell::new("x"));
        assert!(
            !previous
                .diff(&buffer)
                .iter()
                .any(|(x, y, _)| *x == pencil + 1 && *y == single.y)
        );
        let output = snapshot(&mut app, 80, 24);
        assert!(output.contains(name));
        assert!(!output.contains("[✏"));
        assert!(output.contains("… ↗"));

        // Short single-column keyboards stay compact on wide terminals instead of stretching 100+ cols.
        app.store.messages[1].info.extras_mut().inline_keyboard = vec![
            vec![InlineButton {
                text: "1".into(),
                kind: InlineButtonKind::Callback("MQ==".into()),
            }],
            vec![InlineButton {
                text: name.into(),
                kind: InlineButtonKind::Callback("YQ==".into()),
            }],
        ];
        let mut wide = Terminal::new(TestBackend::new(160, 24)).unwrap();
        wide.draw(|frame| draw(frame, &mut app)).unwrap();
        let top_btn = app
            .hit_targets
            .iter()
            .find(|(_, target)| *target == Target::InlineButton(2, 0, 0))
            .unwrap()
            .0;
        let bottom_btn = app
            .hit_targets
            .iter()
            .find(|(_, target)| *target == Target::InlineButton(2, 1, 0))
            .unwrap()
            .0;
        assert_eq!(top_btn.width, bottom_btn.width);
        assert!(top_btn.width <= 36 && top_btn.width >= 26);

        // A VS16 emoji in the bottom-most footer notice must also use ForcedWidth so it never wraps/scrolls the screen.
        app.notice = Some("✏️ Type your answer in the chat.".into());
        let footer_buf = wide
            .draw(|frame| draw(frame, &mut app))
            .unwrap()
            .buffer
            .clone();
        let footer_y = footer_buf.area.bottom() - 1;
        assert_eq!(footer_buf[(0, footer_y)].symbol(), "✏️");
        assert_eq!(footer_buf[(2, footer_y)].symbol(), " ");
        let prev =
            ratatui::buffer::Buffer::filled(footer_buf.area, ratatui::buffer::Cell::new("x"));
        assert!(
            !prev
                .diff(&footer_buf)
                .iter()
                .any(|(x, y, _)| *x == 1 && *y == footer_y)
        );
    }

    #[test]
    fn folded_album_shows_one_caption_and_one_media_hit() {
        let mut app = fixture();
        for (index, message) in app.store.messages.iter_mut().enumerate() {
            message.text = "[图片] 相册共用说明".into();
            message.info.media_album_id = 22;
            message.media = Some(MediaRef {
                kind: MediaKind::Photo,
                file_id: index as i32 + 10,
                path: None,
                detail: None,
            });
        }
        let output = snapshot(&mut app, 80, 24);
        assert_eq!(output.matches("相册共用说明").count(), 1);
        assert!(output.contains("[相册 2/2]"));
        assert!(output.contains("h/l 切图") && output.contains("v 大图"));
        assert_eq!(app.timeline_rows.len(), 1);
        assert_eq!(app.visible_media, [11]);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, target)| *target == Target::Media(1))
        );
    }

    #[test]
    fn wrapped_quotes_and_code_keep_prefixes_styles_and_text_hits() {
        let mut app = fixture();
        let quote = "这一段引用包含足够多的文字可以在小终端里稳定折行，不丢掉左侧竖线。";
        let code = r#"let 中文 = "✏️";"#;
        let body = format!("{quote}\n{code}");
        app.store.messages[1].text = body;
        app.store.messages[1].info.extras_mut().entities = vec![
            TextEntity {
                start: 0,
                end: quote.len(),
                kind: EntityKind::BlockQuote,
            },
            TextEntity {
                start: quote.len() + 1,
                end: quote.len() + 1 + code.len(),
                kind: EntityKind::Pre("rust".into()),
            },
            TextEntity {
                start: 0,
                end: "这".len(),
                kind: EntityKind::Underline,
            },
        ];
        let mut terminal = Terminal::new(TestBackend::new(45, 22)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let first = crate::interaction::target_rect(
            &app,
            Target::Text(Point {
                source: Source::Message(2),
                byte: 0,
            }),
        )
        .unwrap();
        assert_eq!(buffer[(first.x - 2, first.y)].symbol(), "┃");
        assert_eq!(buffer[(first.x - 2, first.y + 1)].symbol(), "┃");
        assert!(
            buffer[(first.x, first.y)]
                .modifier
                .contains(Modifier::UNDERLINED)
        );
        let code_start = crate::interaction::target_rect(
            &app,
            Target::Text(Point {
                source: Source::Message(2),
                byte: quote.len() + 1,
            }),
        )
        .unwrap();
        assert_eq!(buffer[(code_start.x, code_start.y - 1)].symbol(), "r");
        assert_eq!(buffer[(code_start.x - 2, code_start.y)].symbol(), "┃");
        let end_hit = crate::interaction::target_rect(
            &app,
            Target::Text(Point {
                source: Source::Message(2),
                byte: quote.len() + 1 + code.len(),
            }),
        )
        .unwrap();
        assert_eq!(
            buffer[(end_hit.right() - 1, code_start.y)].bg,
            palette().surface
        );
    }

    #[test]
    fn grouped_messages_keep_independent_hits_and_dividers() {
        let mut app = fixture();
        for (i, m) in app.store.messages.iter_mut().enumerate() {
            m.outgoing = false;
            m.text = format!("body{i}");
            m.info.timestamp = 1_700_000_000 + i as i64 * 300;
            m.info.stamp = crate::calendar::local(m.info.timestamp);
        }
        let grouped = snapshot(&mut app, 80, 24);
        assert_eq!(grouped.matches("对方").count(), 1);
        assert!(
            grouped
                .lines()
                .any(|row| row.contains("body1") && row.contains('▸'))
        );
        let hit =
            |app: &App, id| crate::interaction::target_rect(app, Target::Message(id)).unwrap();
        assert_eq!(hit(&app, 1).bottom(), hit(&app, 2).y);
        app.store.messages[1].info.timestamp += 1;
        assert_eq!(snapshot(&mut app, 80, 24).matches("对方").count(), 2);
        app.store.messages[1].info.timestamp -= 1;
        app.store.apply(&json!({"@type":"updateChatReadInbox","chat_id":1,"last_read_inbox_message_id":1,"unread_count":1}));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        for id in [1, 2] {
            app.selected_message = Some(id);
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            let rect = hit(&app, id);
            let buf = terminal.backend().buffer();
            let divider: String = (rect.x..rect.right())
                .map(|x| buf[(x, rect.y - 1)].symbol())
                .collect();
            assert!(divider.contains("──"), "{divider}");
            assert_eq!(buf[(rect.x, rect.y - 1)].bg, palette().background);
            assert_eq!(buf[(rect.x, rect.y)].symbol(), "▸");
        }
    }

    #[test]
    fn compact_headers_do_not_move_and_reactions_show_overflow() {
        let mut app = fixture();
        let m = &mut app.store.messages[0];
        m.author_signature = "长名字".repeat(18);
        m.info.stamp = crate::calendar::local(1_700_000_000);
        m.info.extras_mut().view_count = 1200;
        m.info.extras_mut().reactions = (0..18)
            .map(|_| crate::store::Reaction {
                emoji: "👍".into(),
                count: 4,
                chosen: false,
                custom_emoji_id: None,
            })
            .collect();
        let mut header = None;
        for selected in [1, 2] {
            app.selected_message = Some(selected);
            let output = snapshot(&mut app, 80, 24);
            let line = output.lines().find(|s| s.contains("👁 1.2k")).unwrap();
            let label = &line[line.find("对方").unwrap()..line.find("1.2k").unwrap()];
            assert_eq!(header.get_or_insert_with(|| label.to_owned()), label);
            assert!(output.lines().any(|s| s.contains("👍") && s.contains('+')));
        }
    }

    #[test]
    fn reply_row_hint_survives_long_search_result_and_narrow_screen() {
        let mut app = fixture();
        app.show_search = true;
        app.store.search_results.push(Message {
            id: 99,
            text: "独有结果".repeat(30),
            ..Default::default()
        });
        app.input_mode = InputMode::Reply(99);
        app.draft = "a\nb\nc\nd".into();
        app.draft_cursor = 2;
        for (w, h) in [(30, 12), (45, 18), (80, 24), (110, 32), (180, 44)] {
            let output = snapshot(&mut app, w, h);
            let banner = output.lines().find(|s| s.contains("回复消息")).unwrap();
            assert!(banner.contains("· 第 2/4 行"), "{banner}");
            if w >= 45 {
                assert!(banner.contains("独有结果"));
            }
        }
    }

    #[test]
    fn spoiler_navigation_is_private_and_row_hits_resolve_graphemes() {
        use crossterm::event::KeyCode;
        let mut app = fixture();
        let (worker, _) = crate::TdWorker::test_pair();
        let m = &mut app.store.messages[0];
        m.text = "a👩‍💻密文".into();
        let byte = "a👩‍💻".len();
        m.info.extras_mut().entities.push(TextEntity {
            start: byte,
            end: m.text.len(),
            kind: EntityKind::Spoiler,
        });
        crate::handle_ready_key(&mut app, &worker, KeyCode::Char('k'));
        let hidden = snapshot(&mut app, 110, 32);
        assert!(!hidden.contains("密文") && hidden.contains("░░░░"));
        let rows: Vec<_> = app
            .hit_targets
            .iter()
            .filter(|(_, t)| {
                matches!(
                    t,
                    Target::TextRow(TextRowHit {
                        source: RowSource::Message(1),
                        ..
                    })
                )
            })
            .collect();
        assert_eq!(rows.len(), 1);
        let target = Target::Text(Point {
            source: Source::Message(1),
            byte,
        });
        assert_eq!(
            crate::interaction::target_rect(&app, target).unwrap().x,
            rows[0].0.x + 3
        );
        crate::handle_ready_key(&mut app, &worker, KeyCode::Char(' '));
        assert!(snapshot(&mut app, 110, 32).contains("密文"));
        crate::interaction::perform_target(&mut app, &worker, target);
        assert!(!snapshot(&mut app, 110, 32).contains("密文"));
    }

    #[test]
    fn sidebar_toggle_and_custom_emoji_reactions_render() {
        let mut app = fixture();
        let area = Rect::new(0, 1, 110, 30);
        assert_eq!(chat_column(&app, area).width, 110 - 27);
        app.sidebar_hidden = true;
        assert_eq!(chat_column(&app, area).width, 110);
        app.show_chat_info = true;
        let out = snapshot(&mut app, 120, 32);
        assert!(out.contains("[▷]") && out.contains("会话详情"));
        app.sidebar_hidden = false;
        app.show_chat_info = false;

        app.store.messages[0]
            .info
            .extras_mut()
            .reactions
            .push(crate::store::Reaction {
                emoji: "✦".into(),
                custom_emoji_id: Some(777),
                count: 2,
                chosen: false,
            });
        assert!(snapshot(&mut app, 110, 32).contains("✦ 2"));
        let (ids, req) = app.store.custom_emoji_request(&[]).unwrap();
        assert_eq!(ids, vec![777]);
        assert_eq!(req["@type"], "getCustomEmojiStickers");
        assert!(app.store.apply(&serde_json::json!({
            "@type": "stickers",
            "@extra": "custom-emoji-stickers",
            "stickers": [{
                "full_type": {"@type": "stickerFullTypeCustomEmoji", "custom_emoji_id": "777"},
                "emoji": "🎉"
            }]
        })));
        let rendered = snapshot(&mut app, 110, 32);
        assert!(rendered.contains("🎉 2"));
        assert!(!rendered.contains("✦ 2"));
    }

    #[test]
    fn compact_composer_and_shortcuts_follow_modal_context() {
        for (width, height) in [(80, 24), (120, 36)] {
            let mut app = fixture();
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let composer = app
                .hit_targets
                .iter()
                .find(|(_, target)| *target == Target::Composer)
                .unwrap()
                .0;
            assert_eq!(composer.height, 3);
            for action in [Action::Photo, Action::File, Action::Stickers] {
                let rect = app
                    .hit_targets
                    .iter()
                    .find(|(rect, target)| {
                        *target == Target::Command(action) && rect.y > composer.y
                    })
                    .unwrap()
                    .0;
                assert_eq!(rect.y, composer.bottom() - 1);
                assert_eq!(
                    terminal.backend().buffer()[(rect.x, composer.y)].symbol(),
                    "─"
                );
            }
            let footer = shortcut_hint(&app, width);
            assert!(
                footer.contains("r 回复") && footer.contains("Ctrl+K") && footer.contains("Enter")
            );
            assert!(!footer.contains("I 详情"));
            app.input_mode = InputMode::Search;
            snapshot(&mut app, width, height);
            assert!(app.hit_targets.iter().any(|(rect, target)| {
                *target == Target::Command(Action::CycleMediaFilter) && rect.y == 2
            }));
        }
        let mut app = fixture();
        assert_eq!(composer_height(&app, 70, 12), 2);
        app.input_mode = InputMode::Send;
        assert_eq!(composer_height(&app, 70, 30), 4);
        app.input_mode = InputMode::Off;
        app.proxy.open = true;
        assert!(shortcut_hint(&app, 40).contains("新增"));
        app.proxy.open = false;
        app.show_topics = true;
        assert!(shortcut_hint(&app, 40).contains("话题"));
        app.show_topics = false;
        app.link_picker = Some(crate::LinkPicker {
            items: Vec::new(),
            selected: 0,
        });
        assert!(shortcut_hint(&app, 40).contains("链接"));
        app.link_picker = None;
        app.instant_view = Some(crate::instant_view::Reader::new(
            "https://graph.org/example".into(),
        ));
        assert!(shortcut_hint(&app, 40).contains("浏览器"));
    }

    #[test]
    fn timestamps_quotes_and_retry_buttons_render_at_correct_rows() {
        let mut app = fixture();
        app.store.messages[0].info.stamp = crate::calendar::local(1700000000);
        app.store.messages[1].info.stamp = crate::calendar::local(1700000060);
        app.store.messages[1].info.extras_mut().reply = Some(crate::store::Reply {
            chat_id: 1,
            message_id: 1,
            excerpt: "引用内容".into(),
        });
        app.store.messages[1].info.sending = crate::store::Sending::Failed {
            can_retry: true,
            reason: "断网".into(),
        };
        let screen = snapshot(&mut app, 110, 40);
        assert!(screen.contains("引用内容") && screen.contains("⚠ 失败"));
        assert!(screen.contains(&app.store.messages[0].info.stamp.unwrap().date()));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, target)| *target == Target::ReferencedMessage(1))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, target)| *target == Target::MessageAction(2, Action::Retry))
        );
        app.timeline_anchor = Some((2, 1));
        snapshot(&mut app, 45, 18);
        assert!(
            app.hit_targets
                .iter()
                .all(|(rect, _)| rect.right() <= 45 && rect.bottom() <= 18)
        );
    }

    #[test]
    fn buttons_follow_selection_but_failed_messages_keep_retry_visible() {
        let mut app = fixture();
        app.store.messages[0].info.sending = crate::store::Sending::Failed {
            can_retry: true,
            reason: "断网".into(),
        };
        snapshot(&mut app, 110, 32);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::MessageAction(1, Action::Menu))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::MessageAction(1, Action::Retry))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::MessageAction(2, Action::Menu))
        );
        app.selected_message = Some(1);
        snapshot(&mut app, 110, 32);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::MessageAction(2, Action::Menu))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::MessageAction(1, Action::Menu))
        );
        app.reveal_message = true;
        snapshot(&mut app, 30, 12);
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::MessageAction(1, Action::Retry))
        );
    }

    #[test]
    fn sticker_tray_is_inside_chat_column_above_an_interactive_composer() {
        for (width, height) in [(110, 32), (80, 24), (45, 18), (30, 12)] {
            let mut app = fixture();
            app.sticker_picker = true;
            app.input_mode = InputMode::Send;
            app.store.recent_stickers.push(Sticker {
                file_id: 10,
                emoji: "👋".into(),
                width: 100,
                height: 100,
                duration: 0,
                is_animation: false,
                preview: MediaRef {
                    file_id: 10,
                    path: None,
                    kind: MediaKind::Sticker,
                    detail: None,
                },
            });
            let output = snapshot(&mut app, width, height);
            let column = chat_column(&app, Rect::new(0, 1, width, height - 2));
            let tray = app
                .hit_targets
                .iter()
                .find(|(_, t)| *t == Target::Modal)
                .unwrap()
                .0;
            assert!(tray.x >= column.x && tray.right() <= column.right());
            assert_eq!(
                tray.bottom(),
                height - 1 - composer_height(&app, column.width, column.height)
            );
            assert!(app.hit_targets.iter().any(|(_, t)| *t == Target::Composer));
            assert!(
                app.hit_targets
                    .iter()
                    .any(|(_, t)| *t == Target::Command(Action::Submit))
            );
            assert!(
                app.hit_targets
                    .iter()
                    .any(|(_, t)| *t == Target::Sticker(0))
            );
            assert!(
                app.hit_targets
                    .iter()
                    .all(|(r, _)| r.right() <= width && r.bottom() <= height)
            );
            assert!(
                output.contains("[图片]")
                    && output.contains("[文件]")
                    && output.contains("[贴纸]")
                    && output.contains("[发送]")
            );
            let tile = app
                .hit_targets
                .iter()
                .find(|(_, t)| *t == Target::Sticker(0))
                .unwrap()
                .0;
            assert_eq!(app.sticker_panel.preview_visible, tile.height >= 3);
        }
    }

    #[test]
    fn overlay_bounds_reset_wide_glyphs_and_image_cells() {
        let mut terminal = Terminal::new(TestBackend::new(30, 12)).unwrap();
        terminal
            .draw(|frame| {
                for y in 2..7 {
                    frame.buffer_mut()[(4, y)].set_symbol(if y % 2 == 0 { "界" } else { "👋" });
                }
                dialog(frame, Rect::new(5, 2, 20, 5), "测试");
                let buffer = frame.buffer_mut();
                for y in 2..7 {
                    assert_eq!(buffer[(4, y)].symbol(), " ");
                }
                assert_eq!(buffer[(5, 2)].symbol(), "╭");
                assert_eq!(buffer[(5, 4)].symbol(), "│");
                buffer[(4, 8)].set_symbol("界");
                buffer[(5, 8)].set_diff_option(CellDiffOption::Skip);
                buffer[(6, 8)].set_diff_option(CellDiffOption::ForcedWidth(
                    std::num::NonZeroU16::new(2).unwrap(),
                ));
                draw_line(
                    frame,
                    Rect::new(5, 8, 4, 1),
                    &Line::from("go"),
                    Style::default(),
                );
                draw_line(
                    frame,
                    Rect::new(0, 12, 30, 0),
                    &Line::from("x"),
                    Style::default(),
                );
                let buffer = frame.buffer_mut();
                assert_eq!(buffer[(4, 8)].symbol(), " ");
                for x in 5..9 {
                    assert_eq!(buffer[(x, 8)].diff_option, CellDiffOption::None);
                }
                assert_eq!(buffer[(6, 8)].symbol(), "o");
            })
            .unwrap();
    }

    #[test]
    fn compact_login_settings_and_proxy_have_valid_controls() {
        let mut app = fixture();
        app.auth.state = "authorizationStateWaitPhoneNumber".into();
        snapshot(&mut app, 30, 12);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::Back))
        );
        app.auth.state = "authorizationStateReady".into();
        app.show_settings = true;
        let view = snapshot(&mut app, 30, 12);
        assert!(view.contains("TDLib 缓存"));
        let mut controls = Vec::new();
        for (rect, target) in &app.hit_targets {
            if matches!(target, Target::Command(_)) {
                assert!(rect.bottom() <= 11 && rect.height == 1);
                assert!(controls.iter().all(|other| !rect.intersects(*other)));
                controls.push(*rect);
            }
        }
        assert_eq!(
            controls.len(),
            7 + usize::from(crate::notifications::supported())
        );
        app.proxy.open = true;
        app.start_add_proxy(false);
        snapshot(&mut app, 30, 12);
        for idx in 0..=4 {
            assert!(
                app.hit_targets
                    .iter()
                    .any(|(r, t)| *t == Target::ProxyField(idx)
                        && r.height > 0
                        && r.bottom() <= 11)
            );
        }
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::ToggleMouse))
        );
    }

    #[test]
    fn animation_preview_uses_full_body_and_omits_zoom() {
        let mut app = fixture();
        app.store.messages[1].media = Some(MediaRef {
            kind: MediaKind::Animation,
            file_id: 42,
            path: None,
            detail: None,
        });
        app.preview_message = Some(2);
        let view = snapshot(&mut app, 30, 12);
        assert!(!view.contains("1.0×") && !view.contains("缩放"));
        assert!(
            app.hit_targets
                .contains(&(Rect::new(0, 1, 30, 10), Target::Modal))
        );
        for action in [Action::PreviewNext, Action::PreviewPrev] {
            assert!(
                app.hit_targets
                    .iter()
                    .any(|(_, t)| *t == Target::Command(action))
            );
        }
        app.apply(crate::tdlib::TdEvent::Update(
            json!({"@type":"updateDeleteMessages","chat_id":1,"message_ids":[2]}),
        ));
        assert_eq!(app.preview_message, None);
    }

    #[test]
    fn main_navigation_shows_back_only_for_narrow_chat_and_preserves_auth_back() {
        let mut app = fixture();
        snapshot(&mut app, 110, 32);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::Back))
        );
        snapshot(&mut app, 45, 18);
        assert!(
            app.hit_targets
                .iter()
                .any(|(r, t)| r.y == 0 && *t == Target::Command(Action::Back))
        );
        app.focus_messages = false;
        snapshot(&mut app, 45, 18);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::Back))
        );
        app.auth.begin_setup();
        snapshot(&mut app, 45, 18);
        assert!(
            app.hit_targets
                .iter()
                .any(|(r, t)| r.y == 0 && *t == Target::Command(Action::Back))
        );
    }

    #[test]
    fn inline_media_hides_duplicate_labels_preserves_caption_offsets_and_stable_height() {
        let mut app = fixture();
        let image = crate::clipboard::test_image();
        app.store.messages[0].text = "[图片] 真实说明 👩‍💻".into();
        app.store.messages[0].media = Some(MediaRef {
            file_id: 71,
            path: Some(image.path.to_string_lossy().into()),
            kind: MediaKind::Photo,
            detail: None,
        });
        app.store.messages[1].text = "[贴纸] 🙂".into();
        app.store.messages[1].media = Some(MediaRef {
            file_id: 72,
            path: Some(image.path.to_string_lossy().into()),
            kind: MediaKind::Sticker,
            detail: None,
        });
        let mut terminal = Terminal::new(TestBackend::new(50, 32)).unwrap();
        terminal
            .draw(|frame| message_list(frame, &mut app, frame.area()))
            .unwrap();
        let output = |terminal: &Terminal<TestBackend>| {
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .replace(' ', "")
        };
        assert!(
            output(&terminal).contains("[图片]"),
            "{}",
            output(&terminal)
        );
        assert!(output(&terminal).contains("[贴纸]"));
        let rows = app.timeline_rows.clone();
        let size = Size::new(47, 8);
        // Shared Intel CI runs image-heavy tests concurrently; wait for completion
        // under a total deadline rather than imposing a two-second speed requirement.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while app.media.get_inline(71, size).is_none() || app.media.get_inline(72, size).is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "inline image preparation timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
            app.media.poll();
        }
        app.hit_targets.clear();
        terminal
            .draw(|frame| message_list(frame, &mut app, frame.area()))
            .unwrap();
        let ready = output(&terminal);
        assert!(!ready.contains("[图片]") && !ready.contains("[贴纸]"));
        assert!(ready.contains("真实说明"));
        assert_eq!(
            app.timeline_rows, rows,
            "ready images must not shift the timeline"
        );
        let start = "[图片] ".len();
        assert!(
            crate::interaction::target_rect(
                &app,
                Target::Text(Point {
                    source: Source::Message(1),
                    byte: start
                })
            )
            .is_some()
        );
        app.selection = Some(selection::Selection {
            anchor: Point {
                source: Source::Message(1),
                byte: start,
            },
            head: Point {
                source: Source::Message(1),
                byte: app.store.messages[0].text.len(),
            },
        });
        assert_eq!(
            selection::selected_text(&app).unwrap().as_deref(),
            Some("真实说明 👩‍💻")
        );
        let message = crate::store::Message {
            text: "[图片] 用户自己输入的文字".into(),
            ..Default::default()
        };
        assert_eq!(message_body(&message), message.text);
    }

    #[test]
    fn chat_list_keeps_marker_columns_when_selection_scrolls_out_of_view() {
        for (width, height, focused) in [(26, 12, true), (36, 13, false), (45, 18, true)] {
            let mut app = fixture();
            for id in 4..=30 {
                app.store.apply(&json!({"@type":"updateNewChat","chat": {
                    "id":id,"title":format!("会话 {id}"),
                    "positions":[{"list":{"@type":"chatListMain"},"order":100-id}],
                    "last_message":{"content":{"@type":"messageText","text":{"text":"预览消息"}}}
                }}));
            }
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            for offset in [0, 1, 7, 30, 0] {
                app.chat_offset = offset;
                terminal
                    .draw(|frame| {
                        app.hit_targets.clear();
                        app.scrollbars.clear();
                        chat_list(frame, &mut app, frame.area(), focused, true);
                    })
                    .unwrap();
                let buffer = terminal.backend().buffer();
                for (rect, target) in &app.hit_targets {
                    let Target::Chat(id) = target else { continue };
                    let selected = Some(*id) == app.selected_chat;
                    assert_eq!(
                        buffer[(rect.x, rect.y)].symbol(),
                        if selected { "›" } else { " " },
                        "marker at offset {offset}, chat {id}"
                    );
                    assert_eq!(buffer[(rect.x + 1, rect.y)].symbol(), " ");
                    assert_eq!(buffer[(rect.x, rect.y + 1)].symbol(), " ");
                    assert_eq!(buffer[(rect.x + 1, rect.y + 1)].symbol(), " ");
                    assert_eq!(
                        buffer[(rect.x + 2, rect.y)].symbol(),
                        if Some(*id) == app.store.active_chat {
                            "·"
                        } else if *id <= 3 {
                            if *id == 2 { "小" } else { "T" }
                        } else {
                            "会"
                        }
                    );
                    if *id >= 4 {
                        assert_eq!(buffer[(rect.x + 2, rect.y + 1)].symbol(), "预");
                    }
                }
                assert_eq!(app.selected_chat, Some(1));
                assert_eq!(app.store.active_chat, Some(1));
            }
        }
    }

    #[test]
    fn long_chat_titles_keep_badges_and_selected_prefix_styles() {
        for (width, height) in [(110, 32), (80, 24), (45, 18), (30, 12)] {
            let mut app = fixture();
            app.focus_messages = false;
            app.store.apply(&json!({"@type":"updateChatTitle","chat_id":1,"title":"开发讨论组 👩‍💻 很长的中文与 English 会话标题"}));
            app.store
                .apply(&json!({"@type":"updateChatReadInbox","chat_id":1,"unread_count":2345}));
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let rect = app
                .hit_targets
                .iter()
                .find(|(_, target)| *target == Target::Chat(1))
                .unwrap()
                .0;
            let buffer = terminal.backend().buffer();
            let row: String = (rect.x..rect.right())
                .map(|x| buffer[(x, rect.y)].symbol())
                .collect();
            let preview: String = (rect.x..rect.right())
                .map(|x| buffer[(x, rect.y + 1)].symbol())
                .collect();
            assert!(preview.contains("999+"), "badge clipped: {preview}");
            assert!(row.contains('…'), "title should truncate: {row}");
            let prefix = &buffer[(rect.x, rect.y)];
            let body = &buffer[(rect.x + 2, rect.y)];
            assert_eq!(prefix.bg, body.bg);
            assert_eq!(
                prefix.modifier.contains(Modifier::REVERSED),
                body.modifier.contains(Modifier::REVERSED)
            );
            let badge = &buffer[(rect.right() - 2, rect.y + 1)];
            assert_eq!(badge.bg, palette().primary().bg.unwrap());
            assert_eq!(badge.fg, palette().primary().fg.unwrap());
        }
    }

    #[test]
    fn one_line_excerpts_preserve_graphemes_and_bound_long_replies() {
        assert_eq!(excerpt("ab\r\ncd\te", 20), "ab cd e");
        assert_eq!(excerpt("a\x1b[31mb\0", 20), "a [31mb ");
        assert_eq!(excerpt("abcde", 5), "abcde");
        assert_eq!(excerpt("abcdef", 5), "abcd…");
        assert_eq!(excerpt("中文测试", 5), "中文…");
        assert_eq!(excerpt("👩‍💻hello", 2), "…");
        assert_eq!(excerpt("👩‍💻", 2), "👩‍💻");
        assert!(excerpt(&"长消息\n".repeat(100_000), 22).len() < 100);
        assert!(excerpt(&"\u{200b}".repeat(100_000), 10).len() <= 163);
        let mut app = fixture();
        app.input_mode = InputMode::Reply(1);
        for (width, height) in [(110, 32), (30, 12)] {
            let output = snapshot(&mut app, width, height);
            assert!(output.contains("回复消息"));
            assert!(
                app.hit_targets
                    .iter()
                    .any(|(_, t)| *t == Target::Command(Action::Cancel))
            );
        }
    }

    fn snapshot(app: &mut App, width: u16, height: u16) -> String {
        snapshot_named(app, width, height, None)
    }

    fn snapshot_named(
        app: &mut App,
        width: u16,
        height: u16,
        path: Option<&std::path::Path>,
    ) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        terminal.draw(|frame| draw(frame, app)).expect("draw");
        let buffer = terminal.backend().buffer();
        // Synthetic fixture only. Export actual cell styles for visual review;
        // this code is excluded from the application binary.
        if std::env::var_os("TG_UI_PREVIEW").is_some()
            && let Some(path) = path
        {
            let cells: Vec<_> = (0..height)
                .flat_map(|y| {
                    (0..width).map(move |x| {
                        let cell = &buffer[(x, y)];
                    json!({"x":x,"y":y,"text":cell.symbol(),"width":text_width(cell.symbol()).max(1),"fg":format!("{:?}",cell.fg),
                    "bg":format!("{:?}",cell.bg),"modifiers":cell.modifier.bits()})
                    })
                })
                .collect();
            std::fs::write(
                path,
                serde_json::to_vec(&json!({"width":width,"height":height,"cells":cells})).unwrap(),
            )
            .expect("write styled preview");
        }
        let mut output = String::new();
        for y in 0..height {
            let mut x = 0;
            while x < width {
                let symbol = buffer[(x, y)].symbol();
                output.push_str(symbol);
                x += (text_width(symbol) as u16).max(1);
            }
            output.push('\n');
        }
        let cursor = terminal.get_cursor_position().expect("cursor");
        assert!(
            cursor.x < width && cursor.y < height,
            "cursor outside terminal"
        );
        output
    }

    #[test]
    fn group_title_and_sender_survive_long_names_and_narrow_controls() {
        let mut app = fixture();
        app.store.apply(
            &json!({"@type":"updateChatTitle","chat_id":1,"title":"群名称很长的项目开发讨论群"}),
        );
        app.store
            .apply(&json!({"@type":"updateUser","user":{"id":7,"first_name":"小林"}}));
        app.store.messages[0].sender = Some(crate::store::Sender::User(7));
        app.store.messages[1].sender = Some(crate::store::Sender::Chat(1));
        app.store.messages[1].outgoing = false;
        app.store.messages[1].author_signature = "管理员".into();
        for width in [180, 110, 80, 45, 30] {
            let output = snapshot(&mut app, width, 32);
            assert!(
                output.contains("群名称"),
                "group title missing at {width}: {output}"
            );
            assert!(
                output.contains("小林"),
                "sender missing at {width}: {output}"
            );
            assert!(output.contains("[⋯]") || output.contains("[更多]"));
        }
    }

    #[test]
    fn offline_demo_drives_real_worker_commands_and_renders_inline_images() {
        let worker = crate::tdlib::TdWorker::spawn_demo();
        let mut app = App::with_parts(
            AuthFlow::empty(),
            MediaManager::from_picker(Picker::halfblocks()),
        );
        app.demo = true;
        // The demo creates real PNG fixtures before emitting authorization.
        // Debug builds on shared Intel CI can take longer than one second.
        // Use one bounded deadline rather than failing on a short idle interval.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while app.auth.state != "authorizationStateReady" {
            let event = worker
                .events
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .expect("demo worker did not initialize before the deadline");
            if let (Some(request), _) = app.apply(event) {
                worker.request(request).unwrap();
            }
            assert!(std::time::Instant::now() < deadline);
        }
        app.selected_chat = Some(1);
        for request in app.open_selected() {
            worker.request(request).unwrap();
        }
        while app.store.messages.is_empty() {
            let event = worker
                .events
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .expect("demo worker did not load messages before the deadline");
            if let (Some(request), _) = app.apply(event) {
                worker.request(request).unwrap();
            }
            assert!(std::time::Instant::now() < deadline);
        }
        let output = loop {
            app.media.poll();
            let output = snapshot(&mut app, 110, 40);
            if output.contains('▄') || output.contains('▀') {
                break output;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(output.contains("离线演示") && output.contains("工作"));
        assert!(output.contains("产品讨论") && output.contains("陈同学"));
        assert!(!output.contains("图片 / 贴纸预览"));
        std::fs::create_dir_all("target/ui-previews").unwrap();
        std::fs::write("target/ui-previews/demo-110x40.txt", output).unwrap();
        // Exercise saved messages through the same bounded demo worker.
        let query = |mut req: serde_json::Value| {
            req["@extra"] = json!("demo-check");
            worker.request(req).unwrap();
            loop {
                let event = worker
                    .events
                    .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                    .unwrap();
                if let crate::tdlib::TdEvent::Update(value) = event
                    && value["@extra"] == "demo-check"
                {
                    break value;
                }
            }
        };
        let copies = query(crate::actions::forward_many(1, vec![1, 3], 999));
        assert_eq!(copies["messages"].as_array().unwrap().len(), 2);
        let ids: Vec<_> = copies["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_i64().unwrap())
            .collect();
        worker
            .request(crate::actions::edit_text(
                999,
                ids[0],
                "unique-demo-post".into(),
            ))
            .unwrap();
        let found = query(json!({"@type":"searchMessages","query":"unique-demo-post"}));
        assert_eq!(found["messages"][0]["chat_id"], 999);
        query(crate::actions::delete_many(999, ids, true));
        let history = query(json!({"@type":"getChatHistory","chat_id":999}));
        assert_eq!(history["messages"], json!([]));
        worker
            .request(
                json!({"@type":"sendMessageAlbum","chat_id":999,"input_message_contents":[{},{}]}),
            )
            .unwrap();
        let history = query(json!({"@type":"getChatHistory","chat_id":999}));
        assert_eq!(history["messages"].as_array().unwrap().len(), 2);
        worker.shutdown();
    }

    #[test]
    fn stage5b_visible_video_thumbnails_never_download_the_original_automatically() {
        let mut app = fixture();
        let (worker, rx) = crate::TdWorker::test_pair();
        for format in ["Mpeg4", "Webm", "Tgs", "Jpeg"] {
            app.store.apply(&json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,"new_content":{"@type":"messageVideo","video":{"video":{"id":999,"size":5000000},"thumbnail":{"format":{"@type":format!("thumbnailFormat{format}")},"file":{"id":888}}}}}));
            snapshot(&mut app, 100, 34);
            assert!(!app.visible_media.contains(&999));
            assert_eq!(app.visible_media.contains(&888), format == "Jpeg");
        }
        assert_eq!(app.visible_media_download().unwrap()["file_id"], 888);
        crate::interaction::perform(&mut app, &worker, Action::Preview);
        let crate::tdlib::TdCommand::Request(sent) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(sent["file_id"], 999);
    }
    #[test]
    fn stage5b_keyboard_and_completion_targets_at_minimum_size() {
        let mut app = fixture();
        let (worker, rx) = crate::TdWorker::test_pair();
        app.store.chat_mut_by_id(1).unwrap().apply_markup(
            2,
            &json!({"@type":"replyMarkupShowKeyboard","one_time":true,"rows":[[{"text":"hello"}]]}),
        );
        snapshot(&mut app, 30, 12);
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::BotSend(0)))
        );
        crate::interaction::perform_target(&mut app, &worker, Target::Command(Action::BotSend(0)));
        assert!(rx.try_recv().is_ok());
        app.draft = ":th".into();
        app.composer_focus = true;
        app.input_mode = InputMode::Edit(1);
        snapshot(&mut app, 30, 12);
        assert!(shortcut_hint(&app, 30).contains("Tab 插入"));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::Complete(0)))
        );
    }
    #[test]
    fn all_pages_render_on_wide_and_small_terminals() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui-previews");
        std::fs::create_dir_all(&directory).expect("preview directory");
        for (width, height) in [(180, 44), (110, 32), (80, 24), (45, 18), (30, 12)] {
            for page in [
                "setup",
                "setup-hash",
                "recovery",
                "new-login",
                "connecting",
                "error",
                "phone",
                "code",
                "password",
                "email",
                "email-address",
                "registration",
                "confirmation",
                "chats",
                "compose",
                "bot-keyboard",
                "completion",
                "sticker-pack",
                "poll",
                "reply",
                "edit",
                "search",
                "photo",
                "file",
                "reaction",
                "media",
                "stickers",
                "actions",
                "forward",
                "delete",
                "help",
                "settings",
                "folders",
                "quick-switch",
                "chat-info",
                "multi-select",
                "rich-chat",
                "inline-images",
                "selection",
                "zoom",
            ] {
                let mut app = fixture();
                match page {
                    "selection" => {
                        app.selection = Some(crate::selection::Selection {
                            anchor: Point {
                                source: Source::Message(1),
                                byte: 3,
                            },
                            head: Point {
                                source: Source::Message(2),
                                byte: 9,
                            },
                        });
                    }
                    "zoom" => {
                        app.store.messages[1].media = Some(MediaRef {
                            file_id: 10,
                            path: None,
                            kind: MediaKind::Photo,
                            detail: None,
                        });
                        app.preview_message = Some(2);
                        app.preview_view.zoom = 300;
                    }
                    "recovery" | "new-login" => {
                        app.auth.begin_setup();
                        app.auth.on_update(&json!({"@type":"error","code":400,"message":"Wrong database encryption key","@extra":"set-tdlib-parameters"}));
                        app.auth.paste("private-database-key");
                        if page == "new-login" {
                            app.auth.choose_new_login();
                        }
                    }
                    "setup" | "setup-hash" => {
                        app.auth.begin_setup();
                        app.auth.setup.as_mut().expect("form").api_hash = "private-api-hash".into();
                        if page == "setup-hash" {
                            app.auth.setup.as_mut().expect("form").focused = 1;
                        }
                    }
                    "connecting" | "error" => {
                        app.auth.state.clear();
                        app.tdlib_connected = false;
                        app.status = if page == "error" {
                            "无法连接，请在设置中查看 TDLib 状态"
                        } else {
                            "正在连接 TDLib…"
                        }
                        .into();
                    }
                    "phone" | "code" | "password" | "email" | "email-address" | "registration"
                    | "confirmation" => {
                        let state = match page {
                            "phone" => "authorizationStateWaitPhoneNumber",
                            "code" => "authorizationStateWaitCode",
                            "password" => "authorizationStateWaitPassword",
                            "email" => "authorizationStateWaitEmailCode",
                            "email-address" => "authorizationStateWaitEmailAddress",
                            "registration" => "authorizationStateWaitRegistration",
                            _ => "authorizationStateWaitOtherDeviceConfirmation",
                        };
                        app.auth.on_update(&json!({"@type":"updateAuthorizationState","authorization_state":{"@type":state,"password_hint":"你的密码提示","link":"tg://login?token=example","email_address_pattern":"a***@example.com"}}));
                        if page == "password" {
                            app.auth.paste("private-password");
                        }
                    }
                    "bot-keyboard" => {
                        app.store.chat_mut_by_id(1).unwrap().apply_markup(2,&json!({"@type":"replyMarkupShowKeyboard","input_field_placeholder":"选择操作","rows":[[{"text":"天气"},{"text":"新闻"}],[{"text":"帮助"}]]}));
                    }
                    "completion" => {
                        app.input_mode = InputMode::Send;
                        app.composer_focus = true;
                        app.draft = "好 :th".into();
                    }
                    "sticker-pack" => app.prompt(
                        crate::operations::Dialog::Pack {
                            set: 44,
                            installed: false,
                            emojis: vec!["🔥".into(), "🥳".into(), "😄".into()],
                        },
                        "3 张 · 心情".into(),
                    ),
                    "poll" => {
                        app.store.apply(&json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,"new_content":{"@type":"messagePoll","poll":{"id":"7","question":{"text":"今天开会吗？"},"options":[{"text":"好","vote_percentage":80,"voter_count":4,"is_chosen":true},{"text":"明天","vote_percentage":20,"voter_count":1}],"total_voter_count":5}}}));
                    }
                    "compose" | "reply" | "edit" => {
                        app.input_mode = match page {
                            "compose" => InputMode::Send,
                            "reply" => InputMode::Reply(1),
                            _ => InputMode::Edit(2),
                        };
                        app.draft = "你好，粘贴的文字也可以直接发送。\n第二行内容".into();
                    }
                    "search" => {
                        app.show_search = true;
                        app.search_query = "计划".into();
                        app.input_mode = InputMode::Search;
                        app.draft = "计划".into();
                    }
                    "photo" => crate::interaction::open_attachments(&mut app, true),
                    "file" => crate::interaction::open_attachments(&mut app, false),
                    "reaction" => app.input_mode = InputMode::React(1),
                    "media" => {
                        app.store.messages[1].media = Some(MediaRef {
                            file_id: 10,
                            path: None,
                            kind: MediaKind::Photo,
                            detail: None,
                        });
                        app.preview_message = Some(2);
                    }
                    "stickers" => {
                        app.sticker_picker = true;
                        app.store.recent_stickers.push(Sticker {
                            file_id: 10,
                            emoji: "👋".into(),
                            width: 100,
                            height: 100,
                            duration: 0,
                            is_animation: false,
                            preview: MediaRef {
                                file_id: 10,
                                path: None,
                                kind: MediaKind::Sticker,
                                detail: None,
                            },
                        });
                    }
                    "actions" => {
                        app.menu_scope = crate::menu::Scope::Message {
                            chat: 1,
                            message: 2,
                        };
                        app.action_menu = Some(1);
                    }
                    "forward" => app.forward_message = Some(2),
                    "delete" => app.confirm_delete = Some(2),
                    "help" => app.show_help = true,
                    "folders" => {
                        app.store.apply(&json!({"@type":"updateChatFolders","chat_folders":[{"id":7,"name":{"text":{"text":"工作"}}}]}));
                        app.show_folders = true;
                    }
                    "quick-switch" => {
                        app.quick_switcher = Some(crate::QuickSwitcher {
                            global_messages: false,
                            query: "产品".into(),
                            cursor: "产品".len(),
                            selected: 0,
                            scroll: 0,
                        });
                    }
                    "chat-info" => {
                        if let Some(chat) = app.store.chat_mut_by_id(1) {
                            chat.subtitle = "12 位成员 · 3 人在线".into();
                            chat.username = "teleaf_dev".into();
                            chat.bio = "Teleaf 终端客户端产品与设计讨论群。".into();
                            chat.pinned = true;
                        }
                        app.show_chat_info = true;
                    }
                    "multi-select" => {
                        app.multi_select = vec![1, 2];
                    }
                    "rich-chat" => {
                        if let Some(chat) = app.store.chat_mut_by_id(1) {
                            chat.pinned_message = Some(crate::store::PinnedBanner {
                                id: 1,
                                excerpt: "周五前完成桌面端对齐评审".into(),
                            });
                            chat.unread = 2;
                            chat.read_inbox = 1;
                            chat.pinned = true;
                            chat.mention_count = 1;
                            chat.last_stamp = crate::calendar::local(1700000060);
                        }
                        app.store.messages[0].info.extras_mut().reactions = vec![
                            crate::store::Reaction {
                                emoji: "👍".into(),
                                custom_emoji_id: None,
                                count: 3,
                                chosen: true,
                            },
                            crate::store::Reaction {
                                emoji: "🔥".into(),
                                custom_emoji_id: None,
                                count: 1,
                                chosen: false,
                            },
                        ];
                        app.store.messages[0].info.extras_mut().entities =
                            vec![crate::store::TextEntity {
                                start: 0,
                                end: "我们".len(),
                                kind: crate::store::EntityKind::Bold,
                            }];
                    }
                    "inline-images" => {
                        for (index, message) in app.store.messages.iter_mut().enumerate() {
                            message.media = Some(MediaRef {
                                file_id: 100 + index as i32,
                                path: None,
                                kind: MediaKind::Photo,
                                detail: None,
                            });
                        }
                    }
                    "settings" => app.show_settings = true,
                    _ => {}
                }
                let text = snapshot_named(
                    &mut app,
                    width,
                    height,
                    Some(&directory.join(format!("{page}-{width}x{height}.json"))),
                );
                assert!(
                    !text.contains("private-api-hash")
                        && !text.contains("private-password")
                        && !text.contains("private-database-key")
                );
                assert!(!text.contains("authorizationState"));
                if page == "setup" {
                    assert!(text.contains("API ID"));
                }
                if page == "recovery" {
                    assert!(text.contains("旧本地密钥"));
                    assert!(text.contains("重新登录") && text.contains("恢复登录"));
                }
                if page == "new-login" {
                    assert!(text.contains("确认重新登录"));
                }
                if page == "chats" {
                    assert!(text.contains("产品讨论"));
                }
                std::fs::write(directory.join(format!("{page}-{width}x{height}.txt")), text)
                    .expect("write preview");
            }
        }
    }

    #[test]
    fn wrapping_keeps_unicode_and_long_message_content() {
        let text = "中文👨‍👩‍👧‍👦e\u{301} test\n第二行";
        let lines = wrap_text(text, 8);
        assert_eq!(lines.concat(), text.replace('\n', ""));
        assert!(lines.iter().all(|line| text_width(line.as_str()) <= 8));
        let mut app = fixture();
        app.store.messages[1].text = "这是长消息。".repeat(100);
        app.timeline_anchor = Some((2, 5));
        let text = snapshot(&mut app, 45, 18);
        assert!(text.contains("长消息"));
        assert!(text.contains("回到底部"));
    }

    #[test]
    fn modal_mouse_targets_do_not_activate_background_controls() {
        let mut app = fixture();
        snapshot(&mut app, 80, 24);
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, target)| matches!(target, Target::Chat(1)))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, target)| matches!(target, Target::Message(2)))
        );
        app.action_menu = Some(1);
        app.menu_scope = crate::menu::Scope::Message {
            chat: 1,
            message: 2,
        };
        snapshot(&mut app, 80, 24);
        assert!(!app.hit_targets.is_empty());
        assert!(app.hit_targets.iter().all(|(_, target)| !matches!(
            target,
            Target::Chat(_) | Target::Message(_) | Target::Composer
        )));
        app.close_overlays();
        app.show_help = true;
        snapshot(&mut app, 80, 24);
        assert!(
            app.hit_targets
                .iter()
                .all(|(_, target)| !matches!(target, Target::Chat(_) | Target::Message(_)))
        );
    }

    #[test]
    fn folder_modal_renders_distinct_keyboard_cursor_and_keeps_tab_offset() {
        let mut app = fixture();
        app.store.apply(&json!({
            "@type": "updateChatFolders",
            "chat_folders": [
                {"id": 7, "name": {"text": {"text": "工作"}}},
                {"id": 8, "name": {"text": {"text": "朋友"}}}
            ]
        }));
        app.folder_offset = 1;
        app.show_folders = true;
        app.folder_cursor = 2;
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let rect = app
            .hit_targets
            .iter()
            .find(|(_, target)| *target == Target::Folder(crate::store::ChatList::Folder(8)))
            .unwrap()
            .0;
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(rect.x, rect.y)].symbol(), "›");
        assert_eq!(buffer[(rect.x, rect.y)].bg, palette().selected);
        assert_eq!(app.folder_offset, 1);
    }

    #[test]
    fn error_states_use_error_color_without_tinting_login_hints() {
        let mut app = fixture();
        app.auth.state.clear();
        app.tdlib_connected = false;
        app.status = "无法连接，请在设置中查看 TDLib 状态".into();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut found_error_text = false;
        for y in 1..23 {
            for x in 0..80 {
                if buffer[(x, y)].symbol() == "无" {
                    assert_eq!(buffer[(x, y)].fg, palette().error);
                    found_error_text = true;
                    break;
                }
            }
        }
        assert!(found_error_text, "connection error text not rendered");

        // Login form validation error must not tint the bottom keyboard hint red.
        app.auth.begin_setup();
        app.auth.message = "API ID 应为大于零的数字".into();
        app.auth.is_error = true;
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 23)].fg, palette().muted);

        // Non-retryable failed message must still display its failure status in error color.
        let mut app = fixture();
        app.store.messages[1].info.sending = crate::store::Sending::Failed {
            can_retry: false,
            reason: "禁止发送".into(),
        };
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut found_failed_status = false;
        for y in 1..20 {
            let mut x = 0u16;
            while x < 80 {
                if buffer[(x, y)].symbol() == "失"
                    && x + 2 < 80
                    && buffer[(x + 2, y)].symbol() == "败"
                {
                    assert_eq!(buffer[(x, y)].fg, palette().error);
                    found_failed_status = true;
                    break;
                }
                x += (text_width(buffer[(x, y)].symbol()) as u16).max(1);
            }
            if found_failed_status {
                break;
            }
        }
        assert!(found_failed_status, "non-retryable failed status missing");
    }

    #[test]
    fn small_sticker_cursor_quote_ellipsis_and_mouse_off_badge_render() {
        let mut app = fixture();
        app.mouse_enabled = false;
        app.store.messages[1].info.extras_mut().reply = Some(crate::store::Reply {
            chat_id: 1,
            message_id: 1,
            excerpt: "这是一段非常非常长的被引用消息内容用于验证末尾省略号不会被裁切掉".into(),
        });
        let output = snapshot(&mut app, 45, 18);
        assert!(output.contains("[鼠标关]"));
        assert!(
            output
                .lines()
                .any(|line| line.contains('│') && line.contains('…')),
            "reply quote ellipsis clipped: {output}"
        );

        app.sticker_picker = true;
        app.sticker_cursor = 0;
        app.store.recent_stickers.push(Sticker {
            file_id: 10,
            emoji: "👋".into(),
            width: 100,
            height: 100,
            duration: 0,
            is_animation: false,
            preview: MediaRef {
                file_id: 10,
                path: None,
                kind: MediaKind::Sticker,
                detail: None,
            },
        });
        let mut terminal = Terminal::new(TestBackend::new(30, 12)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let tile = app
            .hit_targets
            .iter()
            .find(|(_, t)| *t == Target::Sticker(0))
            .unwrap()
            .0;
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(tile.x, tile.y)].bg, palette().selected);
    }

    #[test]
    fn help_and_settings_scrollbars_and_theme_toggle_render() {
        let mut app = fixture();
        app.show_help = true;
        snapshot(&mut app, 45, 18);
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| matches!(t, Target::Scroll(Pane::Modal, _)))
        );
        app.close_overlays();
        app.show_settings = true;
        let output = snapshot(&mut app, 80, 24);
        assert!(output.contains("配色："));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::CycleTheme))
        );
    }

    #[test]
    fn desktop_parity_quick_switcher_chat_info_multiselect_and_rich_timeline_render() {
        let mut app = fixture();
        // Quick switcher filters loaded chats and exposes clickable jump targets.
        app.quick_switcher = Some(crate::QuickSwitcher {
            global_messages: false,
            query: "小林".into(),
            cursor: "小林".len(),
            selected: 0,
            scroll: 0,
        });
        let output = snapshot(&mut app, 80, 24);
        assert!(output.contains("快速切换会话") && output.contains("小林"));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::QuickSwitchChat(2))
        );
        app.quick_switcher = None;

        // Chat info is an inline sidebar at >= 120 cols and a modal below 120 cols.
        if let Some(chat) = app.store.chat_mut_by_id(1) {
            chat.subtitle = "12 位成员".into();
            chat.username = "teleaf_dev".into();
            chat.bio = "终端客户端讨论组".into();
            chat.pinned_message = Some(crate::store::PinnedBanner {
                id: 1,
                excerpt: "置顶公告".into(),
            });
            chat.unread = 2;
            chat.read_inbox = 1;
        }
        app.show_chat_info = true;
        let wide = snapshot(&mut app, 130, 32);
        assert!(!app.chat_info_modal);
        assert!(wide.contains("@teleaf_dev") && wide.contains("终端客户端讨论组"));
        let narrow = snapshot(&mut app, 80, 24);
        assert!(app.chat_info_modal);
        assert!(narrow.contains("会话详情") && narrow.contains("@teleaf_dev"));
        app.show_chat_info = false;

        // Pinned banner, unread divider, reactions, media progress card, spoiler & dynamic composer.
        app.store.messages[0].info.extras_mut().reactions = vec![crate::store::Reaction {
            emoji: "👍".into(),
            custom_emoji_id: None,
            count: 4,
            chosen: true,
        }];
        app.store.messages[0].info.extras_mut().entities = vec![crate::store::TextEntity {
            start: 0,
            end: "我们".len(),
            kind: crate::store::EntityKind::Spoiler,
        }];
        app.store.messages[1].outgoing = false;
        app.store.messages[1].media = Some(MediaRef {
            file_id: 90,
            path: None,
            kind: MediaKind::Document,
            detail: None,
        });
        app.store.messages[1].info.extras_mut().media_meta = Some(crate::store::MediaMeta {
            file_name: "design.pdf".into(),
            size_bytes: 2 * 1024 * 1024,
            downloaded_bytes: 1024 * 1024,
            duration_secs: 0,
            downloading: true,
        });
        app.input_mode = InputMode::Send;
        app.draft = "第一行\n第二行\n第三行\n第四行".into();
        let rich = snapshot(&mut app, 110, 32);
        assert!(rich.contains("置顶：置顶公告"));
        assert!(rich.contains("2 条未读消息"));
        assert!(rich.contains("👍 4"));
        assert!(rich.contains("design.pdf") && rich.contains("50%"));
        assert!(rich.contains('░'));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::PinnedBanner(1))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Reaction(1, 0))
        );
        assert!(composer_height(&app, 70, 30) > 4);

        // Multi-select replaces composer with batch action bar.
        app.multi_select = vec![1, 2];
        let multi = snapshot(&mut app, 110, 32);
        assert!(multi.contains("多选模式 · 已选 2 条消息"));
        assert!(
            multi
                .lines()
                .filter(|line| line.contains("✓▎") || line.contains("✓┃") || line.contains("✓│"))
                .count()
                >= 2
        );
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| matches!(t, Target::MessageAction(_, Action::Menu | Action::Reply)))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Command(Action::MultiForward))
        );
    }

    #[test]
    fn proxy_modal_link_preview_inline_keyboard_comments_albums_and_topics_render() {
        let mut app = fixture();
        // 1. Proxy list & add form (masks password).
        app.proxy.open = true;
        app.proxy.entries = vec![crate::proxy::ProxyEntry {
            id: 1,
            server: "127.0.0.1".into(),
            port: 7890,
            kind: crate::proxy::ProxyKind::Socks5,
            enabled: true,
            ping_ms: Some(42),
            pinging: false,
            ping_error: None,
        }];
        let list_view = snapshot(&mut app, 110, 32);
        assert!(list_view.contains("代理设置") && list_view.contains("SOCKS5 127.0.0.1:7890"));
        assert!(list_view.contains("42 ms"));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::ProxyEntry(0))
        );

        app.proxy.form = Some(crate::proxy::ProxyForm {
            password: "super-secret".into(),
            password_cursor: 12,
            ..Default::default()
        });
        let form_view = snapshot(&mut app, 110, 32);
        assert!(form_view.contains("新增代理") && !form_view.contains("super-secret"));
        app.proxy.open = false;
        app.proxy.form = None;

        // 2. Link preview, inline keyboard, comment pill & album grouping.
        app.store.messages[0].info.media_album_id = 999;
        app.store.messages[1].info.media_album_id = 999;
        app.store.messages[0].info.extras_mut().link_preview = Some(crate::store::LinkPreview {
            instant_view_version: 0,
            site_name: "GitHub".into(),
            title: "Teleaf Repo".into(),
            description: "终端客户端仓库".into(),
            url: "https://github.com/YoisakiKnd/teleaf".into(),
        });
        app.store.messages[0].info.extras_mut().inline_keyboard = vec![vec![
            crate::store::InlineButton {
                text: "官网".into(),
                kind: crate::store::InlineButtonKind::Url("https://telegram.org".into()),
            },
            crate::store::InlineButton {
                text: "确认".into(),
                kind: crate::store::InlineButtonKind::Callback("b2s=".into()),
            },
        ]];
        app.store.messages[0].info.can_get_thread = true;
        app.store.messages[0].info.reply_count = 7;
        app.timeline_heights.clear();
        app.selected_message = Some(1);
        let timeline = snapshot(&mut app, 110, 36);
        assert!(timeline.contains("[相册 1/2]"));
        assert_eq!(app.timeline_rows.len(), 1);
        assert!(timeline.contains("GitHub · Teleaf Repo") && timeline.contains("终端客户端仓库"));
        assert!(timeline.contains("官网 ↗") && timeline.contains("确认"));
        assert!(timeline.contains("7 条评论"));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::InlineButton(1, 0, 1))
        );
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::CommentThread(1))
        );

        // 3. Link & mention picker modal.
        app.link_picker = Some(crate::LinkPicker {
            items: vec![
                crate::store::LinkItem::Url("https://example.com".into()),
                crate::store::LinkItem::Mention("@teleaf".into()),
            ],
            selected: 0,
        });
        let picker = snapshot(&mut app, 100, 30);
        assert!(picker.contains("消息中的链接与 @提及") && picker.contains("@teleaf"));
        app.link_picker = None;

        // 4. Forum topics modal.
        if let Some(chat) = app.store.chat_mut_by_id(1) {
            chat.is_forum = true;
            chat.topics = vec![crate::store::ForumTopic {
                thread_id: 42,
                title: "发布公告".into(),
                unread: 3,
                pinned: true,
                order: 0,
                closed: false,
                last_preview: "v0.3.0".into(),
            }];
        }
        app.show_topics = true;
        let topics = snapshot(&mut app, 100, 30);
        assert!(topics.contains("群组话题") && topics.contains("发布公告"));
        assert!(
            app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::TopicEntry(0))
        );
    }
}
