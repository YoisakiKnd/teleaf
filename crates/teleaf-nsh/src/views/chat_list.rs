use super::*;
use teleaf_core::{
    CoreState,
    calendar::{self, Stamp},
    store::unix_now,
};

pub(super) fn chat_time(stamp: Stamp, today: Option<Stamp>) -> String {
    match today {
        Some(d) if d.same_date(stamp) => stamp.time(),
        Some(d) if d.year == stamp.year => format!("{}月{}日", stamp.month, stamp.day),
        _ => format!("{}/{:02}/{:02}", stamp.year, stamp.month, stamp.day),
    }
}

pub fn sidebar(
    b: Bridge,
    in_chat: Signal<bool>,
    searching: Signal<Option<i64>>,
    drawer: Option<Signal<bool>>,
) -> View {
    let visible = use_context::<avatar::Visible>().unwrap().chats;
    let range = signal(None::<(usize, usize)>);
    // Share the ordering between virtual cells, their keys and the avatar
    // viewport. Looking up a deep row must not walk the tree from the start.
    let ids = computed(move || b.read(D::CHAT_LIST, |s| s.store.chat_ids().collect::<Vec<_>>()));
    let quick_open = computed(move || b.read(D::OVERLAY, |s| s.quick_switcher.is_some()));
    let quick_index = signal(0usize);
    let quick_scroller = element_ref();
    effect(move || {
        if quick_open.get() {
            quick_index.set(0);
            quick_switcher::bind_keys(b, quick_index, quick_scroller);
        }
    });
    effect(move || {
        let files = if quick_open.get() {
            b.read(D::CHAT_LIST | D::OVERLAY, |s| {
                s.quick_entries()
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, (id, ..))| {
                        let chat_id = s.global_hit_key(i).map_or(id, |(c, _)| c);
                        Some(s.store.chat_avatar(chat_id)?.file_id)
                    })
                    .take(64)
                    .collect()
            })
        } else if let Some((lo, hi)) = range.get() {
            ids.with(|v| {
                b.read(D::CHAT_LIST, |s| {
                    v.iter()
                        .take(hi + 1)
                        .skip(lo)
                        .filter_map(|&id| Some(s.store.chat_avatar(id)?.file_id))
                        .take(128)
                        .collect()
                })
            })
        } else {
            Vec::new()
        };
        visible.set(files);
    });
    cleanup(move || visible.set(Vec::new()));
    let desktop = use_context::<DesktopWindow>();
    let controls = dynamic(move || {
        if quick_open.get() {
            row()
                .flex_1()
                .min_w(px(0.))
                .gap_1()
                .child(
                    row()
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(33.))
                        .rounded_full()
                        .bg(FIELD)
                        .border_1()
                        .border_color(BRAND)
                        .pl_3()
                        .pr_1()
                        .gap_1()
                        .child(icon_sized(Icon::Search, 15., ACCENT))
                        .child(
                            bare_field("搜索会话或消息…")
                                .flex_1()
                                .min_w(px(0.))
                                .px_1()
                                .py_0()
                                .text_size(px(13.5))
                                .max_length(128)
                                .auto_focus(true)
                                .test_id("quick-query")
                                .value(move || quick_switcher::query_value(b))
                                .on_change(move |v: &str| {
                                    quick_index.set(0);
                                    let mode = b.read(D::default(), |s| s.global_message_mode());
                                    quick_switcher::set_query(b, v.into(), mode);
                                })
                                .on_submit(move |_: &str| {
                                    quick_switcher::submit_selected(b, in_chat, quick_index)
                                }),
                        ),
                )
                .child(
                    icon_btn(Icon::Close, "退出搜索 (Esc)", move || {
                        overlays::dismiss(b, Layer::QuickSwitcher)
                    })
                    .test_id("quick-close"),
                )
                .into_element()
        } else {
            row()
                .flex_1()
                .min_w(px(0.))
                .gap_1()
                .child(
                    row()
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(32.))
                        .rounded_full()
                        .bg(FIELD)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .px_3()
                        .gap_2()
                        .test_id("quick")
                        .on_press(move || b.dispatch(Cmd::OpenQuickSwitcher))
                        .child(icon_sized(Icon::Search, 15., MUTED))
                        .child(
                            text("搜索")
                                .text_size(px(13.))
                                .text_color(MUTED)
                                .flex_1()
                                .truncate(),
                        )
                        .child(when(
                            || !cfg!(any(target_os = "ios", target_os = "android")),
                            || {
                                text(if cfg!(target_os = "macos") {
                                    "⌘K"
                                } else {
                                    "Ctrl+K"
                                })
                                .text_size(px(11.))
                                .text_color(MUTED)
                            },
                        )),
                )
                .child(
                    icon_btn(Icon::Plus, "通讯录 / 新建会话", move || {
                        b.dispatch(Cmd::OpenContacts);
                    })
                    .test_id("contacts-open"),
                )
                .child(
                    icon_btn(Icon::Bookmark, "收藏夹", move || {
                        batch(|| {
                            b.action(Action::Saved);
                            in_chat.set(true);
                        })
                    })
                    .test_id("saved-open"),
                )
                .child(desktop.is_none().then(|| {
                    icon_btn(Icon::Settings, "设置", move || {
                        b.dispatch(Cmd::OpenStorageStats)
                    })
                    .test_id("settings-open")
                }))
                .into_element()
        }
    });
    let side = view().bg(PANEL).test_id("sidebar");
    let side = if let Some(docked) = drawer {
        side.child(header_bar(
            view()
                .child(heading("会话").flex_1().min_w(px(0.)).truncate())
                .child(
                    icon_btn(Icon::Settings, "设置", move || {
                        batch(|| {
                            in_chat.set(true);
                            b.dispatch(Cmd::OpenStorageStats);
                        });
                    })
                    .test_id("drawer-settings"),
                )
                .child(when(
                    || columns::available() >= columns::TWO_COLUMNS,
                    move || {
                        icon_btn(Icon::Sidebar, "固定侧栏", move || {
                            batch(|| {
                                in_chat.set(true);
                                docked.set(true);
                            });
                        })
                        .test_id("dock-chats")
                    },
                ))
                .child(
                    icon_btn(Icon::Close, "收起会话栏", move || {
                        batch(|| {
                            if quick_open.get_untracked() {
                                overlays::dismiss(b, Layer::QuickSwitcher);
                            }
                            in_chat.set(true);
                        })
                    })
                    .test_id("close-chats"),
                ),
        ))
        .child(row().px_3().h(px(48.)).child(controls))
    } else {
        side.child(chrome::toolbar(view().child(controls)))
    };
    side.child(dynamic(move || {
        b.read(D::CONNECTION | D::AUTH, |s| {
            if s.demo {
                return None;
            }
            let status = s.connection_label.as_str();
            (!matches!(status, "" | "在线")).then(|| {
                view()
                    .px_3()
                    .py_1()
                    .bg(SURFACE_ACTIVE)
                    .border_b_1()
                    .border_b_color(DIVIDER)
                    .items_center()
                    .child(note(status).text_color(ACCENT))
            })
        })
    }))
    .child(dynamic(move || {
        if quick_open.get() {
            quick_switcher::results_body(b, in_chat, quick_index, quick_scroller).into_element()
        } else {
            view()
                .flex_1()
                .child(folders(b))
                .child(
                    list(
                        move || ids.with(Vec::len),
                        move |at| {
                            let cell = computed(move || {
                                let id = ids.with(|v| v.get(at.index()).copied())?;
                                b.read(D::CHAT_LIST | D::ACTIVE_CHAT, |s| ChatRow::read(s, id))
                            });
                            dynamic(move || {
                                cell.with(|c| c.as_ref().map(|c| chat(b, c, in_chat, searching)))
                            })
                        },
                    )
                    .flex_1()
                    .estimated_item_size(px(72.))
                    .key_at(move |i| ids.with(|v| v.get(i).copied()))
                    .test_id("chats")
                    .empty(
                        view().py_8().items_center().gap_1().child(
                            text(move || {
                                b.read(D::CHAT_LIST, |s| {
                                    if s.store.exhausted_lists.contains(&s.store.selected_list)
                                        || s.demo
                                    {
                                        "暂无会话"
                                    } else {
                                        "正在加载会话…"
                                    }
                                })
                            })
                            .text_size(px(13.5))
                            .text_color(MUTED),
                        ),
                    )
                    .on_viewable_items_change(move |v: &ViewableItems| range.set(v.viewable))
                    .load_more_threshold(0.3)
                    .on_load_more(move || {
                        if b.read(D::default(), |s| {
                            !s.store.exhausted_lists.contains(&s.store.selected_list)
                        }) {
                            b.dispatch(Cmd::LoadMoreChats)
                        }
                    }),
                )
                .into_element()
        }
    }))
}

