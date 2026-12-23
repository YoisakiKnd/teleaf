use super::*;
use teleaf_core::{QUICK_REACTIONS, menu};

#[derive(Clone, Copy)]
pub(super) struct MenuPoint(pub Signal<Option<Point<Points>>>);

// Keep the menu outside the virtualized message list. Permission responses
// can rebuild a bubble or change the list of actions while the menu is open.
pub(super) fn desktop(b: Bridge, point: MenuPoint) -> View {
    let origin = point.0.get_untracked();
    let available = signal(window());
    cleanup(move || point.0.set(None));
    let dismiss = move || overlays::dismiss(b, Layer::ActionMenu);
    view()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0()
        .on_layout(move |bounds: &Bounds<Points>| available.set(bounds.size))
        .child(
            view()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .test_id("menu-outside")
                .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| dismiss())
                .on_press(dismiss),
        )
        .child(
            view()
                .absolute()
                .style_with(move |style| {
                    let size = available.get();
                    let width = 276f32.min((size.width.0 - 16.).max(0.));
                    let height = b
                        .read(D::OVERLAY | D::TIMELINE, |s| {
                            let pending = if menu::loading_permissions(s) {
                                24.
                            } else {
                                0.
                            };
                            // Padding, reaction bar, dividers and the details row.
                            96. + pending + menu::items(s).count() as f32 * 35.
                        })
                        .min(540.)
                        .min((size.height.0 - 68.).max(0.));
                    let x = origin.map_or((size.width.0 - width) * 0.5, |p| p.x.0 + 4.);
                    let y = origin.map_or((size.height.0 - height) * 0.5, |p| p.y.0 + 4.);
                    style
                        .w(px(width))
                        .h(px(height))
                        .left(px(x.min(size.width.0 - width - 8.).max(8.)))
                        .top(px(y.min(size.height.0 - height - 8.).max(52.)))
                })
                .bg(PANEL)
                .border_1()
                .border_color(DIVIDER)
                .p_1()
                .rounded_2xl()
                .shadow_lg()
                .overflow_hidden()
                .test_id("message-menu")
                .child(menu(b)),
        )
}

fn order(action: Action) -> u8 {
    match action {
        Action::Reply => 0,
        Action::Repeat => 1,
        Action::Copy => 2,
        Action::CopyLink => 3,
        Action::Edit | Action::Retry => 4,
        Action::Forward => 5,
        Action::SaveMessage => 6,
        Action::React => 7,
        Action::ToggleMultiSelect => 8,
        Action::PinMessage | Action::UnpinMessage => 9,
        Action::Delete | Action::AlbumDelete => 11,
        _ => 10,
    }
}

fn menu_icon(action: Action) -> Icon {
    match action {
        Action::Reply | Action::CommentThread | Action::JumpToQuote | Action::JumpToMessage => {
            Icon::Reply
        }
        Action::Edit => Icon::Edit,
        Action::Copy => Icon::Copy,
        Action::Forward | Action::AlbumForward => Icon::Forward,
        Action::SaveMessage | Action::AlbumSave => Icon::Bookmark,
        Action::Repeat | Action::Retry => Icon::Repeat,
        Action::PinMessage | Action::UnpinMessage => Icon::Pin,
        Action::React | Action::StickerPack => Icon::Smile,
        Action::ToggleMultiSelect | Action::Poll | Action::InlineButtons => Icon::Select,
        Action::Preview => Icon::Play,
        Action::OpenExternal => Icon::External,
        Action::SaveFileAs | Action::AlbumExport | Action::SaveGif => Icon::Down,
        Action::CopyLink | Action::OpenMessageLink => Icon::Link,
        Action::ToggleSpoiler => Icon::Details,
        Action::Delete | Action::AlbumDelete => Icon::Trash,
        _ => Icon::More,
    }
}

