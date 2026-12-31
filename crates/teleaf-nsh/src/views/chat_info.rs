use super::*;
use teleaf_core::{
    parity::MediaFilter,
    store::{ChatPeer, MediaKind},
};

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

fn photo_tile(
    b: Bridge,
    index: impl Fn() -> usize + 'static,
    column: usize,
    visible: Signal<Option<(usize, usize)>>,
) -> AnyElement {
    let cell = computed(move || {
        let index = index();
        if !visible
            .get()
            .is_some_and(|(lo, hi)| (lo..=hi).contains(&index))
        {
            return None;
        }
        b.read(D::TIMELINE | D::FILES | D::OVERLAY, |s| {
            if s.preview_message.is_some() {
                return None;
            }
            let m = s.store.search_results.get(index * 3 + column)?;
            let source = s
                .shared_photo_source(m)
                .map(|(file, path)| (file, path.to_owned()));
            Some((m.id, s.media_hidden(m), source))
        })
    });
    dynamic(move || {
        let tile = view()
            .flex_1()
            .h(px(86.))
            .rounded_lg()
            .overflow_hidden()
            .bg(PANEL)
            .items_center()
            .justify_center();
        let Some((id, hidden, source)) = cell.get() else {
            return tile;
        };
        let tile = tile
            .test_id(&format!("info-photo-{id}"))
            .on_press(move || b.dispatch(Cmd::OpenSharedPhoto(id)));
        if hidden {
            return tile.child(note("点击揭示").test_id(&format!("info-hidden-{id}")));
        }
        let Some((file, path)) = source else {
            return tile.child(icon_sized(Icon::File, 18., MUTED));
        };
        let key = (
            file,
            160,
            160,
            teleaf_core::media::View {
                preview: true,
                ..Default::default()
            },
        );
        let src = b.tile_source(key, path);
        tile.child(dynamic(move || match src.get() {
            Some(pixels) => image(pixels)
                .w_full()
                .h_full()
                .object_fit(nsh_core::ResizeMode::Cover)
                .test_id(&format!("info-pixels-{id}"))
                .into_element(),
            None => icon_sized(Icon::File, 18., MUTED).into_element(),
        }))
    })
    .into_element()
}

fn media_result(
    b: Bridge,
    tab: Signal<Option<MediaFilter>>,
    filter: MediaFilter,
    m: &teleaf_core::store::Message,
) -> View {
    use MediaFilter::*;
    let id = m.id;
    let glyph = match m.media.as_ref().map(|med| med.kind) {
        Some(MediaKind::Voice) => Icon::Mic,
        Some(MediaKind::Video | MediaKind::VideoNote | MediaKind::Audio) => Icon::Play,
        Some(MediaKind::Document) => Icon::File,
        _ if filter == Link => Icon::Link,
        _ if filter == Pinned => Icon::Pin,
        _ => Icon::Details,
    };
    let title = if let Some(meta) = &m.info.extras().media_meta
        && !meta.file_name.is_empty()
        && !m.info.extras().media_spoiler
        && !m.info.extras().self_destructing
    {
        meta.file_name.clone()
    } else {
        let (kind, snippet) = timeline::result_preview(m, 80);
        snippet
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| kind.unwrap_or("消息").into())
    };
    let sub = m
        .info
        .stamp
        .map(|st| format!("{} {}", st.date(), st.time()))
        .unwrap_or_default();
    row()
        .px_2()
        .py_2()
        .gap_2()
        .rounded_xl()
        .bg(PANEL)
        .hover(|s| s.bg(SURFACE_HOVER))
        .test_id(&format!("info-hit-{id}"))
        .on_press(move || {
            batch(|| {
                tab.set(None);
                b.dispatch(Cmd::JumpToMessage(id));
            })
        })
        .child(icon_sized(glyph, 16., ACCENT))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(1.))
                .child(
                    text(title)
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate(),
                )
                .child(note(sub).truncate()),
        )
}