fn folders(b: Bridge) -> impl IntoElement {
    let tabs = computed(move || {
        b.read(D::CHAT_LIST, |s| {
            s.store
                .chat_lists()
                .into_iter()
                .map(|(list, title)| {
                    (
                        title,
                        s.store.list_unread(list) as usize,
                        s.store.selected_list == list,
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    // Give every tab a share of the spare width while preserving its natural
    // minimum. For overflow, reveal the current tab on selection or resize,
    // without fighting a manual horizontal scroll.
    let strip = element_ref();
    let viewport = signal(0f32);
    let content = signal(0f32);
    let center = signal(0f32);
    effect(move || {
        let width = viewport.get();
        let max = content.get() - width;
        if width > 0. && max > 0. {
            let x = (center.get() - width / 2.).clamp(0., max);
            strip.scroll_to(Point::new(px(x), px(0.)), false);
        }
    });
    row()
        .h(px(38.))
        .flex_none()
        .border_b_1()
        .border_b_color(DIVIDER)
        .items_center()
        .child(
            scroll()
                .horizontal()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .element_ref(&strip)
                .on_layout(move |r: &Bounds<Points>| viewport.set(r.size.width.0))
                .test_id("folder-strip")
                .child(dynamic(move || {
                    row()
                        .min_w(percentage(1.))
                        .px_1()
                        .gap_1()
                        .on_layout(move |r: &Bounds<Points>| content.set(r.size.width.0))
                        .children(tabs.get().into_iter().enumerate().map(
                            |(i, (title, count, selected))| {
                                let tab = folder_tab(title, count, selected, move || {
                                    b.dispatch(Cmd::SelectFolder(i))
                                })
                                .px(px(5.))
                                .flex_grow(1.)
                                .flex_shrink(0.)
                                .items_center()
                                .test_id(&format!("folder-{i}"));
                                if selected {
                                    tab.on_layout(move |r: &Bounds<Points>| {
                                        center.set(r.origin.x.0 + r.size.width.0 / 2.)
                                    })
                                } else {
                                    tab
                                }
                            },
                        ))
                })),
        )
        .child(
            icon_btn(Icon::Edit, "管理聊天文件夹", move || {
                b.action(Action::Folders)
            })
            .w(px(28.))
            .h(px(28.))
            .mr_1()
            .flex_none()
            .test_id("manage-folders"),
        )
}

fn badge(label: String, muted: bool) -> View {
    if label.is_empty() {
        return view()
            .flex_none()
            .w(px(12.))
            .h(px(12.))
            .rounded_full()
            .bg(if muted { BADGE_MUTED } else { ACCENT });
    }
    view()
        .flex_none()
        .min_w(px(20.))
        .h(px(20.))
        .px(px(6.))
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(if muted { BADGE_MUTED } else { BRAND })
        .child(
            text(label)
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if muted { INK } else { ON_BRAND }),
        )
}

// Keep only the fields painted by a mounted cell. Updates to other chats
// (or just their order) should not replace its controls or context menu.
#[derive(PartialEq)]
struct ChatRow {
    id: i64,
    active: bool,
    title: String,
    avatar: Option<i32>,
    online: bool,
    private: bool,
    muted: bool,
    outgoing_read: Option<bool>,
    last_stamp: Option<Stamp>,
    mention_count: i64,
    unread: i64,
    is_marked_as_unread: bool,
    pinned: bool,
    archived: bool,
}

impl ChatRow {
    fn read(s: &CoreState, id: i64) -> Option<Self> {
        let c = s.store.chat(id)?;
        Some(Self {
            id,
            active: s.store.active_chat == Some(id),
            title: c.title.clone(),
            avatar: c.avatar.as_ref().map(|a| a.file_id),
            online: s.store.chat_status(c).is_online(unix_now()),
            private: matches!(c.peer, Some(teleaf_core::store::ChatPeer::Private(_))),
            muted: c.muted,
            outgoing_read: c
                .last_outgoing
                .then_some(c.latest_message_id <= c.read_outbox),
            last_stamp: c.last_stamp,
            mention_count: c.mention_count,
            unread: c.unread,
            is_marked_as_unread: c.is_marked_as_unread,
            pinned: s.store.chat_pinned(id, s.store.selected_list),
            archived: s.store.archived(id),
        })
    }
}

#[derive(PartialEq)]
enum Preview {
    Typing(String),
    Draft(String),
    Message(Option<String>, String),
}

fn preview(b: Bridge, id: i64, active: bool, secondary: AdaptiveColor) -> impl IntoElement {
    let content = computed(move || {
        if active {
            b.watch(D::COMPOSER);
        }
        b.read(D::CHAT_LIST, |s| {
            let c = s.store.chat(id)?;
            if !c.typing.is_empty() {
                return Some(Preview::Typing(c.typing.clone()));
            }
            if let Some(draft) = s.draft_snippet(id) {
                return Some(Preview::Draft(draft.chars().take(100).collect()));
            }
            let sender = if c.last_outgoing
                || c.is_channel
                || matches!(c.peer, Some(teleaf_core::store::ChatPeer::Private(_)))
            {
                None
            } else {
                c.last_sender
                    .and_then(|sender| s.store.sender_name(sender))
                    .map(|name| format!("{}：", name.chars().take(10).collect::<String>()))
            };
            Some(Preview::Message(sender, c.preview.clone()))
        })
    });
    dynamic(move || {
        content.with(|value| {
            let (prefix, label, color) = match value.as_ref()? {
                Preview::Typing(t) => (None, t, ACCENT),
                Preview::Draft(t) => (Some(("草稿：", DANGER)), t, secondary),
                Preview::Message(sender, t) => (sender.as_deref().map(|s| (s, INK)), t, secondary),
            };
            Some(
                row()
                    .gap_1()
                    .flex_1()
                    .min_w(px(0.))
                    .child(prefix.map(|(name, color)| {
                        text(name.to_owned())
                            .max_w(percentage(0.4))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color)
                    }))
                    .child(
                        text(label.clone())
                            .text_color(color)
                            .text_size(px(13.))
                            .flex_1()
                            .truncate(),
                    ),
            )
        })
    })
}

fn chat(b: Bridge, c: &ChatRow, in_chat: Signal<bool>, searching: Signal<Option<i64>>) -> View {
    let id = c.id;
    let is_active =
        c.active && (use_context::<DesktopWindow>().is_some() || columns::available() >= COMPACT);
    let secondary = if is_active { CHAT_ACTIVE_META } else { MUTED };
    let pinned = c.pinned;

    let mut top = row().gap_1().child(
        text(c.title.clone())
            .text_size(px(14.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(INK)
            .flex_1()
            .truncate(),
    );
    if c.muted {
        top = top.child(icon_sized(Icon::Mute, 13., secondary));
    }
    if let Some(read) = c.outgoing_read {
        top = top.child(icon_sized(
            if read { Icon::Read } else { Icon::Check },
            14.,
            ACCENT,
        ));
    }
    if let Some(stamp) = c.last_stamp {
        top = top.child(
            text(chat_time(stamp, calendar::local(unix_now())))
                .text_size(px(11.5))
                .text_color(secondary)
                .flex_none(),
        );
    }

    let mut bottom = row()
        .gap_1()
        .h(px(20.))
        .child(preview(b, id, c.active, secondary));

    if c.mention_count > 0 {
        bottom = bottom.child(badge(format!("@{}", c.mention_count), false));
    }
    if c.unread > 0 || c.is_marked_as_unread {
        bottom = bottom.child(badge(
            match c.unread {
                0 => String::new(),
                1000.. => "999+".into(),
                n => n.to_string(),
            },
            c.muted,
        ));
    } else if pinned {
        bottom = bottom.child(icon_sized(Icon::Pin, 14., secondary));
    }

    let bg = if is_active { CHAT_ACTIVE } else { PANEL };
    let anchor = element_ref();
    let open = signal(false);
    let archived = c.archived;
    let visit = move |action| {
        batch(|| {
            open.set(false);
            b.dispatch(Cmd::SelectChat(id));
            in_chat.set(true);
            match action {
                Action::Search => searching.set(Some(id)),
                Action::ChatInfo if b.read(D::default(), |s| s.show_chat_info) => (),
                _ => b.action(action),
            }
        });
    };
    let run = move |cmd| {
        open.set(false);
        b.dispatch(cmd);
    };
    let private = c.private;
    let muted = c.muted;
    let unread = c.is_marked_as_unread || c.unread > 0;
    let mute_sub = signal(false);
    let menu = when(
        move || open.get(),
        move || {
            cleanup(move || mute_sub.set(false));
            nsh_base::popover()
                .anchor(anchor)
                .open(move || Some(open.get()))
                .on_open_change(move |e: &nsh_base::PopoverEvent| {
                    if let nsh_base::PopoverEvent::OpenChange(v, _) = e {
                        open.set(*v);
                        if !*v {
                            mute_sub.set(false);
                        }
                    }
                })
                .child(
                    view()
                        .bg(PANEL)
                        .border_1()
                        .border_color(DIVIDER)
                        .shadow_md()
                        .p_1()
                        .gap(px(1.))
                        .rounded_xl()
                        .w(px(204.))
                        .test_id(&format!("chat-menu-{id}"))
                        .child(dynamic(move || {
                            if mute_sub.get() {
                                return view()
                                    .gap(px(1.))
                                    .test_id("chat-mute-submenu")
                                    .child(menu_item(Icon::Back, "返回", "", false, move || {
                                        mute_sub.set(false)
                                    }))
                                    .child(view().mx_2().my_1().h(px(1.)).bg(DIVIDER))
                                    .children(
                                        [
                                            ("静音 1 小时", 3600),
                                            ("静音 8 小时", 28800),
                                            ("静音 2 天", 172_800),
                                            ("永久静音", i32::MAX),
                                            ("恢复通知", 0),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(label, secs)| {
                                                menu_item(
                                                    if secs == 0 { Icon::Bell } else { Icon::Mute },
                                                    label,
                                                    "",
                                                    false,
                                                    move || {
                                                        run(Cmd::MuteChatFor {
                                                            chat_id: id,
                                                            seconds: secs,
                                                        })
                                                    },
                                                )
                                            },
                                        ),
                                    );
                            }
                            view()
                                .gap(px(1.))
                                .child(
                                    menu_item(
                                        if private { Icon::User } else { Icon::Details },
                                        "会话详情",
                                        "",
                                        false,
                                        move || visit(Action::ChatInfo),
                                    )
                                    .test_id("chat-menu-info"),
                                )
                                .child(
                                    menu_item(Icon::Search, "搜索消息", "", false, move || {
                                        visit(Action::Search)
                                    })
                                    .test_id("chat-menu-search"),
                                )
                                .child(view().mx_2().my_1().h(px(1.)).bg(DIVIDER))
                                .child(menu_item(
                                    Icon::Pushpin,
                                    if pinned { "取消置顶" } else { "置顶" },
                                    "",
                                    false,
                                    move || run(Cmd::TogglePin(id)),
                                ))
                                .child(menu_item(
                                    if muted { Icon::Bell } else { Icon::Mute },
                                    if muted { "取消静音" } else { "静音" },
                                    "",
                                    false,
                                    move || run(Cmd::ToggleMute(id)),
                                ))
                                .child(
                                    menu_item(
                                        Icon::Clock,
                                        "定时静音…",
                                        "",
                                        false,
                                        move || mute_sub.set(true),
                                    )
                                    .test_id("chat-menu-timed-mute"),
                                )
                                .child(menu_item(
                                    Icon::Check,
                                    if unread {
                                        "标为已读"
                                    } else {
                                        "标为未读"
                                    },
                                    "",
                                    false,
                                    move || run(Cmd::ToggleUnread(id)),
                                ))
                                .child(menu_item(
                                    Icon::Folder,
                                    if archived { "移出归档" } else { "归档" },
                                    "",
                                    false,
                                    move || run(Cmd::ArchiveChat(id, !archived)),
                                ))
                        })),
                )
        },
    );

    let mut card = row()
        .element_ref(&anchor)
        .test_id(&format!("chat-{id}"))
        .px_3()
        .h(px(72.))
        .gap_3()
        .bg(bg)
        .on_press(move || {
            batch(|| {
                b.dispatch(Cmd::SelectChat(id));
                in_chat.set(true)
            })
        })
        .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| open.set(true))
        .on_long_press(move || open.set(true))
        .child(avatar::chat_face(
            b, id, &c.title, c.avatar, c.online, 50., bg,
        ))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .child(top)
                .child(bottom),
        )
        .child(menu);
    if !is_active {
        card = card.hover(|s| s.bg(SURFACE_HOVER));
    }
    view().child(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_uses_local_dates_for_older_chats() {
        let stamp = Stamp {
            year: 2025,
            month: 12,
            day: 2,
            hour: 9,
            minute: 5,
        };
        assert_eq!(chat_time(stamp, Some(stamp)), "09:05");
        assert_eq!(chat_time(stamp, Some(Stamp { day: 3, ..stamp })), "12月2日");
        assert_eq!(
            chat_time(
                stamp,
                Some(Stamp {
                    year: 2026,
                    ..stamp
                })
            ),
            "2025/12/02"
        );
    }
}
