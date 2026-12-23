use super::*;
use teleaf_core::store::ChatPeer;

fn profile_action(icon: Icon, label: &'static str, f: impl Fn() + 'static) -> View {
    view()
        .flex_1()
        .h(px(60.))
        .gap_1()
        .items_center()
        .justify_center()
        .bg(FIELD)
        .rounded_xl()
        .hover(|s| s.bg(SURFACE_HOVER))
        .on_press(f)
        .child(icon_sized(icon, 21., ACCENT))
        .child(
            note(label)
                .text_color(ACCENT)
                .font_weight(FontWeight::MEDIUM),
        )
}

pub fn details(b: Bridge, searching: Signal<Option<i64>>) -> AnyElement {
    view()
        .flex_1()
        .bg(PANEL)
        .test_id("details")
        .child(header_bar(
            view()
                .child(
                    heading("会话详情")
                        .text_size(px(15.))
                        .flex_1()
                        .min_w(px(0.))
                        .truncate(),
                )
                .child(
                    icon_btn(Icon::Close, "关闭详情", move || {
                        b.dispatch(Cmd::ToggleChatInfo)
                    })
                    .test_id("back-details"),
                ),
        ))
        .child(scroll().flex_1().p_3().child(dynamic(move || {
            b.read(D::CHAT_INFO | D::CHAT_LIST, |s| {
                let c = s.store.chat(s.store.active_chat?)?;
                let id = c.id;
                let now = teleaf_core::store::unix_now();
                let online = s.store.chat_status(c).is_online(now);
                let status = s.store.chat_status_label(c, now);
                let mut profile = view()
                    .items_center()
                    .py_2()
                    .gap_1()
                    .child(avatar::chat(b, &s.store, c, 88., PANEL))
                    .child(heading(c.title.clone()).text_size(px(19.)).truncate());
                if !c.username.is_empty() {
                    profile = profile.child(
                        note(format!("@{}", c.username.trim_start_matches('@'))).text_color(ACCENT),
                    );
                }
                if online {
                    profile = profile.child(note("在线").text_color(ACCENT));
                } else if !status.is_empty() {
                    profile = profile.child(note(&status));
                } else if !c.subtitle.is_empty() {
                    profile = profile.child(note(&c.subtitle));
                }

                let open_media = move || {
                    if b.read(D::default(), |s| s.chat_info_modal) {
                        b.dispatch(Cmd::ToggleChatInfo);
                    }
                    searching.set(Some(id));
                };
                let pinned = s.store.chat_pinned(id, s.store.selected_list);
                let actions = row()
                    .child(
                        profile_action(
                            if c.muted { Icon::Bell } else { Icon::Mute },
                            if c.muted { "取消静音" } else { "静音" },
                            move || b.dispatch(Cmd::ToggleMute(id)),
                        )
                        .test_id("mute"),
                    )
                    .child(
                        profile_action(
                            Icon::Pin,
                            if pinned {
                                "取消置顶"
                            } else {
                                "置顶会话"
                            },
                            move || b.dispatch(Cmd::TogglePin(id)),
                        )
                        .test_id("pin-chat"),
                    )
                    .child(profile_action(Icon::Search, "共享媒体", open_media));
                let mut info = view().gap_3().child(profile).child(actions);
                if !c.bio.is_empty() {
                    info = info.child(
                        view()
                            .p_3()
                            .rounded_xl()
                            .bg(FIELD)
                            .gap_1()
                            .child(note("简介"))
                            .child(text(c.bio.clone()).text_size(px(13.5))),
                    );
                }
                let shared = view().gap_2().child(note("共享内容")).child(
                    row().flex_wrap().gap_1().children({
                        use teleaf_core::parity::MediaFilter::*;
                        [Photo, Document, Link, Voice, Video, Audio, Animation].map(|filter| {
                            button(filter.label(), move || {
                                batch(|| {
                                    open_media();
                                    b.dispatch(Cmd::SearchChat {
                                        query: String::new(),
                                        filter,
                                    });
                                })
                            })
                        })
                    }),
                );
                let options = view()
                    .border_t_1()
                    .border_t_color(DIVIDER)
                    .pt_1()
                    .child(menu_item(
                        Icon::Mute,
                        "定时静音",
                        "",
                        false,
                        move || b.action(Action::MuteDuration),
                    ))
                    .child(menu_item(
                        Icon::Folder,
                        if s.store.archived(id) {
                            "取消归档"
                        } else {
                            "归档会话"
                        },
                        "",
                        false,
                        move || b.action(Action::Archive),
                    ))
                    .child(menu_item(
                        Icon::Check,
                        if c.is_marked_as_unread || c.unread > 0 {
                            "标为已读"
                        } else {
                            "标为未读"
                        },
                        "",
                        false,
                        move || b.action(Action::MarkUnread),
                    ));
                info = info.child(shared).child(options);
                if c.mention_count > 0 {
                    info = info.child(action(b, "清除未读提及", Action::ClearMentions));
                }
                if c.is_forum {
                    info = info.child(button("论坛话题", move || b.dispatch(Cmd::OpenTopics)));
                }
                match c.peer {
                    Some(ChatPeer::Private(_)) => {
                        info = info.child(btn_danger(
                            if c.blocked {
                                "取消屏蔽"
                            } else {
                                "屏蔽用户"
                            },
                            move || b.action(Action::Block),
                        ))
                    }
                    Some(ChatPeer::Supergroup(_) | ChatPeer::BasicGroup(_)) => {
                        info = info.child(
                            row()
                                .gap_1()
                                .child(action(b, "加入", Action::Join))
                                .child(btn_danger("退出群组", move || b.action(Action::Leave))),
                        )
                    }
                    _ => {}
                }
                Some(info)
            })
        })))
        .into_element()
}