fn shared_media_pane(b: Bridge, tab: Signal<Option<MediaFilter>>) -> View {
    use MediaFilter::*;
    let active_tab = tab.get();
    let tabs = [
        (Photo, "图片"),
        (Document, "文件"),
        (Link, "链接"),
        (Voice, "语音"),
        (Pinned, "置顶"),
    ];
    let header = scroll()
        .horizontal()
        .h(px(38.))
        .flex_none()
        .child(row().gap_1().children(tabs.map(|(filter, label)| {
            underline_tab(label, active_tab == Some(filter), move || {
                batch(|| {
                    tab.set(Some(filter));
                    b.dispatch(Cmd::SearchChat {
                        query: String::new(),
                        filter,
                    });
                });
            })
            .test_id(&format!("info-media-{filter:?}"))
        })));
    let mut section = view()
        .rounded_2xl()
        .bg(FIELD)
        .p_2()
        .gap_2()
        .test_id("info-shared-media")
        .child(
            row()
                .px_1()
                .child(note("共享媒体").font_weight(FontWeight::SEMIBOLD).flex_1())
                .child(when(
                    move || tab.get().is_some(),
                    move || {
                        icon_btn(Icon::Close, "收起共享媒体", move || {
                            batch(|| {
                                tab.set(None);
                                b.dispatch(Cmd::ClearSearch);
                            })
                        })
                        .w(px(26.))
                        .h(px(26.))
                    },
                )),
        )
        .child(header);
    if let Some(filter) = active_tab {
        let columns = if filter == Photo { 3 } else { 1 };
        let height = if filter == Photo { 90. } else { 56. };
        let visible = signal(None::<(usize, usize)>);
        let count = computed(move || {
            b.read(D::TIMELINE, |s| {
                if s.show_search && s.parity.filter == filter {
                    s.store.search_results.len().div_ceil(columns)
                } else {
                    0
                }
            })
        });
        let rows =
            list(
                move || count.get(),
                move |at| {
                    if filter == Photo {
                        return row()
                            .h(px(height))
                            .gap_1()
                            .children((0..3).map(move |column| {
                                photo_tile(b, move || at.index(), column, visible)
                            }))
                            .into_element();
                    }
                    dynamic(move || {
                        b.read(D::TIMELINE, |s| {
                            let m = s.store.search_results.get(at.index())?;
                            Some(media_result(b, tab, filter, m))
                        })
                    })
                    .into_element()
                },
            )
            .estimated_item_size(px(height))
            .key_at(move |i| {
                b.read(D::TIMELINE, |s| {
                    s.store.search_results.get(i * columns).map(|m| m.id)
                })
            })
            .on_viewable_items_change(move |v: &ViewableItems| visible.set(v.viewable))
            .test_id(if filter == Photo {
                "info-media-grid"
            } else {
                "info-media-list"
            })
            .flex_1();
        section = section
            .child(
                view()
                    .flex_none()
                    .h(move || px(height * count.get().min(4) as f32))
                    .child(rows),
            )
            .child(dynamic(move || {
                let (loading, failed, more) = b.read(D::TIMELINE, |s| {
                    (s.search_pending(), s.search_failed(), s.search_has_more())
                });
                if loading {
                    return Some(note("正在加载…").self_center().py_3().into_element());
                }
                if more || failed {
                    return Some(
                        button(
                            if failed {
                                "重新加载"
                            } else {
                                "加载更多"
                            },
                            move || {
                                if more {
                                    b.dispatch(Cmd::MoreSearch)
                                } else {
                                    b.dispatch(Cmd::SearchChat {
                                        query: String::new(),
                                        filter,
                                    })
                                }
                            },
                        )
                        .test_id("info-media-more")
                        .into_element(),
                    );
                }
                (count.get() == 0).then(|| note("暂无内容").self_center().py_3().into_element())
            }));
    }
    section
}