fn entry(b: Bridge, item: menu::Item, danger: bool) -> View {
    let action = item.action;
    let label = match action {
        Action::SaveFileAs => "另存为…",
        Action::SaveMessage => "收藏消息",
        Action::Repeat => "+1  复读到当前会话",
        Action::React => "更多表情回应",
        _ => item.label,
    };
    let execute = move || {
        if action == Action::SaveFileAs {
            media_viewer::save_selected(b)
        } else {
            b.dispatch(Cmd::ExecuteMenu(action))
        }
    };
    // Display and bind the same key as the core menu. Normal key bindings
    // yield to an active editor so typing cannot trigger a send.
    let shortcut = match item.key {
        '\0' => String::new(),
        ' ' => {
            on_key("space", move |_| execute());
            "Space".into()
        }
        key if key.is_ascii_uppercase() => {
            on_key(&format!("shift+{}", key.to_ascii_lowercase()), move |_| {
                execute()
            });
            format!("⇧{key}")
        }
        key => {
            on_key(&key.to_string(), move |_| execute());
            key.to_ascii_uppercase().to_string()
        }
    };
    menu_item(menu_icon(action), label, shortcut, danger, execute)
        .test_id(&format!("menu-{action:?}"))
}

pub fn menu(b: Bridge) -> View {
    let details = signal(false);
    let pill_h = px(if nsh_core::element::os().is_desktop() {
        32.
    } else {
        40.
    });
    view()
        .flex_1()
        .gap_1()
        .test_id("menu")
        .child(
            row()
                .px_1()
                .py(px(2.))
                .gap(px(1.))
                .children(QUICK_REACTIONS.map(|glyph| {
                    view()
                        .flex_1()
                        .min_h(pill_h)
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .hover(|s| s.bg(ACTIVE))
                        .child(text(glyph).text_size(px(18.)))
                        .on_press(move || {
                            if let Some(message_id) = b.read(D::default(), |s| s.selected_message) {
                                b.action(Action::Cancel);
                                b.dispatch(Cmd::ToggleReaction {
                                    message_id,
                                    emoji: glyph.into(),
                                })
                            }
                        })
                }))
                .child(
                    view()
                        .w(pill_h)
                        .h(pill_h)
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(FIELD)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .on_press(move || b.dispatch(Cmd::ExecuteMenu(Action::React)))
                        .child(icon_sized(Icon::Plus, 15., MUTED)),
                ),
        )
        .child(view().h(px(1.)).bg(DIVIDER).mx_1())
        .child(
            scroll()
                .flex_1()
                .test_id("menu-scroll")
                .child(dynamic(move || {
                    b.read(D::OVERLAY | D::TIMELINE, |s| {
                        if details.get() {
                            return message_details(s, details);
                        }
                        let mut list = view().gap(px(1.));
                        let mut items = menu::items(s).collect::<Vec<_>>();
                        items.sort_by_key(|item| order(item.action));
                        if menu::loading_permissions(s) {
                            list = list.child(note("正在读取消息权限…").px_3().py_1());
                        }
                        let mut tail = view().gap(px(1.));
                        for item in items {
                            let danger =
                                matches!(item.action, Action::Delete | Action::AlbumDelete);
                            let entry = entry(b, item, danger);
                            if danger {
                                tail = tail.child(entry);
                            } else {
                                list = list.child(entry);
                            }
                        }
                        list.child(
                            menu_item(Icon::Details, "消息详情", "", false, move || {
                                details.set(true)
                            })
                            .test_id("menu-details"),
                        )
                        .child(view().h(px(1.)).bg(DIVIDER).mx_2())
                        .child(tail)
                    })
                })),
        )
}

fn message_details(s: &teleaf_core::CoreState, details: Signal<bool>) -> View {
    let body = view().gap_2().child(
        menu_item(Icon::Back, "返回消息菜单", "", false, move || {
            details.set(false)
        })
        .test_id("menu-back"),
    );
    let Some(msg) = s.selected_message() else {
        return body;
    };
    let extra = msg.info.extras();
    let mut rows = vec![("发送者", s.store.sender_label(msg))];
    if let Some(stamp) = msg.info.stamp {
        rows.push(("发送时间", format!("{} {}", stamp.date(), stamp.time())));
    }
    rows.push(("消息 ID", msg.id.to_string()));
    if let Some(origin) = &extra.forwarded_from {
        rows.push(("转发自", s.store.forward_label(origin)));
    }
    for (key, n) in [
        ("浏览", extra.view_count),
        ("转发", extra.forward_count),
        ("回复", msg.info.reply_count),
    ] {
        if n > 0 {
            rows.push((key, n.to_string()));
        }
    }
    body.children(rows.into_iter().map(|(key, value)| {
        row()
            .px_3()
            .py_1()
            .child(note(key))
            .child(view().flex_1())
            .child(text(value).text_color(INK).text_size(px(13.)).truncate())
    }))
}