pub fn details(
    b: Bridge,
    searching: Signal<Option<i64>>,
    media_tab: Signal<Option<MediaFilter>>,
) -> AnyElement {
    let confirm = signal(None::<(i64, &'static str)>);
    let copied = signal(None::<i64>);
    let mute_options = signal(None::<i64>);
    let content = view()
        .gap_3()
        .child(dynamic(move || {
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
                    let handle = format!("@{}", c.username.trim_start_matches('@'));
                    profile = profile.child(dynamic(move || {
                        let handle = handle.clone();
                        let label = if copied.get() == Some(id) {
                            format!("已复制 {handle}")
                        } else {
                            handle.clone()
                        };
                        note(label)
                            .text_color(ACCENT)
                            .px_2()
                            .py(px(2.))
                            .rounded_md()
                            .hover(|s| s.bg(SURFACE_HOVER))
                            .test_id("copy-username")
                            .on_press(move || {
                                drop(set_clipboard_text(handle.clone()));
                                copied.set(Some(id));
                            })
                    }));
                }
                if online {
                    profile = profile.child(note("在线").text_color(ACCENT));
                } else if !status.is_empty() {
                    profile = profile.child(note(&status));
                } else if !c.subtitle.is_empty() {
                    profile = profile.child(note(&c.subtitle));
                }

                let open_search = move || {
                    media_tab.set(None);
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
                    .child(profile_action(Icon::Search, "搜索消息", open_search));
                let mut info = view().gap_3().child(profile).child(actions);
                if !c.bio.is_empty() {
                    info = info.child(
                        view()
                            .p_3()
                            .rounded_xl()
                            .bg(FIELD)
                            .gap_1()
                            .child(note("简介"))
                            .child(text(c.bio.clone()).text_size(px(13.5)).selectable(true)),
                    );
                }
                Some(info)
            })
        }))
        // Keep the list mounted while notifications, file progress and pagination
        // refresh the profile or its action buttons.
        .child(dynamic(move || shared_media_pane(b, media_tab)))
        .child(social::group_manage_pane(b))
        .child(dynamic(move || {
            b.read(D::CHAT_INFO | D::CHAT_LIST, |s| {
                let c = s.store.chat(s.store.active_chat?)?;
                let id = c.id;
                let options = view()
                    .border_t_1()
                    .border_t_color(DIVIDER)
                    .pt_1()
                    .child(
                        menu_item(Icon::Clock, "定时静音", "", false, move || {
                            mute_options.update(|cur| {
                                *cur = if *cur == Some(id) { None } else { Some(id) };
                            });
                        })
                        .test_id("info-timed-mute"),
                    )
                    .child(when(
                        move || mute_options.get() == Some(id),
                        move || {
                            row()
                                .flex_wrap()
                                .gap_1()
                                .px_3()
                                .py_2()
                                .test_id("info-mute-choices")
                                .children(
                                    [
                                        ("1 小时", 3600),
                                        ("8 小时", 28800),
                                        ("2 天", 172_800),
                                        ("永久", i32::MAX),
                                        ("恢复", 0),
                                    ]
                                    .map(|(label, secs)| {
                                        button(label, move || {
                                            mute_options.set(None);
                                            b.dispatch(Cmd::MuteChatFor {
                                                chat_id: id,
                                                seconds: secs,
                                            });
                                        })
                                    }),
                                )
                        },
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
                let mut info = view().gap_3().child(options);
                if c.mention_count > 0 {
                    info = info.child(action(b, "清除未读提及", Action::ClearMentions));
                }
                if c.is_forum {
                    info = info.child(button("论坛话题", move || b.dispatch(Cmd::OpenTopics)));
                }
                let blocked = c.blocked;
                let is_channel = c.is_channel;
                let is_member = c.is_member;
                match c.peer {
                    Some(ChatPeer::Private(user_id)) => {
                        info = info
                            .child(
                                row()
                                    .gap_1()
                                    .flex_wrap()
                                    .child(
                                        button("查看故事", move || {
                                            b.dispatch(Cmd::OpenChatStories(id))
                                        })
                                        .test_id("open-stories"),
                                    )
                                    .child(
                                        button("秘密聊天", move || {
                                            b.dispatch(Cmd::CreateSecretChat(user_id))
                                        })
                                        .test_id("start-secret-chat"),
                                    ),
                            )
                            .child(
                                view()
                                    .p_2()
                                    .rounded_xl()
                                    .bg(FIELD)
                                    .gap_1()
                                    .child(note("消息自动删除"))
                                    .child(
                                        row().gap_1().flex_wrap().children(
                                            [
                                                ("关闭", 0),
                                                ("1 天", 86_400),
                                                ("7 天", 604_800),
                                                ("30 天", 2_592_000),
                                            ]
                                            .map(
                                                |(label, ttl)| {
                                                    button(label, move || {
                                                        b.dispatch(Cmd::SetAutoDeleteTime {
                                                            chat_id: id,
                                                            ttl,
                                                        })
                                                    })
                                                },
                                            ),
                                        ),
                                    ),
                            )
                            .child(dynamic(move || {
                                if confirm.get() == Some((id, "block")) {
                                    view()
                                        .p_3()
                                        .rounded_xl()
                                        .bg(FIELD)
                                        .gap_2()
                                        .test_id("confirm-block")
                                        .child(note(if blocked {
                                            "确定取消屏蔽该用户？"
                                        } else {
                                            "确定屏蔽该用户？对方将无法向你发送消息。"
                                        }))
                                        .child(
                                            row()
                                                .justify_end()
                                                .child(button("取消", move || confirm.set(None)))
                                                .child(
                                                    btn_danger(
                                                        if blocked {
                                                            "确认取消"
                                                        } else {
                                                            "确认屏蔽"
                                                        },
                                                        move || {
                                                            confirm.set(None);
                                                            b.dispatch(Cmd::BlockUser {
                                                                user_id,
                                                                block: !blocked,
                                                            });
                                                        },
                                                    )
                                                    .test_id("confirm-block-ok"),
                                                ),
                                        )
                                } else {
                                    btn_danger(
                                        if blocked {
                                            "取消屏蔽"
                                        } else {
                                            "屏蔽用户"
                                        },
                                        move || confirm.set(Some((id, "block"))),
                                    )
                                    .test_id("block-user")
                                }
                            }))
                    }
                    Some(ChatPeer::Supergroup(_) | ChatPeer::BasicGroup(_)) => {
                        let join_label = if is_channel {
                            "订阅频道"
                        } else {
                            "加入群组"
                        };
                        let leave_label = if is_channel {
                            "退出频道"
                        } else {
                            "退出群组"
                        };
                        info = info.child(dynamic(move || {
                            if confirm.get() == Some((id, "leave")) {
                                view()
                                    .p_3()
                                    .rounded_xl()
                                    .bg(FIELD)
                                    .gap_2()
                                    .test_id("confirm-leave")
                                    .child(note(if is_channel {
                                        "确定取消订阅并退出该频道？"
                                    } else {
                                        "确定退出该群组？"
                                    }))
                                    .child(
                                        row()
                                            .justify_end()
                                            .child(button("取消", move || confirm.set(None)))
                                            .child(
                                                btn_danger("确认退出", move || {
                                                    confirm.set(None);
                                                    b.dispatch(Cmd::LeaveChat(id));
                                                })
                                                .test_id("confirm-leave-ok"),
                                            ),
                                    )
                            } else {
                                match is_member {
                                    Some(true) => btn_danger(leave_label, move || {
                                        confirm.set(Some((id, "leave")))
                                    })
                                    .test_id("leave-chat"),
                                    Some(false) => btn_primary(join_label, move || {
                                        b.dispatch(Cmd::JoinChat(id))
                                    })
                                    .test_id("join-chat"),
                                    None => row()
                                        .gap_1()
                                        .child(
                                            button(join_label, move || {
                                                b.dispatch(Cmd::JoinChat(id))
                                            })
                                            .test_id("join-chat"),
                                        )
                                        .child(
                                            btn_danger(leave_label, move || {
                                                confirm.set(Some((id, "leave")))
                                            })
                                            .test_id("leave-chat"),
                                        ),
                                }
                            }
                        }))
                    }
                    _ => {}
                }
                Some(info)
            })
        }));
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
        .child(scroll().flex_1().p_3().child(content))
        .into_element()
}
